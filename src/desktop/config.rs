//! Kalıcı ayarlar.
use crate::host::Perms;
use crate::proto::Quality;
use anyhow::{Context, Result};
use rand::{Rng, RngCore};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    /// Kullanıcının kendi aktarıcısı; boşsa Riva Desk ağı (`p2p`).
    pub relay: String,
    /// Yerel ağdan doğrudan bağlantı kabul et.
    pub direct: bool,
    /// Kendi aktarıcısındaki kimlik; Riva Desk ağındaki `ag-kimligi.json` içindedir.
    pub id: Option<u32>,
    /// Kimliğin sahipliğini aktarıcıya kanıtlayan gizli değer.
    pub token: [u8; 32],
    /// Boş değilse rastgele parola yerine kullanılır.
    pub fixed_password: String,
    /// Yalnızca sabit parola varken geçerli.
    pub auto_accept: bool,
    pub history: Vec<Recent>,
    pub light: bool,
    /// Vurgu rengi; bkz. `gui::theme::ACCENTS`.
    pub accent: usize,
    /// Arayüz büyütmesi (1.0 = %100).
    pub scale: f32,
    /// Bağlanılan bilgisayarların son görüntüsünü bu bilgisayarda sakla.
    pub previews: bool,
    /// Program açıkken bilgisayarı uyanık tut (oturum sırasında her zaman tutulur).
    pub keep_awake: bool,
    pub perms: Perms,
    /// Son seçilen görüntü kalitesi ve çözünürlük sınırı; yeni oturumlar bununla açılır.
    pub quality: Quality,
    pub limit: u16,
    /// Yeni sürüm çıkınca haber ver.
    pub updates: bool,
    /// Bildirimi gösterilmiş son sürüm.
    pub seen_update: String,
    /// Linux'ta uygulama menüsünde görün.
    pub menu: bool,
    /// Pencere kapatılınca arka planda çalışmayı sürdür.
    pub tray: bool,
    /// Wayland'da daha önce verilen ekran paylaşım izni.
    pub portal_token: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Recent {
    pub address: String,
    /// Karşı bilgisayarın bildirdiği ad; hiç bağlanılmadıysa boş.
    pub name: String,
    /// Kullanıcının verdiği ad; boşsa `name` gösterilir.
    pub alias: String,
    pub os: String,
    /// Unix saniyesi.
    pub last: u64,
    pub pinned: bool,
    /// Uzaktan uyandırmak için ağ kartının adresi.
    pub mac: Option<[u8; 6]>,
}

impl Default for Config {
    fn default() -> Self {
        let mut token = [0; 32];
        rand::thread_rng().fill_bytes(&mut token);
        Self {
            relay: String::new(),
            direct: true,
            id: None,
            token,
            fixed_password: String::new(),
            auto_accept: false,
            history: vec![],
            light: false,
            accent: 0,
            scale: 1.0,
            previews: true,
            keep_awake: false,
            perms: Perms::ALL,
            quality: Quality::Balanced,
            limit: 0,
            updates: true,
            seen_update: String::new(),
            menu: true,
            tray: true,
            portal_token: None,
        }
    }
}

pub const MIN_FIXED_PASSWORD: usize = 10;

pub fn forget_preview(address: &str) {
    if let Ok(p) = preview_path(address) {
        let _ = std::fs::remove_file(p);
    }
}

/// Önizleme görüntüsünün yolu. Adres dosya adına özet olarak yazılır.
pub fn preview_path(address: &str) -> Result<PathBuf> {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(address.as_bytes());
    let name: String = hash[..12].iter().map(|b| format!("{b:02x}")).collect();
    let dir = path()?.parent().context("ayar klasörü yok")?.join("onizleme");
    Ok(dir.join(name + ".png"))
}

fn path() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("RIVADESK_CONFIG") {
        return Ok(p.into());
    }
    Ok(dirs::config_dir().context("ayar klasörü bulunamadı")?.join("rivadesk").join("config.json"))
}

/// Programın adı UzakMasa iken kaydedilen ayarları (kimlik, geçmiş, önizlemeler) kopyalar.
fn adopt_old(new: &std::path::Path, old: &std::path::Path) -> std::io::Result<()> {
    if new.exists() || !old.join("config.json").exists() {
        return Ok(());
    }
    let dir = new.parent().unwrap_or(new);
    std::fs::create_dir_all(dir.join("onizleme"))?;
    #[cfg(unix)]
    std::fs::set_permissions(dir.join("onizleme"), std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    for f in std::fs::read_dir(old.join("onizleme")).into_iter().flatten().flatten() {
        std::fs::copy(f.path(), dir.join("onizleme").join(f.file_name()))?;
    }
    // Ayar dosyası en son: yarıda kalırsa sonraki açılışta yeniden denenir.
    std::fs::copy(old.join("config.json"), new).map(|_| ())
}

/// Çalışan kopyanın notu (`gui::single`).
pub fn instance_path() -> Result<PathBuf> {
    Ok(path()?.with_file_name("calisan"))
}

impl Config {
    pub fn load() -> Result<Self> {
        let p = path()?;
        if std::env::var_os("RIVADESK_CONFIG").is_none() {
            if let Some(d) = dirs::config_dir() {
                if let Err(e) = adopt_old(&p, &d.join("uzakmasa")) {
                    eprintln!("eski ayarlar taşınamadı: {e}");
                }
            }
        }
        match std::fs::read(&p) {
            Ok(b) => {
                let mut c: Self = serde_json::from_slice(&b)
                    .with_context(|| format!("ayar dosyası bozuk: {}", p.display()))?;
                c.merge_spaced_ids();
                Ok(c)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let c = Self::default();
                c.save()?;
                Ok(c)
            }
            Err(e) => Err(e).with_context(|| format!("okunamadı: {}", p.display())),
        }
    }

    /// 0.2 sürümü "123 456 789" ile "123456789" adreslerini ayrı kaydediyordu.
    fn merge_spaced_ids(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.history.retain_mut(|r| {
            if let Ok(crate::proto::Target::Id(id)) = crate::proto::parse_target(&r.address) {
                r.address = id.to_string();
            }
            seen.insert(r.address.clone())
        });
    }

    pub fn save(&self) -> Result<()> {
        write_private(&path()?, &serde_json::to_vec_pretty(self)?)
    }

    pub fn remember(&mut self, address: &str, name: &str, os: &str) {
        let old = self.history.iter().position(|r| r.address == address);
        let mut r = old.map(|i| self.history.remove(i)).unwrap_or_default();
        r.address = address.into();
        r.name = name.into();
        r.os = os.into();
        r.last = now();
        self.history.insert(0, r);
        // Sabitlenenler her zaman kalır.
        let mut n = 0;
        self.history.retain(|r| {
            n += !r.pinned as usize;
            let keep = r.pinned || n <= 24;
            if !keep {
                forget_preview(&r.address);
            }
            keep
        });
    }
}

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

/// Riva Desk ağındaki kimlik. İlk çağrıda alınır; sonra kimlik hizmetine gerek kalmaz.
/// Ayarlardan ayrı dosyadadır ki ayar yazan arayüzle çakışmasın.
pub async fn network_identity() -> Result<crate::p2p::Identity> {
    let p = path()?.with_file_name("ag-kimligi.json");
    if let Some(me) = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        return Ok(me);
    }
    // Belirteç özel aktarıcıya gönderilenle aynı olmamalı: o sunucu kimliği ele geçirebilirdi.
    let me = crate::p2p::register(&rand::random()).await?;
    write_private(&p, &serde_json::to_vec_pretty(&me)?)?;
    Ok(me)
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Karıştırılabilecek karakterler (0/o, 1/l/i) olmadan 8 karakterlik parola.
pub fn random_password() -> String {
    const ABC: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut rng = rand::thread_rng();
    (0..8).map(|_| ABC[rng.gen_range(0..ABC.len())] as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_of_the_old_name_are_adopted_once() {
        let d = std::env::temp_dir().join(format!("riva-{:x}", rand::random::<u64>()));
        let (old, new) = (d.join("uzakmasa"), d.join("rivadesk/config.json"));
        std::fs::create_dir_all(old.join("onizleme")).unwrap();
        std::fs::write(old.join("onizleme/a.png"), "x").unwrap();
        std::fs::write(old.join("config.json"), "1").unwrap();
        adopt_old(&new, &old).unwrap();
        std::fs::write(old.join("config.json"), "2").unwrap();
        adopt_old(&new, &old).unwrap();
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "1");
        assert!(d.join("rivadesk/onizleme/a.png").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn old_config_loads_and_spaced_ids_merge() {
        let json = r#"{"relay":"x","history":[
            {"address":"104 927 053","name":"yeni","os":"linux","last":2,"pinned":false},
            {"address":"104927053","name":"eski","os":"linux","last":1,"pinned":false}]}"#;
        let mut c: Config = serde_json::from_str(json).unwrap();
        assert!(c.previews && c.scale == 1.0);
        let old = r#"{"perms":{"input":false,"clipboard":true,"files":true}}"#;
        let p = serde_json::from_str::<Config>(old).unwrap().perms;
        assert!(p.files && !p.browse && !p.power, "eski ayardan yeni izin açılmamalı");
        c.merge_spaced_ids();
        assert_eq!(c.history.len(), 1);
        assert_eq!((c.history[0].address.as_str(), c.history[0].name.as_str()), ("104927053", "yeni"));
    }
}
