//! Bilgisayarın çaldığı sesin yakalanması, IMA ADPCM ile sıkıştırılması ve çalınması.
//! Tel üzerindeki biçim hep 48 kHz, çift kanal; parçalar birbirinden bağımsız çözülür.
use anyhow::{ensure, Result};

pub const RATE: u32 = 48_000;
/// Bir parçadaki kanal başına örnek: 20 ms.
pub const BLOCK: usize = 960;

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107,
    118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963,
    1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894,
    6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];
const MOVE: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

#[derive(Clone, Copy, Default)]
struct Channel {
    value: i32,
    index: i32,
}

impl Channel {
    fn apply(&mut self, code: u8) -> i16 {
        let step = STEPS[self.index as usize];
        let mut d = step >> 3;
        for (bit, part) in [(4, step), (2, step >> 1), (1, step >> 2)] {
            if code & bit != 0 {
                d += part;
            }
        }
        self.value = (self.value + if code & 8 != 0 { -d } else { d }).clamp(-32768, 32767);
        self.index = (self.index + MOVE[(code & 7) as usize]).clamp(0, 88);
        self.value as i16
    }

    fn code(&mut self, sample: i16) -> u8 {
        let step = STEPS[self.index as usize];
        let diff = sample as i32 - self.value;
        let c = ((diff.abs() * 4 / step).min(7)) as u8 | if diff < 0 { 8 } else { 0 };
        self.apply(c);
        c
    }
}

/// Kodlayıcı; adım boyu parçalar arasında korunur ki başlangıçlar duyulmasın.
#[derive(Default)]
pub struct Encoder([Channel; 2]);

impl Encoder {
    /// `pcm`: sol, sağ, sol, sağ… en çok birkaç blok.
    pub fn encode(&mut self, pcm: &[i16]) -> Vec<u8> {
        let mut out = Vec::with_capacity(6 + pcm.len() / 2);
        for c in &self.0 {
            out.extend((c.value as i16).to_le_bytes());
            out.push(c.index as u8);
        }
        out.extend(pcm.chunks_exact(2).map(|p| self.0[0].code(p[0]) | self.0[1].code(p[1]) << 4));
        out
    }
}

pub fn decode(data: &[u8]) -> Result<Vec<i16>> {
    ensure!((6..=6 + BLOCK * 10).contains(&data.len()), "geçersiz ses parçası");
    let mut ch = [Channel::default(); 2];
    for (c, h) in ch.iter_mut().zip(data.chunks(3)) {
        *c = Channel { value: i16::from_le_bytes([h[0], h[1]]) as i32, index: (h[2] as i32).min(88) };
    }
    Ok(data[6..].iter().flat_map(|b| [ch[0].apply(b & 15), ch[1].apply(b >> 4)]).collect())
}

/// Ses aygıtının biçimini 48 kHz çift kanala çevirir (doğrusal ara değerle).
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
struct Convert {
    from: u32,
    to: u32,
    /// Son kareden bu yana geçen konum, `from` biriminde.
    at: f64,
    last: [f32; 2],
}

#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
impl Convert {
    fn new(from: u32, to: u32) -> Self {
        Self { from, to, at: 0.0, last: [0.0; 2] }
    }

    fn push(&mut self, frames: impl Iterator<Item = [f32; 2]>, mut out: impl FnMut([f32; 2])) {
        let step = self.from as f64 / self.to as f64;
        for f in frames {
            while self.at < 1.0 {
                let t = self.at as f32;
                out([0, 1].map(|i| self.last[i] + (f[i] - self.last[i]) * t));
                self.at += step;
            }
            self.at -= 1.0;
            self.last = f;
        }
    }
}

#[cfg(not(target_os = "android"))]
pub use device::{capture, play};

/// Linux: PulseAudio (PipeWire'da da vardır) çalışırken yüklenir, yoksa yalnızca ses kapalı kalır.
#[cfg(target_os = "linux")]
mod device {
    use super::*;
    use anyhow::Context;
    use std::ffi::{c_char, c_int, c_void, CStr};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Receiver;

    #[repr(C)]
    struct Spec {
        format: c_int,
        rate: u32,
        channels: u8,
    }
    #[repr(C)]
    struct Buffer {
        max: u32,
        target: u32,
        prebuf: u32,
        min: u32,
        fragment: u32,
    }
    type New = unsafe extern "C" fn(
        *const c_char, *const c_char, c_int, *const c_char, *const c_char, *const Spec, *const c_void, *const Buffer, *mut c_int,
    ) -> *mut c_void;
    type Free = unsafe extern "C" fn(*mut c_void);
    type Io = unsafe extern "C" fn(*mut c_void, *mut c_void, usize, *mut c_int) -> c_int;

    struct Pulse {
        raw: *mut c_void,
        free: Free,
        io: Io,
        _lib: libloading::Library,
    }

    impl Pulse {
        fn open(record: bool) -> Result<Self> {
            // GÜVENLİK: PulseAudio'nun değişmeyen "simple" arayüzü; imzalar başlık dosyasındakiyle aynı.
            unsafe {
                let lib = libloading::Library::new("libpulse-simple.so.0").context("PulseAudio kitaplığı yok")?;
                let new: New = *lib.get(b"pa_simple_new\0")?;
                let free: Free = *lib.get(b"pa_simple_free\0")?;
                let io: Io = *lib.get(if record { b"pa_simple_read\0".as_slice() } else { b"pa_simple_write\0" })?;
                const NONE: u32 = u32::MAX;
                let bytes = (BLOCK * 4) as u32;
                let spec = Spec { format: 3, rate: RATE, channels: 2 };
                let buf = Buffer { max: NONE, target: bytes * 5, prebuf: bytes * 3, min: NONE, fragment: bytes };
                let dev = if record { c"@DEFAULT_MONITOR@".as_ptr() } else { std::ptr::null() };
                let (dir, mut err) = (if record { 2 } else { 1 }, 0);
                let name: &CStr = c"Riva Desk";
                let raw = new(std::ptr::null(), name.as_ptr(), dir, dev, name.as_ptr(), &spec, std::ptr::null(), &buf, &mut err);
                ensure!(!raw.is_null(), "ses sunucusuna bağlanılamadı ({err})");
                Ok(Self { raw, free, io, _lib: lib })
            }
        }

        fn io(&self, pcm: &mut [i16]) -> Result<()> {
            let mut err = 0;
            // GÜVENLİK: uzunluk bayt olarak dizinin boyu; çağrı bitene dek bekler.
            let r = unsafe { (self.io)(self.raw, pcm.as_mut_ptr().cast(), pcm.len() * 2, &mut err) };
            ensure!(r == 0, "ses aygıtı durdu ({err})");
            Ok(())
        }
    }
    impl Drop for Pulse {
        fn drop(&mut self) {
            // GÜVENLİK: `open` içinde alındı, bir kez bırakılır.
            unsafe { (self.free)(self.raw) }
        }
    }

    /// `stop` olana dek çalınan sesi blok blok verir.
    pub fn capture(stop: &AtomicBool, mut out: impl FnMut(&[i16]) + Send + 'static) -> Result<()> {
        let p = Pulse::open(true)?;
        let mut pcm = [0; BLOCK * 2];
        while !stop.load(Ordering::Relaxed) {
            p.io(&mut pcm)?;
            out(&pcm);
        }
        Ok(())
    }

    /// Kanal kapanana dek gelen parçaları çalar.
    pub fn play(rx: Receiver<Vec<i16>>) -> Result<()> {
        let mut p = None;
        while let Ok(mut pcm) = rx.recv() {
            // Hat takılıp açılınca biriken ses atlanır, gecikme kalıcı olmaz.
            let behind: Vec<_> = rx.try_iter().collect();
            if behind.len() > 8 {
                pcm = behind.into_iter().next_back().unwrap();
            } else {
                pcm.extend(behind.into_iter().flatten());
            }
            if p.is_none() {
                p = Some(Pulse::open(false)?);
            }
            p.as_ref().unwrap().io(&mut pcm)?;
        }
        Ok(())
    }
}

/// Ses akışının bildirdiği sorun.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
struct Trouble {
    /// Akış artık işe yaramaz; aygıt yeniden açılmalı. Değilse akış sürüyor demektir.
    fatal: bool,
    text: String,
}

/// Akışı `stop` olana dek açık tutar: aygıt değişince ya da kapanınca yenisini açar. Üst üste
/// `TRIES` kez olmazsa son nedeni döndürür. `open` aldığı ucu akışla birlikte bırakmalıdır.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn keep_open<S>(
    stop: &std::sync::atomic::AtomicBool,
    pause: std::time::Duration,
    mut open: impl FnMut(std::sync::mpsc::Sender<Trouble>) -> Result<S>,
) -> Result<()> {
    use std::sync::{atomic::Ordering::Relaxed, mpsc};
    use std::time::{Duration, Instant};
    const TRIES: u32 = 5;
    let mut failures = 0;
    loop {
        let start = Instant::now();
        let (tx, rx) = mpsc::channel();
        let why = match open(tx) {
            Ok(_stream) => {
                let mut last = "ses aygıtı durdu".to_string();
                loop {
                    if stop.load(Relaxed) {
                        return Ok(());
                    }
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(t) => {
                            last = t.text;
                            if t.fatal {
                                break;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                anyhow::anyhow!(last)
            }
            Err(e) => e,
        };
        if start.elapsed() > Duration::from_secs(10) {
            failures = 0;
        }
        failures += 1;
        eprintln!("ses: {why:#}");
        if failures == TRIES {
            return Err(why);
        }
        std::thread::sleep(pause * failures);
        if stop.load(Relaxed) {
            return Ok(());
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod device {
    use super::*;
    use anyhow::Context;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const PAUSE: Duration = Duration::from_millis(250);

    fn output() -> Result<(cpal::Device, cpal::SupportedStreamConfig)> {
        let d = cpal::default_host().default_output_device().context("ses çıkışı yok")?;
        let c = d.default_output_config()?;
        ensure!(c.sample_format() == cpal::SampleFormat::F32, "ses biçimi desteklenmiyor");
        Ok((d, c))
    }

    /// Kısa atlama (`Xrun`) gibi uyarılarda akış sürer; onlar için ses kesilmez. Akışı bitiren
    /// öbür hatalarda cpal bu işlevi bırakır, `keep_open` bunu görür.
    fn report(tx: Sender<Trouble>) -> impl FnMut(cpal::Error) + Send + 'static {
        use cpal::ErrorKind::*;
        move |e| {
            let fatal = matches!(e.kind(), DeviceNotAvailable | StreamInvalidated | HostUnavailable);
            let _ = tx.send(Trouble { fatal, text: e.to_string() });
        }
    }

    /// `stop` olana dek çalınan sesi blok blok verir.
    pub fn capture(stop: &AtomicBool, out: impl FnMut(&[i16]) + Send + 'static) -> Result<()> {
        if cfg!(target_os = "macos") {
            anyhow::bail!("macOS çalınan sesin paylaşılmasına izin vermiyor");
        }
        let out = Arc::new(Mutex::new(out));
        keep_open(stop, PAUSE, |tx| {
            // Windows'ta çıkış aygıtından açılan giriş akışı, çalınan sesin kendisidir (loopback).
            let (d, c) = output()?;
            let channels = c.channels() as usize;
            let mut conv = Convert::new(c.sample_rate(), RATE);
            let mut pcm = Vec::with_capacity(BLOCK * 4);
            let out = out.clone();
            let s = d.build_input_stream(
                c.config(),
                move |data: &[f32], _: &_| {
                    let frames = data.chunks_exact(channels).map(|f| [f[0], f[1.min(channels - 1)]]);
                    conv.push(frames, |f| pcm.extend(f.map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16)));
                    while pcm.len() >= BLOCK * 2 {
                        (out.lock().unwrap())(&pcm[..BLOCK * 2]);
                        pcm.drain(..BLOCK * 2);
                    }
                },
                report(tx),
                None,
            )?;
            s.play()?;
            Ok(s)
        })
    }

    /// Kanal kapanana dek gelen parçaları çalar.
    pub fn play(rx: Receiver<Vec<i16>>) -> Result<()> {
        let Ok(first) = rx.recv() else { return Ok(()) };
        // 48 kHz; aygıtın hızına, aygıt değişebildiği için çalarken çevrilir.
        let queue = Arc::new(Mutex::new(VecDeque::<[f32; 2]>::new()));
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let speaker = scope.spawn(|| keep_open(&stop, PAUSE, |tx| speaker(queue.clone(), tx)));
            let mut next = Some(first);
            while let Some(pcm) = next.take() {
                if speaker.is_finished() {
                    break;
                }
                let mut q = queue.lock().unwrap();
                q.extend(pcm.chunks_exact(2).map(|p| [p[0] as f32 / 32768.0, p[1] as f32 / 32768.0]));
                // Hat takılıp açılınca biriken ses atlanır, gecikme kalıcı olmaz.
                if q.len() > RATE as usize / 4 {
                    let n = q.len() - RATE as usize / 10;
                    q.drain(..n);
                }
                drop(q);
                next = rx.recv().ok();
            }
            stop.store(true, Ordering::Relaxed);
            speaker.join().unwrap_or(Ok(()))
        })
    }

    fn speaker(queue: Arc<Mutex<VecDeque<[f32; 2]>>>, tx: Sender<Trouble>) -> Result<cpal::Stream> {
        let (d, c) = output()?;
        let channels = c.channels() as usize;
        let mut conv = Convert::new(RATE, c.sample_rate());
        let mut ready = false;
        let mut done = VecDeque::new();
        let s = d.build_output_stream(
            c.config(),
            move |data: &mut [f32], _: &_| {
                let mut q = queue.lock().unwrap();
                // Boşalınca yeniden 60 ms birikmesi beklenir: tek uzun boşluk, sürekli çıtırtıdan iyidir.
                ready |= q.len() > RATE as usize * 60 / 1000;
                for f in data.chunks_exact_mut(channels) {
                    while ready && done.is_empty() {
                        match q.pop_front() {
                            Some(v) => conv.push([v].into_iter(), |v| done.push_back(v)),
                            None => ready = false,
                        }
                    }
                    let v = done.pop_front().unwrap_or_default();
                    f.fill(0.0);
                    f[0] = v[0];
                    f[1.min(channels - 1)] = v[1];
                }
            },
            report(tx),
            None,
        )?;
        s.play()?;
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize) -> Vec<i16> {
        (0..n)
            .flat_map(|i| {
                let t = i as f32 / RATE as f32 * std::f32::consts::TAU;
                [((t * 440.0).sin() * 12000.0) as i16, ((t * 1000.0).sin() * 6000.0) as i16]
            })
            .collect()
    }

    #[test]
    fn packets_decode_on_their_own_with_little_noise() {
        let pcm = tone(BLOCK * 10);
        let mut e = Encoder::default();
        let packets: Vec<_> = pcm.chunks(BLOCK * 2).map(|b| e.encode(b)).collect();
        assert_eq!(packets[0].len(), 6 + BLOCK);
        // İlk ikisi yolda kaybolsa da gerisi doğru çözülür.
        let got: Vec<i16> = packets[2..].iter().flat_map(|p| decode(p).unwrap()).collect();
        let want = &pcm[BLOCK * 4..];
        assert_eq!(got.len(), want.len());
        let power = |f: &dyn Fn(usize) -> f64| (0..want.len()).map(|i| f(i) * f(i)).sum::<f64>();
        let snr = 10.0 * (power(&|i| want[i] as f64) / power(&|i| want[i] as f64 - got[i] as f64)).log10();
        assert!(snr > 25.0, "gürültü oranı {snr} dB");
        assert!(decode(&[1, 2, 3]).is_err() && decode(&[255; 40]).is_ok());
    }

    #[test]
    fn rate_conversion_keeps_length_and_pitch() {
        let pcm = tone(RATE as usize);
        let mut c = Convert::new(RATE, 44_100);
        let mut out = vec![];
        for part in pcm.chunks(500) {
            c.push(part.chunks_exact(2).map(|p| [p[0] as f32, p[1] as f32]), |f| out.push(f[0]));
        }
        assert!(out.len().abs_diff(44_100) <= 1, "{}", out.len());
        let rises = out.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!(rises.abs_diff(440) <= 1, "{rises} Hz");
    }

    #[test]
    fn sound_survives_warnings_and_device_changes() {
        use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        use std::time::Duration;
        let (stop, ms) = (AtomicBool::new(false), Duration::from_millis(1));
        let trouble = |fatal| Trouble { fatal, text: format!("neden {fatal}") };
        // Uyarı akışı kapatmaz, aygıt değişince yenisi açılır.
        let mut opened = 0;
        let r = keep_open(&stop, ms, |tx| {
            opened += 1;
            tx.send(trouble(opened < 3)).unwrap();
            if opened == 3 {
                stop.store(true, Relaxed);
            }
            Ok(tx)
        });
        assert!(r.is_ok() && opened == 3);
        // Düzelmeyen aygıtta sonsuza dek denenmez, asıl neden söylenir.
        stop.store(false, Relaxed);
        let mut opened = 0;
        let r = keep_open(&stop, ms, |tx| {
            opened += 1;
            // Ucun bırakılması akışın kendiliğinden bittiği anlamına gelir.
            tx.send(trouble(false)).unwrap();
            Ok(())
        });
        assert_eq!((r.unwrap_err().to_string().as_str(), opened), ("neden false", 5));
    }
}
