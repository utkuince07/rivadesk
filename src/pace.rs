//! Bağlantının kaldırdığı kadar göndermek: onaylardan gecikme ve hız ölçülür, bit hızı ona uyar.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const MIN_KBPS: u32 = 150;
pub const MAX_KBPS: u32 = 40_000;
/// Temkinli başla: hızlı hatta bir saniyede dört katına çıkar, yavaş hattı ilk karede tıkamaz.
const START_KBPS: u32 = 2_000;
/// Yolda birikmesine izin verilen kuyruk.
const QUEUE: Duration = Duration::from_millis(120);
const MAX_FRAMES: usize = 60;

struct Sent {
    n: u64,
    at: Instant,
    bytes: usize,
}

pub struct Pacer {
    /// Henüz karşıya varmayan kareler: hattı ölçer.
    wire: VecDeque<Sent>,
    /// Henüz çizilmeyen kareler: yavaş izleyende birikmeyi önler.
    undrawn: VecDeque<(u64, Instant)>,
    /// İzleyen varışı ayrıca bildiriyor; bildirmeyende çizim onayı ikisinin yerine geçer.
    split: bool,
    kbps: u32,
    /// Boş hattın gecikmesi: bu ve önceki dilimin en küçüğü.
    base: [Option<Duration>; 2],
    base_since: Instant,
    /// Değerlendirme penceresi: en küçük gecikme, onaylanan ve gönderilen bayt.
    low: Option<Duration>,
    acked: usize,
    sent: usize,
    since: Instant,
    /// En son kuyruk oluştuğunda hattın taşıdığı hız.
    limit: Option<u32>,
}

impl Pacer {
    pub fn new(now: Instant) -> Self {
        Self {
            wire: VecDeque::new(),
            undrawn: VecDeque::new(),
            split: false,
            kbps: START_KBPS,
            base: [None; 2],
            base_since: now,
            low: None,
            acked: 0,
            sent: 0,
            since: now,
            limit: None,
        }
    }

    pub fn kbps(&self) -> u32 {
        self.kbps
    }

    fn base(&self) -> Duration {
        self.base.iter().flatten().min().copied().unwrap_or(Duration::from_millis(100))
    }

    /// Yeni kare gönderilebilir mi; değilse en erken ne zaman yeniden bakılmalı.
    pub fn blocked(&self, now: Instant) -> Option<Duration> {
        // İlk onaya kadar hat hakkında hiçbir şey bilinmiyor.
        if self.base == [None; 2] && !self.undrawn.is_empty() {
            return Some(Duration::from_millis(100));
        }
        // Yavaş hatta bile iki kare yolda olabilir: biri çizilirken öteki gelir.
        if self.undrawn.len() < 2 {
            return None;
        }
        let limit = self.base() + QUEUE;
        let age = now.saturating_duration_since(self.undrawn[0].1);
        // Yaşlanan kare ancak onayla düşer; genç kuyruk her an gönderime açıktır.
        (age > limit || self.undrawn.len() >= MAX_FRAMES).then_some(Duration::from_millis(100))
    }

    pub fn sent(&mut self, n: u64, bytes: usize, now: Instant) {
        self.sent += bytes;
        self.wire.push_back(Sent { n, at: now, bytes });
        self.undrawn.push_back((n, now));
    }

    /// `n` ve öncesi çizildi.
    pub fn ack(&mut self, n: u64, now: Instant) {
        while self.undrawn.front().is_some_and(|f| f.0 <= n) {
            self.undrawn.pop_front();
        }
        if !self.split {
            self.arrived(n, now);
        }
    }

    /// `n` ve öncesi karşıya vardı.
    pub fn got(&mut self, n: u64, now: Instant) {
        self.split = true;
        self.arrived(n, now);
    }

    fn arrived(&mut self, n: u64, now: Instant) {
        let mut delay = None;
        while self.wire.front().is_some_and(|f| f.n <= n) {
            let f = self.wire.pop_front().unwrap();
            self.acked += f.bytes;
            delay = Some(now.saturating_duration_since(f.at));
        }
        let Some(delay) = delay else { return };
        if now.saturating_duration_since(self.base_since) > Duration::from_secs(10) {
            self.base = [None, self.base[0]];
            self.base_since = now;
        }
        self.base[0] = Some(self.base[0].map_or(delay, |b| b.min(delay)));
        self.low = Some(self.low.map_or(delay, |l| l.min(delay)));

        let span = now.saturating_duration_since(self.since);
        if span < Duration::from_millis(250) {
            return;
        }
        // Görüntüleyici simge durumundaydı ya da ekran duruyordu: bu aralık hat hakkında bir şey söylemez.
        if span > Duration::from_secs(2) {
            (self.acked, self.sent, self.since, self.low) = (0, 0, now, None);
            return;
        }
        let rate = |bytes: usize| (bytes as f64 * 8e-3 / span.as_secs_f64()) as u32;
        let (delivered, offered) = (rate(self.acked), rate(self.sent));
        let queue = self.low.take().unwrap_or_default().saturating_sub(self.base());
        // Pencerenin en iyi gecikmesi bile yüksekse kuyruk birikmiştir.
        if queue > Duration::from_millis(35) {
            // Birikeni eritmek için taşınanın biraz altına in.
            self.kbps = self.kbps.min(delivered) * 85 / 100;
            self.limit = Some(delivered);
        } else if queue < Duration::from_millis(20) && offered > self.kbps / 2 {
            // Yalnızca hattın gerçekten sınandığı durumda artır; bilinen sınıra yaklaşınca yavaşla.
            let step = match self.limit {
                None => 3,
                Some(l) if self.kbps < l * 88 / 100 => 12,
                Some(_) => 50,
            };
            self.kbps += self.kbps / step + 10;
            // Sınır kuyruk oluşmadan aşıldıysa hat hızlanmıştır.
            if self.limit.is_some_and(|l| self.kbps > l * 115 / 100) {
                self.limit = None;
            }
        }
        self.kbps = self.kbps.clamp(MIN_KBPS, MAX_KBPS);
        (self.acked, self.sent, self.since) = (0, 0, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `link` kbit/sn'lik, `delay` ms'lik hat; 60 kare/sn gönderim. (kare/sn, kbps, en uzun gecikme)
    fn simulate(link: f64, delay: u64) -> (usize, u32, Duration) {
        let start = Instant::now();
        let at = |us: u64| start + Duration::from_micros(us);
        let mut p = Pacer::new(start);
        let (mut free, mut n, mut frames, mut worst) = (0u64, 0, 0, 0);
        let mut acks: VecDeque<(u64, u64, u64)> = VecDeque::new();
        for us in (0..30_000_000u64).step_by(16_667) {
            while acks.front().is_some_and(|a| a.0 <= us) {
                let (t, n, from) = acks.pop_front().unwrap();
                p.ack(n, at(t));
                if us > 15_000_000 {
                    worst = worst.max(t - from);
                }
            }
            if p.blocked(at(us)).is_some() {
                continue;
            }
            let bytes = p.kbps() as usize * 125 / 60;
            n += 1;
            p.sent(n, bytes, at(us));
            free = free.max(us) + (bytes as f64 * 8000.0 / link) as u64;
            acks.push_back((free + delay * 1000, n, us));
            if us > 15_000_000 {
                frames += 1;
            }
        }
        (frames / 15, p.kbps(), Duration::from_micros(worst))
    }

    /// Hat hızlı, izleyen her kareye 25 ms harcıyor: kareler azalır ama görüntü bozulmaz, gecikme büyümez.
    #[test]
    fn slow_viewer_is_not_a_slow_link() {
        let start = Instant::now();
        let at = |us: u64| start + Duration::from_micros(us);
        let mut p = Pacer::new(start);
        let (mut free, mut n, mut frames, mut worst) = (0u64, 0, 0, 0);
        let mut acks: VecDeque<(u64, u64, u64)> = VecDeque::new();
        let mut gots: VecDeque<(u64, u64)> = VecDeque::new();
        for us in (0..60_000_000u64).step_by(16_667) {
            while gots.front().is_some_and(|g| g.0 <= us) {
                let (t, n) = gots.pop_front().unwrap();
                p.got(n, at(t));
            }
            while acks.front().is_some_and(|a| a.0 <= us) {
                let (t, n, from) = acks.pop_front().unwrap();
                p.ack(n, at(t));
                worst = worst.max(t - from);
            }
            if p.blocked(at(us)).is_some() {
                continue;
            }
            n += 1;
            p.sent(n, p.kbps() as usize * 125 / 60, at(us));
            gots.push_back((us + 5_000, n));
            free = free.max(us + 5_000) + 25_000;
            acks.push_back((free, n, us));
            frames += 1;
            assert!(us < 10_000_000 || p.kbps() > MAX_KBPS / 2, "{us}: {} kbps", p.kbps());
        }
        assert!(frames / 60 >= 36, "{} kare/sn", frames / 60);
        assert!(worst < 200_000, "{worst} µs gecikme");
    }

    #[test]
    fn sixty_frames_fit_very_different_links() {
        for (link, delay) in [(1_500.0, 80), (5_000.0, 40), (20_000.0, 150), (1e6, 5)] {
            let (fps, kbps, worst) = simulate(link, delay);
            assert!(fps >= 55, "{link} kbit, {delay} ms: {fps} kare/sn, {kbps} kbps");
            assert!(kbps as f64 > link.min(MAX_KBPS as f64) * 0.55, "{link} kbit: hat boş kaldı, {kbps} kbps");
            assert!(worst < Duration::from_millis(delay + 250), "{link} kbit: {worst:?} gecikme");
        }
    }
}
