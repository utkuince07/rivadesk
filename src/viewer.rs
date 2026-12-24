//! Bağlanan taraf: oturumun ağ kısmı. Çizim `gui` içindedir.
use crate::crypto::handshake_viewer;
use crate::proto::*;
use crate::{clip, p2p, relay, video::Decoder};
use anyhow::{bail, ensure, Context, Result};
use rayon::prelude::*;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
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
    pub status: Status,
    pub info: Option<HostInfo>,
    pub updates: Vec<Update>,
    pub notices: Vec<(Instant, String)>,
    pub bytes: u64,
    /// Gönderilmekte olan dosya: ad ve oran.
    pub upload: Option<(String, f32)>,
    pub latency: Option<Duration>,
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
    files: mpsc::UnboundedSender<PathBuf>,
}

impl Session {
    pub fn send(&self, m: ToHost) {
        let _ = self.tx.send(m);
    }

    pub fn file_sender(&self) -> mpsc::UnboundedSender<PathBuf> {
        self.files.clone()
    }

    pub fn send_file(&self, p: PathBuf) {
        let _ = self.files.send(p);
    }

    pub fn start(
        rt: &tokio::runtime::Handle,
        address: String,
        password: String,
        relay: String,
        name: String,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let state = Arc::new(Mutex::new(ViewState {
            status: Status::Connecting,
            info: None,
            updates: vec![],
            notices: vec![],
            bytes: 0,
            upload: None,
            latency: None,
        }));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (files, mut files_rx) = mpsc::unbounded_channel();
        let net = Net { name, state: state.clone(), wake: Arc::new(wake) };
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
                    s.latency = None;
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
}

impl Net {
    fn with(&self, f: impl FnOnce(&mut ViewState)) {
        f(&mut self.state.lock().unwrap());
        (self.wake)();
    }

    async fn run(
        &self,
        addr: &str,
        password: &str,
        relay_addr: &str,
        rx: &mut mpsc::UnboundedReceiver<ToHost>,
        files: &mut mpsc::UnboundedReceiver<PathBuf>,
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

        // Dosya parçaları ayrı ve sınırlı bir kuyrukta: girdi hep önce gider.
        let (chunk_tx, mut chunk_rx) = mpsc::channel::<ToHost>(2);
        let (clip_tx, mut clip_rx) = mpsc::unbounded_channel::<String>();
        let clipboard = clip::spawn(move |t| {
            let _ = clip_tx.send(t);
        });

        // Doğrudan yol genellikle ilk saniyelerde bulunur; bulunamadıysa yavaşlığın nedenini söyle.
        let route_note = async {
            tokio::time::sleep(Duration::from_secs(8)).await;
            if route.is_some_and(|r| r.relayed()) {
                let text = "Doğrudan bağlantı kurulamadı, ortak aktarıcı kullanılıyor. Görüntü yavaşsa kaliteyi Hızlı yapın.";
                self.with(|s| s.notices.push((Instant::now(), text.into())));
            }
            std::future::pending::<Result<()>>().await
        };

        let epoch = Instant::now();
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
                    Some(t) = clip_rx.recv() => ToHost::Clipboard(t),
                    Some(m) = chunk_rx.recv() => m,
                };
                tokio::time::timeout(DEAD_AFTER, w.send(&msg))
                    .await
                    .context("Karşı taraf yanıt vermiyor")??;
            }
        };
        let reader = async {
            let mut size = (0u32, 0u32);
            let (mut pending, mut videos) = (vec![], vec![]);
            let mut decoder: Option<Decoder> = None;
            loop {
                let msg = tokio::time::timeout(DEAD_AFTER, r.recv())
                    .await
                    .context("Karşı taraf yanıt vermiyor")??;
                match msg {
                    ToViewer::Resize { w, h } => {
                        ensure!((1..=MAX_DIM).contains(&w) && (1..=MAX_DIM).contains(&h), "geçersiz ekran boyutu");
                        size = (w, h);
                        let (w, h) = (w as usize, h as usize);
                        self.with(|s| s.updates.push(Update::Resize { w, h }));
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
                        let batch = std::mem::take(&mut pending);
                        let frames = std::mem::take(&mut videos);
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
                        self.with(|s| {
                            s.bytes += bytes as u64;
                            s.updates.extend(decoded);
                            s.updates.push(Update::FrameEnd(n));
                        });
                    }
                    ToViewer::Clipboard(t) if t.len() <= MAX_CLIPBOARD => {
                        let _ = clipboard.send(t);
                    }
                    ToViewer::Pong(t) => {
                        let now = epoch.elapsed().as_micros() as u64;
                        let rtt = Duration::from_micros(now.saturating_sub(t));
                        self.with(|s| s.latency = Some(rtt));
                    }
                    ToViewer::Notice(t) => {
                        self.with(|s| s.notices.push((Instant::now(), t)));
                    }
                    ToViewer::Rejected(why) => bail!(Fatal(why)),
                    ToViewer::Ping | ToViewer::Accepted(_) | ToViewer::Clipboard(_) => {}
                }
            }
        };
        tokio::select! {
            r = writer => r,
            r = reader => r,
            r = route_note => r,
            _ = self.uploads(files, chunk_tx) => Ok(()), // Session bırakıldı
        }
    }

    async fn uploads(&self, files: &mut mpsc::UnboundedReceiver<PathBuf>, tx: mpsc::Sender<ToHost>) {
        while let Some(p) = files.recv().await {
            if let Err(e) = self.upload(&p, &tx).await {
                let text = format!("{} gönderilemedi: {e:#}", p.display());
                self.with(|s| s.notices.push((Instant::now(), text)));
            }
            self.with(|s| s.upload = None);
        }
    }

    async fn upload(&self, p: &std::path::Path, tx: &mpsc::Sender<ToHost>) -> Result<()> {
        let mut f = tokio::fs::File::open(p).await?;
        let meta = f.metadata().await?;
        ensure!(meta.is_file(), "yalnızca tek dosyalar gönderilebilir");
        let name = p.file_name().context("ad yok")?.to_string_lossy().into_owned();
        let size = meta.len();
        tx.send(ToHost::FileBegin { name: name.clone(), size }).await?;
        let mut done = 0;
        loop {
            let mut buf = Vec::with_capacity(FILE_CHUNK);
            (&mut f).take(FILE_CHUNK as u64).read_to_end(&mut buf).await?;
            if buf.is_empty() {
                break;
            }
            done += buf.len() as u64;
            tx.send(ToHost::FileChunk(buf)).await?;
            let ratio = done as f32 / size.max(1) as f32;
            self.with(|s| s.upload = Some((name.clone(), ratio)));
        }
        tx.send(ToHost::FileEnd).await?;
        Ok(())
    }
}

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
