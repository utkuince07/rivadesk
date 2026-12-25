//! Ekran karesi ve değişen bölgelerin JPEG ya da VP9 olarak kodlanması.
use crate::proto::{Quality, ToViewer};
use crate::video::{Encoder as Video, Yuv};
use anyhow::Result;
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use rayon::prelude::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Monitörün masaüstü koordinatlarındaki yeri (fare girdisi için).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

pub struct Shot {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
    /// Piksel sırası: BGRA ya da RGBA.
    pub bgra: bool,
    pub geometry: Geometry,
}

pub trait ScreenSource {
    fn monitors(&mut self) -> Result<Vec<String>>;
    /// Son çağrıdan beri ekran değişmediyse `None` dönebilir. `buf`: yeniden kullanılabilecek bellek.
    fn grab(&mut self, monitor: usize, buf: Vec<u8>) -> Result<Option<Shot>>;
}

/// `limit` kısa kenarı aşan ekranın gönderilecek boyutu; aşmıyorsa `None`. Boyutlar çifttir.
fn shrunk(w: u32, h: u32, limit: u32) -> Option<(u32, u32)> {
    let short = w.min(h);
    if limit == 0 || short <= limit {
        return None;
    }
    let f = |n: u32| ((n as u64 * limit as u64 + short as u64) / (2 * short as u64) * 2).max(2) as u32;
    Some((f(w), f(h)))
}

/// 4 baytlık pikselleri `from` boyundan `to` boyuna ölçekler.
pub fn resize(px: &[u8], from: (usize, usize), to: (usize, usize)) -> Result<Vec<u8>> {
    use fast_image_resize::{images, FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
    anyhow::ensure!(px.len() == from.0 * from.1 * 4, "geçersiz kare");
    let from = images::ImageRef::new(from.0 as u32, from.1 as u32, px, PixelType::U8x4)?;
    let mut to = images::Image::new(to.0 as u32, to.1 as u32, PixelType::U8x4);
    // Küçültmede her kaynak piksel hesaba katılır: ince yazılar kaybolmaz.
    let opt = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear)).use_alpha(false);
    Resizer::new().resize(&from, &mut to, &opt)?;
    Ok(to.into_vec())
}

pub const TILE: usize = 64;
/// Tek JPEG'in en çok kaç karo genişliğinde/yüksekliğinde olacağı.
const MAX_TILES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// Hazırlanmış kare: hemen gönderilebilecekler ve `Filmer`in kodlayacağı.
#[derive(Default)]
pub struct Work {
    msgs: Vec<ToViewer>,
    film: Option<Job>,
}

impl Work {
    pub fn is_empty(&self) -> bool {
        self.msgs.is_empty() && self.film.is_none()
    }
}

struct Job {
    yuv: Yuv,
    /// Boyut ya da kalite değişti: kodlayıcı baştan açılacak.
    fresh: bool,
    kbps: u32,
    max_q: u32,
    rects: Vec<(u32, u32, u32, u32)>,
}

/// `Filmer`den `FrameEncoder`e dönenler.
#[derive(Default)]
struct Back {
    /// İşi biten kare bellekleri.
    pool: Vec<Yuv>,
    broken: bool,
    /// Son ölçüm penceresindeki video kareleri ve kodlanma süreleri toplamı.
    frames: u32,
    spent: Duration,
}

/// VP9 kodlaması; hazırlıkla aynı anda, ayrı iş parçacığında yürüyebilsin diye ayrıdır.
pub struct Filmer {
    video: Option<Video>,
    back: Arc<Mutex<Back>>,
}

impl Filmer {
    pub fn finish(&mut self, work: Work) -> Vec<ToViewer> {
        let Work { mut msgs, film } = work;
        let Some(mut job) = film else { return msgs };
        let started = Instant::now();
        let data = self.encode(&mut job);
        let mut back = self.back.lock().unwrap();
        back.pool.push(job.yuv);
        match data {
            Ok(data) => {
                back.frames += 1;
                back.spent += started.elapsed();
                // Yeni boyut bildirimi her şeyden önce gitmeli.
                msgs.push(ToViewer::Video { data, rects: job.rects });
            }
            // Bir sonraki hazırlık ekranın tamamını JPEG olarak yeniden gönderir.
            Err(e) => {
                eprintln!("video: {e:#}");
                (self.video, back.broken) = (None, true);
            }
        }
        msgs
    }

    fn encode(&mut self, job: &mut Job) -> Result<Vec<u8>> {
        if job.fresh || self.video.is_none() {
            let (w, h) = job.yuv.size();
            self.video = Some(Video::new(w, h, job.kbps, job.max_q)?);
        }
        self.video.as_mut().expect("az önce açıldı").encode(&mut job.yuv, job.kbps)
    }
}

/// Önceki kareyi tutar ve yalnızca farkları kodlar: küçük değişiklikler JPEG, büyükler VP9.
pub struct FrameEncoder {
    prev: Vec<u8>,
    bgra: bool,
    w: usize,
    h: usize,
    /// Düşük kaliteyle gönderilmiş, durulunca keskinleştirilecek karolar ve son değişme anları.
    blurry: Vec<bool>,
    changed: Vec<Instant>,
    video_ok: bool,
    fresh: bool,
    back: Arc<Mutex<Back>>,
    /// Video karelerinin sırası ve her karo satırının en son değiştiği kare.
    frame: u64,
    row_changed: Vec<u64>,
    /// Karşı taraf küçük kodlanmış videoyu büyütebiliyor.
    pub scaling: bool,
    /// Videonun kodlandığı boyutun özgününe oranı: makine yetişemezse küçülür.
    scale: f64,
    /// Değişmese de tamamı gönderilecek.
    resend: bool,
    quality: Quality,
    /// Kısa kenarın en çok kaç piksel gönderileceği; 0: sınırsız.
    limit: u32,
    /// Küçültme açıkken ekranın özgün son karesi: sınır değişince yeniden ölçeklenir.
    raw: Option<Shot>,
    /// Sınır değişti; ekran aynı olsa da bu kare kodlanacak.
    again: Option<Shot>,
    /// Artık kullanılmayan kare belleği.
    pub spare: Vec<u8>,
}

const SETTLE: Duration = Duration::from_millis(350);
/// 60 kare/sn için videonun kare başına süresi: aşılırsa hedefe inecek kadar küçük kodlanır.
const TOO_SLOW: Duration = Duration::from_micros(15_500);
const COMFORTABLE: Duration = Duration::from_millis(13);
/// Karar için ortalaması alınan kare sayısı.
const WINDOW: u32 = 40;
const MIN_SCALE: f64 = 0.5;
/// Karşılaştırma için kabaca JPEG boyutları (bayt).
const TILE_BYTES: usize = 500;
const SHARP_TILE_BYTES: usize = 2000;

impl FrameEncoder {
    /// `video`: karşı taraf VP9 çözebiliyor.
    pub fn new(quality: Quality, video: bool) -> Self {
        Self {
            prev: vec![],
            bgra: false,
            w: 0,
            h: 0,
            blurry: vec![],
            changed: vec![],
            video_ok: video,
            fresh: true,
            back: Arc::default(),
            frame: 0,
            row_changed: vec![],
            scaling: false,
            scale: 1.0,
            resend: false,
            quality,
            limit: 0,
            raw: None,
            again: None,
            spare: vec![],
        }
    }

    /// Bu kodlayıcının video karelerini işleyecek taraf.
    pub fn filmer(&self) -> Filmer {
        Filmer { video: None, back: self.back.clone() }
    }

    /// Bir sonraki karede ekranın tamamını yeniden gönder.
    pub fn reset(&mut self) {
        self.resend = true;
    }

    pub fn set_quality(&mut self, q: Quality) {
        self.quality = q;
        self.restart(1.0);
        self.reset();
    }

    /// Video baştan, verilen ölçekte başlar.
    fn restart(&mut self, scale: f64) {
        (self.fresh, self.scale) = (true, scale);
        let mut b = self.back.lock().unwrap();
        (b.frames, b.spent) = (0, Duration::ZERO);
    }

    /// Kodlama 60 kare/sn'ye yetişmiyorsa hareketli görüntüyü küçült; duran yerler yine tam netleşir.
    fn keep_up(&mut self) {
        let mut b = self.back.lock().unwrap();
        if std::mem::take(&mut b.broken) {
            (self.video_ok, self.resend) = (false, true);
        }
        if b.frames < WINDOW {
            return;
        }
        let mean = b.spent / b.frames;
        (b.frames, b.spent) = (0, Duration::ZERO);
        drop(b);
        if self.scaling && self.quality != Quality::Best && mean > TOO_SLOW && self.scale > MIN_SCALE + 0.01 {
            // Süre piksel sayısıyla orantılıdır.
            let f = (COMFORTABLE.as_secs_f64() / mean.as_secs_f64()).sqrt();
            self.restart((self.scale * f).max(MIN_SCALE));
        }
    }

    pub fn set_limit(&mut self, limit: u32) {
        if limit == self.limit {
            return;
        }
        self.limit = limit;
        self.again = self.raw.take().or_else(|| {
            let px = std::mem::take(&mut self.prev);
            let (w, h) = (self.w as u32, self.h as u32);
            (self.prev, self.w, self.h) = (vec![], 0, 0);
            (w > 0).then_some(Shot { w, h, px, bgra: self.bgra, geometry: Geometry::default() })
        });
    }

    /// Gönderilecekleri hazırlar; değişiklik yoksa boş. `shot`: `None` ise ekran aynı.
    /// `kbps`: hattın şu an taşıdığı hız.
    pub fn prepare(&mut self, shot: Option<Shot>, kbps: u32) -> Result<Work> {
        let now = Instant::now();
        let (mut out, mut film) = (vec![], None);
        self.keep_up();
        let again = self.again.take();
        let mut unused = None;
        let shot = match shot.or(again) {
            Some(full) => match shrunk(full.w, full.h, self.limit) {
                Some((w, h)) => {
                    let px = resize(&full.px, (full.w as usize, full.h as usize), (w as usize, h as usize))?;
                    let small = Shot { w, h, px, ..full };
                    unused = self.raw.replace(full);
                    Some(small)
                }
                None => {
                    self.raw = None;
                    Some(full)
                }
            },
            None => None,
        };
        let dirty = match shot {
            Some(shot) => {
                let (w, h) = (shot.w as usize, shot.h as usize);
                anyhow::ensure!(w > 0 && h > 0 && shot.px.len() == w * h * 4, "geçersiz kare");
                let full = (w, h, shot.bgra) != (self.w, self.h, self.bgra);
                let old = std::mem::replace(&mut self.prev, shot.px);
                let tiles = w.div_ceil(TILE) * h.div_ceil(TILE);
                let dirty = if full {
                    if (w, h) != (self.w, self.h) {
                        out.push(ToViewer::Resize { w: shot.w, h: shot.h });
                        self.restart(1.0);
                    }
                    (self.w, self.h, self.bgra) = (w, h, shot.bgra);
                    self.blurry = vec![false; tiles];
                    self.changed = vec![now; tiles];
                    vec![true; tiles]
                } else {
                    diff(&old, &self.prev, w, h)
                };
                // Ekran belleği özgün boyuttadır; küçültme açıkken onun eskisi geri verilir.
                self.spare = unused.map_or(old, |s| s.px);
                dirty
            }
            None => vec![false; self.blurry.len()],
        };
        // Ekran aynı olsa da tamamı istenmiş olabilir (ör. kalite değişti).
        let all = std::mem::take(&mut self.resend);
        let dirty = if all { vec![true; dirty.len()] } else { dirty };
        let (cols, rows) = (self.w.div_ceil(TILE), self.h.div_ceil(TILE));
        if cols == 0 {
            return Ok(Work { msgs: out, film });
        }

        let (fast_q, sharp, max_q) = match self.quality {
            Quality::Fast => (40, 75, 62),
            Quality::Balanced => (65, 92, 56),
            Quality::Best => (92, 92, 44),
        };
        let per_frame = kbps as usize * 125 / 60;
        let count = dirty.iter().filter(|d| **d).count();
        if count > 0 {
            for ((c, s), _) in self.changed.iter_mut().zip(&mut self.blurry).zip(&dirty).filter(|x| *x.1) {
                (*c, *s) = (now, fast_q != sharp);
            }
            self.frame += 1;
            self.row_changed.resize(rows, self.frame);
            for (s, _) in self.row_changed.iter_mut().zip(dirty.chunks(cols)).filter(|x| x.1.contains(&true)) {
                *s = self.frame;
            }
            if self.video_ok && count > (per_frame / TILE_BYTES).clamp(1, 12) {
                film = Some(self.film(&dirty, cols, rows, kbps * 9 / 10, max_q)?);
                self.blurry.iter_mut().zip(&dirty).for_each(|(b, d)| *b |= d);
            } else {
                out.extend(self.jpegs(&dirty, cols, rows, fast_q)?);
            }
        }

        // Bir süredir değişmeyen bulanık karolar, hareketi geciktirmeyecek kadar azar azar keskinleşir.
        let share = if count > 0 { per_frame / 4 } else { per_frame * 2 };
        let mut left = (share / SHARP_TILE_BYTES).max(1);
        let mut settled = vec![false; dirty.len()];
        for i in 0..dirty.len() {
            if left > 0 && self.blurry[i] && !dirty[i] && now - self.changed[i] > SETTLE {
                (settled[i], self.blurry[i]) = (true, false);
                left -= 1;
            }
        }
        if settled.contains(&true) {
            out.extend(self.jpegs(&settled, cols, rows, sharp)?);
        }
        Ok(Work { msgs: out, film })
    }

    fn film(&mut self, dirty: &[bool], cols: usize, rows: usize, kbps: u32, max_q: u32) -> Result<Job> {
        let part = |n: usize| ((n as f64 * self.scale / 2.0).round() as usize * 2).clamp(2, n.max(2));
        let full = (self.w, self.h);
        let size = if self.scale < 1.0 { (part(full.0), part(full.1)) } else { full };
        let yuv = {
            let mut b = self.back.lock().unwrap();
            b.pool.retain(|y| y.size() == size);
            b.pool.pop()
        };
        let mut yuv = yuv.unwrap_or_else(|| Yuv::new(size.0, size.1));
        if size == full {
            let old: Vec<_> = self.row_changed.iter().map(|c| *c > yuv.seen).collect();
            yuv.update(&self.prev, self.bgra, &old, TILE)?;
        } else {
            let small = resize(&self.prev, full, size)?;
            yuv.update(&small, self.bgra, &vec![true; size.1.div_ceil(TILE)], TILE)?;
        }
        yuv.seen = self.frame;
        let rects = regions(dirty, cols, rows).into_iter().map(|r| {
            let (x, y, w, h) = self.pixels(r);
            (x as u32, y as u32, w as u32, h as u32)
        });
        let rects = rects.collect();
        Ok(Job { yuv, fresh: std::mem::take(&mut self.fresh), kbps, max_q, rects })
    }

    fn pixels(&self, r: Region) -> (usize, usize, usize, usize) {
        let (x, y) = (r.x * TILE, r.y * TILE);
        (x, y, (r.w * TILE).min(self.w - x), (r.h * TILE).min(self.h - y))
    }

    fn jpegs(&self, mask: &[bool], cols: usize, rows: usize, q: u8) -> Result<Vec<ToViewer>> {
        regions(mask, cols, rows)
            .into_par_iter()
            .map(|r| {
                let (x, y, rw, rh) = self.pixels(r);
                let mut px = Vec::with_capacity(rw * rh * 4);
                for row in y..y + rh {
                    px.extend_from_slice(&self.prev[(row * self.w + x) * 4..(row * self.w + x + rw) * 4]);
                }
                let mut jpeg = Vec::with_capacity(px.len() / 12);
                let mut e = Encoder::new(&mut jpeg, q);
                // Yüksek kalitede renkli yazılar bulanmasın diye renk alt örneklemesi yok.
                e.set_sampling_factor(if q >= 90 { SamplingFactor::F_1_1 } else { SamplingFactor::F_2_2 });
                e.encode(&px, rw as u16, rh as u16, if self.bgra { ColorType::Bgra } else { ColorType::Rgba })?;
                Ok(ToViewer::Rect { x: x as u32, y: y as u32, w: rw as u32, h: rh as u32, jpeg })
            })
            .collect()
    }
}

fn diff(a: &[u8], b: &[u8], w: usize, h: usize) -> Vec<bool> {
    let cols = w.div_ceil(TILE);
    let mut out = vec![false; cols * h.div_ceil(TILE)];
    out.par_chunks_mut(cols).enumerate().for_each(|(ty, line)| {
        for y in ty * TILE..((ty + 1) * TILE).min(h) {
            let range = y * w * 4..(y + 1) * w * 4;
            let (ra, rb) = (&a[range.clone()], &b[range]);
            if ra == rb {
                continue;
            }
            for (d, (ta, tb)) in line
                .iter_mut()
                .zip(ra.chunks(TILE * 4).zip(rb.chunks(TILE * 4)))
            {
                *d = *d || ta != tb;
            }
        }
    });
    out
}

/// İşaretli karoları, örtüşmeyen dikdörtgenlere toplar.
pub fn regions(mask: &[bool], cols: usize, rows: usize) -> Vec<Region> {
    let mut left = mask.to_vec();
    let mut out = vec![];
    for y in 0..rows {
        for x in 0..cols {
            if !left[y * cols + x] {
                continue;
            }
            let w = (x..cols.min(x + MAX_TILES)).take_while(|&i| left[y * cols + i]).count();
            let h = (y..rows.min(y + MAX_TILES))
                .take_while(|&j| left[j * cols + x..j * cols + x + w].iter().all(|&d| d))
                .count();
            for j in y..y + h {
                left[j * cols + x..j * cols + x + w].fill(false);
            }
            out.push(Region { x, y, w, h });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hazırlık ve videoyu art arda yürütür.
    struct Both(FrameEncoder, Filmer);
    impl Both {
        fn new(q: Quality, video: bool) -> Self {
            let e = FrameEncoder::new(q, video);
            let f = e.filmer();
            Self(e, f)
        }
        fn encode(&mut self, shot: Option<Shot>, kbps: u32) -> Result<Vec<ToViewer>> {
            Ok(self.1.finish(self.0.prepare(shot, kbps)?))
        }
    }

    fn shot(w: u32, h: u32) -> Shot {
        Shot { w, h, px: vec![128; (w * h * 4) as usize], bgra: false, geometry: Geometry::default() }
    }
    fn rects(m: &[ToViewer]) -> Vec<(u32, u32, u32, u32)> {
        m.iter()
            .filter_map(|m| match m {
                ToViewer::Rect { x, y, w, h, .. } => Some((*x, *y, *w, *h)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn regions_cover_mask_exactly_once() {
        let (cols, rows) = (23, 17);
        let mask: Vec<bool> = (0..cols * rows).map(|_| rand::random::<f32>() < 0.7).collect();
        let mut seen = vec![0; cols * rows];
        for r in regions(&mask, cols, rows) {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    seen[y * cols + x] += 1;
                }
            }
        }
        for (m, s) in mask.iter().zip(seen) {
            assert_eq!(*m as i32, s);
        }
    }

    fn area(m: &[ToViewer]) -> u32 {
        rects(m).iter().map(|r| r.2 * r.3).sum()
    }

    /// Ekran dururken gönderilen bütün keskin bölgelerin alanı.
    fn settle(e: &mut Both) -> u32 {
        assert_eq!(area(&e.encode(None, 8000).unwrap()), 0, "erken keskinleştirme");
        std::thread::sleep(SETTLE + Duration::from_millis(20));
        let mut sum = 0;
        loop {
            match area(&e.encode(None, 8000).unwrap()) {
                0 => return sum,
                n => sum += n,
            }
        }
    }

    #[test]
    fn only_changes_are_sent_then_sharpened() {
        let mut e = Both::new(Quality::Balanced, false);
        let first = e.encode(Some(shot(1000, 700)), 8000).unwrap();
        assert!(matches!(first[0], ToViewer::Resize { w: 1000, h: 700 }));
        assert_eq!(area(&first), 1000 * 700);
        assert!(e.encode(Some(shot(1000, 700)), 8000).unwrap().is_empty());

        // Sağ alt köşedeki tek piksel, kırpılmış kenar karosunu değiştirir.
        let mut s = shot(1000, 700);
        *s.px.last_mut().unwrap() = 0;
        assert_eq!(rects(&e.encode(Some(s), 8000).unwrap()), [(960, 640, 40, 60)]);
        assert_eq!(settle(&mut e), 1000 * 700);
        // Kalite değişince ekran aynı olsa da tamamı gider.
        e.0.set_quality(Quality::Fast);
        assert_eq!(area(&e.encode(None, 8000).unwrap()), 1000 * 700);
    }

    #[test]
    fn resolution_limit_scales_and_returns() {
        assert_eq!(shrunk(1920, 1080, 720), Some((1280, 720)));
        assert_eq!(shrunk(1080, 1920, 480), Some((480, 854)));
        assert_eq!(shrunk(1366, 768, 480), Some((854, 480)));
        assert_eq!((shrunk(1920, 1080, 1080), shrunk(1280, 720, 1440), shrunk(99, 9, 0)), (None, None, None));

        let size = |m: &[ToViewer]| match m[0] {
            ToViewer::Resize { w, h } => (w, h),
            _ => panic!("yeni boyut bildirilmedi"),
        };
        // Bu kalitede sonradan keskinleştirme yoktur; yavaş makinede alan ölçümünü bozmaz.
        let mut e = Both::new(Quality::Best, false);
        assert_eq!(size(&e.encode(Some(shot(1600, 900)), 8000).unwrap()), (1600, 900));
        // Ekran dururken de geçerli olur.
        e.0.set_limit(480);
        let m = e.encode(None, 8000).unwrap();
        assert_eq!((size(&m), area(&m)), ((854, 480), 854 * 480));
        let mut s = shot(1600, 900);
        s.px[..1600 * 4 * 40].fill(0);
        let changed = area(&e.encode(Some(s), 8000).unwrap());
        assert!(changed > 0 && changed <= 854 * 64, "{changed}");
        e.0.set_limit(720);
        assert_eq!(size(&e.encode(None, 8000).unwrap()), (1280, 720));
        e.0.set_limit(0);
        assert_eq!(size(&e.encode(None, 8000).unwrap()), (1600, 900));
    }

    #[test]
    fn big_changes_go_as_video_and_only_dirty_tiles_are_drawn() {
        let mut e = Both::new(Quality::Balanced, true);
        let first = e.encode(Some(shot(1000, 700)), 8000).unwrap();
        assert!(matches!(first[..], [ToViewer::Resize { .. }, ToViewer::Video { .. }]));
        let mut s = shot(1000, 700);
        s.px[..1000 * 4 * 128].fill(10);
        let [ToViewer::Video { rects, .. }] = &e.encode(Some(s), 8000).unwrap()[..] else { panic!() };
        assert_eq!(rects.iter().map(|r| r.2 * r.3).sum::<u32>(), 1000 * 128);
        assert_eq!(settle(&mut e), 1000 * 700);
    }

    #[test]
    fn slow_machine_films_smaller_but_sharpens_fully() {
        let mut e = Both::new(Quality::Balanced, true);
        let mut dec = crate::video::Decoder::new().unwrap();
        let mut film = |e: &mut Both, c: u8| {
            let mut s = shot(1000, 700);
            s.px.fill(c);
            let m = e.encode(Some(s), 8000).unwrap();
            let Some(ToViewer::Video { data, rects }) = m.last() else { panic!("video gelmedi") };
            assert_eq!(rects.iter().map(|r| r.2 * r.3).sum::<u32>(), 1000 * 700);
            let got = dec.frame(data, 1000, 700, &[(936, 636, 64, 64)]).unwrap();
            assert!(got[0].chunks(4).all(|p| p[0].abs_diff(c) < 6), "{c}: {:?}", &got[0][..4]);
            data.len()
        };
        let slow = |e: &Both| {
            let mut b = e.0.back.lock().unwrap();
            (b.frames, b.spent) = (WINDOW, WINDOW * Duration::from_millis(26));
        };
        film(&mut e, 10);
        slow(&e);
        film(&mut e, 60);
        assert_eq!(e.0.scale, 1.0, "eski sürüm küçük kareyi açamaz");
        e.0.scaling = true;
        slow(&e);
        film(&mut e, 110);
        assert!((e.0.scale - 0.707).abs() < 0.01, "{}", e.0.scale);
        film(&mut e, 160);
        slow(&e);
        film(&mut e, 210);
        assert!((e.0.scale - MIN_SCALE).abs() < 0.01, "{}", e.0.scale);
        assert_eq!(settle(&mut e), 1000 * 700);
    }

    #[test]
    fn broken_video_falls_back_to_pictures() {
        let mut e = Both::new(Quality::Balanced, true);
        e.encode(Some(shot(1000, 700)), 8000).unwrap();
        e.0.back.lock().unwrap().broken = true;
        assert_eq!(area(&e.encode(None, 8000).unwrap()), 1000 * 700);
    }
}
