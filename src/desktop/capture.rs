//! Ekran yakalama ve değişen bölgelerin JPEG olarak kodlanması.
use crate::proto::{Quality, ToViewer};
use anyhow::{Context, Result};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use rayon::prelude::*;
use std::time::{Duration, Instant};

/// Monitörün masaüstü koordinatlarındaki yeri (fare girdisi için).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

pub struct Shot {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub geometry: Geometry,
}

pub trait ScreenSource {
    fn monitors(&mut self) -> Result<Vec<String>>;
    fn grab(&mut self, monitor: usize) -> Result<Shot>;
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
                if crate::wayland::unavailable(&e) && s.grab(0).is_ok() {
                    return Ok(Box::new(s));
                }
                return Err(e);
            }
        }
    }
    Ok(Box::<RealScreen>::default())
}

/// Gerçek ekran.
#[derive(Default)]
pub struct RealScreen {
    list: Vec<xcap::Monitor>,
    refreshed: Option<Instant>,
}

impl RealScreen {
    fn refresh(&mut self) -> Result<()> {
        // Çözünürlük ve monitör değişikliklerini yakalamak için ara sıra yenile.
        if self.refreshed.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.list = xcap::Monitor::all().context("monitörler listelenemedi")?;
            self.list.sort_by_key(|m| !m.is_primary().unwrap_or(false));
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
            .map(|(i, m)| {
                let (w, h) = (m.width().unwrap_or(0), m.height().unwrap_or(0));
                format!("{}: {w}×{h}", i + 1)
            })
            .collect())
    }

    fn grab(&mut self, monitor: usize) -> Result<Shot> {
        self.refresh()?;
        let m = self.list.get(monitor).or(self.list.first()).context("monitör bulunamadı")?;
        let r = m.capture_image().context("ekran yakalanamadı").and_then(|img| {
            Ok(Shot {
                w: img.width(),
                h: img.height(),
                rgba: img.into_raw(),
                geometry: Geometry { x: m.x()?, y: m.y()?, w: m.width()?, h: m.height()? },
            })
        });
        if r.is_err() {
            self.refreshed = None;
        }
        r
    }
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

/// Önceki kareyi tutar ve yalnızca farkları kodlar.
pub struct FrameEncoder {
    prev: Vec<u8>,
    w: usize,
    h: usize,
    /// Düşük kaliteyle gönderilmiş, ekran durulunca keskinleştirilecek karolar.
    blurry: Vec<bool>,
    last_change: Instant,
    pub quality: Quality,
}

const SETTLE: Duration = Duration::from_millis(350);

impl FrameEncoder {
    pub fn new(quality: Quality) -> Self {
        Self {
            prev: vec![],
            w: 0,
            h: 0,
            blurry: vec![],
            last_change: Instant::now(),
            quality,
        }
    }

    /// Bir sonraki karede ekranın tamamını yeniden gönder.
    pub fn reset(&mut self) {
        self.w = 0;
    }

    /// Gönderilecek mesajlar; değişiklik yoksa boş.
    pub fn encode(&mut self, shot: Shot) -> Result<Vec<ToViewer>> {
        let (w, h) = (shot.w as usize, shot.h as usize);
        anyhow::ensure!(w > 0 && h > 0 && shot.rgba.len() == w * h * 4, "geçersiz kare");
        let (cols, rows) = (w.div_ceil(TILE), h.div_ceil(TILE));
        let mut out = vec![];
        let full = (w, h) != (self.w, self.h);
        let dirty: Vec<bool> = if full {
            (self.w, self.h) = (w, h);
            self.blurry = vec![false; cols * rows];
            out.push(ToViewer::Resize { w: shot.w, h: shot.h });
            vec![true; cols * rows]
        } else {
            diff(&self.prev, &shot.rgba, w, h)
        };
        self.prev = shot.rgba;

        let (fast_q, sharp) = match self.quality {
            Quality::Fast => (40, 75),
            Quality::Balanced => (65, 92),
            Quality::Best => (92, 92),
        };
        let (mask, q) = if dirty.contains(&true) {
            self.last_change = Instant::now();
            if fast_q != sharp {
                self.blurry.iter_mut().zip(&dirty).for_each(|(b, d)| *b |= d);
            }
            (dirty, fast_q)
        } else if self.last_change.elapsed() > SETTLE && self.blurry.contains(&true) {
            let n = self.blurry.len();
            (std::mem::replace(&mut self.blurry, vec![false; n]), sharp)
        } else {
            return Ok(out);
        };

        let img = &self.prev;
        let rects: Result<Vec<_>> = regions(&mask, cols, rows)
            .into_par_iter()
            .map(|r| {
                let (x, y) = (r.x * TILE, r.y * TILE);
                let (rw, rh) = ((r.w * TILE).min(w - x), (r.h * TILE).min(h - y));
                let mut px = Vec::with_capacity(rw * rh * 4);
                for row in y..y + rh {
                    px.extend_from_slice(&img[(row * w + x) * 4..(row * w + x + rw) * 4]);
                }
                let mut jpeg = Vec::with_capacity(px.len() / 12);
                let mut e = Encoder::new(&mut jpeg, q);
                // Yüksek kalitede renkli yazılar bulanmasın diye renk alt örneklemesi yok.
                e.set_sampling_factor(if q >= 90 {
                    SamplingFactor::F_1_1
                } else {
                    SamplingFactor::F_2_2
                });
                e.encode(&px, rw as u16, rh as u16, ColorType::Rgba)?;
                Ok(ToViewer::Rect {
                    x: x as u32,
                    y: y as u32,
                    w: rw as u32,
                    h: rh as u32,
                    jpeg,
                })
            })
            .collect();
        out.extend(rects?);
        Ok(out)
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
        Shot { w, h, rgba: vec![128; (w * h * 4) as usize], geometry: Geometry::default() }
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

    #[test]
    fn only_changes_are_sent_then_sharpened() {
        let mut e = FrameEncoder::new(Quality::Balanced);
        let first = e.encode(shot(1000, 700)).unwrap();
        assert!(matches!(first[0], ToViewer::Resize { w: 1000, h: 700 }));
        let area: u32 = rects(&first).iter().map(|r| r.2 * r.3).sum();
        assert_eq!(area, 1000 * 700);
        assert!(e.encode(shot(1000, 700)).unwrap().is_empty());

        // Sağ alt köşedeki tek piksel, kırpılmış kenar karosunu değiştirir.
        let changed = || {
            let mut s = shot(1000, 700);
            *s.rgba.last_mut().unwrap() = 0;
            s
        };
        assert_eq!(rects(&e.encode(changed()).unwrap()), [(960, 640, 40, 60)]);
        std::thread::sleep(SETTLE + Duration::from_millis(20));
        let sharp: u32 = rects(&e.encode(changed()).unwrap()).iter().map(|r| r.2 * r.3).sum();
        assert_eq!(sharp, 1000 * 700);
        assert!(e.encode(changed()).unwrap().is_empty());
    }
}
