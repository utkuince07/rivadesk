//! Windows kurulumu: programı Program Files'a koyar, `service` hizmetini, Başlat menüsü kısayolunu ve
//! "Uygulamalar" listesindeki kaldırma kaydını ekler. Program kurulmadan da tek dosya olarak çalışır.
use crate::service::{image, same_file, wide, NAME};
use anyhow::{bail, ensure, Context, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::{w, Interface, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const RECORD: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RivaDesk");

fn folder(id: &GUID) -> Result<PathBuf> {
    // GÜVENLİK: dönen yazı sıfırla biter ve kopyalandıktan sonra bırakılır.
    unsafe {
        let p = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None)?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0.cast()));
        Ok(s?.into())
    }
}

/// Kurulu programın yeri (kurulu olmasa da).
pub fn exe() -> Result<PathBuf> {
    Ok(folder(&FOLDERID_ProgramFiles)?.join("Riva Desk").join("RivaDesk.exe"))
}

fn shortcut() -> Result<PathBuf> {
    Ok(folder(&FOLDERID_CommonPrograms)?.join("Riva Desk.lnk"))
}

/// Bu süreç kurulu program mı?
pub fn installed() -> bool {
    static YES: OnceLock<bool> = OnceLock::new();
    *YES.get_or_init(|| exe().is_ok_and(|e| std::env::current_exe().is_ok_and(|me| same_file(&me, &e))))
}

/// Kurulu sürüm; kurulu değilse `None`.
pub fn version() -> Option<String> {
    exe().ok().filter(|e| e.is_file())?;
    let (mut buf, mut size) = ([0u16; 64], 128);
    // GÜVENLİK: `size` arabelleğin bayt boyutudur.
    let r = unsafe {
        let to = Some(buf.as_mut_ptr().cast());
        RegGetValueW(HKEY_LOCAL_MACHINE, RECORD, w!("DisplayVersion"), RRF_RT_REG_SZ, None, to, Some(&mut size))
    };
    (r == ERROR_SUCCESS).then(|| buf.iter().map_while(|c| char::from_u32(*c as u32).filter(|c| *c != '\0')).collect())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    None,
    /// Kurulu sürüm bu programdan eski.
    Older(String),
    Stopped,
    Running,
}

pub fn status() -> Status {
    match version() {
        None => Status::None,
        Some(v) if crate::update::newer(VERSION, &v) => Status::Older(v),
        Some(_) => match Service::open(SERVICE_QUERY_STATUS).and_then(|s| s.state()) {
            Ok(SERVICE_RUNNING) => Status::Running,
            _ => Status::Stopped,
        },
    }
}

/// Tek dosya olarak açılan program yerini, en az onun kadar yeni olan kurulu programa bırakır.
pub fn hand_over() -> bool {
    const ONCE: &str = "RIVADESK_KURULU";
    if installed() || std::env::var_os(ONCE).is_some() || version().is_none_or(|v| crate::update::newer(VERSION, &v)) {
        return false;
    }
    exe().is_ok_and(|e| std::process::Command::new(e).env(ONCE, "1").spawn().is_ok())
}

// ---------------------------------------------------------------- hizmet kaydı

struct Service {
    manager: SC_HANDLE,
    service: SC_HANDLE,
}

impl Drop for Service {
    fn drop(&mut self) {
        // GÜVENLİK: tanıtıcılar bu yapının.
        unsafe {
            if !self.service.is_invalid() {
                let _ = CloseServiceHandle(self.service);
            }
            let _ = CloseServiceHandle(self.manager);
        }
    }
}

impl Service {
    fn manager(access: u32) -> Result<Self> {
        // GÜVENLİK: sonuç sahiplenilir.
        let manager = unsafe { OpenSCManagerW(None, None, access) }.context("hizmet yöneticisi açılamadı")?;
        Ok(Self { manager, service: SC_HANDLE::default() })
    }

    fn open(access: u32) -> Result<Self> {
        let mut s = Self::manager(SC_MANAGER_CONNECT)?;
        s.service = unsafe { OpenServiceW(s.manager, NAME, access) }?;
        Ok(s)
    }

    fn state(&self) -> Result<SERVICE_STATUS_CURRENT_STATE> {
        let mut s = SERVICE_STATUS::default();
        unsafe { QueryServiceStatus(self.service, &mut s)? };
        Ok(s.dwCurrentState)
    }

    fn wait(&self, want: SERVICE_STATUS_CURRENT_STATE) -> Result<()> {
        let start = Instant::now();
        while self.state()? != want {
            ensure!(start.elapsed() < Duration::from_secs(15), "hizmet yanıt vermiyor");
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        if self.state()? != SERVICE_STOPPED {
            let mut s = SERVICE_STATUS::default();
            // Zaten duruyorsa hata verir; önemli olan sonunda durmuş olması.
            let _ = unsafe { ControlService(self.service, SERVICE_CONTROL_STOP, &mut s) };
        }
        self.wait(SERVICE_STOPPED)
    }

    /// Kaydeder ya da var olan kaydı yeniler, sonra başlatır.
    fn install(exe: &Path) -> Result<()> {
        let line = wide(format!("\"{}\" service", exe.display()));
        let (line, title) = (PCWSTR(line.as_ptr()), w!("Riva Desk"));
        let mut s = Self::manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
        // GÜVENLİK: bütün yazılar sıfırla biter ve çağrılar boyunca yaşar.
        unsafe {
            let (kind, start, err) = (SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL);
            s.service = match OpenServiceW(s.manager, NAME, SERVICE_ALL_ACCESS) {
                Ok(h) => {
                    ChangeServiceConfigW(h, kind, start, err, line, None, None, None, None, None, title)?;
                    h
                }
                Err(_) => CreateServiceW(
                    s.manager, NAME, title, SERVICE_ALL_ACCESS, kind, start, err, line, None, None, None, None, None,
                )
                .context("hizmet kaydedilemedi")?,
            };
            let mut text = wide("Uzak bağlantı sırasında yönetici onayı pencerelerini ve kilit ekranını gösterir.");
            let about = SERVICE_DESCRIPTIONW { lpDescription: PWSTR(text.as_mut_ptr()) };
            let _ = ChangeServiceConfig2W(s.service, SERVICE_CONFIG_DESCRIPTION, Some((&raw const about).cast()));
            let mut again = [SC_ACTION { Type: SC_ACTION_RESTART, Delay: 5000 }; 3];
            let fail = SERVICE_FAILURE_ACTIONSW {
                dwResetPeriod: 3600,
                cActions: again.len() as u32,
                lpsaActions: again.as_mut_ptr(),
                ..Default::default()
            };
            let _ = ChangeServiceConfig2W(s.service, SERVICE_CONFIG_FAILURE_ACTIONS, Some((&raw const fail).cast()));
            if s.state()? != SERVICE_RUNNING {
                StartServiceW(s.service, None).context("hizmet başlatılamadı")?;
            }
        }
        s.wait(SERVICE_RUNNING)
    }
}

// ---------------------------------------------------------------- yönetici yetkisi

fn elevated() -> bool {
    // GÜVENLİK: çıktı yapısının boyutu verilir; tanıtıcı kapatılır.
    unsafe {
        let mut t = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() {
            return false;
        }
        let (mut e, mut n) = (TOKEN_ELEVATION::default(), 0);
        let ok = GetTokenInformation(t, TokenElevation, Some((&raw mut e).cast()), size_of_val(&e) as u32, &mut n);
        let _ = CloseHandle(t);
        ok.is_ok() && e.TokenIsElevated != 0
    }
}

/// Programı yönetici onayıyla çalıştırır ve bitmesini bekler.
fn elevate(exe: &Path, args: &str) -> Result<()> {
    let (file, args) = (wide(exe), wide(args));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // GÜVENLİK: yazılar çağrı boyunca yaşar; süreç tanıtıcısı kapatılır.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        if let Err(e) = ShellExecuteExW(&mut i) {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                bail!("Yönetici onayı verilmedi");
            }
            return Err(e).context("Yönetici onayı istenemedi");
        }
        ensure!(!i.hProcess.is_invalid(), "Kurulum başlatılamadı");
        WaitForSingleObject(i.hProcess, INFINITE);
        let mut code = 1;
        let _ = GetExitCodeProcess(i.hProcess, &mut code);
        let _ = CloseHandle(i.hProcess);
        ensure!(code == 0, "Kurulum tamamlanamadı");
    }
    Ok(())
}

/// `from` dosyasını yönetici onayıyla kurdurur.
pub fn ask_install(from: &Path) -> Result<()> {
    elevate(from, "install")
}

/// Kaldırmayı ayrı bir süreçte başlatır; onay penceresini o gösterir.
pub fn ask_uninstall() -> Result<()> {
    std::process::Command::new(exe()?).arg("uninstall").spawn()?;
    Ok(())
}

// ---------------------------------------------------------------- kurma ve kaldırma

/// Eski sürümlerden kalan dosyaları siler; çalışan programınki bir sonraki sefere kalır.
pub fn sweep() {
    let Some(dir) = exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())) else { return };
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if f.path().extension().is_some_and(|e| e == "eski" || e == "yeni") {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

fn place(from: &Path, to: &Path) -> Result<()> {
    let dir = to.parent().context("klasör yok")?;
    std::fs::create_dir_all(dir).context("program klasörü açılamadı")?;
    sweep();
    // Kopyalamak yerine yeniden yazılır: indirilen dosyanın "internetten geldi" işareti taşınmasın.
    let new = to.with_extension("yeni");
    std::fs::write(&new, std::fs::read(from)?).context("program klasörüne yazılamadı")?;
    let old = to.with_extension(format!("{:x}.eski", rand::random::<u32>()));
    if to.exists() {
        // Çalışan programın dosyası silinemez ama adı değiştirilebilir.
        std::fs::rename(to, &old).context("eski sürüm yerinden alınamadı")?;
    }
    if let Err(e) = std::fs::rename(&new, to) {
        let _ = std::fs::rename(&old, to);
        return Err(e).context("yeni sürüm yerine konamadı");
    }
    let _ = std::fs::remove_file(&old);
    // Zip'ten açılmış pakette kitaplık lisansları da vardır.
    if let Some(l) = from.parent().map(|d| d.join("Lisanslar")).filter(|l| l.is_dir()) {
        let there = dir.join("Lisanslar");
        std::fs::create_dir_all(&there)?;
        for f in std::fs::read_dir(l)?.flatten().filter(|f| f.path().is_file()) {
            std::fs::write(there.join(f.file_name()), std::fs::read(f.path())?)?;
        }
    }
    Ok(())
}

fn link(exe: &Path) -> Result<()> {
    let (target, file) = (wide(exe), wide(shortcut()?));
    // GÜVENLİK: COM nesneleri başvuru sayaçlıdır; yazılar çağrılar boyunca yaşar.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(PCWSTR(target.as_ptr()))?;
        l.SetDescription(w!("Uzak masaüstü"))?;
        l.cast::<IPersistFile>()?.Save(PCWSTR(file.as_ptr()), true)?;
    }
    Ok(())
}

fn record(exe: &Path) -> Result<()> {
    let set = |name: PCWSTR, kind: REG_VALUE_TYPE, data: &[u8]| {
        // GÜVENLİK: veri ve boyutu aynı dilimdendir.
        unsafe {
            RegSetKeyValueW(HKEY_LOCAL_MACHINE, RECORD, name, kind.0, Some(data.as_ptr().cast()), data.len() as u32)
        }
        .ok()
    };
    let text = |name, value: &str| {
        let bytes: Vec<u8> = wide(value).iter().flat_map(|c| c.to_le_bytes()).collect();
        set(name, REG_SZ, &bytes)
    };
    let path = exe.display().to_string();
    text(w!("DisplayName"), "Riva Desk")?;
    text(w!("DisplayIcon"), &path)?;
    text(w!("Publisher"), "Riva Desk")?;
    text(w!("URLInfoAbout"), "https://rivadesk.vercel.app")?;
    text(w!("InstallLocation"), &exe.parent().unwrap_or(exe).display().to_string())?;
    text(w!("UninstallString"), &format!("\"{path}\" uninstall"))?;
    let kb = std::fs::metadata(exe).map_or(0, |m| m.len() / 1024) as u32;
    for (name, n) in [(w!("NoModify"), 1), (w!("NoRepair"), 1), (w!("EstimatedSize"), kb)] {
        set(name, REG_DWORD, &n.to_le_bytes())?;
    }
    text(w!("DisplayVersion"), VERSION)?;
    Ok(())
}

/// Kurar, günceller ya da onarır; yönetici yetkisiyle çağrılır.
pub fn install() -> Result<()> {
    ensure!(elevated(), "Kurulum yönetici yetkisi ister. Riva Desk'in Ayarlar sayfasındaki Kur düğmesini kullanın");
    let (from, to) = (std::env::current_exe()?, exe()?);
    if let Ok(s) = Service::open(SERVICE_ALL_ACCESS) {
        s.stop()?;
    }
    let placed = if same_file(&from, &to) { Ok(()) } else { place(&from, &to) };
    // Kopyalanamadıysa da önceki sürümün hizmeti geri açılsın.
    let started = if to.is_file() { Service::install(&to) } else { Ok(()) };
    placed?;
    record(&to).context("kurulum kaydı yazılamadı")?;
    if let Err(e) = link(&to) {
        eprintln!("kısayol: {e:#}");
    }
    started
}

/// `by` yoksa kullanıcıya sorar ve yönetici onayı ister; varsa kaldırmayı yapar.
pub fn uninstall(by: Option<u32>) -> Result<()> {
    let Some(parent) = by else {
        let ask = w!("Riva Desk bu bilgisayardan kaldırılsın mı?\n\nKimliğiniz ve ayarlarınız silinmez.");
        // GÜVENLİK: sabit yazılar.
        if unsafe { MessageBoxW(None, ask, w!("Riva Desk"), MB_YESNO | MB_ICONQUESTION) } != IDYES {
            return Ok(());
        }
        elevate(&std::env::current_exe()?, &format!("uninstall --by {}", std::process::id()))?;
        crate::platform::set_autostart(false);
        return Ok(());
    };
    ensure!(elevated(), "Kaldırma yönetici yetkisi ister");
    let exe = exe()?;
    if let Ok(s) = Service::open(SERVICE_ALL_ACCESS) {
        s.stop()?;
        // GÜVENLİK: tanıtıcı geçerlidir.
        unsafe { DeleteService(s.service) }.context("hizmet silinemedi")?;
    }
    close_all(&exe, &[parent, std::process::id()]);
    if let Ok(l) = shortcut() {
        let _ = std::fs::remove_file(l);
    }
    // GÜVENLİK: sabit yazı.
    let r = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, RECORD) };
    ensure!(r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND, "kurulum kaydı silinemedi");
    remove_later(exe.parent().context("klasör yok")?)
}

/// Kurulu dosyadan çalışan öbür kopyaları kapatır.
fn close_all(exe: &Path, keep: &[u32]) {
    // GÜVENLİK: açılan bütün tanıtıcılar kapatılır.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return };
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list, &mut p).is_ok();
        while more {
            let id = p.th32ProcessID;
            let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE;
            if let (false, Ok(h)) = (keep.contains(&id), OpenProcess(access, false, id)) {
                if image(h).is_ok_and(|i| same_file(&i, exe)) {
                    let _ = TerminateProcess(h, 0);
                }
                let _ = CloseHandle(h);
            }
            more = Process32NextW(list, &mut p).is_ok();
        }
        let _ = CloseHandle(list);
    }
}

/// Çalışan program kendi klasörünü silemez: kapandıktan sonra komut satırı siler.
fn remove_later(dir: &Path) -> Result<()> {
    let mut buf = [0u16; 260];
    // GÜVENLİK: arabelleğin boyutu dilimden alınır.
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    let system = PathBuf::from(String::from_utf16(buf.get(..n).context("sistem klasörü")?)?);
    let dir = dir.display();
    let line = format!(
        "/d /c \"for /l %i in (1,1,30) do (rd /s /q \"{dir}\" 2>nul & if not exist \"{dir}\" exit & \"{}\" -n 2 127.0.0.1 >nul)\"",
        system.join("ping.exe").display()
    );
    let mut c = std::process::Command::new(system.join("cmd.exe"));
    c.raw_arg(line).current_dir(&system).creation_flags(CREATE_NO_WINDOW.0).spawn()?;
    Ok(())
}
