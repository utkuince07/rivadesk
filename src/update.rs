//! Uygulama içi güncelleme. Yeni sürüm yalnızca haber verilir; kullanıcı istemeden hiçbir şey inmez.
//! Liste ve dosyalar siteden, ulaşılamazsa GitHub'daki kopyasından alınır; dosya SHA-256 özetiyle doğrulanır.
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

const SOURCES: [&str; 2] =
    ["https://rivadesk.vercel.app/", "https://raw.githubusercontent.com/utkuince07/rivadesk/main/yayin/"];
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_LIST: usize = 256 * 1024;
const MAX_FILE: u64 = 300 << 20;

pub const PLATFORM: &str = if cfg!(target_os = "android") {
    "android"
} else if cfg!(windows) {
    "windows"
} else if cfg!(target_os = "macos") {
    "macos"
} else {
    "linux"
};

/// Sitedeki `surum.json`; `site/hazirla.py` yazar.
#[derive(Deserialize)]
struct Manifest {
    dosyalar: HashMap<String, Package>,
    /// En yenisi başta.
    surumler: Vec<Release>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Package {
    /// Kaynağa göre yol.
    pub yol: String,
    pub boyut: u64,
    pub sha256: String,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Release {
    pub surum: String,
    pub tarih: String,
    pub notlar: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Update {
    pub version: String,
    pub package: Package,
    /// Kurulu sürümden sonra çıkanlar, en yenisi başta.
    pub releases: Vec<Release>,
}

fn sources() -> Vec<String> {
    // Yalnızca denemeler için.
    match std::env::var("RIVADESK_UPDATE") {
        Ok(s) => s.split(',').map(str::to_owned).collect(),
        Err(_) => SOURCES.map(str::to_owned).to_vec(),
    }
}

fn parse(v: &str) -> Option<[u32; 3]> {
    let mut p = v.split('.').map(|n| n.parse().ok().filter(|_| n.bytes().all(|b| b.is_ascii_digit())));
    let out = [p.next()??, p.next()??, p.next()??];
    p.next().is_none().then_some(out)
}

pub fn newer(a: &str, than: &str) -> bool {
    matches!((parse(a), parse(than)), (Some(a), Some(b)) if a > b)
}

fn pick(list: &[u8], current: &str, platform: &str) -> Result<Option<Update>> {
    let mut m: Manifest = serde_json::from_slice(list).context("sürüm bilgisi okunamadı")?;
    m.surumler.retain(|r| newer(&r.surum, current));
    m.surumler.sort_by_key(|r| std::cmp::Reverse(parse(&r.surum)));
    let (Some(first), Some(package)) = (m.surumler.first(), m.dosyalar.remove(platform)) else { return Ok(None) };
    let safe = |c: char| c.is_ascii_alphanumeric() || "/-_.".contains(c);
    ensure!(
        package.yol.starts_with("indir/") && package.yol.chars().all(safe) && !package.yol.contains("..")
            && package.boyut <= MAX_FILE && package.sha256.len() == 64,
        "sürüm bilgisi geçersiz"
    );
    Ok(Some(Update { version: first.surum.clone(), package, releases: m.surumler }))
}

/// Daha yeni bir sürüm varsa bilgisini verir.
pub async fn check() -> Result<Option<Update>> {
    let http = crate::p2p::web()?.timeout(Duration::from_secs(15)).build()?;
    let mut last = None;
    for s in sources() {
        let get = async {
            let mut r = http.get(format!("{s}surum.json")).send().await?.error_for_status()?;
            let mut body = vec![];
            while let Some(c) = r.chunk().await? {
                body.extend_from_slice(&c);
                ensure!(body.len() <= MAX_LIST, "sürüm bilgisi çok büyük");
            }
            pick(&body, CURRENT, PLATFORM)
        };
        match get.await {
            Ok(u) => return Ok(u),
            Err(e) => {
                eprintln!("güncelleme denetimi: {s}: {e:#}");
                last = Some(e);
            }
        }
    }
    if let Some(e) = last {
        eprintln!("güncelleme: {e:#}");
    }
    bail!("Güncelleme sunucusuna ulaşılamadı, internet bağlantınızı kontrol edin")
}

/// Paketi `to` dosyasına indirir ve doğrular. `progress`: 0–1.
pub async fn download(p: &Package, to: &Path, progress: impl Fn(f32)) -> Result<()> {
    let http = crate::p2p::web()?.connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30)).build()?;
    let mut last = None;
    for s in sources() {
        let get = async {
            let mut r = http.get(format!("{s}{}", p.yol)).send().await?.error_for_status()?;
            let mut f = std::fs::File::create(to).context("indirme klasörüne yazılamıyor")?;
            let (mut hash, mut done) = (Sha256::new(), 0u64);
            while let Some(c) = r.chunk().await? {
                done += c.len() as u64;
                ensure!(done <= p.boyut, "indirilen dosya beklenenden büyük");
                hash.update(&c);
                f.write_all(&c)?;
                progress(done as f32 / p.boyut as f32);
            }
            f.sync_all()?;
            let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
            ensure!(got.eq_ignore_ascii_case(&p.sha256), "indirilen dosya doğrulanamadı");
            Ok(())
        };
        match get.await {
            Ok(()) => return Ok(()),
            Err(e) => {
                eprintln!("güncelleme indirme: {s}: {e:#}");
                last = Some(e);
            }
        }
    }
    let _ = std::fs::remove_file(to);
    Err(last.context("indirme kaynağı yok")?.context("Güncelleme indirilemedi"))
}

#[cfg(not(target_os = "android"))]
mod install {
    use super::*;
    use std::path::PathBuf;

    /// Çalışan programın diskteki yeri: Linux'ta AppImage dosyası, Mac'te `.app` klasörü.
    fn target() -> Result<PathBuf> {
        let exe = std::env::current_exe()?;
        if cfg!(target_os = "macos") {
            let app = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"));
            return app.map(Into::into).context("Program Riva Desk.app içinden çalışmıyor");
        }
        if cfg!(target_os = "linux") {
            let file = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_file());
            return file.context("Bu kurulum kendini güncelleyemez. Siteden yeni dosyayı indirin");
        }
        Ok(exe)
    }

    fn beside(p: &Path, end: &str) -> PathBuf {
        let mut n = p.file_name().unwrap_or_default().to_os_string();
        n.push(end);
        p.with_file_name(n)
    }

    /// Önceki güncellemeden kalanları siler (Windows çalışan programın dosyasını sildirmez).
    pub fn clean() {
        if let Ok(t) = target() {
            for end in [".eski", ".yeni", ".indi"] {
                let p = beside(&t, end);
                let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
            }
        }
    }

    /// Bu kurulum kendini güncelleyebilir mi; değilse nedeni.
    pub fn possible() -> Result<()> {
        #[cfg(windows)]
        if crate::setup::installed() {
            return Ok(());
        }
        let t = target()?;
        let probe = beside(&t, ".yeni");
        std::fs::File::create(&probe)
            .context("Programın bulunduğu klasöre yazılamıyor. Dosyayı kendi klasörlerinizden birine taşıyın")?;
        Ok(std::fs::remove_file(probe)?)
    }

    /// Zip içindeki tek programı çıkarır.
    pub(super) fn unzip_exe(zip: &Path, to: &Path) -> Result<()> {
        let mut z = zip::ZipArchive::new(std::fs::File::open(zip)?)?;
        let name = z.file_names().flatten().find(|n| n.ends_with(".exe")).context("pakette program yok")?.into_owned();
        let mut f = z.by_name(&name)?;
        ensure!(f.size() <= MAX_FILE, "program çok büyük");
        std::io::copy(&mut f, &mut std::fs::File::create(to)?)?;
        Ok(())
    }

    /// `new`, `old`un yerine geçer; olmazsa eskisi yerinde kalır.
    pub(super) fn swap(new: &Path, old: &Path) -> Result<()> {
        let keep = beside(old, ".eski");
        std::fs::rename(old, &keep).context("eski sürüm yerinden alınamadı")?;
        if let Err(e) = std::fs::rename(new, old) {
            std::fs::rename(&keep, old).context("eski sürüm geri konamadı")?;
            return Err(e).context("yeni sürüm yerine konamadı");
        }
        Ok(())
    }

    /// İndirir, doğrular, programın yerine koyar ve yeni sürümü açar. Başarılıysa çağıran kapanmalıdır.
    pub async fn install(u: &Update, progress: impl Fn(f32)) -> Result<()> {
        possible()?;
        #[cfg(windows)]
        if crate::setup::installed() {
            return install_as_admin(u, progress).await;
        }
        let target = target()?;
        let (got, new) = (beside(&target, ".indi"), beside(&target, ".yeni"));
        download(&u.package, &got, progress).await?;
        let done = || -> Result<()> {
            if cfg!(windows) {
                unzip_exe(&got, &new)?;
                ensure!(std::fs::read(&new)?.starts_with(b"MZ"), "indirilen dosya program değil");
                swap(&new, &target)?;
            } else if cfg!(target_os = "macos") {
                let _ = std::fs::remove_dir_all(&new);
                let ok = std::process::Command::new("ditto").args(["-xk"]).arg(&got).arg(&new).status()?.success();
                ensure!(ok, "paket açılamadı");
                let app = std::fs::read_dir(&new)?.flatten().map(|e| e.path());
                let app = app.into_iter().find(|p| p.extension().is_some_and(|e| e == "app")).context("pakette program yok")?;
                swap(&app, &target)?;
            } else {
                #[cfg(unix)]
                std::fs::set_permissions(&got, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
                ensure!(std::fs::read(&got)?.starts_with(b"\x7fELF"), "indirilen dosya program değil");
                // Aynı klasörde yeniden adlandırma tek adımdır; çalışan kopya etkilenmez.
                std::fs::rename(&got, &target)?;
            }
            Ok(())
        };
        let r = done();
        let _ = std::fs::remove_file(&got);
        r?;
        launch(&target)
    }

    /// Kurulu programın klasörüne yalnızca yönetici yazabilir: yeni sürüm kendi kurulumunu onay alarak yapar.
    #[cfg(windows)]
    async fn install_as_admin(u: &Update, progress: impl Fn(f32)) -> Result<()> {
        let dir = std::env::temp_dir().join(format!("rivadesk-guncelleme-{:x}", rand::random::<u64>()));
        std::fs::create_dir(&dir)?;
        let work = async {
            let (got, new) = (dir.join("paket.zip"), dir.join("RivaDesk.exe"));
            download(&u.package, &got, progress).await?;
            unzip_exe(&got, &new)?;
            ensure!(std::fs::read(&new)?.starts_with(b"MZ"), "indirilen dosya program değil");
            tokio::task::spawn_blocking(move || crate::setup::ask_install(&new)).await?
        };
        let r = work.await;
        let _ = std::fs::remove_dir_all(&dir);
        r?;
        launch(&crate::setup::exe()?)
    }

    /// Yeni sürüm bunu görünce "güncellendi" der ve eskisinin kapanmasını bekler.
    pub const FROM: &str = "RIVADESK_ESKI_SURUM";

    pub fn launch(target: &Path) -> Result<()> {
        let mut c = if cfg!(target_os = "macos") {
            let mut c = std::process::Command::new("open");
            c.arg("-n").arg("--env").arg(format!("{FROM}={CURRENT}")).arg(target);
            c
        } else {
            std::process::Command::new(target)
        };
        c.env(FROM, CURRENT).env_remove("APPIMAGE").env_remove("APPDIR");
        c.stdin(std::process::Stdio::null());
        c.spawn().context("Yeni sürüm kuruldu ama açılamadı; programı kendiniz yeniden açın")?;
        Ok(())
    }
}
#[cfg(not(target_os = "android"))]
pub use install::{clean, install, launch, possible, FROM};

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn manifest(sha: &str, size: usize) -> String {
        format!(
            r#"{{"dosyalar":{{"linux":{{"yol":"indir/a","boyut":{size},"sha256":"{sha}"}}}},
            "surumler":[{{"surum":"9.0.0","tarih":"x","notlar":["a"]}},{{"surum":"10.0.0","tarih":"x","notlar":[]}},
                        {{"surum":"0.1.0","tarih":"x","notlar":[]}},{{"surum":"11.0.0-beta","tarih":"x","notlar":[]}}]}}"#
        )
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("0.10.0", "0.9.9") && newer("1.0.0", "0.99.99"));
        for (a, b) in [("0.7.0", "0.7.0"), ("0.6.9", "0.7.0"), ("v1.0.0", "0.7.0"), ("1.0", "0.7.0"), ("1.0.0.0", "0.7.0"), ("+1.0.0", "0.7.0")] {
            assert!(!newer(a, b), "{a} {b}");
        }
        let u = pick(manifest(&"0".repeat(64), 5).as_bytes(), "0.7.0", "linux").unwrap().unwrap();
        assert_eq!(u.version, "10.0.0");
        assert_eq!(u.releases.len(), 2);
        assert!(pick(manifest(&"0".repeat(64), 5).as_bytes(), "10.0.0", "linux").unwrap().is_none());
        assert!(pick(manifest(&"0".repeat(64), 5).as_bytes(), "0.7.0", "amiga").unwrap().is_none());
        let bad = manifest(&"0".repeat(64), 5).replace("indir/a", "indir/../../a");
        assert!(pick(bad.as_bytes(), "0.7.0", "linux").is_err());
    }

    /// İlk kaynak bozuk dosya verir, ikincisi doğrusunu.
    #[tokio::test]
    async fn corrupt_download_falls_back_then_fails() {
        let serve = |body: &'static [u8]| async move {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", l.local_addr().unwrap());
            tokio::spawn(async move {
                while let Ok((mut s, _)) = l.accept().await {
                    let mut b = [0; 2000];
                    let _ = s.read(&mut b).await;
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = s.write_all(&[head.as_bytes(), body].concat()).await;
                }
            });
            url
        };
        let (bad, good) = (serve(b"bozuk").await, serve(b"dogru").await);
        let sha: String = Sha256::digest(b"dogru").iter().map(|b| format!("{b:02x}")).collect();
        let p = Package { yol: "indir/a".into(), boyut: 5, sha256: sha };
        let to = std::env::temp_dir().join(format!("riva-gun-{:x}", rand::random::<u64>()));
        std::env::set_var("RIVADESK_UPDATE", format!("{bad},{good}"));
        download(&p, &to, |_| {}).await.unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"dogru");
        std::env::set_var("RIVADESK_UPDATE", bad);
        assert!(download(&p, &to, |_| {}).await.is_err());
        assert!(!to.exists(), "doğrulanmayan dosya kalmamalı");
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn swap_keeps_a_working_program() {
        let d = std::env::temp_dir().join(format!("riva-gun-{:x}", rand::random::<u64>()));
        std::fs::create_dir_all(&d).unwrap();
        let (new, old) = (d.join("p.yeni"), d.join("p"));
        std::fs::write(&old, "eski").unwrap();
        assert!(super::install::swap(&new, &old).is_err());
        assert_eq!(std::fs::read(&old).unwrap(), b"eski");
        let mut z = zip::ZipWriter::new(std::fs::File::create(d.join("z")).unwrap());
        z.start_file("Riva Desk.exe", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"MZyeni").unwrap();
        z.finish().unwrap();
        super::install::unzip_exe(&d.join("z"), &new).unwrap();
        super::install::swap(&new, &old).unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), b"MZyeni");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
