//! Buluşma ve aktarma sunucusu. Yalnızca şifreli bayt görür.
use crate::proto::*;
use anyhow::{bail, Context, Result};
use rand::{Rng, RngCore};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot, Semaphore};

const HOUR: Duration = Duration::from_secs(3600);
const MINUTE: Duration = Duration::from_secs(60);

type Sid = [u8; 16];

#[derive(Default)]
struct State {
    /// Kimlik -> sahip anahtarının özeti (diske de yazılır).
    owners: HashMap<u32, [u8; 32]>,
    online: HashMap<u32, (u64, mpsc::Sender<Sid>)>,
    waiting: HashMap<Sid, oneshot::Sender<TcpStream>>,
    limits: HashMap<(IpAddr, &'static str), (Instant, u32)>,
    next_conn: u64,
}

impl State {
    /// Sabit pencereli hız sınırı; izin varsa `true`.
    fn allow(&mut self, ip: IpAddr, what: &'static str, max: u32, window: Duration) -> bool {
        if self.limits.len() > 50_000 {
            self.limits.retain(|_, (t, _)| t.elapsed() < HOUR);
        }
        let e = self.limits.entry((ip, what)).or_insert((Instant::now(), 0));
        if e.0.elapsed() > window {
            *e = (Instant::now(), 0);
        }
        e.1 += 1;
        e.1 <= max
    }
}

pub struct Relay {
    state: Mutex<State>,
    db: Option<PathBuf>,
}

impl Relay {
    /// `db` verilirse kimlik kayıtları orada saklanır ve yeniden başlatmada korunur.
    pub fn new(db: Option<PathBuf>) -> Result<Arc<Self>> {
        let mut state = State::default();
        if let Some(text) = db.as_ref().filter(|p| p.exists()).map(std::fs::read_to_string) {
            for line in text?.lines() {
                let parsed = line
                    .split_once(' ')
                    .and_then(|(id, h)| Some((id.parse().ok()?, unhex(h)?)));
                match parsed {
                    Some((id, h)) => {
                        state.owners.insert(id, h);
                    }
                    None => eprintln!("aktarıcı: bozuk kayıt atlandı"),
                }
            }
        }
        Ok(Arc::new(Self { state: Mutex::new(state), db }))
    }

    pub async fn serve(self: Arc<Self>, listener: TcpListener) -> Result<()> {
        let slots = Arc::new(Semaphore::new(4096));
        loop {
            let permit = slots.clone().acquire_owned().await?;
            let (stream, addr) = match listener.accept().await {
                Ok(x) => x,
                Err(e) => {
                    eprintln!("aktarıcı: accept: {e}");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
            };
            let me = self.clone();
            tokio::spawn(async move {
                let _permit = permit;
                let _ = me.client(stream, addr.ip().to_canonical()).await;
            });
        }
    }

    async fn client(&self, mut s: TcpStream, ip: IpAddr) -> Result<()> {
        s.set_nodelay(true)?;
        let first = tokio::time::timeout(Duration::from_secs(10), recv(&mut s)).await??;
        let result = match first {
            RelayReq::Register { token, id } => self.host(&mut s, ip, token, id).await,
            RelayReq::Connect { id } => return self.connect(s, ip, id).await,
            RelayReq::Accept { sid } => {
                let waiter = self.state.lock().unwrap().waiting.remove(&sid);
                if let Some(w) = waiter {
                    send(&mut s, &RelayResp::Ready).await?;
                    let _ = w.send(s);
                }
                return Ok(());
            }
            RelayReq::Ping => return Ok(()),
        };
        if let Err(e) = &result {
            let _ = send(&mut s, &RelayResp::Error(e.to_string())).await;
        }
        result
    }

    /// Kimliği doğrular ya da yenisini verir.
    fn claim(&self, ip: IpAddr, token: &[u8; 32], want: Option<u32>) -> Result<u32> {
        let hash: [u8; 32] = Sha256::digest(token).into();
        let mut st = self.state.lock().unwrap();
        if let Some(id) = want {
            if st.owners.get(&id) == Some(&hash) {
                return Ok(id);
            }
        }
        if !st.allow(ip, "yeni", 20, HOUR) {
            bail!("Çok fazla yeni kimlik istendi");
        }
        let id = loop {
            let id = rand::thread_rng().gen_range(100_000_000..=999_999_999);
            if !st.owners.contains_key(&id) {
                break id;
            }
        };
        if let Some(p) = &self.db {
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p)?;
            writeln!(f, "{id} {}", hex(&hash))?;
        }
        st.owners.insert(id, hash);
        Ok(id)
    }

    async fn host(
        &self,
        s: &mut TcpStream,
        ip: IpAddr,
        token: [u8; 32],
        want: Option<u32>,
    ) -> Result<()> {
        let id = self.claim(ip, &token, want)?;
        let (tx, mut rx) = mpsc::channel(8);
        let conn = {
            let mut st = self.state.lock().unwrap();
            st.next_conn += 1;
            let c = st.next_conn;
            st.online.insert(id, (c, tx));
            c
        };
        let (mut r, mut w) = s.split();
        let result = async {
            send(&mut w, &RelayResp::Registered { id }).await?;
            let (ping_tx, mut ping_rx) = mpsc::channel(4);
            let reader = async {
                loop {
                    match tokio::time::timeout(MINUTE, recv(&mut r)).await?? {
                        RelayReq::Ping => ping_tx.send(()).await?,
                        _ => bail!("beklenmeyen istek"),
                    }
                }
            };
            let writer = async {
                loop {
                    let msg = tokio::select! {
                        m = rx.recv() => match m {
                            Some(sid) => RelayResp::Incoming { sid },
                            None => bail!("Bu kimlik başka bir yerde açıldı"),
                        },
                        Some(()) = ping_rx.recv() => RelayResp::Pong,
                    };
                    send(&mut w, &msg).await?;
                }
            };
            tokio::select! { r = reader => r, r = writer => r }
        }
        .await;
        let mut st = self.state.lock().unwrap();
        if st.online.get(&id).is_some_and(|(c, _)| *c == conn) {
            st.online.remove(&id);
        }
        result
    }

    async fn connect(&self, mut s: TcpStream, ip: IpAddr, id: u32) -> Result<()> {
        let mut sid = [0; 16];
        rand::thread_rng().fill_bytes(&mut sid);
        let (tx, rx) = oneshot::channel();
        let found = {
            let mut st = self.state.lock().unwrap();
            if !st.allow(ip, "bağlan", 30, MINUTE) {
                Err("Çok sık denediniz, bir dakika bekleyin")
            } else if let Some((_, host)) = st.online.get(&id).cloned() {
                st.waiting.insert(sid, tx);
                Ok(host)
            } else {
                Err("Bu kimlik çevrimdışı ya da yok")
            }
        };
        let peer = match found {
            Err(e) => Err(e),
            Ok(host) => {
                let wait = async {
                    host.send(sid).await.ok()?;
                    rx.await.ok()
                };
                let peer = tokio::time::timeout(Duration::from_secs(10), wait).await;
                self.state.lock().unwrap().waiting.remove(&sid);
                peer.ok().flatten().ok_or("Karşı taraf yanıt vermedi")
            }
        };
        let mut peer = match peer {
            Ok(p) => p,
            Err(e) => return send(&mut s, &RelayResp::Error(e.into())).await,
        };
        send(&mut s, &RelayResp::Ready).await?;
        // Bir yön kapanınca oturum biter; yarı açık bağlantı bırakmayız.
        let (mut ar, mut aw) = s.split();
        let (mut br, mut bw) = peer.split();
        tokio::select! {
            r = tokio::io::copy(&mut ar, &mut bw) => r?,
            r = tokio::io::copy(&mut br, &mut aw) => r?,
        };
        Ok(())
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut out = [0; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Aktarıcıya bağlanır; ağ hatalarını anlaşılır hale getirir.
pub async fn dial(addr: &str) -> Result<TcpStream> {
    let s = tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(addr))
        .await
        .context("Bağlantı zaman aşımına uğradı")?
        .with_context(|| format!("{addr} adresine ulaşılamadı"))?;
    s.set_nodelay(true)?;
    Ok(s)
}

/// `Ready` yanıtını bekler; sonrasında akış karşı uca aittir.
pub async fn open(addr: &str, req: RelayReq) -> Result<TcpStream> {
    let mut s = dial(addr).await?;
    send(&mut s, &req).await?;
    match tokio::time::timeout(Duration::from_secs(15), recv(&mut s))
        .await
        .context("Aktarıcı yanıt vermedi")??
    {
        RelayResp::Ready => Ok(s),
        RelayResp::Error(e) => bail!(e),
        _ => bail!("Aktarıcıdan beklenmeyen yanıt"),
    }
}
