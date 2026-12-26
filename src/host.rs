//! Kontrol edilen taraf: bağlantı kabulü, onay, ekran gönderimi, girdi uygulama.
use crate::frames::{FrameEncoder, Geometry, ScreenSource, Shot, Work};
use crate::crypto::{handshake_host, HostHandshake, SecureReader, SecureWriter};
use crate::files::{self, Incoming, Piece};
use crate::pace::Pacer;
use crate::proto::*;
use crate::{p2p, relay, sound};
#[cfg(target_os = "android")]
use crate::android::share as os;
#[cfg(not(target_os = "android"))]
use crate::platform::host as os;
use iroh::Watcher;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot, watch, Notify};

pub trait InputSink {
    fn apply(&mut self, msg: InputMsg, screen: Geometry) -> Result<()>;
    /// Bağlantı koparsa basılı kalan her şeyi bırakır.
    fn release_all(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "OldPerms")]
pub struct Perms {
    pub input: bool,
    pub clipboard: bool,
    pub files: bool,
    /// Klasörleri görme ve dosya alma.
    pub browse: bool,
    pub sound: bool,
    /// Kilitleme, yeniden başlatma, kapatma.
    pub power: bool,
}

impl Perms {
    pub const ALL: Self = Self { input: true, clipboard: true, files: true, browse: true, sound: true, power: true };
}

/// 0.6 ve öncesinin ayarlarında yalnızca ilk üç izin vardı.
#[derive(serde::Deserialize)]
struct OldPerms {
    input: bool,
    clipboard: bool,
    files: bool,
    browse: Option<bool>,
    sound: Option<bool>,
    power: Option<bool>,
}

impl From<OldPerms> for Perms {
    fn from(o: OldPerms) -> Self {
        Self {
            input: o.input,
            clipboard: o.clipboard,
            files: o.files,
            // Fareyi ve klavyeyi vermiş olan bunların hepsini zaten vermiştir; vermeyene yeni kapı açılmaz.
            browse: o.browse.unwrap_or(o.input && o.files),
            sound: o.sound.unwrap_or(o.input),
            power: o.power.unwrap_or(o.input),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RelayStatus {
    Off,
    Connecting,
    Online(u32),
    Failed(String),
}

pub struct Request {
    pub name: String,
    pub address: String,
    pub at: Instant,
    pub reply: oneshot::Sender<bool>,
}

#[derive(Clone)]
pub struct Active {
    pub name: String,
    pub address: String,
    pub since: Instant,
}

#[derive(Clone)]
pub struct LogEntry {
    pub at: Instant,
    pub good: bool,
    pub text: String,
}

struct Resume {
    token: [u8; 16],
    /// Oturum sürerken `None`.
    until: Option<Instant>,
}

/// Arayüz ile paylaşılan durum.
pub struct HostState {
    pub password: String,
    pub perms: Perms,
    pub auto_accept: bool,
    pub relay: RelayStatus,
    pub direct: Result<(), String>,
    pub request: Option<Request>,
    pub active: Option<Active>,
    pub log: Vec<LogEntry>,
    /// Süren oturumun sohbeti: benden mi, metin.
    pub chat: Vec<(bool, String)>,
    /// Karşı taraf sohbeti destekliyorsa ona giden yol.
    talk: Option<mpsc::UnboundedSender<ToViewer>>,
    resume: Option<Resume>,
    failures: u32,
    locked_until: Option<Instant>,
}

type ScreenFactory = Box<dyn Fn() -> Result<Box<dyn ScreenSource>> + Send + Sync>;
type SoundSource = Box<dyn Fn(&AtomicBool, Box<dyn FnMut(&[i16]) + Send>) -> Result<()> + Send + Sync>;
type InputFactory = Box<dyn Fn() -> Result<Box<dyn InputSink>> + Send + Sync>;

pub struct Host {
    pub state: Mutex<HostState>,
    pub relay_addr: watch::Sender<String>,
    pub direct_on: watch::Sender<bool>,
    pub direct_port: u16,
    pub download_dir: PathBuf,
    pub name: String,
    /// Durum değişince arayüzü uyandırır.
    pub on_change: Mutex<Box<dyn Fn() + Send>>,
    /// Aktarıcı yeni kimlik verince çağrılır.
    pub on_id: Mutex<Box<dyn Fn(u32) + Send>>,
    kick: Notify,
    replace: Notify,
    screen: ScreenFactory,
    input: InputFactory,
    /// Testlerde değiştirilebilir: ses kaynağı ve kapatma, kilitleme.
    pub sound: SoundSource,
    pub power: Box<dyn Fn(Power) -> Result<()> + Send + Sync>,
}

pub const APPROVAL_TIMEOUT: Duration = Duration::from_secs(120);
/// Kopan istemcinin yeniden onay istemeden dönebileceği süre.
const RESUME_WINDOW: Duration = Duration::from_secs(15 * 60);
const FREE_ATTEMPTS: u32 = 5;
/// Saniyede 60 kare; uyku payı olarak biraz kısa.
const FRAME_TIME: Duration = Duration::from_micros(16_400);
/// Ekran duruyorken değişikliği haber veren kaynağın en uzun bekleyişi. Değişiklik onu hemen uyandırır;
/// kalite değişimi gibi istekler ise bu süre içinde görülür.
const STILL_WAIT: Duration = Duration::from_millis(200);

impl Host {
    pub fn new(password: String, auto_accept: bool, relay: String, direct: bool) -> Self {
        Self {
            state: Mutex::new(HostState {
                password,
                perms: Perms::ALL,
                auto_accept,
                relay: RelayStatus::Off,
                direct: Ok(()),
                request: None,
                active: None,
                log: vec![],
                chat: vec![],
                talk: None,
                resume: None,
                failures: 0,
                locked_until: None,
            }),
            relay_addr: watch::channel(relay).0,
            direct_on: watch::channel(direct).0,
            direct_port: DIRECT_PORT,
            download_dir: os::download_dir(),
            name: os::name(),
            on_change: Mutex::new(Box::new(|| {})),
            on_id: Mutex::new(Box::new(|_| {})),
            kick: Notify::new(),
            replace: Notify::new(),
            screen: Box::new(os::screen),
            input: Box::new(os::input),
            sound: Box::new(|stop, out| os::sound(stop, out)),
            power: Box::new(os::power),
        }
    }

    /// Testlerde sahte ekran ve girdi kullanmak için.
    pub fn with_devices(mut self, screen: ScreenFactory, input: InputFactory) -> Self {
        self.screen = screen;
        self.input = input;
        self
    }

    pub fn update<T>(&self, f: impl FnOnce(&mut HostState) -> T) -> T {
        let r = f(&mut self.state.lock().unwrap());
        (self.on_change.lock().unwrap())();
        r
    }

    fn log(&self, good: bool, line: String) {
        eprintln!("host: {line}");
        self.update(|s| {
            s.log.push(LogEntry { at: Instant::now(), good, text: line });
            if s.log.len() > 200 {
                s.log.remove(0);
            }
        });
    }

    /// Bağlı kişiye yazar; karşı taraf sohbeti desteklemiyorsa `false`.
    pub fn say(&self, text: &str) -> bool {
        let text: String = text.trim().chars().take(MAX_CHAT / 4).collect();
        self.update(|s| {
            let sent = s.talk.as_ref().is_some_and(|t| t.send(ToViewer::Chat(text.clone())).is_ok());
            if sent {
                s.chat.push((true, text));
            }
            sent
        })
    }

    pub fn can_chat(&self) -> bool {
        self.state.lock().unwrap().talk.is_some()
    }

    /// Oturumu bu bilgisayardan bitirir; karşı taraf ancak yeni onayla dönebilir.
    pub fn disconnect(&self) {
        self.state.lock().unwrap().resume = None;
        self.kick.notify_waiters();
    }

    pub async fn run(self: Arc<Self>) {
        tokio::join!(self.clone().relay_loop(), self.clone().direct_loop());
    }

    async fn direct_loop(self: Arc<Self>) {
        let mut on = self.direct_on.subscribe();
        loop {
            if !*on.borrow_and_update() {
                self.update(|s| s.direct = Ok(()));
                if on.changed().await.is_err() {
                    return;
                }
                continue;
            }
            // Çift yığınlı soket yoksa yalnızca IPv4 dinle.
            let listener = match TcpListener::bind(("::", self.direct_port)).await {
                Ok(l) => Ok(l),
                Err(_) => TcpListener::bind(("0.0.0.0", self.direct_port)).await,
            };
            match listener {
                Ok(l) => {
                    self.update(|s| s.direct = Ok(()));
                    tokio::select! {
                        _ = self.clone().accept_direct(l) => {}
                        r = on.changed() => if r.is_err() { return },
                    }
                }
                Err(e) => {
                    let why = match e.kind() {
                        std::io::ErrorKind::AddrInUse => {
                            format!("Port {} başka bir programda açık", self.direct_port)
                        }
                        _ => format!("Port {} açılamadı: {e}", self.direct_port),
                    };
                    self.update(|s| s.direct = Err(why));
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(10)) => {}
                        r = on.changed() => if r.is_err() { return },
                    }
                }
            }
        }
    }

    pub async fn accept_direct(self: Arc<Self>, l: TcpListener) {
        // Doğrulanmamış bağlantılar kaynak tüketmesin.
        let slots = Arc::new(tokio::sync::Semaphore::new(16));
        loop {
            let permit = slots.clone().acquire_owned().await.expect("kapatılmaz");
            match l.accept().await {
                Ok((s, a)) => {
                    let me = self.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        let _ = s.set_nodelay(true);
                        let (r, w) = s.into_split();
                        me.session(r, w, a.ip().to_canonical().to_string()).await;
                    });
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
    }

    async fn relay_loop(self: Arc<Self>) {
        let mut addr_rx = self.relay_addr.subscribe();
        let mut backoff = 1;
        loop {
            let addr = addr_rx.borrow_and_update().trim().to_string();
            if addr.is_empty() {
                self.update(|s| s.relay = RelayStatus::Off);
                if addr_rx.changed().await.is_err() {
                    return;
                }
                continue;
            }
            self.update(|s| s.relay = RelayStatus::Connecting);
            let started = Instant::now();
            tokio::select! {
                r = async {
                    if addr == p2p::BUILTIN {
                        self.clone().p2p_once().await
                    } else {
                        self.clone().relay_once(&with_port(&addr, RELAY_PORT)).await
                    }
                } => {
                    let e = r.err().map(|e| e.to_string()).unwrap_or_default();
                    self.update(|s| s.relay = RelayStatus::Failed(e));
                }
                r = addr_rx.changed() => {
                    if r.is_err() { return }
                    backoff = 1;
                    continue;
                }
            }
            if started.elapsed() > Duration::from_secs(60) {
                backoff = 1;
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(backoff)) => {}
                r = addr_rx.changed() => if r.is_err() { return },
            }
            backoff = (backoff * 2).min(30);
        }
    }

    async fn relay_once(self: Arc<Self>, addr: &str) -> Result<()> {
        let (token, id) = os::relay_identity().context("ayarlar okunamadı")?;
        let mut s = relay::dial(addr).await?;
        send(&mut s, &RelayReq::Register { token, id }).await?;
        let (mut r, mut w) = s.split();
        let reader = async {
            loop {
                match tokio::time::timeout(Duration::from_secs(45), recv(&mut r))
                    .await
                    .context("Aktarıcı yanıt vermiyor")??
                {
                    RelayResp::Registered { id } => {
                        (self.on_id.lock().unwrap())(id);
                        self.update(|s| s.relay = RelayStatus::Online(id));
                    }
                    RelayResp::Incoming { sid } => {
                        let (me, addr) = (self.clone(), addr.to_string());
                        tokio::spawn(async move {
                            if let Ok(s) = relay::open(&addr, RelayReq::Accept { sid }).await {
                                let (r, w) = s.into_split();
                                me.session(r, w, "aktarıcı üzerinden".into()).await;
                            }
                        });
                    }
                    RelayResp::Pong => {}
                    RelayResp::Error(e) => bail!(e),
                    RelayResp::Ready => bail!("beklenmeyen yanıt"),
                }
            }
        };
        let pinger = async {
            loop {
                tokio::time::sleep(Duration::from_secs(15)).await;
                send(&mut w, &RelayReq::Ping).await?;
            }
        };
        tokio::select! { r = reader => r, r = pinger => r }
    }

    /// Riva Desk ağında kimlikle bulunur olur; hata ya da iptalde ağdan ayrılır.
    async fn p2p_once(self: Arc<Self>) -> Result<()> {
        let me = os::network_identity().await?;
        println!("kimlik: {}", format_id(me.id));
        self.serve_p2p(p2p::listen(&me).await?, me.id).await
    }

    pub async fn serve_p2p(self: Arc<Self>, ep: iroh::Endpoint, id: u32) -> Result<()> {
        let mut relays = ep.home_relay_status();
        let status = async {
            loop {
                let list = relays.get();
                let error = list.iter().find_map(|r| r.last_error());
                let new = if list.iter().any(|r| r.is_connected()) {
                    RelayStatus::Online(id)
                } else if let Some(e) = error {
                    eprintln!("internet: {e:#}");
                    RelayStatus::Failed("İnternet bağlantısı yok ya da engelleniyor".into())
                } else {
                    RelayStatus::Connecting
                };
                self.update(|s| s.relay = new);
                relays.updated().await?;
            }
        };
        let accept = async {
            let slots = Arc::new(tokio::sync::Semaphore::new(16));
            loop {
                let permit = slots.clone().acquire_owned().await?;
                let incoming = ep.accept().await.context("ağ kapandı")?;
                let me = self.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    if let Ok((r, w)) = p2p::answer(incoming).await {
                        me.session(r, w, "internet üzerinden".into()).await;
                    }
                });
            }
        };
        tokio::select! { r = status => r, r = accept => r }
    }

    async fn session<R, W>(self: Arc<Self>, r: R, w: W, address: String)
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        if let Err(e) = self.clone().session_inner(r, w, &address).await {
            self.log(false, format!("{address}: {e:#}"));
        }
    }

    async fn session_inner<R, W>(self: Arc<Self>, r: R, w: W, address: &str) -> Result<()>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let password = {
            let mut st = self.state.lock().unwrap();
            if st.locked_until.is_some_and(|t| t > Instant::now()) {
                bail!("çok fazla hatalı parola; bağlantı reddedildi");
            }
            // Denemeyi baştan say: eşzamanlı bağlantılar sınırı aşamasın.
            st.failures += 1;
            if st.failures >= FREE_ATTEMPTS {
                let secs = 30u64 << (st.failures - FREE_ATTEMPTS).min(7);
                st.locked_until = Some(Instant::now() + Duration::from_secs(secs));
            }
            st.password.clone()
        };
        let (mut r, mut w) = match handshake_host(r, w, &password).await {
            Ok(HostHandshake::Ok(r, w)) => {
                self.update(|s| (s.failures, s.locked_until) = (0, None));
                (r, w)
            }
            Ok(HostHandshake::WrongPassword) => bail!("hatalı parola"),
            // Parola denenmeden kopan bağlantı (ör. port taraması) sayılmaz.
            Err(e) => {
                self.update(|s| {
                    s.failures = s.failures.saturating_sub(1);
                    if s.failures < FREE_ATTEMPTS {
                        s.locked_until = None;
                    }
                });
                return Err(e);
            }
        };
        let hello = tokio::time::timeout(Duration::from_secs(10), r.recv()).await??;
        let ToHost::Hello { name, version, resume } = hello else { bail!("beklenmeyen mesaj") };
        let name: String = name.chars().filter(|c| !c.is_control()).take(64).collect();

        let reject = if version < MIN_VERSION {
            Some("Sürümler uyumsuz, iki tarafı da güncelleyin")
        } else {
            self.approve(&name, address, resume).await.err()
        };
        if let Some(why) = reject {
            w.send(&ToViewer::Rejected(why.into())).await?;
            drain(&mut r).await;
            bail!("{name}: {why}");
        }
        self.log(true, format!("{name} ({address}) bağlandı"));
        let result = self.clone().stream(r, w, version >= 3).await;
        self.update(|s| {
            s.active = None;
            s.talk = None;
            if let Some(r) = &mut s.resume {
                r.until = Some(Instant::now() + RESUME_WINDOW);
            }
        });
        let why = result.err().map(|e| format!(": {e:#}")).unwrap_or_default();
        self.log(true, format!("{name} oturumu bitti{why}"));
        Ok(())
    }

    /// Kullanıcı onayı; başarılıysa oturum yuvası ayrılmış olur.
    async fn approve(
        &self,
        name: &str,
        address: &str,
        resume: Option<[u8; 16]>,
    ) -> Result<(), &'static str> {
        let resumed = |s: &HostState| {
            s.resume.as_ref().is_some_and(|r| {
                Some(r.token) == resume && r.until.is_none_or(|t| t > Instant::now())
            })
        };
        if resumed(&self.state.lock().unwrap()) {
            // Eski bağlantının koptuğunu henüz fark etmemiş olabiliriz: yerini al.
            for _ in 0..100 {
                let taken = self.update(|s| {
                    let ok = s.active.is_none() && resumed(s);
                    if ok {
                        s.active = Some(Active {
                            name: name.into(),
                            address: address.into(),
                            since: Instant::now(),
                        });
                    }
                    ok
                });
                if taken {
                    return Ok(());
                }
                self.replace.notify_waiters();
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        let rx = self.update(|s| {
            if s.active.is_some() || s.request.as_ref().is_some_and(|r| !r.reply.is_closed()) {
                return Err("Karşı taraf şu anda başka bir oturumda");
            }
            let active =
                Active { name: name.into(), address: address.into(), since: Instant::now() };
            if s.auto_accept {
                s.active = Some(active);
                return Ok(None);
            }
            let (reply, rx) = oneshot::channel();
            s.request = Some(Request {
                name: name.into(),
                address: address.into(),
                at: Instant::now(),
                reply,
            });
            Ok(Some((rx, active)))
        })?;
        let Some((rx, active)) = rx else { return Ok(()) };
        let answer = tokio::time::timeout(APPROVAL_TIMEOUT, rx).await;
        self.update(|s| {
            s.request = None;
            match answer {
                Ok(Ok(true)) => {
                    s.active = Some(active);
                    Ok(())
                }
                Ok(_) => Err("Karşı taraf isteği reddetti"),
                Err(_) => Err("Karşı taraf isteği yanıtlamadı"),
            }
        })
    }

    async fn stream<R, W>(self: Arc<Self>, mut r: SecureReader<R>, mut w: SecureWriter<W>, video: bool) -> Result<()>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let shared = Arc::new(StreamShared::default());
        // Oturum hangi yoldan biterse bitsin yakalama durur.
        let _stop = StopOnDrop(shared.clone());
        let (frame_tx, mut frame_rx) = mpsc::channel::<ToViewer>(16);
        let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel::<ToViewer>();
        let (info_tx, info_rx) = oneshot::channel();

        let (me, sh) = (self.clone(), shared.clone());
        std::thread::spawn(move || me.capture_thread(sh, info_tx, frame_tx, video));
        let monitors = match info_rx.await.context("yakalama başlamadı").flatten() {
            Ok(m) => m,
            Err(e) => {
                // Karşı taraf nedensiz bir kopma görmesin.
                w.send(&ToViewer::Rejected(format!("Karşı tarafın ekranı alınamadı: {e:#}"))).await?;
                drain(&mut r).await;
                return Err(e);
            }
        };
        let _awake = os::KeepAwake::new();
        let resume = rand::random();
        self.update(|s| {
            s.resume = Some(Resume { token: resume, until: None });
            s.chat.clear();
        });
        w.send(&ToViewer::Accepted(HostInfo {
            resume,
            name: self.name.clone(),
            os: std::env::consts::OS.into(),
            monitors,
        }))
        .await?;

        let (input_tx, input_rx) = std::sync::mpsc::channel::<InputMsg>();
        let (me, sh, ctl) = (self.clone(), shared.clone(), ctl_tx.clone());
        std::thread::spawn(move || me.input_thread(sh, input_rx, ctl));

        let (me, ctl) = (self.clone(), ctl_tx.clone());
        let clip_tx = os::clipboard(move |t| {
            if me.state.lock().unwrap().perms.clipboard {
                let _ = ctl.send(ToViewer::Clipboard(t));
            }
        });

        // Hat yetişemezse ses birikmez, atılır.
        let (sound_tx, mut sound_rx) = mpsc::channel::<ToViewer>(12);
        let mut tap: Option<StopTap> = None;
        // Dosyalar en son sırada: görüntü ve girdi beklemez.
        let (file_tx, mut file_rx) = mpsc::channel::<ToViewer>(2);
        let (get_tx, mut get_rx) = mpsc::unbounded_channel::<(String, u32)>();
        let cancelled = AtomicU32::new(0);
        let getter = async {
            while let Some((path, turn)) = get_rx.recv().await {
                let wrap = |p| match p {
                    Piece::Begin { name, size } => ToViewer::FileBegin { name, size },
                    Piece::Chunk(d) => ToViewer::FileChunk(d),
                    Piece::End => ToViewer::FileEnd,
                };
                let stop =
                    || cancelled.load(Ordering::Relaxed) != turn || !self.state.lock().unwrap().perms.browse;
                let end = match files::send_tree(Path::new(&path), &file_tx, wrap, stop, |_, _| {}).await {
                    Ok(true) => {
                        self.log(true, format!("Dosya verildi: {path}"));
                        None
                    }
                    Ok(false) => Some("aktarım iptal edildi".into()),
                    Err(e) => Some(format!("{e:#}")),
                };
                let _ = file_tx.send(ToViewer::GetDone(end)).await;
            }
        };

        let writer = async {
            let mut ping = tokio::time::interval(PING_EVERY);
            loop {
                let msg = tokio::select! {
                    biased;
                    Some(m) = ctl_rx.recv() => m,
                    Some(m) = sound_rx.recv() => m,
                    _ = ping.tick() => ToViewer::Ping,
                    m = frame_rx.recv() => m.context("ekran yakalama durdu")?,
                    Some(m) = file_rx.recv() => m,
                };
                tokio::time::timeout(DEAD_AFTER, w.send(&msg))
                    .await
                    .context("bağlantı yanıt vermiyor")??;
                if matches!(msg, ToViewer::Rejected(_)) {
                    bail!("bağlantı bu taraftan kesildi");
                }
            }
        };
        let reader = async {
            let mut file: Option<Incoming> = None;
            loop {
                let msg = tokio::time::timeout(DEAD_AFTER, r.recv())
                    .await
                    .context("bağlantı yanıt vermiyor")??;
                let perms = self.state.lock().unwrap().perms;
                let deny = |what: &str| {
                    let _ = ctl_tx.send(ToViewer::Notice(format!("Karşı taraf buna izin vermiyor: {what}")));
                };
                match msg {
                    ToHost::Ping(t) if hello_level(t).is_some() => {
                        let _ = ctl_tx.send(ToViewer::Features(Features { version: LEVEL, mac: os::mac() }));
                        self.update(|s| s.talk = Some(ctl_tx.clone()));
                    }
                    ToHost::Limit(n) => shared.with(|s| {
                        (s.limit, s.shrink, s.moved) = (Some(n as u32), Some(n as u32), true)
                    }),
                    ToHost::Rate(n) => shared.with(|s| s.rate = n),
                    ToHost::Chat(t) => {
                        let t: String = t.chars().take(MAX_CHAT).collect();
                        self.update(|s| {
                            s.chat.push((false, t));
                            if s.chat.len() > 500 {
                                s.chat.remove(0);
                            }
                        });
                    }
                    ToHost::Sound(false) => tap = None,
                    ToHost::Sound(true) if !perms.sound => deny("ses"),
                    ToHost::Sound(true) => {
                        let stop = StopTap::default();
                        self.clone().start_sound(stop.0.clone(), sound_tx.clone(), ctl_tx.clone());
                        tap = Some(stop);
                    }
                    ToHost::Power(p) if perms.power => {
                        let what = match p {
                            Power::Lock => "kilitleme",
                            Power::Restart => "yeniden başlatma",
                            Power::ShutDown => "kapatma",
                        };
                        self.log(true, format!("Uzaktan {what} istendi"));
                        if let Err(e) = (self.power)(p) {
                            let _ = ctl_tx.send(ToViewer::Notice(format!("Uzaktan {what} yapılamadı: {e:#}")));
                        }
                    }
                    ToHost::Power(_) => deny("kilitleme ve kapatma"),
                    ToHost::List(path) if perms.browse => {
                        let ctl = ctl_tx.clone();
                        tokio::task::spawn_blocking(move || {
                            let _ = ctl.send(ToViewer::Listing(files::list(&path, os::places)));
                        });
                    }
                    ToHost::List(path) => {
                        let error = Some("Karşı taraf dosyalarını göstermeye izin vermiyor".into());
                        let _ = ctl_tx.send(ToViewer::Listing(Listing { path, error, ..Default::default() }));
                    }
                    ToHost::Get(path) if perms.browse => {
                        let _ = get_tx.send((path, cancelled.load(Ordering::Relaxed)));
                    }
                    ToHost::Get(_) => deny("dosya alma"),
                    ToHost::GetCancel => {
                        cancelled.fetch_add(1, Ordering::Relaxed);
                    }
                    ToHost::PutCancel => file = None,
                    ToHost::Put { ref dir, .. } if !dir.is_empty() && !perms.browse => deny("klasör seçme"),
                    ToHost::Ping(t) => {
                        let _ = ctl_tx.send(ToViewer::Pong(t));
                    }
                    ToHost::Hello { .. } => {}
                    ToHost::Ack(n) => shared.with(|s| {
                        let now = Instant::now();
                        s.pace.get_or_insert_with(|| Pacer::new(now)).ack(n, now)
                    }),
                    ToHost::Got(n) => shared.with(|s| {
                        let now = Instant::now();
                        s.pace.get_or_insert_with(|| Pacer::new(now)).got(n, now)
                    }),
                    ToHost::Quality(q) => shared.with(|s| (s.quality, s.moved) = (Some(q), true)),
                    ToHost::Monitor(m) => shared.with(|s| (s.monitor, s.moved) = (m as usize, true)),
                    // Tuşu bırakma her zaman geçerli: izin kapanınca basılı kalmasın.
                    ToHost::Input(m)
                        if perms.input
                            || matches!(m, InputMsg::Button { down: false, .. }) =>
                    {
                        // Yapılan işin sonucu hemen görülsün.
                        shared.with(|s| s.moved = true);
                        let _ = input_tx.send(m);
                    }
                    ToHost::Clipboard(t) if perms.clipboard && t.len() <= MAX_CLIPBOARD => {
                        let _ = clip_tx.send(t);
                    }
                    ToHost::Input(_) | ToHost::Clipboard(_) => {}
                    m @ (ToHost::FileBegin { .. }
                    | ToHost::Put { .. }
                    | ToHost::FileChunk(_)
                    | ToHost::FileEnd) => {
                        if let Some(note) = self.file_msg(&mut file, m, perms.files) {
                            self.log(true, note.clone());
                            let _ = ctl_tx.send(ToViewer::Notice(note));
                        }
                    }
                }
            }
        };
        let result: Result<()> = tokio::select! {
            r = writer => r,
            r = reader => r,
            _ = getter => Ok(()),
            // Çerçeve yarım kalmasın diye veda mesajını yazıcı gönderir.
            _ = async {
                self.kick.notified().await;
                let _ = ctl_tx.send(ToViewer::Rejected("Karşı taraf bağlantıyı kesti".into()));
                tokio::time::sleep(Duration::from_secs(3)).await;
            } => Ok(()),
            _ = self.replace.notified() => bail!("aynı kişi yeniden bağlandı"),
        };
        result
    }

    /// Dosya mesajını işler; kullanıcıya bildirilecek bir şey varsa döndürür.
    fn file_msg(&self, file: &mut Option<Incoming>, m: ToHost, allowed: bool) -> Option<String> {
        if !allowed {
            *file = None;
            return matches!(m, ToHost::FileBegin { .. } | ToHost::Put { .. })
                .then(|| "Dosya aktarımına izin verilmiyor".into());
        }
        let mut begin = |dir: &Path, name: &str, size| {
            Incoming::begin(dir, name, size).map(|f| {
                *file = Some(f);
                None
            })
        };
        let r = match m {
            ToHost::FileBegin { name, size } => begin(&self.download_dir, &name, size),
            ToHost::Put { dir, name, size } => {
                let dir = if dir.is_empty() { self.download_dir.clone() } else { dir.into() };
                begin(&dir, &name, size)
            }
            // Hata olduysa geri kalan parçalar sessizce atlanır.
            ToHost::FileChunk(d) => match file {
                Some(f) => f.chunk(&d).map(|_| None),
                None => Ok(None),
            },
            _ => match file.take() {
                Some(f) => f.finish().map(|p| Some(os::saved(&p))),
                None => Ok(None),
            },
        };
        r.unwrap_or_else(|e| {
            *file = None;
            Some(format!("Dosya alınamadı: {e:#}"))
        })
    }

    fn start_sound(
        self: Arc<Self>,
        stop: Arc<AtomicBool>,
        out: mpsc::Sender<ToViewer>,
        ctl: mpsc::UnboundedSender<ToViewer>,
    ) {
        std::thread::spawn(move || {
            let mut enc = sound::Encoder::default();
            let me = self.clone();
            let mut quiet = 0;
            let block = move |pcm: &[i16]| {
                // Sessizlikte hat boş kalsın; kısa boşluklarda akış sürsün.
                quiet = if pcm.iter().all(|s| s.unsigned_abs() < 4) { quiet + 1 } else { 0 };
                if quiet < 25 && me.state.lock().unwrap().perms.sound {
                    let _ = out.try_send(ToViewer::Sound(enc.encode(pcm)));
                }
            };
            if let Err(e) = (self.sound)(&stop, Box::new(block)) {
                let _ = ctl.send(ToViewer::Notice(format!("Ses paylaşılamıyor: {e:#}")));
            }
        });
    }

    fn capture_thread(
        &self,
        shared: Arc<StreamShared>,
        info: oneshot::Sender<Result<Vec<String>>>,
        out: mpsc::Sender<ToViewer>,
        video: bool,
    ) {
        let mut screen = match (self.screen)().and_then(|mut s| Ok((s.monitors()?, s))) {
            Ok((m, s)) => {
                let _ = info.send(Ok(m));
                s
            }
            Err(e) => {
                let _ = info.send(Err(e));
                return;
            }
        };
        std::thread::scope(|t| {
            t.spawn(|| {
                encode_loop(&shared, video, out);
                shared.with(|s| s.stop = true);
            });
            let mut idle_since = Instant::now();
            let mut due = Instant::now();
            loop {
                let (monitor, buf, pending, shrink) = {
                    let mut s = shared.inner.lock().unwrap();
                    while !s.stop && !s.want {
                        s = shared.cond.wait(s).unwrap();
                    }
                    if s.stop {
                        return;
                    }
                    s.want = false;
                    let pending = matches!(s.shot, Some((_, Ok(Some(_)))));
                    (s.monitor, std::mem::take(&mut s.spare), pending, s.shrink.take())
                };
                if let Some(n) = shrink {
                    screen.limit(n);
                }
                // Gönderilmeyi bekleyen kare varken yenisi için oyalanma.
                let still = idle_since.elapsed();
                let wait = match still > Duration::from_secs(1) {
                    _ if pending => Duration::ZERO,
                    true => STILL_WAIT,
                    false => FRAME_TIME,
                };
                let asked = Instant::now();
                let shot = screen.grab(monitor, buf, wait);
                let failed = shot.is_err();
                // Değişikliği gerçekten bekledi: yeniden sormak pahalı değil.
                let same = matches!(shot, Ok(None)) && asked.elapsed() + Duration::from_millis(2) >= wait;
                shared.with(|s| {
                    if let Ok(Some(shot)) = &shot {
                        s.geometry = shot.geometry;
                    }
                    // Değişmedi haberi, henüz kodlanmamış bir kareyi silmez.
                    let shot = match (shot, s.shot.take()) {
                        (Ok(None), Some((_, Ok(old)))) => Ok(old),
                        (new, _) => new,
                    };
                    s.shot = Some((Instant::now(), shot));
                });
                // Kilit ekranı gibi geçici hatalarda işlemciyi yorma. Duran ekranda, değişmediğini
                // bilmeden aynı kareyi veren kaynağa da giderek seyrek bakılır.
                let mut s = shared.inner.lock().unwrap();
                let pace = match failed {
                    true => Duration::from_millis(500),
                    false if same || still < Duration::from_secs(1) => FRAME_TIME,
                    false if still < Duration::from_secs(5) => 2 * FRAME_TIME,
                    false if still < Duration::from_secs(30) => 4 * FRAME_TIME,
                    false => 7 * FRAME_TIME,
                };
                let slowest = match s.rate {
                    0 => Duration::ZERO,
                    n => Duration::from_secs(1) / n.max(5) as u32,
                };
                // Sıradaki an öncekinden sayılır: uykunun her seferki taşması birikip kare kaçırtmasın.
                due = (due + pace.max(slowest)).max(Instant::now());
                let least = due.min(Instant::now() + FRAME_TIME.max(slowest));
                // Karşı taraf bir şey yapınca ya da görüntü oynayınca seyrek bakış hemen biter.
                loop {
                    let now = Instant::now();
                    let until = if s.moved && !failed { least } else { due };
                    if s.stop || until <= now {
                        due = until;
                        break;
                    }
                    s = shared.cond.wait_timeout(s, until - now).unwrap().0;
                }
                if std::mem::take(&mut s.moved) {
                    idle_since = Instant::now();
                }
                drop(s);
            }
        });
    }

    fn input_thread(
        &self,
        shared: Arc<StreamShared>,
        rx: std::sync::mpsc::Receiver<InputMsg>,
        ctl: mpsc::UnboundedSender<ToViewer>,
    ) {
        let mut sink = match (self.input)() {
            Ok(s) => s,
            Err(e) => {
                let _ = ctl.send(ToViewer::Notice(format!("Fare/klavye kullanılamıyor: {e:#}")));
                return;
            }
        };
        let mut warned = false;
        let mut next = rx.recv().ok();
        while let Some(mut msg) = next.take() {
            // Birikmiş fare hareketlerinden yalnızca sonuncusu uygulanır.
            while let InputMsg::Move { .. } = msg {
                match rx.try_recv() {
                    Ok(m @ InputMsg::Move { .. }) => msg = m,
                    Ok(m) => {
                        next = Some(m);
                        break;
                    }
                    Err(_) => break,
                }
            }
            let g = shared.with(|s| s.geometry);
            if let Err(e) = sink.apply(msg, g) {
                eprintln!("host: girdi: {e:#}");
                if !warned {
                    warned = true;
                    let _ = ctl.send(ToViewer::Notice(format!("Girdi uygulanamadı: {e:#}")));
                }
            }
            if next.is_none() {
                next = rx.recv().ok();
            }
        }
        sink.release_all();
    }
}

/// Yakalanan ekranı kodlayıp gönderir; yakalama bu sırada bir sonraki kareyi hazırlar.
fn encode_loop(shared: &StreamShared, video: bool, out: mpsc::Sender<ToViewer>) {
    let enc = FrameEncoder::new(Quality::Balanced, video);
    let mut filmer = enc.filmer();
    // Sıra tutulmaz: hazır kare, önceki kodlanınca elden ele geçer; gecikme birikmez.
    let (tx, rx) = std::sync::mpsc::sync_channel::<Work>(0);
    std::thread::scope(|t| {
        let to = out.clone();
        t.spawn(move || {
            let mut sent = 0u64;
            for work in rx {
                let msgs = filmer.finish(work);
                if msgs.is_empty() {
                    continue;
                }
                sent += 1;
                let bytes = msgs.iter().map(size).sum();
                shared.with(|s| {
                    s.moved = true;
                    s.pace.as_mut().expect("hazırlıkta kuruldu").sent(sent, bytes, Instant::now());
                });
                for m in msgs.into_iter().chain([ToViewer::FrameEnd(sent)]) {
                    if to.blocking_send(m).is_err() {
                        return;
                    }
                }
            }
        });
        prepare_loop(shared, enc, tx, out);
    });
}

/// Sıradaki kareyi bekler, değişenleri bulur ve kodlanmaya hazırlar.
fn prepare_loop(
    shared: &StreamShared,
    mut enc: FrameEncoder,
    work: std::sync::mpsc::SyncSender<Work>,
    out: mpsc::Sender<ToViewer>,
) {
    let (mut monitor, mut errors) = (0, 0);
    loop {
        let (shot, kbps) = {
            let mut s = shared.inner.lock().unwrap();
            loop {
                if s.stop {
                    return;
                }
                let now = Instant::now();
                let pace = s.pace.get_or_insert_with(|| Pacer::new(now));
                if let Some(wait) = pace.blocked(now) {
                    s = shared.cond.wait_timeout(s, wait).unwrap().0;
                    continue;
                }
                // Hat beklerken eskiyen kare yerine yenisi istenir.
                if s.shot.as_ref().is_some_and(|(at, _)| at.elapsed() < Duration::from_millis(40)) {
                    break;
                }
                if !s.want {
                    s.want = true;
                    shared.cond.notify_all();
                }
                s = shared.cond.wait_timeout(s, Duration::from_secs(1)).unwrap().0;
            }
            if monitor != s.monitor {
                monitor = s.monitor;
                enc.reset();
            }
            if let Some(q) = s.quality.take() {
                enc.set_quality(q);
            }
            if let Some(n) = s.limit.take() {
                enc.set_limit(n);
            }
            s.want = true;
            s.spare = std::mem::take(&mut enc.spare);
            shared.cond.notify_all();
            (s.shot.take().unwrap().1, s.pace.as_ref().unwrap().kbps())
        };
        match shot.and_then(|shot| enc.prepare(shot, kbps)) {
            Ok(w) => {
                errors = 0;
                if !w.is_empty() && work.send(w).is_err() {
                    return;
                }
            }
            // Geçici hatalarda yakalama kendini yavaşlatır; kalıcıysa bırak.
            Err(e) => {
                errors += 1;
                if errors == 1 {
                    let _ = out.blocking_send(ToViewer::Notice(format!("{e:#}")));
                }
                if errors > 60 {
                    return;
                }
            }
        }
    }
}

/// Mesajın hatta kapladığı yaklaşık bayt.
fn size(m: &ToViewer) -> usize {
    32 + match m {
        ToViewer::Rect { jpeg, .. } => jpeg.len(),
        ToViewer::Video { data, rects } => data.len() + rects.len() * 8,
        _ => 0,
    }
}

#[derive(Default)]
struct StreamInner {
    stop: bool,
    pace: Option<Pacer>,
    /// Kodlayıcı yeni kare istiyor.
    want: bool,
    /// Son yakalanan kare; içteki `None`: ekran aynı.
    shot: Option<(Instant, Result<Option<Shot>>)>,
    spare: Vec<u8>,
    /// Son bakıştan beri kare gönderildi ya da karşı taraf bir şey yaptı.
    moved: bool,
    monitor: usize,
    quality: Option<Quality>,
    /// Yeni istenen çözünürlük sınırı.
    limit: Option<u32>,
    /// Aynısı, ekran kaynağı için.
    shrink: Option<u32>,
    /// Karşı tarafın istediği en yüksek kare hızı; 0: sınırsız.
    rate: u8,
    geometry: Geometry,
}

#[derive(Default)]
struct StreamShared {
    inner: Mutex<StreamInner>,
    cond: Condvar,
}

impl StreamShared {
    fn with<T>(&self, f: impl FnOnce(&mut StreamInner) -> T) -> T {
        let r = f(&mut self.inner.lock().unwrap());
        self.cond.notify_all();
        r
    }
}

/// Bırakılınca ses yakalama durur.
#[derive(Default)]
struct StopTap(Arc<AtomicBool>);
impl Drop for StopTap {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Karıştırılabilecek karakterler (0/o, 1/l/i) olmadan 8 karakterlik parola.
pub fn random_password() -> String {
    const ABC: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut rng = rand::thread_rng();
    (0..8).map(|_| ABC[rand::Rng::gen_range(&mut rng, 0..ABC.len())] as char).collect()
}

struct StopOnDrop(Arc<StreamShared>);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.with(|s| s.stop = true);
    }
}

/// Son mesaj ulaşmadan bağlantıyı koparma.
async fn drain<R: AsyncRead + Unpin>(r: &mut SecureReader<R>) {
    let rest = async { while r.recv::<ToHost>().await.is_ok() {} };
    let _ = tokio::time::timeout(Duration::from_secs(3), rest).await;
}
