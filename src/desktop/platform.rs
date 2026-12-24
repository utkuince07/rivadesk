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

    /// Ayar iş parçacığına bağlıdır; bu yüzden kendi iş parçacığında tutulur.
    pub struct Guard(#[allow(dead_code)] std::sync::mpsc::Sender<()>);
    impl Guard {
        pub fn new() -> Option<Self> {
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            let (ok_tx, ok) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                // GÜVENLİK: yalnızca bayrak alan Win32 çağrıları.
                let r = unsafe { SetThreadExecutionState(CONTINUOUS | SYSTEM_AND_DISPLAY) };
                let _ = ok_tx.send(r != 0);
                let _ = rx.recv();
                unsafe { SetThreadExecutionState(CONTINUOUS) };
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

    pub fn autostart() -> Option<bool> {
        // Programın eski adıyla açılmış başlangıç kaydını yenile.
        if reg(&["query", RUN, "/v", "UzakMasa"]) && set_autostart(true) {
            reg(&["delete", RUN, "/v", "UzakMasa", "/f"]);
        }
        Some(reg(&["query", RUN, "/v", "Riva Desk"]))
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
        // Desktop Entry kuralı: önce tırnaklı dize, sonra genel kaçış; % alan kodudur.
        let mut quoted = String::new();
        for c in exe.chars() {
            match c {
                '"' | '`' | '$' => quoted.extend(['\\', '\\', c]),
                '\\' => quoted.push_str(r"\\\\"),
                '%' => quoted.push_str("%%"),
                c => quoted.push(c),
            }
        }
        format!("[Desktop Entry]\nType=Application\nName=Riva Desk\nIcon=rivadesk\nExec=\"{quoted}\"\n")
    }
}

pub use imp::{attach_console, autostart, fatal, set_autostart};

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
