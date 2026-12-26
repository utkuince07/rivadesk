//! Windows ekranını Desktop Duplication ile yakalar: yalnızca ekran değişince kare gelir.
//! Desteklenmeyen durumlarda (dönük ekran, uzak oturum, güvenli masaüstü) `capture` GDI'ye döner.
use crate::capture::{Geometry, Shot};
use anyhow::{bail, ensure, Context, Result};
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::*;

/// Ekran değişmezse bir yakalamanın en uzun bekleyeceği süre.

/// Windows, penceresi arkada ya da simge durumunda olan programı yavaşlatır ve zamanlayıcısını
/// kabalaştırır; paylaşan bilgisayarda pencere hep öyledir ve kare hızı düşer. Oturum yokken
/// karar yine Windows'undur: boştaki program pil harcamaz.
pub fn full_speed(on: bool) {
    let set = |mask| {
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: if on { mask } else { 0 },
            StateMask: 0,
        };
        // GÜVENLİK: yapı çağrı boyunca yaşar ve boyutu doğru bildirilir.
        unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                (&raw const state).cast(),
                size_of_val(&state) as u32,
            )
        }
    };
    let speed = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
    // Windows 10 zamanlayıcı seçeneğini tanımaz; öteki orada da işe yarar.
    if set(speed | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION).is_err() {
        let _ = set(speed);
    }
}

pub struct Fast {
    context: ID3D11DeviceContext,
    dup: IDXGIOutputDuplication,
    staging: ID3D11Texture2D,
    g: Geometry,
    /// Henüz hiç kare alınmadı: ilk kare değişiklik beklemeden gelmeli.
    first: bool,
}

impl Fast {
    pub fn open(g: Geometry) -> Result<Self> {
        // GÜVENLİK: COM çağrıları; nesneler başvuru sayaçlıdır ve tek iş parçacığında kullanılır.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            for a in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(a) else { break };
                for o in 0.. {
                    let Ok(output) = adapter.EnumOutputs(o) else { break };
                    let d = output.GetDesc()?;
                    let r = d.DesktopCoordinates;
                    let same = (r.left, r.top) == (g.x, g.y)
                        && (r.right - r.left, r.bottom - r.top) == (g.w as i32, g.h as i32);
                    if !d.AttachedToDesktop.as_bool() || !same {
                        continue;
                    }
                    ensure!(
                        matches!(d.Rotation, DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED),
                        "dönük ekran"
                    );
                    return Self::duplicate(&adapter, &output.cast()?, g);
                }
            }
        }
        bail!("ekran kartı çıkışı bulunamadı")
    }

    unsafe fn duplicate(adapter: &IDXGIAdapter1, output: &IDXGIOutput1, g: Geometry) -> Result<Self> {
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            &adapter.cast::<IDXGIAdapter>()?,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let device: ID3D11Device = device.context("D3D11 aygıtı yok")?;
        let dup = output.DuplicateOutput(&device)?;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: g.w,
            Height: g.h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging = None;
        device.CreateTexture2D(&desc, None, Some(&mut staging))?;
        Ok(Self { context: context.context("bağlam yok")?, dup, staging: staging.context("doku yok")?, g, first: true })
    }

    /// `None`: ekran değişmedi. Hata (çözünürlük değişimi, UAC penceresi) yeniden açmayı gerektirir.
    pub fn grab(&mut self, g: Geometry, mut buf: Vec<u8>, wait: Duration) -> Result<Option<Shot>> {
        ensure!(g == self.g, "ekran düzeni değişti");
        // GÜVENLİK: alınan kare her yoldan bırakılır, eşlenen bellek bırakılmadan önce kopyalanır.
        unsafe {
            let (mut info, mut res) = (DXGI_OUTDUPL_FRAME_INFO::default(), None);
            let end = Instant::now() + if self.first { Duration::from_millis(200) } else { wait };
            loop {
                let wait = end.saturating_duration_since(Instant::now()).as_millis() as u32;
                match self.dup.AcquireNextFrame(wait, &mut info, &mut res) {
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                        ensure!(!self.first, "ilk kare gelmedi");
                        return Ok(None);
                    }
                    r => r?,
                }
                if info.LastPresentTime != 0 || self.first {
                    break;
                }
                // Yalnızca fare imleci oynadı: asıl kare hemen ardından gelebilir, beklemeyi sürdür.
                res = None;
                self.dup.ReleaseFrame()?;
                if wait == 0 {
                    return Ok(None);
                }
            }
            let copied = self.copy(res, &mut buf);
            let _ = self.dup.ReleaseFrame();
            copied?;
        }
        if self.first {
            // Bazı sürücüler ilk seferde boş kare verir.
            ensure!(buf.iter().any(|b| !matches!(b, 0 | 255)), "ilk kare boş");
            self.first = false;
        }
        Ok(Some(Shot { w: g.w, h: g.h, px: buf, bgra: true, geometry: g }))
    }

    unsafe fn copy(&self, res: Option<IDXGIResource>, buf: &mut Vec<u8>) -> Result<()> {
        let tex: ID3D11Texture2D = res.context("kare yok")?.cast()?;
        let mut d = D3D11_TEXTURE2D_DESC::default();
        tex.GetDesc(&mut d);
        ensure!(
            (d.Width, d.Height, d.Format) == (self.g.w, self.g.h, DXGI_FORMAT_B8G8R8A8_UNORM),
            "beklenmeyen kare biçimi"
        );
        self.context.CopyResource(&self.staging, &tex);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        self.context.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        let (row, pitch) = (self.g.w as usize * 4, m.RowPitch as usize);
        let ok = !m.pData.is_null() && pitch >= row;
        if ok {
            buf.clear();
            buf.reserve(row * self.g.h as usize);
            for y in 0..self.g.h as usize {
                buf.extend_from_slice(std::slice::from_raw_parts(m.pData.cast::<u8>().add(y * pitch), row));
            }
        }
        self.context.Unmap(&self.staging, 0);
        ensure!(ok, "kare okunamadı");
        Ok(())
    }
}
