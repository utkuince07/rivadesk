//! Ekran yakalama ve değişen bölgelerin JPEG olarak kodlanması.
use crate::proto::{Quality, ToViewer};
use crate::video::Encoder as Video;
use anyhow::{Context, Result};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use rayon::prelude::*;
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

/// Bu oturumda çalışan ekran kaynağı.
pub fn open() -> Result<Box<dyn ScreenSource>> {
    #[cfg(target_os = "linux")]
    if crate::wayland::active() {
        match crate::wayland::PortalScreen::new() {
            Ok(s) => return Ok(Box::new(s)),
            Err(e) => {
                // Uzaktan denetim portalı olmayan ortamlar (ör. Sway) ekranı yine de verebilir.
                let mut s = RealScreen::default();
                if crate::wayland::unavailable(&e) && s.grab(0, vec![]).is_ok() {
                    return Ok(Box::new(s));
                }
                return Err(e);
            }
        }
    }
    #[cfg(windows)]
    return Ok(Box::<crate::service::Screen>::default());
    #[cfg(not(windows))]
    Ok(Box::<RealScreen>::default())
}

#[cfg(windows)]
use crate::dxgi::Fast;
#[cfg(target_os = "linux")]
use crate::x11::Fast;

/// Gerçek ekran.
#[derive(Default)]
pub struct RealScreen {
    list: Vec<(xcap::Monitor, Geometry)>,
    refreshed: Option<Instant>,
    #[cfg(not(target_os = "macos"))]
    fast: Option<Fast>,
    /// Hızlı yol açılamadıysa yeniden denenecek zaman.
    #[cfg(not(target_os = "macos"))]
    retry: Option<Instant>,
    #[cfg(not(target_os = "macos"))]
    failures: u32,
}

impl RealScreen {
    fn refresh(&mut self) -> Result<()> {
        // Çözünürlük ve monitör değişikliklerini yakalamak için ara sıra yenile.
        if self.refreshed.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            let mut all = xcap::Monitor::all().context("monitörler listelenemedi")?;
            all.sort_by_key(|m| !m.is_primary().unwrap_or(false));
            let place = |m: &xcap::Monitor| {
                Ok::<_, xcap::XCapError>(Geometry { x: m.x()?, y: m.y()?, w: m.width()?, h: m.height()? })
            };
            self.list = all.into_iter().map(|m| place(&m).map(|g| (m, g))).collect::<Result<_, _>>()?;
            self.refreshed = Some(Instant::now());
        }
        Ok(())
    }
}

impl ScreenSource for RealScreen {
    fn monitors(&mut self) -> Result<Vec<String>> {
        self.refresh()?;
        Ok(self
            .list
            .iter()
            .enumerate()
            .map(|(i, (_, g))| format!("{}: {}×{}", i + 1, g.w, g.h))
            .collect())
    }

    fn grab(&mut self, monitor: usize, buf: Vec<u8>) -> Result<Option<Shot>> {
        self.refresh()?;
        let (m, g) = self.list.get(monitor).or(self.list.first()).context("monitör bulunamadı")?;
        let g = *g;
        #[cfg(not(target_os = "macos"))]
        if self.retry.is_none_or(|t| t < Instant::now()) {
            let fast = match self.fast.take() {
                Some(f) => Ok(f),
                #[cfg(target_os = "linux")]
                None if crate::wayland::active() => Err(anyhow::anyhow!("Wayland")),
                None => Fast::open(g),
            };
            match fast.and_then(|mut f| f.grab(g, buf).map(|s| (f, s))) {
                Ok((f, shot)) => {
                    self.fast = Some(f);
                    self.failures = 0;
                    return Ok(shot);
                }
                // Ekran düzeni değişmiş olabilir; bu kareyi yavaş yoldan al, sonra yeniden dene.
                Err(e) => {
                    if self.retry.is_none() {
                        eprintln!("hızlı ekran yakalama: {e:#}");
                    }
                    self.retry = Some(Instant::now() + Duration::from_secs(1 << self.failures.min(5)));
                    self.failures += 1;
                }
            }
        }
        #[cfg(target_os = "macos")]
        drop(buf);
        let shot = m.capture_image().context("ekran yakalanamadı").map(|img| Shot {
            w: img.width(),
            h: img.height(),
            px: img.into_raw(),
            bgra: false,
            geometry: g,
        });
        if shot.is_err() {
            self.refreshed = None;
        }
        shot.map(Some)
    }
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

fn resize(s: &Shot, w: u32, h: u32) -> Result<Vec<u8>> {
    use fast_image_resize::{images, FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
    anyhow::ensure!(s.px.len() == s.w as usize * s.h as usize * 4, "geçersiz kare");
    let from = images::ImageRef::new(s.w, s.h, &s.px, PixelType::U8x4)?;
    let mut to = images::Image::new(w, h, PixelType::U8x4);
    // Küçültmede her kaynak piksel hesaba katılır: ince yazılar kaybolmaz.
    let opt = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear)).use_alpha(false);
    Resizer::new().resize(&from, &mut to, &opt)?;
    Ok(to.into_vec())
}

const TILE: usize = 64;
/// Tek JPEG'in en çok kaç karo genişliğinde/yüksekliğinde olacağı.
const MAX_TILES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Region {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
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
    video: Option<Video>,
    /// Kodlayıcının YUV kopyasında eskimiş karo satırları.
    stale: Vec<bool>,
    video_ok: bool,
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
            video: None,
            stale: vec![],
            video_ok: video,
            resend: false,
            quality,
            limit: 0,
            raw: None,
            again: None,
            spare: vec![],
        }
    }

    /// Bir sonraki karede ekranın tamamını yeniden gönder.
    pub fn reset(&mut self) {
        self.resend = true;
    }

    pub fn set_quality(&mut self, q: Quality) {
        self.quality = q;
        self.video = None;
        self.reset();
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

    /// Gönderilecek mesajlar; değişiklik yoksa boş. `shot`: `None` ise ekran aynı.
    /// `kbps`: hattın şu an taşıdığı hız.
    pub fn encode(&mut self, shot: Option<Shot>, kbps: u32) -> Result<Vec<ToViewer>> {
        let now = Instant::now();
        let mut out = vec![];
        let again = self.again.take();
        let mut unused = None;
        let shot = match shot.or(again) {
            Some(full) => match shrunk(full.w, full.h, self.limit) {
                Some((w, h)) => {
                    let px = resize(&full, w, h)?;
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
                        self.video = None;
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
            return Ok(out);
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
            self.stale.resize(rows, true);
            for (s, d) in self.stale.iter_mut().zip(dirty.chunks(cols)) {
                *s |= d.contains(&true);
            }
            let mut sent = false;
            if self.video_ok && count > (per_frame / TILE_BYTES).clamp(1, 12) {
                match self.film(&dirty, cols, rows, kbps * 9 / 10, max_q) {
                    Ok(m) => {
                        out.push(m);
                        self.blurry.iter_mut().zip(&dirty).for_each(|(b, d)| *b |= d);
                        sent = true;
                    }
                    Err(e) => {
                        eprintln!("video: {e:#}");
                        (self.video, self.video_ok) = (None, false);
                    }
                }
            }
            if !sent {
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
        Ok(out)
    }

    fn film(&mut self, dirty: &[bool], cols: usize, rows: usize, kbps: u32, max_q: u32) -> Result<ToViewer> {
        if self.video.is_none() {
            self.video = Some(Video::new(self.w, self.h, kbps, max_q)?);
            self.stale = vec![true; rows];
        }
        let v = self.video.as_mut().unwrap();
        let data = v.frame(&self.prev, self.bgra, &self.stale, TILE, kbps)?;
        self.stale.fill(false);
        let rects = regions(dirty, cols, rows).into_iter().map(|r| {
            let (x, y, w, h) = self.pixels(r);
            (x as u32, y as u32, w as u32, h as u32)
        });
        Ok(ToViewer::Video { data, rects: rects.collect() })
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
fn regions(mask: &[bool], cols: usize, rows: usize) -> Vec<Region> {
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
    fn settle(e: &mut FrameEncoder) -> u32 {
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
        let mut e = FrameEncoder::new(Quality::Balanced, false);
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
        e.set_quality(Quality::Fast);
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
        let mut e = FrameEncoder::new(Quality::Best, false);
        assert_eq!(size(&e.encode(Some(shot(1600, 900)), 8000).unwrap()), (1600, 900));
        // Ekran dururken de geçerli olur.
        e.set_limit(480);
        let m = e.encode(None, 8000).unwrap();
        assert_eq!((size(&m), area(&m)), ((854, 480), 854 * 480));
        let mut s = shot(1600, 900);
        s.px[..1600 * 4 * 40].fill(0);
        let changed = area(&e.encode(Some(s), 8000).unwrap());
        assert!(changed > 0 && changed <= 854 * 64, "{changed}");
        e.set_limit(720);
        assert_eq!(size(&e.encode(None, 8000).unwrap()), (1280, 720));
        e.set_limit(0);
        assert_eq!(size(&e.encode(None, 8000).unwrap()), (1600, 900));
    }

    #[test]
    fn big_changes_go_as_video_and_only_dirty_tiles_are_drawn() {
        let mut e = FrameEncoder::new(Quality::Balanced, true);
        let first = e.encode(Some(shot(1000, 700)), 8000).unwrap();
        assert!(matches!(first[..], [ToViewer::Resize { .. }, ToViewer::Video { .. }]));
        let mut s = shot(1000, 700);
        s.px[..1000 * 4 * 128].fill(10);
        let [ToViewer::Video { rects, .. }] = &e.encode(Some(s), 8000).unwrap()[..] else { panic!() };
        assert_eq!(rects.iter().map(|r| r.2 * r.3).sum::<u32>(), 1000 * 128);
        assert_eq!(settle(&mut e), 1000 * 700);
    }
}
