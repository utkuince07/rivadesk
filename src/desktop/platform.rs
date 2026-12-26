//! İşletim sistemine özgü küçük parçalar.

/// Yaşadığı sürece bilgisayarın uykuya geçmesini ve ekranın kapanmasını engeller.
pub struct KeepAwake(#[allow(dead_code)] Option<imp::Guard>);

impl KeepAwake {
    pub fn new() -> Self {
        let g = imp::Guard::new();
        if g.is_none() {
            eprintln!("uyku engellenemedi; güç ayarlarını elle değiştirin");
        }
        Self(g)
    }
}

impl Default for KeepAwake {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
mod imp {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
        fn AttachConsole(pid: u32) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(hwnd: *mut core::ffi::c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    const CONTINUOUS: u32 = 0x8000_0000;
    const SYSTEM_AND_DISPLAY: u32 = 0x3;

    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    /// Süren oturumlar.
    static ACTIVE: AtomicUsize = AtomicUsize::new(0);

    /// Ayar iş parçacığına bağlıdır; bu yüzden kendi iş parçacığında tutulur.
    pub struct Guard(#[allow(dead_code)] std::sync::mpsc::Sender<()>);
    impl Guard {
        pub fn new() -> Option<Self> {
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            let (ok_tx, ok) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                if ACTIVE.fetch_add(1, SeqCst) == 0 {
                    crate::dxgi::full_speed(true);
                }
                // GÜVENLİK: yalnızca bayrak alan Win32 çağrıları.
                let r = unsafe { SetThreadExecutionState(CONTINUOUS | SYSTEM_AND_DISPLAY) };
                let _ = ok_tx.send(r != 0);
                let _ = rx.recv();
                unsafe { SetThreadExecutionState(CONTINUOUS) };
                if ACTIVE.fetch_sub(1, SeqCst) == 1 {
                    crate::dxgi::full_speed(false);
                }
            });
            ok.recv().unwrap_or(false).then_some(Self(tx))
        }
    }

    /// Pencere uygulaması olarak derlendiğimiz için komut satırı çıktısı ancak
    /// çağıran konsola bağlanınca görünür.
    pub fn attach_console() {
        // GÜVENLİK: işaretçi almaz; başarısızlığı zararsızdır.
        unsafe { AttachConsole(u32::MAX) };
    }

    pub fn fatal(text: &str) {
        let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (t, c) = (w(text), w("Riva Desk"));
        const ERROR: u32 = 0x10;
        // GÜVENLİK: iki dizi de sıfırla biter ve çağrı boyunca yaşar.
        unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), ERROR) };
    }

    const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

    fn reg(args: &[&str]) -> bool {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("reg")
            .args(args)
            .creation_flags(NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    /// Bildirimlerde görünecek ad; kaydedilemezse Windows başka bir programın adını gösterir.
    pub fn toast_id() -> Option<&'static str> {
        const KEY: &str = r"HKCU\Software\Classes\AppUserModelId\RivaDesk";
        reg(&["add", KEY, "/v", "DisplayName", "/t", "REG_SZ", "/d", "Riva Desk", "/f"]).then_some("RivaDesk")
    }

    pub fn autostart() -> Option<bool> {
        // Programın eski adıyla açılmış başlangıç kaydını yenile.
        if reg(&["query", RUN, "/v", "UzakMasa"]) && set_autostart(true) {
            reg(&["delete", RUN, "/v", "UzakMasa", "/f"]);
        }
        let on = reg(&["query", RUN, "/v", "Riva Desk"]);
        // Kurulumdan sonra eski dosya değil, kurulu program açılsın.
        if on && crate::setup::installed() {
            set_autostart(true);
        }
        Some(on)
    }

    pub fn set_autostart(on: bool) -> bool {
        if !on {
            return reg(&["delete", RUN, "/v", "Riva Desk", "/f"]);
        }
        let Ok(exe) = std::env::current_exe() else { return false };
        let cmd = format!("\"{}\"", exe.display());
        reg(&["add", RUN, "/v", "Riva Desk", "/t", "REG_SZ", "/d", &cmd, "/f"])
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};

    pub struct Guard(Child);
    impl Guard {
        pub fn new() -> Option<Self> {
            let mut c = if cfg!(target_os = "macos") {
                let mut c = Command::new("caffeinate");
                c.args(["-d", "-i", "-w", &std::process::id().to_string()]);
                c
            } else {
                let mut c = Command::new("systemd-inhibit");
                c.args(["--what=idle:sleep", "--who=Riva Desk", "--why=Uzak oturum"]);
                // Biz beklenmedik biçimde kapanırsak engel de kalksın.
                c.args(["tail", "-f", "/dev/null", "--pid", &std::process::id().to_string()]);
                c
            };
            c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok().map(Self)
        }
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            // SIGTERM: systemd-inhibit alt sürecini de sonlandırabilsin diye önce kibarca.
            let _ = Command::new("kill").arg(self.0.id().to_string()).status();
            let _ = self.0.wait();
        }
    }

    pub fn attach_console() {}
    pub fn fatal(_: &str) {}

    fn autostart_file() -> Option<PathBuf> {
        if cfg!(target_os = "macos") {
            Some(dirs::home_dir()?.join("Library/LaunchAgents/com.rivadesk.app.plist"))
        } else {
            Some(dirs::config_dir()?.join("autostart/rivadesk.desktop"))
        }
    }

    pub fn autostart() -> Option<bool> {
        Some(autostart_file()?.exists())
    }

    pub fn set_autostart(on: bool) -> bool {
        let Some(file) = autostart_file() else { return false };
        if !on {
            return std::fs::remove_file(file).is_ok();
        }
        // AppImage her açılışta geçici bir yere bağlanır; kalıcı yolu APPIMAGE verir.
        let exe = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok());
        let Some(exe) = exe.and_then(|e| e.to_str().map(str::to_owned)) else { return false };
        let dir = file.parent().expect("dosyanın klasörü var");
        std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&file, autostart_entry(&exe))).is_ok()
    }

    fn autostart_entry(exe: &str) -> String {
        if cfg!(target_os = "macos") {
            let exe = exe.replace('&', "&amp;").replace('<', "&lt;");
            return format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>com.rivadesk.app</string>
<key>ProgramArguments</key><array><string>{exe}</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#
            );
        }
        format!("[Desktop Entry]\nType=Application\nName=Riva Desk\nIcon=rivadesk\nExec={}\n", quoted(exe))
    }

    /// Desktop Entry kuralı: önce tırnaklı dize, sonra genel kaçış; % alan kodudur.
    pub fn quoted(exe: &str) -> String {
        let mut quoted = String::from("\"");
        for c in exe.chars() {
            match c {
                '"' | '`' | '$' => quoted.extend(['\\', '\\', c]),
                '\\' => quoted.push_str(r"\\\\"),
                '%' => quoted.push_str("%%"),
                c => quoted.push(c),
            }
        }
        quoted + "\""
    }
}

pub use imp::{attach_console, autostart, fatal, set_autostart};

/// Komutlardan ilk başarılı olanda durur.
fn any(commands: &[&[&str]]) -> anyhow::Result<()> {
    for c in commands {
        let mut p = std::process::Command::new(c[0]);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut p, 0x0800_0000);
        p.args(&c[1..]).stdin(std::process::Stdio::null());
        if p.status().is_ok_and(|s| s.success()) {
            return Ok(());
        }
    }
    anyhow::bail!("işletim sistemi izin vermedi")
}

/// Uzaktan istenen kilitleme, yeniden başlatma ve kapatma.
pub fn power(p: crate::proto::Power) -> anyhow::Result<()> {
    use crate::proto::Power::*;
    if cfg!(windows) {
        match p {
            Lock => any(&[&["rundll32.exe", "user32.dll,LockWorkStation"]]),
            Restart => any(&[&["shutdown", "/r", "/t", "3"]]),
            ShutDown => any(&[&["shutdown", "/s", "/t", "3"]]),
        }
    } else if cfg!(target_os = "macos") {
        let ask = |what| format!("tell application \"System Events\" to {what}");
        match p {
            Lock => any(&[&["pmset", "displaysleepnow"]]),
            Restart => any(&[&["osascript", "-e", &ask("restart")]]),
            ShutDown => any(&[&["osascript", "-e", &ask("shut down")]]),
        }
    } else {
        match p {
            Lock => any(&[&["loginctl", "lock-session"], &["xdg-screensaver", "lock"]]),
            Restart => any(&[&["systemctl", "reboot"], &["loginctl", "reboot"]]),
            ShutDown => any(&[&["systemctl", "poweroff"], &["loginctl", "poweroff"]]),
        }
    }
}

/// Yerel ağdaki kapalı ya da uyuyan bilgisayarı uyandırma paketi (Wake-on-LAN).
pub fn wake(mac: [u8; 6]) -> std::io::Result<()> {
    let mut packet = vec![0xff; 6];
    (0..16).for_each(|_| packet.extend(mac));
    let s = std::net::UdpSocket::bind("0.0.0.0:0")?;
    s.set_broadcast(true)?;
    for port in [9, 7] {
        s.send_to(&packet, ("255.255.255.255", port))?;
    }
    Ok(())
}

/// Klasörü ya da adresi sistemin kendi programıyla açar.
pub fn open(what: &std::ffi::OsStr) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut c = std::process::Command::new(program);
    // AppImage'ın kendi ortamı başka programlara geçmesin.
    c.arg(what).env_remove("APPIMAGE").env_remove("APPDIR").stdin(std::process::Stdio::null());
    match c.spawn() {
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(e) => eprintln!("{program}: {e}"),
    }
}

/// Tek dosyalık Linux sürümü kendini uygulama menüsüne ekler ya da çıkarır. Kurulu değilse `None`.
#[cfg(target_os = "linux")]
pub fn app_menu(on: bool) -> Option<()> {
    let exe = std::env::var("APPIMAGE").ok()?;
    let data = dirs::data_dir()?;
    let entry = data.join("applications/rivadesk.desktop");
    let icon = data.join("icons/hicolor/256x256/apps/rivadesk.png");
    let r = if on {
        let text = include_str!("../../paket/linux/rivadesk.desktop");
        let text = text.replace("Exec=rivadesk\n", &format!("Exec={}\n", imp::quoted(&exe)));
        // Dosya başka klasöre taşındıysa ya da sürüm değiştiyse yenilenir.
        if std::fs::read_to_string(&entry).is_ok_and(|t| t == text) && icon.exists() {
            return Some(());
        }
        let write = |p: &std::path::Path, d: &[u8]| {
            std::fs::create_dir_all(p.parent().expect("üst klasörü var")).and_then(|_| std::fs::write(p, d))
        };
        write(&icon, include_bytes!("../../assets/icons/256.png")).and_then(|_| write(&entry, text.as_bytes()))
    } else {
        std::fs::remove_file(&entry).and_then(|_| std::fs::remove_file(&icon))
    };
    if let Err(e) = r {
        eprintln!("uygulama menüsü: {e}");
    }
    Some(())
}

/// Sistem bildirimi. Gösterilemezse sorun değildir: aynı bilgi pencerede de vardır.
pub fn notify(title: &str, text: &str) {
    let (title, text) = (title.to_string(), text.to_string());
    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        let r = {
            let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
            any(&[&["osascript", "-e", &format!("display notification \"{}\" with title \"{}\"", q(&text), q(&title))]])
        };
        #[cfg(not(target_os = "macos"))]
        let r = {
            let mut n = notify_rust::Notification::new();
            n.appname("Riva Desk").summary(&title).body(&text).icon("rivadesk");
            #[cfg(windows)]
            if let Some(id) = imp::toast_id() {
                n.app_id(id);
            }
            n.show().map(|_| ())
        };
        if let Err(e) = r {
            eprintln!("bildirim gösterilemedi: {e}");
        }
    });
}

/// Bu bilgisayarın paylaşılabilmesi için eksik olan işletim sistemi izni.
pub struct Missing {
    pub name: &'static str,
    pub why: &'static str,
    pub ask: fn(),
}

#[cfg(not(target_os = "macos"))]
pub fn missing_permissions() -> Vec<Missing> {
    vec![]
}

#[cfg(target_os = "macos")]
pub fn missing_permissions() -> Vec<Missing> {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
    }
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> u8;
    }
    fn settings(pane: &str) {
        let url = format!("x-apple.systempreferences:com.apple.preference.security?{pane}");
        let _ = std::process::Command::new("open").arg(url).status();
    }
    let mut out = vec![];
    // GÜVENLİK: parametresiz sistem sorguları.
    if !unsafe { CGPreflightScreenCaptureAccess() } {
        out.push(Missing {
            name: "Ekran Kaydı",
            why: "bağlanan kişi ekranınızı görebilsin",
            ask: || {
                unsafe { CGRequestScreenCaptureAccess() };
                settings("Privacy_ScreenCapture");
            },
        });
    }
    if unsafe { AXIsProcessTrusted() } == 0 {
        out.push(Missing {
            name: "Erişilebilirlik",
            why: "bağlanan kişi fare ve klavyeyi kullanabilsin",
            ask: || {
                // Yalnızca izin penceresini açtırmak ve programı listeye eklemek için.
                let _ = enigo::Enigo::new(&enigo::Settings::default());
                settings("Privacy_Accessibility");
            },
        });
    }
    out
}

/// Ses kitaplığı macOS 14.2 ile gelen bu işleve doğrudan bağlanır ve daha eski sürümlerde program
/// hiç açılmazdı. macOS'ta bilgisayar sesi paylaşılmadığından çağrılmaz; boş karşılığı yeter.
#[cfg(target_os = "macos")]
#[no_mangle]
#[allow(non_snake_case)]
extern "C" fn AudioHardwareDestroyProcessTap(_tap: u32) -> i32 {
    0
}

/// `crate::host` için bu bilgisayarın karşılıkları; telefondaki eşi `android::share`.
pub mod host {
    pub use super::{power, KeepAwake};
    pub use crate::capture::open as screen;
    pub use crate::clip::spawn as clipboard;
    pub use crate::config::network_identity;
    pub use crate::files::{download_dir, places};
    pub use crate::input::open as input;
    pub use crate::sound::capture as sound;
    use anyhow::Result;

    pub fn name() -> String {
        hostname::get().map(|h| h.to_string_lossy().into_owned()).unwrap_or_else(|_| "bilgisayar".into())
    }

    /// Kullanıcının kendi aktarıcısına kaydolurken gösterilen belirteç ve son kimlik.
    pub fn relay_identity() -> Result<([u8; 32], Option<u32>)> {
        let c = crate::config::Config::load()?;
        Ok((c.token, c.id))
    }

    /// İnternete çıkan ağ kartının adresi.
    pub fn mac() -> Option<[u8; 6]> {
        let m = netdev::get_default_interface().ok()?.mac_addr?.octets();
        (m != [0; 6]).then_some(m)
    }

    pub fn saved(p: &std::path::Path) -> String {
        format!("Dosya kaydedildi: {}", p.display())
    }
}
