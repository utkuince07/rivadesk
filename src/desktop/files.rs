//! Gelen dosyaların güvenli biçimde kaydedilmesi.
use anyhow::{bail, Result};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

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
    pub fn begin(dir: &Path, name: &str, size: u64) -> Result<Self> {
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
