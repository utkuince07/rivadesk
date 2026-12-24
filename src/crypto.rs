//! Uçtan uca şifreleme.
//!
//! Paroladan SPAKE2 ile ortak anahtar türetilir: aktarıcı sunucu dahil ağdaki
//! hiç kimse parolayı çevrimdışı deneyemez, her deneme canlı bir bağlantı ister.
//! Trafik yön başına ayrı ChaCha20-Poly1305 anahtarı ve sayaç nonce'u kullanır.
use crate::proto::{read_frame, write_frame, MAX_FRAME};
use anyhow::{anyhow, bail, Context, Result};
use chacha20poly1305::{aead::Aead, ChaCha20Poly1305, KeyInit, Nonce};
use hkdf::Hkdf;
use serde::{de::DeserializeOwned, Serialize};
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};

const MAGIC: &[u8; 4] = b"UZM1";
const TIMEOUT: Duration = Duration::from_secs(15);

struct Half {
    cipher: ChaCha20Poly1305,
    counter: u64,
}

impl Half {
    fn new(key: &[u8]) -> Self {
        Self { cipher: ChaCha20Poly1305::new_from_slice(key).expect("32 bayt"), counter: 0 }
    }
    fn nonce(&mut self) -> Nonce {
        let mut n = [0u8; 12];
        n[4..].copy_from_slice(&self.counter.to_le_bytes());
        self.counter += 1;
        n.into()
    }
}

pub struct SecureReader<R> {
    inner: R,
    half: Half,
}

pub struct SecureWriter<W> {
    inner: W,
    half: Half,
}

impl<R: AsyncRead + Unpin> SecureReader<R> {
    /// İptal güvenli değildir: `select!` içinde değil, kendi görevinde çağırın.
    pub async fn recv<T: DeserializeOwned>(&mut self) -> Result<T> {
        let ct = read_frame(&mut self.inner, MAX_FRAME).await?;
        let nonce = self.half.nonce();
        let pt = self
            .half
            .cipher
            .decrypt(&nonce, ct.as_slice())
            .map_err(|_| anyhow!("şifre çözme hatası"))?;
        Ok(postcard::from_bytes(&pt)?)
    }
}

impl<W: AsyncWrite + Unpin> SecureWriter<W> {
    pub async fn send<T: Serialize>(&mut self, msg: &T) -> Result<()> {
        let pt = postcard::to_stdvec(msg)?;
        let nonce = self.half.nonce();
        let ct = self
            .half
            .cipher
            .encrypt(&nonce, pt.as_slice())
            .map_err(|_| anyhow!("şifreleme hatası"))?;
        write_frame(&mut self.inner, &ct).await
    }
}

type Pair<R, W> = (SecureReader<R>, SecureWriter<W>);

async fn exchange<R, W>(mut r: R, mut w: W, password: &str, viewer: bool) -> Result<Pair<R, W>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let pw = Password::new(password.as_bytes());
    let (a, b) = (Identity::new(b"uzakmasa viewer"), Identity::new(b"uzakmasa host"));
    let (state, mine) = if viewer {
        Spake2::<Ed25519Group>::start_a(&pw, &a, &b)
    } else {
        Spake2::<Ed25519Group>::start_b(&pw, &a, &b)
    };
    write_frame(&mut w, &[MAGIC.as_slice(), &mine].concat()).await?;
    let theirs = read_frame(&mut r, 256).await?;
    let Some(theirs) = theirs.strip_prefix(MAGIC.as_slice()) else {
        bail!("karşı taraf uyumlu bir Riva Desk sürümü değil");
    };
    let shared = state.finish(theirs).map_err(|e| anyhow!("anahtar değişimi: {e:?}"))?;

    let mut keys = [0u8; 64];
    Hkdf::<Sha256>::new(None, &shared)
        .expand(b"uzakmasa v1 trafik anahtarlari", &mut keys)
        .map_err(|_| anyhow!("hkdf"))?;
    let (v2h, h2v) = keys.split_at(32);
    let (tx, rx) = if viewer { (v2h, h2v) } else { (h2v, v2h) };
    Ok((
        SecureReader { inner: r, half: Half::new(rx) },
        SecureWriter { inner: w, half: Half::new(tx) },
    ))
}

/// Bağlanan taraf. Parolayı bildiğini önce bu taraf kanıtlar.
pub async fn handshake_viewer<R, W>(r: R, w: W, password: &str) -> Result<Pair<R, W>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    tokio::time::timeout(TIMEOUT, async {
        let (mut r, mut w) = exchange(r, w, password, true)
            .await
            .context("Karşı taraf bağlantıyı reddetti (çok fazla hatalı deneme olabilir)")?;
        w.send(&"viewer").await?;
        let ok: String = r.recv().await.map_err(|_| WrongPassword)?;
        if ok != "host" {
            bail!("beklenmeyen onay");
        }
        Ok((r, w))
    })
    .await
    .map_err(|_| anyhow!("El sıkışma zaman aşımına uğradı"))?
}

#[derive(Debug)]
pub struct WrongPassword;
impl std::fmt::Display for WrongPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Parola yanlış")
    }
}
impl std::error::Error for WrongPassword {}

pub enum HostHandshake<R, W> {
    Ok(SecureReader<R>, SecureWriter<W>),
    WrongPassword,
}

/// Kontrol edilen taraf.
pub async fn handshake_host<R, W>(r: R, w: W, password: &str) -> Result<HostHandshake<R, W>>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    tokio::time::timeout(TIMEOUT, async {
        let (mut r, mut w) = exchange(r, w, password, false).await?;
        // Yanıtımızı aldıktan sonra onaylamayan (ya da kopan) her bağlantı,
        // parola denemesi sayılır; aksi halde deneme sınırı atlatılabilirdi.
        match r.recv::<String>().await {
            Ok(s) if s == "viewer" => {}
            _ => return Ok(HostHandshake::WrongPassword),
        }
        w.send(&"host").await?;
        Ok(HostHandshake::Ok(r, w))
    })
    .await
    .unwrap_or(Ok(HostHandshake::WrongPassword))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run(host_pw: &str, viewer_pw: &str) -> (bool, Result<()>) {
        let (a, b) = tokio::io::duplex(4096);
        let (ar, aw) = tokio::io::split(a);
        let (br, bw) = tokio::io::split(b);
        let host = async {
            let h = handshake_host(ar, aw, host_pw).await.unwrap();
            match h {
                HostHandshake::Ok(mut r, mut w) => {
                    let m: String = r.recv().await.unwrap();
                    w.send(&format!("{m}!")).await.unwrap();
                    true
                }
                HostHandshake::WrongPassword => false,
            }
        };
        let viewer = async {
            let (mut r, mut w) = handshake_viewer(br, bw, viewer_pw).await?;
            w.send(&"merhaba").await?;
            assert_eq!(r.recv::<String>().await?, "merhaba!");
            Ok(())
        };
        tokio::join!(host, viewer)
    }

    #[tokio::test]
    async fn right_password() {
        let (h, v) = run("gizli", "gizli").await;
        assert!(h);
        v.unwrap();
    }

    #[tokio::test]
    async fn wrong_password() {
        let (h, v) = run("gizli", "yanlis").await;
        assert!(!h);
        assert_eq!(v.unwrap_err().to_string(), "Parola yanlış");
    }

    #[tokio::test]
    async fn tampering_is_detected() {
        let mut wire = Vec::new();
        let key = [7u8; 32];
        let mut w = SecureWriter { inner: &mut wire, half: Half::new(&key) };
        w.send(&"veri").await.unwrap();
        let last = wire.len() - 1;
        let mut bad = wire.clone();
        bad[last] ^= 1;
        let mut r = SecureReader { inner: &bad[..], half: Half::new(&key) };
        assert!(r.recv::<String>().await.is_err());
        // Aynı çerçevenin tekrar oynatılması da reddedilir.
        let twice = [wire.clone(), wire].concat();
        let mut r = SecureReader { inner: &twice[..], half: Half::new(&key) };
        assert!(r.recv::<String>().await.is_ok());
        assert!(r.recv::<String>().await.is_err());
    }
}
