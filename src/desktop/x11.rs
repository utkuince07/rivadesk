//! X11 ekranını paylaşılan bellekle yakalar; her karede milyonlarca baytı soketten okumaz.
//! Sunucu değişiklikleri haber verebiliyorsa duran ekran hiç kopyalanmaz.
use crate::capture::{Geometry, Shot};
use anyhow::{ensure, Context, Result};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};
use xcb::{damage, shm, x, xfixes, Xid};

/// Haber gelmese de ekrana bu aralıkla bakılır.
const CHECK: Duration = Duration::from_secs(1);

pub struct Fast {
    conn: xcb::Connection,
    root: x::Window,
    g: Geometry,
    seg: shm::Seg,
    mem: *mut u8,
    len: usize,
    /// Değişiklik haberleri; güvenilmezse `None`.
    damage: Option<damage::Damage>,
    /// Son yakalamadan beri değişiklik haberi geldi.
    dirty: bool,
    checked: Instant,
}
// GÜVENLİK: bellek yalnızca `&mut self` ile, tek iş parçacığından okunur.
unsafe impl Send for Fast {}

impl Fast {
    pub fn open(g: Geometry) -> Result<Self> {
        let (conn, screen) = xcb::Connection::connect_with_extensions(
            None,
            &[xcb::Extension::Shm],
            &[xcb::Extension::Damage, xcb::Extension::XFixes],
        )?;
        let s = conn.get_setup().roots().nth(screen as usize).context("ekran yok")?;
        let (root, depth) = (s.root(), s.root_depth());
        let setup = conn.get_setup();
        let fmt = setup.pixmap_formats().iter().find(|f| f.depth() == depth).context("biçim yok")?;
        let bgr = s
            .allowed_depths()
            .flat_map(|d| d.visuals())
            .any(|v| v.visual_id() == s.root_visual() && (v.red_mask(), v.blue_mask()) == (0xff0000, 0xff));
        ensure!(
            fmt.bits_per_pixel() == 32 && bgr && setup.image_byte_order() == x::ImageOrder::LsbFirst,
            "alışılmadık piksel biçimi"
        );
        let len = g.w as usize * g.h as usize * 4;
        ensure!(len > 0, "boş ekran");
        // GÜVENLİK: bölüm hemen silinmek üzere işaretlenir, son kullanan ayrılınca yok olur.
        let (id, mem) = unsafe {
            let id = libc::shmget(libc::IPC_PRIVATE, len, libc::IPC_CREAT | 0o600);
            ensure!(id >= 0, "paylaşılan bellek alınamadı");
            let mem = libc::shmat(id, std::ptr::null(), 0);
            if mem as isize == -1 {
                libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut());
                anyhow::bail!("paylaşılan bellek bağlanamadı");
            }
            (id, mem.cast::<u8>())
        };
        let seg: shm::Seg = conn.generate_id();
        let attached = conn.send_and_check_request(&shm::Attach { shmseg: seg, shmid: id as u32, read_only: false });
        // GÜVENLİK: id yukarıda alındı.
        unsafe { libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut()) };
        let mut me = Self { conn, root, g, seg, mem, len, damage: None, dirty: true, checked: Instant::now() };
        attached.context("sunucu paylaşılan belleği kabul etmedi")?;
        me.damage = me.watch().inspect_err(|e| eprintln!("ekran değişiklikleri izlenemiyor: {e:#}")).ok();
        Ok(me)
    }

    /// Sunucudan değişiklik haberi ister.
    fn watch(&self) -> Result<damage::Damage> {
        ensure!(self.conn.active_extensions().any(|e| e == xcb::Extension::Damage), "sunucu desteklemiyor");
        let v = self.conn.send_request(&xfixes::QueryVersion { client_major_version: 5, client_minor_version: 0 });
        self.conn.wait_for_reply(v)?;
        let v = self.conn.send_request(&damage::QueryVersion { client_major_version: 1, client_minor_version: 1 });
        self.conn.wait_for_reply(v)?;
        let damage: damage::Damage = self.conn.generate_id();
        self.conn.send_and_check_request(&damage::Create {
            damage,
            drawable: x::Drawable::Window(self.root),
            level: damage::ReportLevel::NonEmpty,
        })?;
        Ok(damage)
    }

    /// Bekleyen haberleri okur.
    fn news(&mut self) -> Result<()> {
        while let Some(e) = self.conn.poll_for_event()? {
            self.dirty |= matches!(e, xcb::Event::Damage(_));
        }
        Ok(())
    }

    /// Değişiklik haberi gelene ya da süre dolana kadar bekler.
    fn sleep(&mut self, wait: Duration) -> Result<()> {
        let end = Instant::now() + wait;
        self.news()?;
        while !self.dirty {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let mut fd = libc::pollfd { fd: self.conn.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // GÜVENLİK: tek öğelik dizi, çağrı boyunca yaşar.
            unsafe { libc::poll(&mut fd, 1, left.as_millis() as i32 + 1) };
            self.news()?;
        }
        Ok(())
    }

    pub fn grab(&mut self, g: Geometry, mut buf: Vec<u8>, wait: Duration) -> Result<Option<Shot>> {
        ensure!(g.w as usize * g.h as usize * 4 == self.len, "ekran boyutu değişti");
        // Başka bir monitör istendi.
        self.dirty |= std::mem::replace(&mut self.g, g) != g;
        let mut old = None;
        if let Some(damage) = self.damage {
            self.sleep(wait)?;
            if !self.dirty {
                if self.checked.elapsed() < CHECK {
                    return Ok(None);
                }
                // GÜVENLİK: bölüm `len` bayt; sunucu yeni istek gelene kadar yazmaz.
                old = Some(unsafe { std::slice::from_raw_parts(self.mem, self.len) }.to_vec());
            }
            // Önce sıfırlanır: bundan sonraki her değişiklik yeniden haber verilir.
            self.dirty = false;
            let (repair, parts) = (xfixes::Region::none(), xfixes::Region::none());
            self.conn.send_request(&damage::Subtract { damage, repair, parts });
        }
        let cookie = self.conn.send_request(&shm::GetImage {
            drawable: x::Drawable::Window(self.root),
            x: g.x.try_into()?,
            y: g.y.try_into()?,
            width: g.w.try_into()?,
            height: g.h.try_into()?,
            plane_mask: u32::MAX,
            format: x::ImageFormat::ZPixmap as u8,
            shmseg: self.seg,
            offset: 0,
        });
        let r = self.conn.wait_for_reply(cookie)?;
        ensure!(r.size() as usize == self.len, "beklenmeyen görüntü boyutu");
        self.checked = Instant::now();
        // GÜVENLİK: bölüm `len` bayt, sunucu yazmayı bitirdi.
        let new = unsafe { std::slice::from_raw_parts(self.mem, self.len) };
        if let Some(old) = old {
            if old == new {
                return Ok(None);
            }
            self.news()?;
            if !self.dirty {
                // Bazı sürücüler doğrudan çizilenleri haber vermez: sürekli bakmaya dön.
                eprintln!("ekran değişiklikleri haber verilmiyor");
                self.damage = None;
            }
        }
        buf.clear();
        buf.extend_from_slice(new);
        Ok(Some(Shot { w: g.w, h: g.h, px: buf, bgra: true, geometry: g }))
    }
}

impl Drop for Fast {
    fn drop(&mut self) {
        debug_assert!(!self.seg.is_none());
        self.conn.send_request(&shm::Detach { shmseg: self.seg });
        let _ = self.conn.flush();
        // GÜVENLİK: `open` içinde bağlandı, bir kez ayrılır.
        unsafe { libc::shmdt(self.mem.cast()) };
    }
}

/// Panonun kaç kez el değiştirdiğini sayar.
pub struct Copies {
    conn: xcb::Connection,
    n: u64,
}

impl Copies {
    pub fn new() -> Result<Self> {
        let (conn, screen) = xcb::Connection::connect_with_extensions(None, &[xcb::Extension::XFixes], &[])?;
        let v = conn.send_request(&xfixes::QueryVersion { client_major_version: 5, client_minor_version: 0 });
        conn.wait_for_reply(v)?;
        let window = conn.get_setup().roots().nth(screen as usize).context("ekran yok")?.root();
        let atom = conn.send_request(&x::InternAtom { only_if_exists: false, name: b"CLIPBOARD" });
        let selection = conn.wait_for_reply(atom)?.atom();
        conn.send_and_check_request(&xfixes::SelectSelectionInput {
            window,
            selection,
            event_mask: xfixes::SelectionEventMask::SET_SELECTION_OWNER,
        })?;
        Ok(Self { conn, n: 0 })
    }

    pub fn count(&mut self) -> Option<u64> {
        while self.conn.poll_for_event().ok()?.is_some() {
            self.n += 1;
        }
        Some(self.n)
    }
}
