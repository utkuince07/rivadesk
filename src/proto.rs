//! Tel üzerindeki mesajlar ve uzunluk önekli çerçeveleme.
use anyhow::{anyhow, bail, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const RELAY_PORT: u16 = 7419;
pub const DIRECT_PORT: u16 = 7420;
/// Şifreli bir çerçevenin en büyük boyu.
pub const MAX_FRAME: usize = 8 * 1024 * 1024;
/// Aktarıcı kontrol mesajlarının en büyük boyu.
pub const MAX_RELAY_FRAME: usize = 1024;
pub const MAX_CLIPBOARD: usize = 1024 * 1024;
pub const FILE_CHUNK: usize = 128 * 1024;
pub const MAX_CHAT: usize = 4000;
pub const MAX_DIM: u32 = 16384;
pub const PING_EVERY: Duration = Duration::from_secs(5);
/// Bu süre boyunca hiçbir şey gelmezse karşı taraf kopmuş sayılır.
pub const DEAD_AFTER: Duration = Duration::from_secs(20);

// ---- Aktarıcı (relay) protokolü ----

#[derive(Serialize, Deserialize, Debug)]
pub enum RelayReq {
    /// Bu bilgisayarı erişilebilir yap. `token` kimliğin sahipliğini kanıtlar.
    Register { token: [u8; 32], id: Option<u32> },
    Connect { id: u32 },
    Accept { sid: [u8; 16] },
    Ping,
}

#[derive(Serialize, Deserialize, Debug)]
pub enum RelayResp {
    Registered { id: u32 },
    Incoming { sid: [u8; 16] },
    /// Bundan sonraki baytlar doğrudan karşı uca aktarılır.
    Ready,
    Error(String),
    Pong,
}

// ---- Uçtan uca şifreli protokol ----

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    /// Platformun ana kısayol tuşu: Windows/Linux'ta Ctrl, macOS'ta Cmd.
    pub command: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    F(u8),
    Enter,
    Tab,
    Backspace,
    Escape,
    Insert,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Right,
    Up,
    Down,
    /// Windows / Super / Cmd
    Meta,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum InputMsg {
    /// Etkin monitöre göre 0..=65535 aralığında konum.
    Move { x: u16, y: u16 },
    Button { button: Button, down: bool, mods: Mods },
    Scroll { dx: i16, dy: i16 },
    Tap { key: Key, mods: Mods },
    Text(String),
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    Fast,
    #[default]
    Balanced,
    Best,
}

#[derive(Serialize, Deserialize, Debug)]
pub enum ToHost {
    /// `resume`: kopan oturumu yeniden onay istemeden sürdürme anahtarı.
    Hello { version: u32, name: String, resume: Option<[u8; 16]> },
    Ping(u64),
    Ack(u64),
    Input(InputMsg),
    Clipboard(String),
    Quality(Quality),
    Monitor(u8),
    FileBegin { name: String, size: u64 },
    FileChunk(Vec<u8>),
    FileEnd,
    // ---- Buradan sonrası yalnızca `Features` gönderen karşı tarafa yollanır (sürüm 4) ----
    /// Görüntünün kısa kenarı en çok bu kadar piksel olsun; 0: ekranın kendi çözünürlüğü.
    Limit(u16),
    Chat(String),
    Sound(bool),
    Power(Power),
    /// Klasör içeriği; boş yol: başlangıç yerleri.
    List(String),
    /// Dosyayı ya da klasörü gönder.
    Get(String),
    GetCancel,
    /// Dosyayı `dir` klasörüne kaydet (boşsa İndirilenler). `name` `/` ile ayrılmış alt yol olabilir.
    /// Ardından `FileChunk` ve `FileEnd` gelir.
    Put { dir: String, name: String, size: u64 },
    PutCancel,
    // ---- Sürüm 5 ----
    /// Bu kare ve öncekiler vardı; `Ack` ise çizildiğini bildirir.
    Got(u64),
    // ---- Sürüm 6 ----
    /// Saniyede en çok bu kadar kare; 0: sınırsız. İzleyen pilini korumak isteyebilir.
    Rate(u8),
}

impl ToHost {
    /// Mesajı anlayan en eski sürüm; `Features` göndermeyen karşı taraf 0 sayılır.
    pub fn level(&self) -> u32 {
        use ToHost::*;
        match self {
            Hello { .. } | Ping(_) | Ack(_) | Input(_) | Clipboard(_) | Quality(_) | Monitor(_) => 0,
            FileBegin { .. } | FileChunk(_) | FileEnd => 0,
            Got(_) => 5,
            Rate(_) => 6,
            _ => 4,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    Lock,
    Restart,
    ShutDown,
}

/// Sürüm 4 ile gelen özellikleri destekleyen bilgisayarın tanıtımı.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Features {
    pub version: u32,
    /// Uyandırma paketi için ağ kartının adresi.
    pub mac: Option<[u8; 6]>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// Unix saniyesi.
    pub modified: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Listing {
    pub path: String,
    /// Bir üst klasör; başlangıç yerlerinde yok.
    pub parent: Option<String>,
    pub entries: Vec<Entry>,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct HostInfo {
    pub name: String,
    pub os: String,
    pub monitors: Vec<String>,
    pub resume: [u8; 16],
}

#[derive(Serialize, Deserialize, Debug)]
pub enum ToViewer {
    Accepted(HostInfo),
    /// Karşı tarafın bilinçli kararı: istemci yeniden denemez.
    Rejected(String),
    Pong(u64),
    Ping,
    Resize { w: u32, h: u32 },
    Rect { x: u32, y: u32, w: u32, h: u32, jpeg: Vec<u8> },
    FrameEnd(u64),
    Clipboard(String),
    Notice(String),
    /// Bütün ekranın VP9 karesi; yalnızca `rects` bölgeleri (x, y, en, boy) çizilir. Sürüm 3 ile geldi.
    Video { data: Vec<u8>, rects: Vec<(u32, u32, u32, u32)> },
    // ---- Buradan sonrası yalnızca `hello` gönderen istemciye yollanır (sürüm 4) ----
    Features(Features),
    Chat(String),
    /// `sound::encode` ile kodlanmış 48 kHz çift kanal ses parçası.
    Sound(Vec<u8>),
    Listing(Listing),
    /// `name` `/` ile ayrılmış alt yol olabilir.
    FileBegin { name: String, size: u64 },
    FileChunk(Vec<u8>),
    FileEnd,
    /// İstenen aktarım bitti; hata olduysa nedeni.
    GetDone(Option<String>),
}

/// Sürüm 3 ve öncesi, tanımadığı `version` değerini geri çevirir ve tanımadığı mesajda kopar.
/// Bu yüzden yeni özellikler oturum açıldıktan sonra, eskilerin zararsızca yanıtladığı
/// özel bir `Ping` ile duyurulur; destekleyen bilgisayar `Features` ile karşılık verir.
const HELLO: u64 = u64::MAX - 0xffff;
/// 5: izleyen, karelerin varışını bildirir (`Got`).
pub const LEVEL: u32 = 6;

pub fn hello() -> ToHost {
    ToHost::Ping(HELLO + LEVEL as u64)
}

/// `Ping`/`Pong` değeri bir duyuruysa karşı tarafın sürümü.
pub fn hello_level(t: u64) -> Option<u32> {
    t.checked_sub(HELLO).map(|v| v as u32)
}

pub fn device_name() -> String {
    hostname::get().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default()
}

pub const VERSION: u32 = 3;
/// Kabul edilen en eski istemci; video yerine yalnızca JPEG alır.
pub const MIN_VERSION: u32 = 2;

// ---- Çerçeveleme ----

pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, data: &[u8]) -> Result<()> {
    let mut buf = Vec::with_capacity(data.len() + 4);
    buf.extend_from_slice(&u32::try_from(data.len())?.to_le_bytes());
    buf.extend_from_slice(data);
    w.write_all(&buf).await?;
    w.flush().await?;
    Ok(())
}

fn closed(e: std::io::Error) -> anyhow::Error {
    match e.kind() {
        std::io::ErrorKind::UnexpectedEof => anyhow!("Karşı taraf bağlantıyı kapattı"),
        _ => anyhow!("Bağlantı koptu: {e}"),
    }
}

pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R, max: usize) -> Result<Vec<u8>> {
    let len = r.read_u32_le().await.map_err(closed)? as usize;
    if len > max {
        bail!("çerçeve çok büyük: {len}");
    }
    let mut buf = vec![0; len];
    r.read_exact(&mut buf).await.map_err(closed)?;
    Ok(buf)
}

pub async fn send<W: AsyncWrite + Unpin, T: Serialize>(w: &mut W, msg: &T) -> Result<()> {
    write_frame(w, &postcard::to_stdvec(msg)?).await
}

pub async fn recv<R: AsyncRead + Unpin, T: DeserializeOwned>(r: &mut R) -> Result<T> {
    Ok(postcard::from_bytes(&read_frame(r, MAX_RELAY_FRAME).await?)?)
}

pub fn format_id(id: u32) -> String {
    let s = format!("{id:09}");
    format!("{} {} {}", &s[..3], &s[3..6], &s[6..])
}

/// Kullanıcının yazdığı adres: 9 haneli kimlik ya da doğrudan IP/alan adı.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Target {
    Id(u32),
    Direct(String),
}

pub fn parse_target(s: &str) -> Result<Target> {
    let compact: String = s.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    if !compact.is_empty() && compact.chars().all(|c| c.is_ascii_digit()) {
        if compact.len() != 9 {
            bail!("Kimlik 9 haneli olmalı");
        }
        return Ok(Target::Id(compact.parse()?));
    }
    let s = s.trim();
    if s.is_empty() {
        bail!("Bir kimlik veya IP adresi yazın");
    }
    Ok(Target::Direct(with_port(s, DIRECT_PORT)))
}

/// Port belirtilmemişse varsayılanı ekler.
pub fn with_port(addr: &str, port: u16) -> String {
    if let Ok(ip) = addr.parse::<std::net::Ipv6Addr>() {
        return format!("[{ip}]:{port}");
    }
    let has_port = addr
        .rsplit_once(':')
        .is_some_and(|(_, p)| p.parse::<u16>().is_ok());
    if has_port {
        addr.to_string()
    } else {
        format!("{addr}:{port}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        assert_eq!(parse_target(" 123 456 789 ").unwrap(), Target::Id(123456789));
        assert!(parse_target("1234").is_err());
        assert!(parse_target("  ").is_err());
        let d = |s: &str| match parse_target(s).unwrap() {
            Target::Direct(a) => a,
            t => panic!("{t:?}"),
        };
        assert_eq!(d("192.168.1.5"), "192.168.1.5:7420");
        assert_eq!(d("pc.local:99"), "pc.local:99");
        assert_eq!(d("fe80::1"), "[fe80::1]:7420");
        assert_eq!(d("[::1]:5"), "[::1]:5");
    }

    #[tokio::test]
    async fn oversized_frame_is_rejected() {
        let data = u32::MAX.to_le_bytes();
        assert!(read_frame(&mut &data[..], MAX_FRAME).await.is_err());
    }
}
