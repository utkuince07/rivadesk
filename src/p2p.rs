//! Sunucu kiralamadan internet üzerinden bağlantı: 9 haneli kimlik sitedeki küçük bir
//! hizmetle (api/kimlik.mjs) cihaz anahtarına çevrilir, cihazlar iroh ile doğrudan ya da
//! olmazsa iroh'un ortak aktarıcıları üzerinden buluşur. Parola doğrulaması ve şifreleme
//! bunun üstünde, `crypto` içindedir.
use anyhow::{bail, Context, Result};
use iroh::endpoint::{presets, Connection, QuicTransportConfig, RecvStream, SendStream, VarInt, WeakConnectionHandle};
use iroh::tls::{default_provider, CaTlsConfig};
use iroh::{Endpoint, EndpointAddr, PublicKey, SecretKey};
use serde::{Deserialize, Serialize};
use std::pin::Pin;
use std::task::{self, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Aktarıcı adresi yerine geçen değer: Riva Desk'in kendi ağı.
pub const BUILTIN: &str = "*";
const DIRECTORY: &str = "https://rivadesk.vercel.app/api/kimlik";
const ALPN: &[u8] = b"rivadesk/1";
const STEP: Duration = Duration::from_secs(10);

/// Ayarlarda yazan aktarıcı; boşsa Riva Desk ağı.
pub fn or_builtin(custom: &str) -> String {
    match custom.trim() {
        "" => BUILTIN.into(),
        a => a.into(),
    }
}

/// Bu bilgisayarın ağdaki kimliği. Bir kez alınır, sonra diskteki kullanılır.
#[derive(Serialize, Deserialize, Clone)]
pub struct Identity {
    pub id: u32,
    #[serde(with = "hex32")]
    pub key: [u8; 32],
}

mod hex32 {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(b: &[u8; 32], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&crate::relay::hex(b))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 32], D::Error> {
        crate::relay::unhex(&String::deserialize(d)?).ok_or_else(|| D::Error::custom("bozuk anahtar"))
    }
}

/// Masaüstünde sistemin sertifikaları: kurum ağları ve virüs koruyucular kendi köklerini ekler.
pub(crate) fn roots() -> CaTlsConfig {
    #[cfg(not(target_os = "android"))]
    if CaTlsConfig::system().client_config(default_provider()).is_ok() {
        return CaTlsConfig::system();
    }
    CaTlsConfig::embedded()
}

fn directory() -> String {
    std::env::var("RIVADESK_DIZIN").unwrap_or_else(|_| DIRECTORY.into())
}

/// Vercel'in saldırı koruması ara sıra tek bir isteği 403 ile geri çevirir; sonraki geçer.
const RETRY: [Duration; 4] = [
    Duration::from_millis(500),
    Duration::from_millis(1000),
    Duration::from_millis(2000),
    Duration::from_millis(4000),
];

/// Sistemin sertifikalarını kullanan HTTPS istemcisi.
pub(crate) fn web() -> Result<reqwest::ClientBuilder> {
    Ok(reqwest::Client::builder().tls_backend_preconfigured(roots().client_config(default_provider())?))
}

async fn ask<T: serde::de::DeserializeOwned>(
    build: impl Fn(&reqwest::Client, String) -> reqwest::RequestBuilder,
) -> Result<T> {
    let request = async {
        let http = web()?.timeout(STEP).build()?;
        let mut waits = RETRY.iter();
        loop {
            let r = build(&http, directory()).send().await?;
            let code = r.status().as_u16();
            if matches!(code, 403 | 429 | 500..=599) {
                if let Some(wait) = waits.next() {
                    eprintln!("kimlik hizmeti: {code}, yeniden deneniyor");
                    tokio::time::sleep(*wait).await;
                    continue;
                }
            }
            return Ok::<_, anyhow::Error>(serde_json::from_slice(&r.error_for_status()?.bytes().await?)?);
        }
    };
    request.await.map_err(|e| {
        eprintln!("kimlik hizmeti: {e:#}");
        let answered = e.downcast_ref::<reqwest::Error>().is_some_and(|e| e.is_status());
        anyhow::Error::msg(if answered {
            "Kimlik hizmeti şu an yanıt vermiyor, biraz sonra yeniden deneyin"
        } else {
            "Kimlik hizmetine ulaşılamadı, internet bağlantınızı kontrol edin"
        })
    })
}

/// `token` hep aynı kimliği verir; onu yalnızca bu bilgisayar bilir.
pub async fn register(token: &[u8; 32]) -> Result<Identity> {
    let body = format!(r#"{{"token":"{}"}}"#, crate::relay::hex(token));
    ask(|h, url| h.post(url).header("Content-Type", "application/json").body(body.clone())).await
}

/// `file` içindeki kimlik; yoksa alınıp oraya yazılır, sonra kimlik hizmetine gerek kalmaz.
pub async fn identity(file: &std::path::Path) -> Result<Identity> {
    if let Some(me) = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        return Ok(me);
    }
    // Belirteç özel aktarıcıya gönderilenle aynı olmamalı: o sunucu kimliği ele geçirebilirdi.
    let me = register(&rand::random()).await?;
    crate::files::write_private(file, &serde_json::to_vec_pretty(&me)?)?;
    Ok(me)
}

async fn lookup(id: u32) -> Result<PublicKey> {
    #[derive(Deserialize)]
    struct Found {
        node: String,
    }
    let f: Found = ask(|h, url| h.get(format!("{url}?id={id}"))).await?;
    let key = crate::relay::unhex(&f.node).context("kimlik hizmetinden bozuk yanıt")?;
    Ok(PublicKey::from_bytes(&key)?)
}

fn transport() -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .keep_alive_interval(Duration::from_secs(5))
        // Dosya gönderirken girdi ve görüntü uzun bir kuyruğun arkasında kalmasın.
        .send_window(1024 * 1024)
        .max_concurrent_bidi_streams(VarInt::from_u32(1))
        .max_concurrent_uni_streams(VarInt::from_u32(0))
        .build()
}

fn builder() -> iroh::endpoint::Builder {
    Endpoint::builder(presets::N0)
        .ca_tls_config(roots())
        .proxy_from_env()
        .transport_config(transport())
}

/// Bağlantı kabul eden uç.
pub async fn listen(me: &Identity) -> Result<Endpoint> {
    listen_on(builder(), me).await
}

pub async fn listen_on(b: iroh::endpoint::Builder, me: &Identity) -> Result<Endpoint> {
    let b = b.secret_key(SecretKey::from_bytes(&me.key)).alpns(vec![ALPN.into()]);
    b.bind().await.context("ağ açılamadı")
}

/// Gelen bağlantıyı akışa çevirir.
pub async fn answer(incoming: iroh::endpoint::Incoming) -> Result<(Reader, Writer)> {
    let open = async {
        let conn = incoming.accept()?.await?;
        let (send, recv) = conn.accept_bi().await?;
        Ok::<_, anyhow::Error>(pair(conn, send, recv, None))
    };
    tokio::time::timeout(STEP, open).await.context("zaman aşımı")?
}

/// Kimliğe bağlanır.
pub async fn dial(id: u32) -> Result<(Reader, Writer)> {
    let node = lookup(id).await?;
    dial_on(builder(), node.into()).await
}

pub async fn dial_on(b: iroh::endpoint::Builder, to: EndpointAddr) -> Result<(Reader, Writer)> {
    let ep = b.bind().await.context("ağ açılamadı")?;
    let open = async {
        let conn = ep.connect(to, ALPN).await?;
        let (send, recv) = conn.open_bi().await?;
        Ok::<_, anyhow::Error>((conn, send, recv))
    };
    let why = match tokio::time::timeout(2 * STEP, open).await {
        Ok(Ok((conn, send, recv))) => return Ok(pair(conn, send, recv, Some(ep))),
        Ok(Err(e)) => format!("{e:#}"),
        Err(_) => "zaman aşımı".into(),
    };
    eprintln!("internet bağlantısı: {why}");
    tokio::spawn(async move { ep.close().await });
    bail!("Bu kimlik çevrimdışı ya da yok")
}

impl Writer {
    /// Oturumun gittiği yolu izlemek için; bağlantıyı açık tutmaz.
    pub fn route(&self) -> Route {
        Route(self.0.as_ref().map(|(_, conn, _)| conn.weak_handle()))
    }
}

pub struct Route(Option<WeakConnectionHandle>);

impl Route {
    /// Cihazlar doğrudan ulaşamadı, trafik ortak aktarıcıdan geçiyor. Ortak aktarıcılar
    /// bağlantı başına saniyede yaklaşık 0,35 Mbit ile sınırlı (Aralık 2026 ölçümü).
    pub fn relayed(&self) -> bool {
        let conn = self.0.as_ref().and_then(|w| w.upgrade());
        conn.is_some_and(|c| c.paths().iter().any(|p| p.is_selected() && p.is_relay()))
    }
}

pub struct Reader(RecvStream);

/// Bırakılınca yazılanların ulaşmasını kısa süre bekler, sonra bağlantıyı kapatır.
pub struct Writer(Option<(SendStream, Connection, Option<Endpoint>)>);

fn pair(conn: Connection, send: SendStream, recv: RecvStream, ep: Option<Endpoint>) -> (Reader, Writer) {
    (Reader(recv), Writer(Some((send, conn, ep))))
}

impl Drop for Writer {
    fn drop(&mut self) {
        let Some((mut send, conn, ep)) = self.0.take() else { return };
        let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
        rt.spawn(async move {
            if send.finish().is_ok() {
                let _ = tokio::time::timeout(Duration::from_secs(3), send.stopped()).await;
            }
            conn.close(VarInt::from_u32(0), b"");
            if let Some(ep) = ep {
                ep.close().await;
            }
        });
    }
}

impl AsyncRead for Reader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        AsyncRead::poll_read(Pin::new(&mut self.0), cx, buf)
    }
}

impl Writer {
    fn stream(&mut self) -> Pin<&mut SendStream> {
        Pin::new(&mut self.0.as_mut().expect("yalnızca drop boşaltır").0)
    }
}

impl AsyncWrite for Writer {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
        data: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        AsyncWrite::poll_write(self.stream(), cx, data)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>) -> Poll<std::io::Result<()>> {
        AsyncWrite::poll_flush(self.stream(), cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut task::Context<'_>) -> Poll<std::io::Result<()>> {
        AsyncWrite::poll_shutdown(self.stream(), cx)
    }
}
