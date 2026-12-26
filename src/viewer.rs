//! Bağlanan taraf: oturumun ağ kısmı. Çizim `gui` içindedir.
use crate::crypto::handshake_viewer;
use crate::proto::*;
use crate::files::{send_tree, Incoming, Piece};
use crate::{clip, p2p, relay, sound, video::Decoder};
use anyhow::{bail, ensure, Context, Result};
use rayon::prelude::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Connecting,
    WaitingApproval,
    Active,
    /// Bağlantı koptu; kaçıncı deneme olduğu ve son hata.
    Reconnecting(u32, String),
    Ended(String),
}

/// Ekran dokusuna uygulanacak değişiklikler, sırayla.
pub enum Update {
    Resize { w: usize, h: usize },
    Patch { x: usize, y: usize, w: usize, h: usize, rgba: Vec<u8> },
    /// Çizildikten sonra `Ack` ile bildirilmeli.
    FrameEnd(u64),
}

pub struct ViewState {
    /// Görüntü ve ses dışında bir şey değiştikçe artar.
    pub rev: u64,
    pub status: Status,
    pub info: Option<HostInfo>,
    pub updates: Vec<Update>,
    pub notices: Vec<(Instant, String)>,
    pub bytes: u64,
    /// Gönderilmekte olan dosya: ad ve oran.
    pub upload: Option<(String, f32)>,
    /// Alınmakta olan dosya: ad, gelen ve toplam bayt.
    pub download: Option<(String, u64, u64)>,
    /// İnmesi biten dosyalar; arayüz alıp gösterir.
    pub saved: Vec<PathBuf>,
    pub latency: Option<Duration>,
    /// Karşı taraf 0.7 ve sonrasıysa.
    pub features: Option<Features>,
    /// Sohbet: benden mi, metin.
    pub chat: Vec<(bool, String)>,
    /// En son istenen klasörün içeriği.
    pub listing: Option<Listing>,
    /// Çalınmayı bekleyen ses (yalnızca Android; masaüstünde doğrudan çalınır).
    pub sound: Vec<i16>,
}

struct Upload {
    path: PathBuf,
    /// Karşı taraftaki klasör; boşsa İndirilenler.
    to: String,
    /// Seçildiği andaki iptal sayacı: sonra iptal edildiyse gönderilmez.
    turn: u32,
}

/// Dosya gönderme kuyruğu.
#[derive(Clone)]
pub struct Uploader {
    tx: mpsc::UnboundedSender<Upload>,
    cancelled: Arc<AtomicU32>,
}

impl Uploader {
    pub fn send(&self, path: PathBuf, to: &str) {
        let turn = self.cancelled.load(Ordering::Relaxed);
        let _ = self.tx.send(Upload { path, to: to.into(), turn });
    }
}

/// Yeniden denemenin anlamsız olduğu hata.
#[derive(Debug)]
struct Fatal(String);
impl std::fmt::Display for Fatal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Fatal {}

/// Bırakıldığında bağlantı kapanır.
pub struct Session {
    pub address: String,
    pub state: Arc<Mutex<ViewState>>,
    tx: mpsc::UnboundedSender<ToHost>,
    pub files: Uploader,
}

impl Session {
    pub fn send(&self, m: ToHost) {
        let _ = self.tx.send(m);
    }

    pub fn chat(&self, text: &str) {
        let text: String = text.trim().chars().take(MAX_CHAT / 4).collect();
        if !text.is_empty() {
            self.state.lock().unwrap().chat.push((true, text.clone()));
            self.send(ToHost::Chat(text));
        }
    }

    /// Süren ve bekleyen bütün dosya aktarımlarını iki yönde de bırakır.
    pub fn cancel_files(&self) {
        self.files.cancelled.fetch_add(1, Ordering::Relaxed);
        self.send(ToHost::GetCancel);
    }

    pub fn start(
        rt: &tokio::runtime::Handle,
        address: String,
        password: String,
        relay: String,
        name: String,
        downloads: PathBuf,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let state = Arc::new(Mutex::new(ViewState {
            rev: 0,
            status: Status::Connecting,
            info: None,
            updates: vec![],
            notices: vec![],
            bytes: 0,
            upload: None,
            download: None,
            saved: vec![],
            latency: None,
            features: None,
            chat: vec![],
            listing: None,
            sound: vec![],
        }));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (files_tx, mut files_rx) = mpsc::unbounded_channel();
        let cancelled = Arc::new(AtomicU32::new(0));
        let net = Net { name, state: state.clone(), wake: Arc::new(wake), downloads, cancelled: cancelled.clone() };
        let files = Uploader { tx: files_tx, cancelled };
        let addr = address.clone();
        rt.spawn(async move {
            let mut resume = None;
            let mut attempt = 0u32;
            let end = loop {
                let before = resume;
                let r = net.run(&addr, &password, &relay, &mut rx, &mut files_rx, &mut resume).await;
                let Err(e) = r else { break "Bağlantı kapatıldı".to_string() };
                // Hiç oturum açılmadıysa hatayı hemen göster; açıldıysa kullanıcı
                // vazgeçene dek denemeyi sürdür.
                if resume.is_none() || e.is::<Fatal>() || e.is::<crate::crypto::WrongPassword>() {
                    break format!("{e:#}");
                }
                attempt = if before == resume { attempt + 1 } else { 1 };
                net.with(|s| {
                    s.status = Status::Reconnecting(attempt, e.to_string());
                    s.updates.clear();
                    s.upload = None;
                    s.download = None;
                    s.latency = None;
                    // Karşı taraf bu arada güncellenmiş olabilir: her bağlantıda yeniden duyurur.
                    s.features = None;
                });
                let wait = Duration::from_secs((1 << (attempt - 1).min(3)).min(8));
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = closed(&mut rx) => return,
                }
            };
            net.with(|s| s.status = Status::Ended(end));
        });
        Self { address, state, tx, files }
    }
}

type In = Box<dyn AsyncRead + Send + Unpin>;
type Out = Box<dyn AsyncWrite + Send + Unpin>;

#[derive(Clone)]
struct Net {
    /// Karşı tarafta görünecek ad.
    name: String,
    state: Arc<Mutex<ViewState>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    downloads: PathBuf,
    cancelled: Arc<AtomicU32>,
}

impl Net {
    fn with(&self, f: impl FnOnce(&mut ViewState)) {
        self.draw(|s| {
            f(s);
            s.rev += 1;
        });
    }

    /// Yalnızca görüntü değişti.
    fn draw(&self, f: impl FnOnce(&mut ViewState)) {
        f(&mut self.state.lock().unwrap());
        (self.wake)();
    }

    async fn run(
        &self,
        addr: &str,
        password: &str,
        relay_addr: &str,
        rx: &mut mpsc::UnboundedReceiver<ToHost>,
        files: &mut mpsc::UnboundedReceiver<Upload>,
        resume: &mut Option<[u8; 16]>,
    ) -> Result<()> {
        let mut route = None;
        let connect = async {
            let tcp = match parse_target(addr)? {
                Target::Id(id) if relay_addr == p2p::BUILTIN => {
                    let (r, w) = p2p::dial(id).await?;
                    route = Some(w.route());
                    return handshake_viewer(Box::new(r) as In, Box::new(w) as Out, password).await;
                }
                Target::Direct(a) => relay::dial(&a).await?,
                Target::Id(id) => {
                    ensure!(
                        !relay_addr.trim().is_empty(),
                        "Kimlikle bağlanmak için ayarlardan bir aktarıcı sunucu girin"
                    );
                    relay::open(&with_port(relay_addr.trim(), RELAY_PORT), RelayReq::Connect { id })
                        .await?
                }
            };
            let (r, w) = tcp.into_split();
            handshake_viewer(Box::new(r) as In, Box::new(w) as Out, password).await
        };
        // Kullanıcı vazgeçerse (Session bırakılırsa) rx kapanır.
        let (mut r, mut w) = tokio::select! {
            r = connect => r?,
            _ = closed(rx) => return Ok(()),
        };
        w.send(&ToHost::Hello { name: self.name.clone(), version: VERSION, resume: *resume }).await?;
        if resume.is_none() {
            self.with(|s| s.status = Status::WaitingApproval);
        }

        let first = tokio::select! {
            m = tokio::time::timeout(Duration::from_secs(140), r.recv()) => {
                m.context("Karşı taraf yanıt vermedi")??
            }
            _ = closed(rx) => return Ok(()),
        };
        match first {
            ToViewer::Accepted(info) => {
                *resume = Some(info.resume);
                self.with(|s| {
                    s.info = Some(info);
                    s.status = Status::Active;
                })
            }
            ToViewer::Rejected(why) => bail!(Fatal(why)),
            _ => bail!("beklenmeyen mesaj"),
        }
        w.send(&hello()).await?;

        // Dosya parçaları ayrı ve sınırlı bir kuyrukta: girdi hep önce gider.
        let (chunk_tx, mut chunk_rx) = mpsc::channel::<ToHost>(2);
        let (clip_tx, mut clip_rx) = mpsc::unbounded_channel::<String>();
        let clipboard = clip::spawn(move |t| {
            let _ = clip_tx.send(t);
        });

        // Ses ilk parçayla açılır; kanal oturumla birlikte kapanır.
        #[cfg(not(target_os = "android"))]
        let speaker = {
            let (tx, rx) = std::sync::mpsc::channel::<Vec<i16>>();
            let me = self.clone();
            std::thread::spawn(move || {
                if let Err(e) = sound::play(rx) {
                    me.notice(format!("Ses çalınamıyor: {e:#}"));
                }
            });
            tx
        };

        // Doğrudan yol genellikle ilk saniyelerde bulunur; bulunamadıysa yavaşlığın nedenini söyle.
        let route_note = async {
            tokio::time::sleep(Duration::from_secs(8)).await;
            if route.is_some_and(|r| r.relayed()) {
                let text = "Doğrudan bağlantı kurulamadı, ortak aktarıcı kullanılıyor. Görüntü yavaşsa kaliteyi Hızlı yapın.";
                self.notice(text.into());
            }
            std::future::pending::<Result<()>>().await
        };

        let epoch = Instant::now();
        let (draw_tx, mut draw_rx) = mpsc::channel::<Draw>(64);
        let (got_tx, mut got_rx) = mpsc::unbounded_channel::<u64>();
        let writer = async {
            let mut ping = tokio::time::interval(Duration::from_secs(2));
            loop {
                let msg = tokio::select! {
                    biased;
                    m = rx.recv() => match m {
                        Some(m) => m,
                        None => return Ok(()),
                    },
                    _ = ping.tick() => ToHost::Ping(epoch.elapsed().as_micros() as u64),
                    Some(n) = got_rx.recv() => ToHost::Got(n),
                    Some(t) = clip_rx.recv() => ToHost::Clipboard(t),
                    Some(m) = chunk_rx.recv() => m,
                };
                // Eski sürüm tanımadığı mesajda bağlantıyı koparır.
                if msg.level() > self.state.lock().unwrap().features.as_ref().map_or(0, |f| f.version) {
                    continue;
                }
                tokio::time::timeout(DEAD_AFTER, w.send(&msg))
                    .await
                    .context("Karşı taraf yanıt vermiyor")??;
            }
        };
        // Çözme okumayı bekletmez: yavaş cihaz, hattı yavaş göstermez.
        let drawer = async {
            let mut decoder: Option<Decoder> = None;
            while let Some(d) = draw_rx.recv().await {
                let (n, batch, frames) = match d {
                    Draw::Resize { w, h } => {
                        self.draw(|s| s.updates.push(Update::Resize { w, h }));
                        continue;
                    }
                    Draw::Frame { n, batch, frames } => (n, batch, frames),
                };
                let bytes = batch.iter().map(|b| b.4.len()).sum::<usize>()
                    + frames.iter().map(|f| f.0.len()).sum::<usize>();
                let mut dec = decoder.take();
                let decoded = tokio::task::spawn_blocking(move || {
                    let mut out = vec![];
                    for (data, (w, h), rects) in frames {
                        let d = match &mut dec {
                            Some(d) => d,
                            None => dec.insert(Decoder::new()?),
                        };
                        let px = d.frame(&data, w as usize, h as usize, &rects)?;
                        out.extend(
                            rects
                                .into_iter()
                                .zip(px)
                                .map(|((x, y, w, h), rgba)| Update::Patch { x, y, w, h, rgba }),
                        );
                    }
                    let rest: Result<Vec<_>> = batch
                        .into_par_iter()
                        .map(|(x, y, w, h, jpeg)| {
                            Ok(Update::Patch { x, y, w, h, rgba: decode(&jpeg, w, h)? })
                        })
                        .collect();
                    out.extend(rest?);
                    Ok::<_, anyhow::Error>((out, dec))
                });
                let (decoded, dec) = decoded.await??;
                decoder = dec;
                self.draw(|s| {
                    s.bytes += bytes as u64;
                    s.updates.extend(decoded);
                    s.updates.push(Update::FrameEnd(n));
                });
            }
            // Okuyucu bitti; sonucu o bildirir.
            std::future::pending().await
        };
        let reader = async {
            let mut size = (0u32, 0u32);
            let (mut pending, mut videos) = (vec![], vec![]);
            let mut incoming: Option<Incoming> = None;
            loop {
                let msg = tokio::time::timeout(DEAD_AFTER, r.recv())
                    .await
                    .context("Karşı taraf yanıt vermiyor")??;
                match msg {
                    ToViewer::Resize { w, h } => {
                        ensure!((1..=MAX_DIM).contains(&w) && (1..=MAX_DIM).contains(&h), "geçersiz ekran boyutu");
                        size = (w, h);
                        let (w, h) = (w as usize, h as usize);
                        let _ = draw_tx.send(Draw::Resize { w, h }).await;
                    }
                    ToViewer::Rect { x, y, w, h, jpeg } => {
                        ensure!(
                            fits(x, w, size.0) && fits(y, h, size.1) && pending.len() < 100_000,
                            "geçersiz bölge"
                        );
                        pending.push((x as usize, y as usize, w as usize, h as usize, jpeg));
                    }
                    ToViewer::Video { data, rects } => {
                        ensure!(videos.len() < 100, "çok fazla video karesi");
                        let area: u64 = rects.iter().map(|r| r.2 as u64 * r.3 as u64).sum();
                        ensure!(
                            area <= size.0 as u64 * size.1 as u64
                                && rects.iter().all(|r| fits(r.0, r.2, size.0) && fits(r.1, r.3, size.1)),
                            "geçersiz bölge"
                        );
                        let rects = rects.iter().map(|r| (r.0 as usize, r.1 as usize, r.2 as usize, r.3 as usize));
                        videos.push((data, size, rects.collect::<Vec<_>>()));
                    }
                    ToViewer::FrameEnd(n) => {
                        // Çizimden önce: hattın hızı bununla ölçülür.
                        if self.state.lock().unwrap().features.as_ref().is_some_and(|f| f.version >= 5) {
                            let _ = got_tx.send(n);
                        }
                        let (batch, frames) = (std::mem::take(&mut pending), std::mem::take(&mut videos));
                        let _ = draw_tx.send(Draw::Frame { n, batch, frames }).await;
                    }
                    ToViewer::Clipboard(t) if t.len() <= MAX_CLIPBOARD => {
                        let _ = clipboard.send(t);
                    }
                    // Eski sürüm duyuruyu sıradan ping sanıp geri yollar.
                    ToViewer::Pong(t) if hello_level(t).is_some() => {}
                    ToViewer::Pong(t) => {
                        let now = epoch.elapsed().as_micros() as u64;
                        let rtt = Duration::from_micros(now.saturating_sub(t));
                        self.with(|s| s.latency = Some(rtt));
                    }
                    ToViewer::Notice(t) => self.notice(t),
                    ToViewer::Features(f) => self.with(|s| s.features = Some(f)),
                    ToViewer::Chat(t) => {
                        self.with(|s| s.chat.push((false, t.chars().take(MAX_CHAT).collect())))
                    }
                    ToViewer::Listing(l) => self.with(|s| s.listing = Some(l)),
                    ToViewer::Sound(d) => {
                        let pcm = sound::decode(&d)?;
                        #[cfg(not(target_os = "android"))]
                        let _ = speaker.send(pcm);
                        #[cfg(target_os = "android")]
                        {
                            let mut s = self.state.lock().unwrap();
                            // Uygulama arkadayken birikmesin: en çok yarım saniye.
                            if s.sound.len() > sound::RATE as usize {
                                s.sound.clear();
                            }
                            s.sound.extend(pcm);
                            HEARD.notify_all();
                        }
                    }
                    ToViewer::FileBegin { name, size } => {
                        incoming = match Incoming::begin(&self.downloads, &name, size) {
                            Ok(f) => Some(f),
                            Err(e) => {
                                self.notice(format!("{name} kaydedilemedi: {e:#}"));
                                None
                            }
                        };
                        self.with(|s| s.download = Some((name, 0, size)));
                    }
                    ToViewer::FileChunk(d) => {
                        if let Some(Err(e)) = incoming.as_mut().map(|f| f.chunk(&d)) {
                            incoming = None;
                            self.notice(format!("Dosya kaydedilemedi: {e:#}"));
                        }
                        self.with(|s| {
                            if let Some(f) = &mut s.download {
                                f.1 += d.len() as u64;
                            }
                        });
                    }
                    ToViewer::FileEnd => match incoming.take().map(Incoming::finish) {
                        Some(Ok(p)) => self.with(|s| s.saved.push(p)),
                        Some(Err(e)) => self.notice(format!("Dosya kaydedilemedi: {e:#}")),
                        None => {}
                    },
                    ToViewer::GetDone(error) => {
                        incoming = None;
                        self.with(|s| s.download = None);
                        if let Some(e) = error {
                            self.notice(format!("Dosya alınamadı: {e}"));
                        }
                    }
                    ToViewer::Rejected(why) => bail!(Fatal(why)),
                    ToViewer::Ping | ToViewer::Accepted(_) | ToViewer::Clipboard(_) => {}
                }
            }
        };
        tokio::select! {
            r = writer => r,
            r = reader => r,
            r = drawer => r,
            r = route_note => r,
            _ = self.uploads(files, chunk_tx) => Ok(()), // Session bırakıldı
        }
    }

    fn notice(&self, text: String) {
        self.with(|s| s.notices.push((Instant::now(), text)));
    }

    async fn uploads(&self, files: &mut mpsc::UnboundedReceiver<Upload>, tx: mpsc::Sender<ToHost>) {
        while let Some(u) = files.recv().await {
            match self.upload(&u, &tx).await {
                Ok(true) => {}
                Ok(false) => {
                    let _ = tx.send(ToHost::PutCancel).await;
                    self.notice("Aktarım iptal edildi".into());
                }
                Err(e) => self.notice(format!("{} gönderilemedi: {e:#}", u.path.display())),
            }
            self.with(|s| s.upload = None);
        }
    }

    async fn upload(&self, u: &Upload, tx: &mpsc::Sender<ToHost>) -> Result<bool> {
        let modern = self.state.lock().unwrap().features.is_some();
        ensure!(
            modern || tokio::fs::metadata(&u.path).await?.is_file(),
            "klasör göndermek için karşı tarafın Riva Desk'i güncellemesi gerekiyor"
        );
        let wrap = |p| match p {
            Piece::Begin { name, size } if modern => ToHost::Put { dir: u.to.clone(), name, size },
            Piece::Begin { name, size } => ToHost::FileBegin { name, size },
            Piece::Chunk(d) => ToHost::FileChunk(d),
            Piece::End => ToHost::FileEnd,
        };
        let stop = || self.cancelled.load(Ordering::Relaxed) != u.turn;
        send_tree(&u.path, tx, wrap, stop, |name, part| {
            self.with(|s| s.upload = Some((name.into(), part)));
        })
        .await
    }
}

/// Çalınacak ses geldi (`ViewState::sound`).
#[cfg(target_os = "android")]
pub static HEARD: std::sync::Condvar = std::sync::Condvar::new();

type Patch<T> = (usize, usize, usize, usize, T);

/// Hattan gelmiş, çözülmeyi bekleyen.
enum Draw {
    Resize { w: usize, h: usize },
    Frame { n: u64, batch: Vec<Patch<Vec<u8>>>, frames: Vec<Film> },
}

/// Video karesi, ekranın o anki boyutu ve çizilecek bölgeler.
type Film = (Vec<u8>, (u32, u32), Vec<crate::video::Rect>);

/// Bağlantı kurulana dek gelen mesajları atar, kanal kapanınca döner.
async fn closed(rx: &mut mpsc::UnboundedReceiver<ToHost>) {
    while rx.recv().await.is_some() {}
}

fn fits(o: u32, l: u32, max: u32) -> bool {
    l > 0 && o.checked_add(l).is_some_and(|e| e <= max)
}

fn decode(jpeg: &[u8], w: usize, h: usize) -> Result<Vec<u8>> {
    let opts = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(w)
        .set_max_height(h);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(jpeg), opts);
    let px = d.decode().map_err(|e| anyhow::anyhow!("görüntü çözülemedi: {e:?}"))?;
    ensure!(d.dimensions() == Some((w, h)) && px.len() == w * h * 4, "görüntü boyutu uyuşmuyor");
    Ok(px)
}
