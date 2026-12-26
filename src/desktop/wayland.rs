//! Wayland'da ekran ve girdi: masaüstü portalı (RemoteDesktop + ScreenCast) ve PipeWire.
//! X11'den farklı olarak masaüstü ortamı ilk bağlantıda kullanıcıdan izin ister;
//! verilen izin `portal_token` ile saklanır ve sonraki bağlantılarda sorulmaz.
use crate::capture::{Geometry, ScreenSource, Shot};
use crate::config::Config;
use crate::input::{to_screen, InputSink};
use crate::proto::{Button, InputMsg, Key, Mods};
use anyhow::{anyhow, bail, ensure, Context, Result};
use ashpd::desktop::remote_desktop::{Axis, DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions};
use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use ashpd::desktop::{PersistMode, Session};
use pipewire as pw;
use pw::spa;
use spa::param::video::{VideoFormat, VideoInfoRaw};
use std::os::fd::OwnedFd;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

pub fn active() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "wayland")
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty())
}

/// Portal hiç yok ya da çalışmıyor. Kullanıcının izni reddetmesi buna girmez.
pub fn unavailable(e: &anyhow::Error) -> bool {
    e.is::<ashpd::Error>()
}

/// Bekleyen D-Bus işlerini bitirir. Yalnızca kendi iş parçacıklarımızdan çağrılır.
fn wait<T>(f: impl std::future::Future<Output = T>) -> T {
    pollster::block_on(f)
}

struct Stream {
    node: u32,
    at: (i32, i32),
    size: (u32, u32),
    frame: Mutex<Option<Frame>>,
    arrived: Condvar,
}

/// Bir uzak oturumun masaüstü ortamındaki karşılığı. Bırakılınca paylaşım biter.
struct Portal {
    desktop: RemoteDesktop,
    session: Session<RemoteDesktop>,
    streams: Vec<Arc<Stream>>,
    devices: DeviceType,
    stop: pw::channel::Sender<()>,
    failed: Arc<Mutex<Option<String>>>,
}

/// Ekranı açan yakalama iş parçacığı ile girdi iş parçacığı aynı oturumu paylaşır.
static CURRENT: Mutex<Weak<Portal>> = Mutex::new(Weak::new());

impl Portal {
    fn open() -> Result<Arc<Self>> {
        let token = Config::load().ok().and_then(|c| c.portal_token);
        let (desktop, session, picked, fd) = wait(async {
            let desktop = RemoteDesktop::new().await?;
            let cast = Screencast::new().await?;
            let session = desktop.create_session(Default::default()).await?;
            let devices = SelectDevicesOptions::default()
                .set_devices(DeviceType::KEYBOARD | DeviceType::POINTER)
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(token.as_deref());
            desktop.select_devices(&session, devices).await?.response()?;
            // Bağlanan taraf kendi imlecini çizer; ikinci bir imleç görünmesin.
            let modes = cast.available_cursor_modes().await.unwrap_or(CursorMode::EMBEDDED);
            let hidden = modes.contains(CursorMode::HIDDEN);
            let sources = SelectSourcesOptions::default()
                .set_sources(SourceType::MONITOR)
                .set_multiple(true)
                .set_cursor_mode(if hidden { CursorMode::HIDDEN } else { CursorMode::EMBEDDED });
            cast.select_sources(&session, sources).await?.response()?;
            let picked = desktop.start(&session, None, Default::default()).await?.response()?;
            let fd = cast.open_pipe_wire_remote(&session, Default::default()).await?;
            Ok::<_, ashpd::Error>((desktop, session, picked, fd))
        })
        .map_err(|e| match e {
            ashpd::Error::Response(_) => anyhow!("Ekran paylaşım izni bu bilgisayarda verilmedi"),
            e => anyhow::Error::from(e).context("Wayland ekran paylaşımı açılamadı"),
        })?;

        // İzin anahtarı tek kullanımlıktır: her seferinde yenisi saklanır. Fare ve klavye
        // verilmediyse saklanmaz; yoksa eksik izin sonraki bağlantılarda da sürerdi.
        let full = picked.devices().contains(DeviceType::KEYBOARD | DeviceType::POINTER);
        if let Ok(mut c) = Config::load() {
            let new = picked.restore_token().filter(|_| full).map(str::to_owned);
            if c.portal_token != new {
                c.portal_token = new;
                if let Err(e) = c.save() {
                    eprintln!("paylaşım izni kaydedilemedi: {e:#}");
                }
            }
        }
        let streams: Vec<_> = picked
            .streams()
            .iter()
            .map(|s| {
                let (w, h) = s.size().unwrap_or((0, 0));
                Arc::new(Stream {
                    node: s.pipe_wire_node_id(),
                    at: s.position().unwrap_or((0, 0)),
                    size: (w.max(0) as u32, h.max(0) as u32),
                    frame: Mutex::new(None),
                    arrived: Condvar::new(),
                })
            })
            .collect();
        ensure!(!streams.is_empty(), "Paylaşılacak ekran seçilmedi");

        let (stop, stopped) = pw::channel::channel();
        let failed = Arc::new(Mutex::new(None));
        let (list, fail) = (streams.clone(), failed.clone());
        std::thread::spawn(move || {
            if let Err(e) = receive(fd, &list, stopped, &fail) {
                fail.lock().unwrap().get_or_insert(format!("Ekran akışı koptu: {e:#}"));
            }
            for s in &list {
                s.arrived.notify_all();
            }
        });
        Ok(Arc::new(Self { desktop, session, streams, devices: picked.devices(), stop, failed }))
    }
}

impl Drop for Portal {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        let _ = wait(self.session.close());
    }
}

/// PipeWire döngüsü: her ekranın en son karesini saklar.
fn receive(
    fd: OwnedFd,
    streams: &[Arc<Stream>],
    stopped: pw::channel::Receiver<()>,
    failed: &Arc<Mutex<Option<String>>>,
) -> Result<()> {
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main, None)?;
    let core = context.connect_fd_rc(fd, None)?;
    let quit = main.clone();
    let _stop = stopped.attach(main.loop_(), move |_| quit.quit());

    let mut keep = vec![];
    for target in streams {
        let props = pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        };
        let stream = pw::stream::StreamRc::new(core.clone(), "rivadesk", props)?;
        let (quit, failed) = (main.clone(), failed.clone());
        let listener = stream
            .add_local_listener_with_user_data((target.clone(), VideoInfoRaw::default()))
            .state_changed(move |_, _, old, new| {
                use pw::stream::StreamState as S;
                let lost = matches!(new, S::Unconnected) && !matches!(old, S::Connecting);
                if let S::Error(e) = &new {
                    *failed.lock().unwrap() = Some(format!("Ekran akışı koptu: {e}"));
                } else if lost {
                    *failed.lock().unwrap() = Some("Ekran paylaşımı durduruldu".into());
                }
                if lost || matches!(new, S::Error(_)) {
                    quit.quit();
                }
            })
            .param_changed(|_, (_, info), id, param| {
                if id == spa::param::ParamType::Format.as_raw() {
                    if let Some(p) = param {
                        let _ = info.parse(p);
                    }
                }
            })
            .process(|stream, (target, info)| {
                // Birikenlerden yalnızca en yenisi işe yarar.
                let mut newest = None;
                while let Some(b) = stream.dequeue_buffer() {
                    newest = Some(b);
                }
                let Some(mut buffer) = newest else { return };
                let Some(data) = buffer.datas_mut().first_mut() else { return };
                if let Some(f) = read(info, data) {
                    *target.frame.lock().unwrap() = Some(f);
                    target.arrived.notify_all();
                }
            })
            .register()?;

        use spa::param::format::{FormatProperties as P, MediaSubtype, MediaType};
        use spa::utils::{Direction, Fraction, Rectangle, SpaTypes};
        let format = spa::pod::object!(
            SpaTypes::ObjectParamFormat,
            spa::param::ParamType::EnumFormat,
            spa::pod::property!(P::MediaType, Id, MediaType::Video),
            spa::pod::property!(P::MediaSubtype, Id, MediaSubtype::Raw),
            spa::pod::property!(
                P::VideoFormat, Choice, Enum, Id,
                VideoFormat::BGRx, VideoFormat::BGRx, VideoFormat::RGBx, VideoFormat::BGRA, VideoFormat::RGBA
            ),
            spa::pod::property!(
                P::VideoSize, Choice, Range, Rectangle,
                Rectangle { width: 1920, height: 1080 },
                Rectangle { width: 1, height: 1 },
                Rectangle { width: 16384, height: 16384 }
            ),
            spa::pod::property!(
                P::VideoFramerate, Choice, Range, Fraction,
                Fraction { num: 60, denom: 1 },
                Fraction { num: 0, denom: 1 },
                Fraction { num: 60, denom: 1 }
            ),
        );
        let bytes = spa::pod::serialize::PodSerializer::serialize(
            std::io::Cursor::new(Vec::new()),
            &spa::pod::Value::Object(format),
        )
        .map_err(|e| anyhow!("{e:?}"))?
        .0
        .into_inner();
        let mut params = [spa::pod::Pod::from_bytes(&bytes).context("biçim")?];
        stream.connect(
            Direction::Input,
            Some(target.node),
            pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS,
            &mut params,
        )?;
        keep.push((stream, listener));
    }
    main.run();
    Ok(())
}

/// Akıştan gelen en yeni görüntü.
struct Frame {
    w: u32,
    h: u32,
    px: Vec<u8>,
    bgra: bool,
    /// Henüz `grab` ile alınmadı.
    fresh: bool,
}

fn read(info: &VideoInfoRaw, data: &mut spa::buffer::Data) -> Option<Frame> {
    let bgra = match info.format() {
        VideoFormat::BGRx | VideoFormat::BGRA => true,
        VideoFormat::RGBx | VideoFormat::RGBA => false,
        _ => return None,
    };
    let (w, h) = (info.size().width as usize, info.size().height as usize);
    let chunk = data.chunk();
    if chunk.flags().contains(spa::buffer::ChunkFlags::CORRUPTED) || chunk.size() == 0 {
        return None;
    }
    let (offset, stride) = (chunk.offset() as usize, usize::try_from(chunk.stride()).ok()?);
    let row = w.checked_mul(4).filter(|r| *r > 0 && stride >= *r)?;
    let src = data.data()?.get(offset..)?;
    if h == 0 || src.len() < stride.checked_mul(h - 1)?.checked_add(row)? {
        return None;
    }
    let mut out = Vec::with_capacity(row * h);
    for line in src.chunks(stride).take(h) {
        out.extend_from_slice(&line[..row]);
    }
    Some(Frame { w: w as u32, h: h as u32, px: out, bgra, fresh: true })
}

/// Portal ve en son verilen monitör.
pub struct PortalScreen(Arc<Portal>, usize);

impl PortalScreen {
    pub fn new() -> Result<Self> {
        let p = Portal::open()?;
        *CURRENT.lock().unwrap() = Arc::downgrade(&p);
        Ok(Self(p, usize::MAX))
    }
}

impl ScreenSource for PortalScreen {
    fn monitors(&mut self) -> Result<Vec<String>> {
        let name = |(i, s): (usize, &Arc<Stream>)| format!("{}: {}×{}", i + 1, s.size.0, s.size.1);
        Ok(self.0.streams.iter().enumerate().map(name).collect())
    }

    fn grab(&mut self, monitor: usize, mut buf: Vec<u8>, wait: Duration) -> Result<Option<Shot>> {
        let s = self.0.streams.get(monitor).unwrap_or(&self.0.streams[0]);
        if let Some(e) = self.0.failed.lock().unwrap().clone() {
            bail!(e);
        }
        let first = s.frame.lock().unwrap();
        let (mut frame, _) = s
            .arrived
            .wait_timeout_while(first, Duration::from_secs(3), |f| f.is_none())
            .unwrap();
        if self.1 == monitor {
            let still = |f: &mut Option<Frame>| f.as_ref().is_some_and(|f| !f.fresh);
            frame = s.arrived.wait_timeout_while(frame, wait, still).unwrap().0;
        }
        let f = frame.as_mut().context("Ekrandan henüz görüntü gelmedi")?;
        if !f.fresh && self.1 == monitor {
            return Ok(None);
        }
        self.1 = monitor;
        f.fresh = false;
        buf.clone_from(&f.px);
        let (w, h, bgra) = (f.w, f.h, f.bgra);
        let (gw, gh) = if s.size.0 > 0 { s.size } else { (w, h) };
        Ok(Some(Shot { w, h, px: buf, bgra, geometry: Geometry { x: s.at.0, y: s.at.1, w: gw, h: gh } }))
    }
}

pub struct PortalInput {
    portal: Weak<Portal>,
    held: Vec<(Button, Mods)>,
    /// Son basılan tuş ASCII dışı bir harf miydi ve ne zaman basıldı?
    last: Option<(bool, Instant)>,
}

/// IBus, `ş` gibi harfleri uygulamaya tuş olarak değil metin olarak iletir. İki yol
/// birbirini beklemediğinden, art arda çok hızlı gelirlerse harflerin sırası bozulur.
const PATH_SWITCH: Duration = Duration::from_millis(40);

impl PortalInput {
    pub fn new() -> Result<Self> {
        let portal = CURRENT.lock().unwrap().clone();
        let p = portal.upgrade().context("ekran paylaşımı açık değil")?;
        ensure!(
            p.devices.contains(DeviceType::POINTER) || p.devices.contains(DeviceType::KEYBOARD),
            "karşı taraf paylaşım penceresinde uzaktan etkileşime izin vermedi, yalnızca izleyebilirsiniz"
        );
        Ok(Self { portal, held: vec![], last: None })
    }

    fn portal(&self) -> Result<Arc<Portal>> {
        self.portal.upgrade().context("ekran paylaşımı bitti")
    }

    fn key(&self, sym: u32, down: bool) -> Result<()> {
        let p = self.portal()?;
        let state = if down { KeyState::Pressed } else { KeyState::Released };
        Ok(wait(p.desktop.notify_keyboard_keysym(&p.session, sym as i32, state, Default::default()))?)
    }

    fn tap(&mut self, sym: u32) -> Result<()> {
        let as_text = (0x80..0xfd00).contains(&sym) || sym >= 0x0100_0000;
        if let Some((_, at)) = self.last.filter(|(was, _)| *was != as_text) {
            std::thread::sleep(PATH_SWITCH.saturating_sub(at.elapsed()));
        }
        self.last = Some((as_text, Instant::now()));
        self.key(sym, true)?;
        self.key(sym, false)
    }

    fn mods(&self, m: Mods, down: bool) -> Result<()> {
        let list = [
            (m.ctrl || m.command, 0xffe3),
            (m.alt, 0xffe9),
            (m.shift, 0xffe1),
        ];
        // Hata olsa da kalanları dene: basılı tuş kalmasın.
        let mut result = Ok(());
        for (_, sym) in list.into_iter().filter(|(on, _)| *on) {
            result = result.and(self.key(sym, down));
        }
        result
    }

    fn button(&self, b: Button, down: bool) -> Result<()> {
        // linux/input-event-codes.h
        let code = match b {
            Button::Left => 0x110,
            Button::Right => 0x111,
            Button::Middle => 0x112,
            Button::Back => 0x113,
            Button::Forward => 0x114,
        };
        let p = self.portal()?;
        let state = if down { KeyState::Pressed } else { KeyState::Released };
        Ok(wait(p.desktop.notify_pointer_button(&p.session, code, state, Default::default()))?)
    }

    fn release(&mut self, button: Button) -> Result<()> {
        let Some(i) = self.held.iter().position(|(b, _)| *b == button) else {
            return Ok(());
        };
        let (_, mods) = self.held.remove(i);
        let r = self.button(button, false);
        self.mods(mods, false)?;
        r
    }
}

impl InputSink for PortalInput {
    fn apply(&mut self, msg: InputMsg, g: Geometry) -> Result<()> {
        match msg {
            InputMsg::Move { x, y } => {
                let p = self.portal()?;
                let at = p.streams.iter().find(|s| s.at == (g.x, g.y)).unwrap_or(&p.streams[0]);
                // Konum, akışın kendi köşesine göredir.
                let (x, y) = to_screen(x, y, Geometry { x: 0, y: 0, ..g });
                let (s, o) = (&p.session, Default::default());
                wait(p.desktop.notify_pointer_motion_absolute(s, at.node, x.into(), y.into(), o))?;
            }
            InputMsg::Button { button, down: true, mods } => {
                self.release(button)?;
                self.held.push((button, mods));
                self.mods(mods, true)?;
                self.button(button, true)?;
            }
            InputMsg::Button { button, down: false, .. } => self.release(button)?,
            InputMsg::Scroll { dx, dy } => {
                let p = self.portal()?;
                for (axis, n) in [(Axis::Vertical, dy), (Axis::Horizontal, dx)] {
                    if n != 0 {
                        let n = n.clamp(-50, 50).into();
                        wait(p.desktop.notify_pointer_axis_discrete(&p.session, axis, n, Default::default()))?;
                    }
                }
            }
            InputMsg::Tap { key, mods } => {
                let Some(sym) = keysym(key) else { return Ok(()) };
                self.mods(mods, true)?;
                let r = self.tap(sym);
                self.mods(mods, false)?;
                r?;
            }
            InputMsg::Text(t) => {
                for c in t.chars() {
                    let sym = match c {
                        '\n' => 0xff0d,
                        '\t' => 0xff09,
                        c => char_sym(c),
                    };
                    self.tap(sym)?;
                }
            }
        }
        Ok(())
    }

    fn release_all(&mut self) {
        while let Some(&(b, _)) = self.held.first() {
            let _ = self.release(b);
        }
    }
}

/// Klavye düzenleri `ş` gibi harfleri eski adlarıyla (`scedilla`) bilir; xkeysym bunu çevirir.
fn char_sym(c: char) -> u32 {
    xkeysym::Keysym::from_char(c).raw()
}

fn keysym(k: Key) -> Option<u32> {
    Some(match k {
        Key::Char(c) => char_sym(c),
        Key::F(n @ 1..=12) => 0xffbd + n as u32,
        Key::F(_) => return None,
        Key::Enter => 0xff0d,
        Key::Tab => 0xff09,
        Key::Backspace => 0xff08,
        Key::Escape => 0xff1b,
        Key::Insert => 0xff63,
        Key::Delete => 0xffff,
        Key::Home => 0xff50,
        Key::End => 0xff57,
        Key::PageUp => 0xff55,
        Key::PageDown => 0xff56,
        Key::Left => 0xff51,
        Key::Up => 0xff52,
        Key::Right => 0xff53,
        Key::Down => 0xff54,
        Key::Meta => 0xffeb,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turkish_letters_use_layout_keysyms() {
        // xkb "tr" düzenindeki adlar: scedilla, gbreve, idotless, Iabovedot
        assert_eq!(['ş', 'ğ', 'ı', 'İ', 'a'].map(char_sym), [0x1ba, 0x2bb, 0x2b9, 0x2a9, 0x61]);
        assert_eq!(keysym(Key::F(1)), Some(0xffbe));
        assert_eq!(keysym(Key::F(12)), Some(0xffc9));
    }
}
