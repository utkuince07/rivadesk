//! VP9 kodlama ve çözme (libvpx, bkz. paket/vpx/build.sh) ile renk dönüşümü.
use anyhow::{bail, ensure, Result};
use rayon::prelude::*;
use std::ffi::{c_int, c_uint, c_void};

#[repr(C)]
struct RawDec(c_void);

extern "C" {
    fn rv_dec_new(threads: c_uint) -> *mut RawDec;
    fn rv_dec_free(d: *mut RawDec);
    fn rv_dec_frame(
        d: *mut RawDec,
        data: *const u8,
        len: c_uint,
        w: c_uint,
        h: c_uint,
        planes: *mut [*const u8; 3],
        strides: *mut [c_int; 3],
    ) -> c_int;
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(1, 8)
}

/// Kare içindeki dikdörtgen: x, y, genişlik, yükseklik.
pub type Rect = (usize, usize, usize, usize);

pub struct Decoder(*mut RawDec);
// GÜVENLİK: bağlam iş parçacığına bağlı değildir, yalnızca `&mut` ile kullanılır.
unsafe impl Send for Decoder {}

impl Drop for Decoder {
    fn drop(&mut self) {
        // GÜVENLİK: `new` içinde alındı, bir kez bırakılır.
        unsafe { rv_dec_free(self.0) }
    }
}

impl Decoder {
    pub fn new() -> Result<Self> {
        // GÜVENLİK: önkoşulu yok.
        let d = unsafe { rv_dec_new(threads() as c_uint) };
        ensure!(!d.is_null(), "video çözücü açılamadı");
        Ok(Self(d))
    }

    /// Kareyi çözer, istenen bölgeleri RGBA olarak verir. Bölgeler `w`×`h` içinde olmalı.
    pub fn frame(&mut self, data: &[u8], w: usize, h: usize, rects: &[Rect]) -> Result<Vec<Vec<u8>>> {
        ensure!(w > 0 && h > 0 && !data.is_empty() && rects.iter().all(|r| r.0 + r.2 <= w && r.1 + r.3 <= h));
        let (mut planes, mut strides) = ([std::ptr::null(); 3], [0; 3]);
        // GÜVENLİK: veri uzunluğuyla verilir; C tarafı boyutu ve biçimi denetler.
        let r = unsafe {
            rv_dec_frame(self.0, data.as_ptr(), c_uint::try_from(data.len())?, w as _, h as _, &mut planes, &mut strides)
        };
        if r != 0 {
            bail!("video karesi çözülemedi");
        }
        let size = [(w, h), (w.div_ceil(2), h.div_ceil(2)), (w.div_ceil(2), h.div_ceil(2))];
        let mut src = [(&[][..], 0); 3];
        for i in 0..3 {
            let (pw, ph) = size[i];
            let stride = usize::try_from(strides[i])?;
            ensure!(!planes[i].is_null() && stride >= pw);
            // GÜVENLİK: libvpx düzlemi en az bu kadar satır ve sütun içerir, `self` ödünçken değişmez.
            src[i] = (unsafe { std::slice::from_raw_parts(planes[i], stride * (ph - 1) + pw) }, stride);
        }
        Ok(rects.par_iter().map(|&r| to_rgba(src, r)).collect())
    }
}

fn to_rgba(src: [(&[u8], usize); 3], (x, y, w, h): Rect) -> Vec<u8> {
    let mut out = vec![255; w * h * 4];
    // Çift sütundan başlanır: karolar 64'ün katında olduğundan hep öyledir, değilse de renk yarım piksel kayar.
    for (row, line) in out.chunks_exact_mut((w * 4).max(1)).enumerate() {
        let part = |i: usize, x: usize, y: usize, n: usize| &src[i].0[y * src[i].1 + x..][..n];
        let ys = part(0, x, y + row, w);
        let n = w.div_ceil(2);
        let (us, vs) = (part(1, x / 2, (y + row) / 2, n), part(2, x / 2, (y + row) / 2, n));
        for (((px, ys), u), v) in line.chunks_mut(8).zip(ys.chunks(2)).zip(us).zip(vs) {
            let (u, v) = (*u as i32 - 128, *v as i32 - 128);
            let (r, g, b) = (403 * v + 128, -48 * u - 120 * v + 128, 475 * u + 128);
            for (px, y) in px.chunks_exact_mut(4).zip(ys) {
                let y = (*y as i32) << 8;
                px[0] = ((y + r) >> 8).clamp(0, 255) as u8;
                px[1] = ((y + g) >> 8).clamp(0, 255) as u8;
                px[2] = ((y + b) >> 8).clamp(0, 255) as u8;
            }
        }
    }
    out
}

#[cfg(not(target_os = "android"))]
pub use encoder::Encoder;

#[cfg(not(target_os = "android"))]
mod encoder {
    use super::*;

    #[repr(C)]
    struct RawEnc(c_void);

    extern "C" {
        fn rv_enc_new(w: c_uint, h: c_uint, threads: c_uint, kbps: c_uint, max_q: c_uint) -> *mut RawEnc;
        fn rv_enc_free(e: *mut RawEnc);
        fn rv_enc_rate(e: *mut RawEnc, kbps: c_uint) -> c_int;
        fn rv_enc_frame(
            e: *mut RawEnc,
            yuv: *mut u8,
            pts: std::ffi::c_longlong,
            ms: c_uint,
            out: *mut *const u8,
            len: *mut usize,
        ) -> c_int;
    }

    pub struct Encoder {
        raw: *mut RawEnc,
        w: usize,
        h: usize,
        yuv: Vec<u8>,
        kbps: u32,
        start: std::time::Instant,
        pts: i64,
    }
    // GÜVENLİK: bağlam iş parçacığına bağlı değildir, yalnızca `&mut` ile kullanılır.
    unsafe impl Send for Encoder {}
    unsafe impl Sync for Encoder {}

    impl Drop for Encoder {
        fn drop(&mut self) {
            // GÜVENLİK: `new` içinde alındı, bir kez bırakılır.
            unsafe { rv_enc_free(self.raw) }
        }
    }

    impl Encoder {
        /// `max_q`: 0–63, izin verilen en kaba niceleme.
        pub fn new(w: usize, h: usize, kbps: u32, max_q: u32) -> Result<Self> {
            ensure!((2..=16384).contains(&w) && (2..=16384).contains(&h), "video için uygunsuz boyut");
            // GÜVENLİK: boyutlar yukarıda denetlendi.
            let raw = unsafe { rv_enc_new(w as _, h as _, threads() as _, kbps, max_q) };
            ensure!(!raw.is_null(), "video kodlayıcı açılamadı");
            let yuv = vec![0; w * h + 2 * w.div_ceil(2) * h.div_ceil(2)];
            Ok(Self { raw, w, h, yuv, kbps, start: std::time::Instant::now(), pts: -1 })
        }

        /// `rows` satır bantlarını (çift sayıdan başlayan) görüntüden yeniler ve kareyi kodlar.
        pub fn frame(&mut self, px: &[u8], bgra: bool, rows: &[bool], band: usize, kbps: u32) -> Result<Vec<u8>> {
            ensure!(px.len() == self.w * self.h * 4 && band % 2 == 0 && rows.len() == self.h.div_ceil(band));
            self.convert(px, bgra, rows, band);
            // Küçük oynamalar için kodlayıcıyı yeniden ayarlama.
            if kbps.abs_diff(self.kbps) * 20 > self.kbps {
                // GÜVENLİK: bağlam geçerli.
                ensure!(unsafe { rv_enc_rate(self.raw, kbps) } == 0, "video hızı ayarlanamadı");
                self.kbps = kbps;
            }
            let pts = (self.start.elapsed().as_millis() as i64).max(self.pts + 1);
            let (mut out, mut len) = (std::ptr::null(), 0);
            // GÜVENLİK: yuv, C tarafının beklediği I420 boyutunda; çıktı hemen kopyalanır.
            unsafe {
                let r = rv_enc_frame(self.raw, self.yuv.as_mut_ptr(), pts, 17, &mut out, &mut len);
                ensure!(r == 0 && !out.is_null(), "video karesi kodlanamadı");
                self.pts = pts;
                Ok(std::slice::from_raw_parts(out, len).to_vec())
            }
        }

        fn convert(&mut self, px: &[u8], bgra: bool, rows: &[bool], band: usize) {
            let (w, cw) = (self.w, self.w.div_ceil(2));
            let (ys, uv) = self.yuv.split_at_mut(w * self.h);
            let (us, vs) = uv.split_at_mut(uv.len() / 2);
            ys.par_chunks_mut(w * band)
                .zip(us.par_chunks_mut(cw * band / 2))
                .zip(vs.par_chunks_mut(cw * band / 2))
                .zip(px.par_chunks(w * 4 * band))
                .zip(rows)
                .filter(|(_, dirty)| **dirty)
                .for_each(|((((ys, us), vs), px), _)| {
                    if bgra {
                        convert_band::<2, 0>(ys, us, vs, px, w)
                    } else {
                        convert_band::<0, 2>(ys, us, vs, px, w)
                    }
                });
        }
    }

    fn convert_band<const R: usize, const B: usize>(ys: &mut [u8], us: &mut [u8], vs: &mut [u8], px: &[u8], w: usize) {
        let cw = w.div_ceil(2);
        for (ys, px) in ys.chunks_exact_mut(w).zip(px.chunks_exact(w * 4)) {
            for (y, p) in ys.iter_mut().zip(px.chunks_exact(4)) {
                *y = ((54 * p[R] as u32 + 183 * p[1] as u32 + 19 * p[B] as u32 + 128) >> 8) as u8;
            }
        }
        for ((us, vs), two) in us.chunks_exact_mut(cw).zip(vs.chunks_exact_mut(cw)).zip(px.chunks(w * 8)) {
            // Tek sayılı boyutlarda son satır ve sütun yinelenir.
            let (a, b) = if two.len() == w * 8 { two.split_at(w * 4) } else { (two, two) };
            for (((u, v), a), b) in us.iter_mut().zip(vs).zip(a.chunks(8)).zip(b.chunks(8)) {
                let sum = |c: usize| {
                    let at = if a.len() == 8 { c + 4 } else { c };
                    a[c] as i32 + a[at] as i32 + b[c] as i32 + b[at] as i32
                };
                let (r, g, b) = (sum(R), sum(1), sum(B));
                *u = (((-29 * r - 99 * g + 128 * b + 512) >> 10) + 128).clamp(0, 255) as u8;
                *v = (((128 * r - 116 * g - 12 * b + 512) >> 10) + 128).clamp(0, 255) as u8;
            }
        }
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    fn picture(w: usize, h: usize, shift: usize) -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| {
                let (x, y) = (i % w + shift, i / w);
                [(x * 255 / (w + 50)) as u8, (y * 255 / h) as u8, if (x / 40 + y / 40) % 2 == 0 { 200 } else { 60 }, 255]
            })
            .collect()
    }

    #[test]
    fn colors_survive_odd_sizes_and_motion() {
        for (w, h, bgra) in [(320, 200, false), (321, 201, true), (65, 131, false)] {
            let mut enc = Encoder::new(w, h, 20_000, 30).unwrap();
            let mut dec = Decoder::new().unwrap();
            for shift in [0, 7, 14] {
                let want = picture(w, h, shift);
                let mut px = want.clone();
                if bgra {
                    px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
                }
                let data = enc.frame(&px, bgra, &vec![true; h.div_ceil(64)], 64, 20_000).unwrap();
                let got = dec.frame(&data, w, h, &[(0, 0, w, h), (w - 1, h - 1, 1, 1)]).unwrap();
                let err: u64 = got[0].iter().zip(&want).map(|(a, b)| a.abs_diff(*b) as u64).sum();
                let mean = err as f64 / want.len() as f64;
                assert!(mean < 5.0, "{w}x{h} {shift}: ortalama sapma {mean}");
                assert_eq!(got[1].len(), 4);
            }
        }
    }

    #[test]
    fn hostile_data_is_an_error() {
        let mut dec = Decoder::new().unwrap();
        assert!(dec.frame(&[0; 40], 64, 64, &[]).is_err());
        assert!(dec.frame(&[], 64, 64, &[]).is_err());
        let data = Encoder::new(128, 128, 1000, 40)
            .unwrap()
            .frame(&[90; 128 * 128 * 4], false, &[true; 2], 64, 1000)
            .unwrap();
        // Bildirilenden farklı boyut ve kare dışına taşan bölge.
        assert!(dec.frame(&data, 64, 64, &[]).is_err());
        assert!(dec.frame(&data, 128, 128, &[(100, 0, 64, 64)]).is_err());
        for i in 0..data.len() {
            let mut bad = data.clone();
            bad[i] ^= 0x5a;
            let _ = Decoder::new().unwrap().frame(&bad, 128, 128, &[(0, 0, 128, 128)]);
        }
    }
}
