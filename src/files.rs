//! Dosya ve klasör aktarımı: gelenlerin güvenle kaydedilmesi, gidenlerin parçalanması, klasör listeleme.
use crate::proto::{Entry, Listing, FILE_CHUNK};
use anyhow::{bail, ensure, Context, Result};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

/// Uzaktan gelen adı tek bir zararsız dosya adına indirger.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base
        .chars()
        .map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c })
        .take(120)
        .collect();
    let clean = clean.trim_matches(|c| c == '.' || c == ' ');
    let stem = clean.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    match clean {
        "" => "dosya".into(),
        c if reserved => format!("_{c}"),
        c => c.into(),
    }
}

/// Alınmakta olan dosya. Tamamlanmadan bırakılırsa geçici dosya silinir.
pub struct Incoming {
    file: File,
    tmp: PathBuf,
    dir: PathBuf,
    name: String,
    left: u64,
}

impl Incoming {
    /// `name`, `/` ile ayrılmış alt klasörler içerebilir; her parçası zararsız hâle getirilir.
    pub fn begin(dir: &Path, name: &str, size: u64) -> Result<Self> {
        let mut parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
        let name = parts.pop().unwrap_or("");
        ensure!(parts.len() < 64, "klasörler çok derin");
        let dir = &parts.iter().fold(dir.to_path_buf(), |d, p| d.join(safe_name(p)));
        std::fs::create_dir_all(dir)?;
        let name = safe_name(name);
        let tmp = dir.join(format!(".{:016x}.rivadesk-part", rand::random::<u64>()));
        let file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        Ok(Self { file, tmp, dir: dir.into(), name, left: size })
    }

    pub fn chunk(&mut self, data: &[u8]) -> Result<()> {
        let Some(left) = self.left.checked_sub(data.len() as u64) else {
            bail!("dosya bildirilen boyutu aştı");
        };
        self.left = left;
        Ok(self.file.write_all(data)?)
    }

    /// Var olan hiçbir dosyanın üzerine yazmadan son adına taşır.
    pub fn finish(mut self) -> Result<PathBuf> {
        if self.left != 0 {
            bail!("dosya eksik geldi");
        }
        self.file.flush()?;
        let (stem, ext) = match self.name.rsplit_once('.') {
            Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
            _ => (self.name.clone(), String::new()),
        };
        for n in 0..10_000 {
            let name = if n == 0 { self.name.clone() } else { format!("{stem} ({n}){ext}") };
            let dst = self.dir.join(name);
            // Adı önce ayır, sonra taşı: arada oluşan dosya ezilmez.
            match OpenOptions::new().write(true).create_new(true).open(&dst) {
                Ok(_) => {
                    std::fs::rename(&self.tmp, &dst)?;
                    return Ok(dst);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        bail!("uygun dosya adı bulunamadı")
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.tmp);
    }
}

/// Aktarımın parçaları; iki yön kendi mesajlarına çevirir.
pub enum Piece {
    Begin { name: String, size: u64 },
    Chunk(Vec<u8>),
    End,
}

/// Gönderilecek dosyalar ve karşı tarafta alacakları alt yollar. Klasörlerde simgesel bağlar izlenmez.
fn walk(root: &Path) -> Result<Vec<(PathBuf, String, u64)>> {
    let name = root.file_name().context("bütün bir sürücü gönderilemez")?.to_string_lossy().into_owned();
    let meta = std::fs::metadata(root)?;
    if !meta.is_dir() {
        ensure!(meta.is_file(), "bu tür dosya gönderilemez");
        return Ok(vec![(root.into(), name, meta.len())]);
    }
    let (mut out, mut left) = (vec![], vec![(root.to_path_buf(), name)]);
    while let Some((dir, rel)) = left.pop() {
        for e in std::fs::read_dir(&dir)?.flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let rel = format!("{rel}/{}", e.file_name().to_string_lossy());
            if kind.is_dir() {
                left.push((e.path(), rel));
            } else if kind.is_file() {
                out.push((e.path(), rel, e.metadata().map_or(0, |m| m.len())));
                ensure!(out.len() <= 200_000, "klasörde çok fazla dosya var");
            }
        }
    }
    ensure!(!out.is_empty(), "klasör boş");
    Ok(out)
}

/// Dosyayı ya da klasörü parça parça kuyruğa yazar. `progress`: dosya adı ve bütün aktarımın oranı.
/// `cancelled` doğru olursa sessizce bırakır ve `false` döner.
pub async fn send_tree<T: Send>(
    root: &Path,
    tx: &mpsc::Sender<T>,
    wrap: impl Fn(Piece) -> T + Send,
    cancelled: impl Fn() -> bool + Send,
    progress: impl Fn(&str, f32) + Send,
) -> Result<bool> {
    let from = root.to_path_buf();
    let list = tokio::task::spawn_blocking(move || walk(&from)).await??;
    let total: u64 = list.iter().map(|f| f.2).sum::<u64>().max(1);
    let mut done = 0u64;
    for (path, name, _) in list {
        let mut f = tokio::fs::File::open(&path).await.with_context(|| name.clone())?;
        let size = f.metadata().await?.len();
        progress(&name, done as f32 / total as f32);
        tx.send(wrap(Piece::Begin { name: name.clone(), size })).await.ok().context("bağlantı kapandı")?;
        let mut left = size;
        while left > 0 {
            if cancelled() {
                return Ok(false);
            }
            // Dosya bu sırada büyürse bildirilen boyutta kalınır.
            let mut buf = Vec::with_capacity(FILE_CHUNK);
            (&mut f).take(left.min(FILE_CHUNK as u64)).read_to_end(&mut buf).await?;
            ensure!(!buf.is_empty(), "{name} okunurken kısaldı");
            left -= buf.len() as u64;
            done += buf.len() as u64;
            tx.send(wrap(Piece::Chunk(buf))).await.ok().context("bağlantı kapandı")?;
            progress(&name, (done as f32 / total as f32).min(1.0));
        }
        tx.send(wrap(Piece::End)).await.ok().context("bağlantı kapandı")?;
    }
    Ok(!cancelled())
}

const MAX_ENTRIES: usize = 10_000;

/// `path` klasörünün içeriği; boşsa `places` ile verilen başlangıç yerleri.
pub fn list(path: &str, places: impl FnOnce() -> Vec<(String, PathBuf)>) -> Listing {
    let text = |p: &Path| p.to_string_lossy().into_owned();
    if path.is_empty() {
        let entries = places()
            .into_iter()
            .map(|(name, p)| Entry { name, path: text(&p), dir: true, size: 0, modified: 0 })
            .collect();
        return Listing { entries, ..Default::default() };
    }
    let dir = Path::new(path);
    let parent = Some(dir.parent().map(text).unwrap_or_default());
    let read = || -> Result<Vec<Entry>> {
        ensure!(dir.is_absolute(), "geçersiz klasör yolu");
        let mut out = vec![];
        for e in std::fs::read_dir(dir)?.flatten().take(MAX_ENTRIES) {
            // Kısayolun gösterdiği yer önemlidir; kırık olanlar atlanır.
            let Ok(m) = std::fs::metadata(e.path()) else { continue };
            let modified = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            out.push(Entry {
                name: e.file_name().to_string_lossy().into_owned(),
                path: text(&e.path()),
                dir: m.is_dir(),
                size: if m.is_dir() { 0 } else { m.len() },
                modified: modified.map_or(0, |d| d.as_secs()),
            });
        }
        out.sort_by_cached_key(|e| (e.name.starts_with('.'), !e.dir, e.name.to_lowercase()));
        Ok(out)
    };
    let (entries, error) = match read() {
        Ok(e) => (e, None),
        Err(e) => (vec![], Some(format!("Klasör açılamadı: {e:#}"))),
    };
    Listing { path: path.into(), parent, entries, error }
}

/// Yalnızca bu kullanıcının okuyabileceği dosya.
pub fn write_private(p: &std::path::Path, data: &[u8]) -> Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    // Önce geçici dosyaya yaz: yarım kalan yazma ayarları bozmasın.
    let tmp = p.with_extension("tmp");
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    std::io::Write::write_all(&mut o.open(&tmp)?, data)?;
    std::fs::rename(&tmp, p)?;
    Ok(())
}

/// Dosya yöneticisinin başlangıç yerleri: kullanıcının klasörleri ve sürücüler.
#[cfg(not(target_os = "android"))]
pub fn places() -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = [
        ("Ev klasörü", dirs::home_dir()),
        ("Masaüstü", dirs::desktop_dir()),
        ("Belgeler", dirs::document_dir()),
        ("İndirilenler", Some(download_dir())),
        ("Resimler", dirs::picture_dir()),
    ]
    .into_iter()
    .filter_map(|(n, p)| Some((n.to_string(), p.filter(|p| p.is_dir())?)))
    .collect();
    if cfg!(windows) {
        let drives = ('A'..='Z').map(|c| (format!("{c}: sürücüsü"), PathBuf::from(format!("{c}:\\"))));
        out.extend(drives.filter(|(_, p)| p.is_dir()));
    } else {
        out.push(("Bütün dosyalar".into(), "/".into()));
    }
    out
}

#[cfg(not(target_os = "android"))]
pub fn download_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(std::env::temp_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("C:\\Windows\\a.exe"), "a.exe");
        assert_eq!(safe_name(".."), "dosya");
        assert_eq!(safe_name("a:b\n.txt"), "a_b_.txt");
        assert_eq!(safe_name("nul.txt"), "_nul.txt");
        assert_eq!(safe_name("şiir ğ.txt"), "şiir ğ.txt");
    }

    #[test]
    fn folders_travel_with_their_structure() {
        let d = std::env::temp_dir().join(format!("uzm-{:x}", rand::random::<u64>()));
        let (src, dst) = (d.join("proje"), d.join("hedef"));
        std::fs::create_dir_all(src.join("alt/boş")).unwrap();
        std::fs::write(src.join("a.txt"), "bir").unwrap();
        std::fs::write(src.join("alt/büyük.bin"), vec![7; FILE_CHUNK * 2 + 5]).unwrap();
        std::fs::write(src.join("alt/sıfır"), "").unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (tx, mut rx) = mpsc::channel(1);
            let to = dst.clone();
            let take = tokio::spawn(async move {
                let mut f = None;
                while let Some(p) = rx.recv().await {
                    match p {
                        Piece::Begin { name, size } => f = Some(Incoming::begin(&to, &name, size).unwrap()),
                        Piece::Chunk(c) => f.as_mut().unwrap().chunk(&c).unwrap(),
                        Piece::End => drop(f.take().unwrap().finish().unwrap()),
                    }
                }
            });
            assert!(send_tree(&src, &tx, |p| p, || false, |_, _| {}).await.unwrap());
            drop(tx);
            take.await.unwrap();
        });
        assert_eq!(std::fs::read(dst.join("proje/a.txt")).unwrap(), b"bir");
        assert_eq!(std::fs::read(dst.join("proje/alt/büyük.bin")).unwrap().len(), FILE_CHUNK * 2 + 5);
        assert!(dst.join("proje/alt/sıfır").exists());
        // Alt yol, hedef klasörün dışına çıkamaz.
        let mut f = Incoming::begin(&dst, "../../x/../kaçak", 0).unwrap();
        f.chunk(&[]).unwrap();
        assert!(f.finish().unwrap().starts_with(&dst));

        let l = list(&src.to_string_lossy(), Vec::new);
        assert_eq!(l.entries.iter().map(|e| (e.name.as_str(), e.dir)).collect::<Vec<_>>(), [("alt", true), ("a.txt", false)]);
        assert_eq!(l.parent.as_deref(), d.to_str());
        assert!(list("../..", Vec::new).error.is_some());
        assert!(list("", || vec![("Ev".into(), d.clone())]).parent.is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn never_overwrites_and_cleans_up() {
        let d = std::env::temp_dir().join(format!("uzm-{:x}", rand::random::<u64>()));
        for expect in ["a.txt", "a (1).txt"] {
            let mut f = Incoming::begin(&d, "a.txt", 3).unwrap();
            f.chunk(b"abc").unwrap();
            assert_eq!(f.finish().unwrap(), d.join(expect));
        }
        let mut f = Incoming::begin(&d, "b.txt", 2).unwrap();
        assert!(f.chunk(b"abc").is_err());
        assert!(f.finish().is_err());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
