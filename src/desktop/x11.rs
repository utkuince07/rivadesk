//! X11 ekranını paylaşılan bellekle yakalar; her karede milyonlarca baytı soketten okumaz.
use crate::capture::{Geometry, Shot};
use anyhow::{ensure, Context, Result};
use xcb::{shm, x, Xid};

pub struct Fast {
    conn: xcb::Connection,
    root: x::Window,
    seg: shm::Seg,
    mem: *mut u8,
    len: usize,
}
// GÜVENLİK: bellek yalnızca `&mut self` ile, tek iş parçacığından okunur.
unsafe impl Send for Fast {}

impl Fast {
    pub fn open(g: Geometry) -> Result<Self> {
        let (conn, screen) = xcb::Connection::connect_with_extensions(None, &[xcb::Extension::Shm], &[])?;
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
        let me = Self { conn, root, seg, mem, len };
        attached.context("sunucu paylaşılan belleği kabul etmedi")?;
        Ok(me)
    }

    pub fn grab(&mut self, g: Geometry, mut buf: Vec<u8>) -> Result<Option<Shot>> {
        ensure!(g.w as usize * g.h as usize * 4 == self.len, "ekran boyutu değişti");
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
        buf.clear();
        // GÜVENLİK: bölüm `len` bayt, sunucu yazmayı bitirdi.
        buf.extend_from_slice(unsafe { std::slice::from_raw_parts(self.mem, self.len) });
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
