//! Bilgisayarın ekranını yakalama.
pub use crate::frames::{Geometry, ScreenSource, Shot};
use anyhow::{Context, Result};
use std::time::{Duration, Instant};

/// Bu oturumda çalışan ekran kaynağı.
pub fn open() -> Result<Box<dyn ScreenSource>> {
    #[cfg(target_os = "linux")]
    if crate::wayland::active() {
        match crate::wayland::PortalScreen::new() {
            Ok(s) => return Ok(Box::new(s)),
            Err(e) => {
                // Uzaktan denetim portalı olmayan ortamlar (ör. Sway) ekranı yine de verebilir.
                let mut s = RealScreen::default();
                if crate::wayland::unavailable(&e) && s.grab(0, vec![], Duration::ZERO).is_ok() {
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

    fn grab(&mut self, monitor: usize, buf: Vec<u8>, wait: Duration) -> Result<Option<Shot>> {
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
            match fast.and_then(|mut f| f.grab(g, buf, wait).map(|s| (f, s))) {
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
        let _ = (buf, wait);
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
