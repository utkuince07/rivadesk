//! Windows hizmeti: yönetici onayı (UAC), yönetici pencereleri ve kilit ekranı.
//!
//! Bunlar sıradan programların göremediği güvenli masaüstünde ya da daha yüksek yetkide çalışır.
//! Kurulumla gelen hizmet (`setup`), ekran başındaki oturumda SYSTEM yetkili bir yardımcı açar.
//! Pencere programı ağı, parolayı ve onayı yine kendisi yürütür; yalnızca ekranı ve girdiyi
//! yardımcıdan ister. Yardımcı yoksa ya da koparsa sıradan yola döner.
//!
//! GÜVENLİK: Yardımcı yalnızca kendisiyle aynı dosyadan (Program Files, yalnızca yönetici yazabilir)
//! çalışan ve aynı oturumdaki programa hizmet verir. Pencere programı da borunun sahibinin SYSTEM
//! olduğunu denetler.
use crate::bridge::{receive, send, Ask, Frame, Reply};
use crate::capture::{Geometry, RealScreen, ScreenSource, Shot};
use crate::input::{InputSink, RealInput};
use crate::proto::InputMsg;
use crate::setup;
use anyhow::{bail, ensure, Context, Result};
use std::fs::File;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;

pub const NAME: PCWSTR = w!("RivaDesk");

pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(s.as_ref()).chain([0]).collect()
}

fn code(e: &windows::core::Error, w: WIN32_ERROR) -> bool {
    e.code() == w.to_hresult()
}

fn raw(h: &impl AsRawHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

/// GÜVENLİK: `h` geçerli olmalı ve başka yerde kapatılmamalıdır.
unsafe fn own(h: HANDLE) -> OwnedHandle {
    OwnedHandle::from_raw_handle(h.0)
}

/// Hizmetin günlüğü. Yalnızca yöneticinin yazabildiği program klasöründedir: SYSTEM, herkesin
/// yazabildiği bir yere yazarsa bağlantı dosyasıyla başka yere yönlendirilebilir.
fn log(text: &str) {
    let Ok(exe) = std::env::current_exe() else { return };
    let p = exe.with_file_name("hizmet.log");
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = std::fs::remove_file(&p);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(p) {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(f, "{t} [{}] {text}", std::process::id());
    }
}

/// Çalışan bir programın dosyası.
pub fn image(process: HANDLE) -> Result<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    // GÜVENLİK: `len` arabelleğin boyutudur.
    unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)? };
    Ok(String::from_utf16(&buf[..len as usize])?.into())
}

/// Windows yollarında büyük küçük harf fark etmez.
pub fn same_file(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

fn session_of(pid: u32) -> Result<u32> {
    let mut s = 0;
    // GÜVENLİK: çıktı yerel değişkendir.
    unsafe { ProcessIdToSessionId(pid, &mut s)? };
    Ok(s)
}

fn pipe_name(session: u32) -> String {
    format!(r"\\.\pipe\rivadesk-{session}")
}

/// Okuma ve veri yazma; yeni boru ucu açma hakkı (0x4) bilerek yoktur.
const CLIENT_RIGHTS: u32 = 0x0012_019b;

// ---------------------------------------------------------------- hizmet

static WAKE: OnceLock<mpsc::Sender<bool>> = OnceLock::new();

/// Hizmet denetleyicisinin açtığı süreç; hizmet durana kadar dönmez.
pub fn run_service() -> Result<()> {
    let mut name = wide("RivaDesk");
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(service_main) },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // GÜVENLİK: tablo boş kayıtla biter ve çağrı boyunca yaşar.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.context("hizmet yalnızca Windows tarafından başlatılır")
}

unsafe extern "system" fn control(kind: u32, _: u32, _: *mut core::ffi::c_void, _: *mut core::ffi::c_void) -> u32 {
    let wake = |stop| WAKE.get().map(|w| w.send(stop));
    match kind {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => drop(wake(true)),
        SERVICE_CONTROL_SESSIONCHANGE => drop(wake(false)),
        SERVICE_CONTROL_INTERROGATE => {}
        _ => return ERROR_CALL_NOT_IMPLEMENTED.0,
    }
    0
}

unsafe extern "system" fn service_main(_: u32, _: *mut PWSTR) {
    let (tx, rx) = mpsc::channel();
    let _ = WAKE.set(tx);
    let Ok(h) = RegisterServiceCtrlHandlerExW(NAME, Some(control), None) else { return };
    let report = |state, accepted| {
        let s = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: accepted,
            ..Default::default()
        };
        let _ = SetServiceStatus(h, &s);
    };
    report(SERVICE_RUNNING, SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_SESSIONCHANGE);
    log(&format!("hizmet başladı, sürüm {}", env!("CARGO_PKG_VERSION")));
    setup::sweep();
    keep_helper(&rx);
    log("hizmet durdu");
    report(SERVICE_STOPPED, 0);
}

/// Yardımcıyı ekran başındaki oturumda açık tutar.
fn keep_helper(rx: &mpsc::Receiver<bool>) {
    let mut now: Option<(u32, Helper, Instant)> = None;
    let mut failures = 0u32;
    loop {
        // GÜVENLİK: parametresizdir. u32::MAX: şu an ekran başında oturum yok.
        let session = unsafe { WTSGetActiveConsoleSessionId() };
        if let Some((s, h, since)) = &now {
            if *s != session {
                now = None;
            } else if !h.alive() {
                failures = if since.elapsed() > Duration::from_secs(60) { 1 } else { failures + 1 };
                log("yardımcı kapandı");
                now = None;
            }
        }
        if now.is_none() && session != u32::MAX {
            match Helper::start(session) {
                Ok(h) => now = Some((session, h, Instant::now())),
                Err(e) => {
                    failures += 1;
                    log(&format!("yardımcı {session}. oturumda açılamadı: {e:#}"));
                }
            }
        }
        // Yardımcı hep kapanıyorsa bilgisayarı yorma.
        let wait = Duration::from_secs(1 << failures.min(5));
        match rx.recv_timeout(wait) {
            Ok(true) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Ok(false) => failures = 0,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

struct Helper {
    process: OwnedHandle,
    /// Kapanınca (hizmet çökse de) yardımcı da kapanır.
    _job: OwnedHandle,
}

impl Helper {
    fn start(session: u32) -> Result<Self> {
        let exe = std::env::current_exe()?;
        // GÜVENLİK: bütün tanıtıcılar sahiplenilir; yapılar çağrılar boyunca yaşar.
        unsafe {
            let mut t = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY, &mut t)?;
            let token = own(t);
            let mut t = HANDLE::default();
            DuplicateTokenEx(raw(&token), TOKEN_ALL_ACCESS, None, SecurityAnonymous, TokenPrimary, &mut t)?;
            let token = own(t);
            SetTokenInformation(raw(&token), TokenSessionId, (&raw const session).cast(), 4)
                .context("oturum seçilemedi")?;

            let job = own(CreateJobObjectW(None, PCWSTR::null())?);
            let mut limit = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limit.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of_val(&limit) as u32;
            SetInformationJobObject(raw(&job), JobObjectExtendedLimitInformation, (&raw const limit).cast(), size)?;

            let mut desktop = wide(r"winsta0\default");
            let mut line = wide(format!("\"{}\" helper", exe.display()));
            let start = STARTUPINFOW {
                cb: size_of::<STARTUPINFOW>() as u32,
                lpDesktop: PWSTR(desktop.as_mut_ptr()),
                ..Default::default()
            };
            let mut p = PROCESS_INFORMATION::default();
            CreateProcessAsUserW(
                Some(raw(&token)),
                PCWSTR(wide(&exe).as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NO_WINDOW | CREATE_SUSPENDED,
                None,
                PCWSTR::null(),
                &start,
                &mut p,
            )?;
            let (process, thread) = (own(p.hProcess), own(p.hThread));
            if let Err(e) = AssignProcessToJobObject(raw(&job), raw(&process)) {
                let _ = TerminateProcess(raw(&process), 1);
                return Err(e).context("iş nesnesi");
            }
            ResumeThread(raw(&thread));
            Ok(Self { process, _job: job })
        }
    }

    fn alive(&self) -> bool {
        // GÜVENLİK: tanıtıcı bu yapının.
        unsafe { WaitForSingleObject(raw(&self.process), 0) == WAIT_TIMEOUT }
    }
}

// ---------------------------------------------------------------- yardımcı

/// Yardımcı süreç: bağlanan her uca ayrı iş parçacığında hizmet verir.
pub fn run_helper() -> Result<()> {
    let r = helper();
    if let Err(e) = &r {
        log(&format!("yardımcı: {e:#}"));
    }
    r
}

fn helper() -> Result<()> {
    // GÜVENLİK: sabit sözde tanıtıcı.
    let me = image(unsafe { GetCurrentProcess() })?;
    let session = session_of(std::process::id())?;
    // GÜVENLİK: istasyon süreç boyunca açık kalır. Ekrandaki masaüstleri yalnızca buradadır.
    unsafe {
        const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
        let r = OpenWindowStationW(w!("WinSta0"), false, MAXIMUM_ALLOWED).and_then(|s| SetProcessWindowStation(s));
        if let Err(e) = r {
            log(&format!("pencere istasyonu: {e}"));
        }
    }
    log(&format!("yardımcı {session}. oturumda hazır"));
    let mut waiting = pipe(session, true)?;
    loop {
        // GÜVENLİK: boru ucu bu işlevin.
        if let Err(e) = unsafe { ConnectNamedPipe(raw(&waiting), None) } {
            if !code(&e, ERROR_PIPE_CONNECTED) && !code(&e, ERROR_NO_DATA) {
                return Err(e).context("boru");
            }
        }
        // Yenisi eskisi bırakılmadan açılır: ad hiçbir an başka programa kalmaz.
        let next = loop {
            match pipe(session, false) {
                Ok(p) => break p,
                // Bütün uçlar dolu.
                Err(_) => std::thread::sleep(Duration::from_millis(200)),
            }
        };
        let client = std::mem::replace(&mut waiting, next);
        let me = me.clone();
        std::thread::spawn(move || {
            if let Err(e) = serve(File::from(client), &me, session) {
                log(&format!("bağlantı: {e:#}"));
            }
        });
    }
}

fn pipe(session: u32, first: bool) -> Result<OwnedHandle> {
    let name = wide(pipe_name(session));
    // SYSTEM'e tam, oturum açmış kullanıcılara yalnızca okuma ve yazma. Kim olduğu `serve` içinde denetlenir.
    let rule = wide(format!("O:SYD:P(A;;GA;;;SY)(A;;{CLIENT_RIGHTS:#x};;;IU)"));
    let mut mode = PIPE_ACCESS_DUPLEX;
    if first {
        mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    // GÜVENLİK: güvenlik tanımı işletim sisteminden alınır ve çağrıdan sonra bırakılır.
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(rule.as_ptr()), SDDL_REVISION_1, &mut sd, None)?;
        let attr = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let kind = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let h = CreateNamedPipeW(PCWSTR(name.as_ptr()), mode, kind, 32, 65536, 65536, 0, Some(&attr));
        let e = windows::core::Error::from_thread();
        LocalFree(Some(HLOCAL(sd.0)));
        if h.is_invalid() {
            return Err(e).context("boru açılamadı");
        }
        Ok(own(h))
    }
}

/// Bağlananın kurulu program olduğunu doğrular ve sürecini verir.
fn check(pipe: &File, me: &Path, session: u32) -> Result<OwnedHandle> {
    let mut pid = 0;
    // GÜVENLİK: çıktı yerel değişkendir; süreç tanıtıcısı sahiplenilir.
    let process = unsafe {
        GetNamedPipeClientProcessId(raw(pipe), &mut pid)?;
        own(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_DUP_HANDLE, false, pid)?)
    };
    let who = image(raw(&process))?;
    ensure!(same_file(&who, me), "tanınmayan program: {}", who.display());
    ensure!(session_of(pid)? == session, "başka oturum");
    Ok(process)
}

fn serve(mut pipe: File, me: &Path, session: u32) -> Result<()> {
    let client = check(&pipe, me, session)?;
    let mut w = Worker { client, desk: Desk::default(), screen: None, input: None, share: None, lost: None };
    let r = (|| {
        while let Some(ask) = receive::<Ask>(&mut pipe)? {
            let reply = w.answer(ask)?;
            send(&mut pipe, &reply)?;
        }
        Ok(())
    })();
    w.release();
    r
}

struct Worker {
    client: OwnedHandle,
    desk: Desk,
    screen: Option<RealScreen>,
    input: Option<RealInput>,
    share: Option<Share>,
    /// Etkin masaüstünün açılamadığı ilk an.
    lost: Option<Instant>,
}

impl Worker {
    fn release(&mut self) {
        if let Some(mut i) = self.input.take() {
            i.release_all();
        }
    }

    /// Bu iş parçacığını ekranda görünen masaüstüne taşır. `false`: masaüstü şu an değişiyor.
    /// Hata bağlantıyı bitirir; karşı taraf yeniden bağlanınca temiz bir iş parçacığı başlar.
    fn follow(&mut self) -> Result<bool> {
        match self.desk.changed() {
            Ok(None) => {}
            Ok(Some(new)) => {
                self.release();
                self.screen = None;
                self.desk.enter(new)?;
            }
            Err(e) => {
                let since = *self.lost.get_or_insert_with(Instant::now);
                if since.elapsed() > Duration::from_secs(5) {
                    self.lost = None;
                    return Err(e).context("etkin masaüstü açılamıyor");
                }
                return Ok(false);
            }
        }
        self.lost = None;
        Ok(true)
    }

    fn answer(&mut self, ask: Ask) -> Result<Reply> {
        if let Ask::Release = ask {
            self.release();
            return Ok(Reply::Done);
        }
        if !self.follow()? {
            return Ok(match ask {
                Ask::Grab { .. } => Reply::Same,
                Ask::Monitors => Reply::Failed("ekran şu an değişiyor".into()),
                // Geçiş anındaki bir fare hareketi önemsizdir.
                _ => Reply::Done,
            });
        }
        let r = match ask {
            Ask::Monitors => self.screen.get_or_insert_default().monitors().map(Reply::Monitors),
            Ask::Grab { monitor, wait } => self.grab(monitor as usize, Duration::from_millis(wait as u64)),
            Ask::Input(m, g) => self.apply(m, g).map(|_| Reply::Done),
            Ask::Release => unreachable!("yukarıda ele alındı"),
        };
        Ok(r.unwrap_or_else(|e| Reply::Failed(format!("{e:#}"))))
    }

    fn apply(&mut self, m: InputMsg, g: Geometry) -> Result<()> {
        if self.input.is_none() {
            self.input = Some(RealInput::new()?);
        }
        self.input.as_mut().expect("az önce açıldı").apply(m, g)
    }

    fn grab(&mut self, monitor: usize, wait: Duration) -> Result<Reply> {
        let spare = self.share.as_mut().map(|s| std::mem::take(&mut s.spare)).unwrap_or_default();
        let Some(shot) = self.screen.get_or_insert_default().grab(monitor, spare, wait)? else { return Ok(Reply::Same) };
        let mut map = None;
        if self.share.as_ref().is_none_or(|s| s.view.len < shot.px.len()) {
            let (s, handle) = Share::new(shot.px.len(), &self.client)?;
            map = Some((handle, s.view.len as u64));
            self.share = Some(s);
        }
        let s = self.share.as_mut().expect("az önce açıldı");
        // GÜVENLİK: alan yeterlidir; karşı taraf yanıt gelmeden okumaz.
        unsafe { std::ptr::copy_nonoverlapping(shot.px.as_ptr(), s.view.at.Value.cast(), shot.px.len()) };
        s.spare = shot.px;
        Ok(Reply::Frame(Frame { w: shot.w, h: shot.h, bgra: shot.bgra, geometry: shot.geometry, map }))
    }
}

/// Karelerin yazıldığı adsız paylaşılan bellek; karşı taraf yalnızca okuyabilir.
struct Share {
    view: View,
    spare: Vec<u8>,
}

impl Share {
    fn new(len: usize, client: &OwnedHandle) -> Result<(Self, u64)> {
        // GÜVENLİK: bellek adsızdır; tanıtıcı yalnızca denetlenmiş sürece, salt okunur verilir.
        unsafe {
            let (high, low) = ((len as u64 >> 32) as u32, len as u32);
            let map = own(CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, high, low, PCWSTR::null())?);
            let view = View::new(&map, FILE_MAP_WRITE, len)?;
            let mut there = HANDLE::default();
            DuplicateHandle(
                GetCurrentProcess(),
                raw(&map),
                raw(client),
                &mut there,
                FILE_MAP_READ.0,
                false,
                DUPLICATE_HANDLE_OPTIONS(0),
            )?;
            Ok((Self { view, spare: vec![] }, there.0 as u64))
        }
    }
}

struct View {
    at: MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

// GÜVENLİK: adres süreç boyunca her iş parçacığında geçerlidir, sahibi tektir.
unsafe impl Send for View {}

impl View {
    fn new(map: &OwnedHandle, access: FILE_MAP, len: usize) -> Result<Self> {
        // GÜVENLİK: sonuç denetlenir; `len` belleğin boyutunu aşarsa çağrı başarısız olur.
        let at = unsafe { MapViewOfFile(raw(map), access, 0, 0, len) };
        if at.Value.is_null() {
            return Err(windows::core::Error::from_thread()).context("paylaşılan bellek");
        }
        Ok(Self { at, len })
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // GÜVENLİK: adres `new` içinde eşlendi.
        let _ = unsafe { UnmapViewOfFile(self.at) };
    }
}

/// İş parçacığının bağlı olduğu masaüstü ("Default", "Winlogon", ...).
#[derive(Default)]
struct Desk {
    now: Option<(HDESK, Vec<u16>)>,
}

impl Desk {
    /// Ekrandaki masaüstü bu iş parçacığınınkinden farklıysa onu verir.
    fn changed(&self) -> Result<Option<(HDESK, Vec<u16>)>> {
        // GÜVENLİK: açılan masaüstü ya verilir ya da kapatılır.
        unsafe {
            let d = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(GENERIC_ALL.0))?;
            match desk_name(d) {
                Ok(n) if self.now.as_ref().is_none_or(|(_, old)| *old != n) => Ok(Some((d, n))),
                r => {
                    let _ = CloseDesktop(d);
                    r.map(|_| None)
                }
            }
        }
    }

    fn enter(&mut self, new: (HDESK, Vec<u16>)) -> Result<()> {
        // GÜVENLİK: eski masaüstü ancak iş parçacığı ondan ayrılınca kapatılır.
        unsafe {
            if let Err(e) = SetThreadDesktop(new.0) {
                let _ = CloseDesktop(new.0);
                return Err(e).context("masaüstüne geçilemedi");
            }
            if let Some((old, _)) = self.now.replace(new) {
                let _ = CloseDesktop(old);
            }
        }
        Ok(())
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        if let Some((d, _)) = self.now.take() {
            // İş parçacığı hâlâ bağlıysa başarısız olur; o durumda iş parçacığıyla birlikte bırakılır.
            let _ = unsafe { CloseDesktop(d) };
        }
    }
}

unsafe fn desk_name(d: HDESK) -> Result<Vec<u16>> {
    let mut name = [0u16; 128];
    let size = size_of_val(&name) as u32;
    GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(name.as_mut_ptr().cast()), size, None)?;
    Ok(name.iter().copied().take_while(|c| *c != 0).collect())
}

/// Ekranda bu programın göremeyeceği bir masaüstü mü var (UAC onayı, kilit ekranı)?
fn hidden_desktop() -> bool {
    // GÜVENLİK: açılan masaüstü kapatılır.
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) {
            Ok(d) => {
                let _ = CloseDesktop(d);
                false
            }
            Err(e) => code(&e, ERROR_ACCESS_DENIED),
        }
    }
}

// ---------------------------------------------------------------- pencere programı

/// Yardımcıya açık bağlantı.
struct Link {
    pipe: File,
    view: Option<View>,
}

impl Link {
    fn open() -> Result<Self> {
        let name = pipe_name(session_of(std::process::id())?);
        let mut o = std::fs::OpenOptions::new();
        // Karşı taraf bu programın yetkisini üstlenemesin.
        o.read(true).access_mode(CLIENT_RIGHTS).security_qos_flags(SECURITY_IDENTIFICATION.0);
        let mut tries = 0;
        let pipe = loop {
            match o.open(&name) {
                Ok(f) => break f,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) && tries < 10 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(e.into()),
            }
        };
        ensure!(system_owned(&pipe)?, "boru hizmetin değil");
        Ok(Self { pipe, view: None })
    }

    fn ask(&mut self, a: &Ask) -> Result<Reply> {
        send(&mut self.pipe, a)?;
        receive(&mut self.pipe)?.context("yardımcı kapandı")
    }

    /// Dıştaki hata bağlantının koptuğunu, içteki yardımcının hatasını bildirir.
    fn grab(&mut self, monitor: usize, mut buf: Vec<u8>, wait: Duration) -> Result<Result<Option<Shot>>> {
        let f = match self.ask(&Ask::Grab { monitor: monitor as u32, wait: wait.as_millis() as u32 })? {
            Reply::Same => return Ok(Ok(None)),
            Reply::Failed(e) => return Ok(Err(anyhow::anyhow!(e))),
            Reply::Frame(f) => f,
            r => bail!("beklenmeyen yanıt: {r:?}"),
        };
        if let Some((handle, len)) = f.map {
            self.view = None;
            // GÜVENLİK: tanıtıcıyı SYSTEM yardımcısı bu süreç için açtı; eşlendikten sonra gerekmez.
            let map = unsafe { own(HANDLE(handle as *mut _)) };
            self.view = Some(View::new(&map, FILE_MAP_READ, len as usize)?);
        }
        let len = f.w as usize * f.h as usize * 4;
        let v = self.view.as_ref().filter(|v| v.len >= len && len > 0).context("kare eksik")?;
        buf.clear();
        // GÜVENLİK: alan yeterlidir; yardımcı yeni istek gelene kadar yazmaz.
        buf.extend_from_slice(unsafe { std::slice::from_raw_parts(v.at.Value.cast::<u8>(), len) });
        Ok(Ok(Some(Shot { w: f.w, h: f.h, px: buf, bgra: f.bgra, geometry: f.geometry })))
    }
}

fn system_owned(pipe: &File) -> Result<bool> {
    // GÜVENLİK: `owner`, bırakılana kadar `sd` içini gösterir.
    unsafe {
        let (mut owner, mut sd) = (PSID::default(), PSECURITY_DESCRIPTOR::default());
        GetSecurityInfo(
            raw(pipe),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            Some(&mut sd),
        )
        .ok()?;
        let yes = IsWellKnownSid(owner, WinLocalSystemSid).as_bool();
        LocalFree(Some(HLOCAL(sd.0)));
        Ok(yes)
    }
}

/// Bağlantıyı gerektikçe açar; hizmet kurulu değilse hiç denemez.
#[derive(Default)]
struct Line {
    link: Option<Link>,
    retry: Option<Instant>,
    /// Bağlanılamadığı bir kez yazıldı.
    told: bool,
}

impl Line {
    fn get(&mut self) -> Option<&mut Link> {
        if self.link.is_none() && setup::installed() && self.retry.is_none_or(|t| t < Instant::now()) {
            self.retry = Some(Instant::now() + Duration::from_secs(2));
            match Link::open() {
                Ok(l) => (self.link, self.told) = (Some(l), false),
                Err(e) if !self.told => {
                    self.told = true;
                    eprintln!("hizmete bağlanılamadı: {e:#}");
                }
                Err(_) => {}
            }
        }
        self.link.as_mut()
    }

    fn drop_link(&mut self, e: &anyhow::Error) {
        eprintln!("hizmet bağlantısı koptu: {e:#}");
        self.link = None;
        // Uzun süredir çalışan bağlantı hemen, yeni açılmış olan bekleyerek yenilenir.
        if self.retry.is_some_and(|t| t < Instant::now()) {
            self.retry = None;
        }
    }
}

/// Ekran: hizmet varsa ondan, yoksa doğrudan.
#[derive(Default)]
pub struct Screen {
    line: Line,
    local: RealScreen,
    /// Görünmeyen masaüstünün başladığı an ve uyarının verilip verilmediği.
    hidden: Option<(Instant, bool)>,
}

impl ScreenSource for Screen {
    fn monitors(&mut self) -> Result<Vec<String>> {
        if let Some(l) = self.line.get() {
            match l.ask(&Ask::Monitors) {
                Ok(Reply::Monitors(m)) if !m.is_empty() => return Ok(m),
                Ok(_) => {}
                Err(e) => self.line.drop_link(&e),
            }
        }
        self.local.monitors()
    }

    fn grab(&mut self, monitor: usize, mut buf: Vec<u8>, wait: Duration) -> Result<Option<Shot>> {
        // Yardımcı masaüstü değişirken bağlantıyı kesebilir: bir kez hemen yeniden bağlan.
        for _ in 0..2 {
            let Some(l) = self.line.get() else { break };
            match l.grab(monitor, std::mem::take(&mut buf), wait) {
                Ok(r) => return r,
                Err(e) => self.line.drop_link(&e),
            }
        }
        if !hidden_desktop() {
            self.hidden = None;
            return self.local.grab(monitor, buf, wait);
        }
        let (since, warned) = self.hidden.get_or_insert((Instant::now(), false));
        // Oturum sürsün: görüntü, pencere kapanınca kendiliğinden gelir. Hizmete toparlanacak süre tanınır.
        if *warned || (setup::installed() && since.elapsed() < Duration::from_secs(4)) {
            return Ok(None);
        }
        *warned = true;
        let help = match setup::installed() {
            true => "Riva Desk hizmeti çalışmıyor; o bilgisayarda Ayarlar sayfasından onarın",
            false => "Bunları da görmek için o bilgisayarda Riva Desk'i Ayarlar sayfasından kurun",
        };
        bail!("Karşı ekranda yönetici onayı ya da kilit ekranı var. {help}")
    }
}

/// Fare ve klavye: hizmet varsa onunla, yoksa doğrudan.
pub struct Input {
    line: Line,
    local: RealInput,
}

impl Input {
    pub fn new() -> Result<Self> {
        Ok(Self { line: Line::default(), local: RealInput::new()? })
    }
}

impl InputSink for Input {
    fn apply(&mut self, msg: InputMsg, screen: Geometry) -> Result<()> {
        let ask = Ask::Input(msg, screen);
        if let Some(l) = self.line.get() {
            match l.ask(&ask) {
                Ok(Reply::Failed(e)) => bail!(e),
                Ok(_) => return Ok(()),
                Err(e) => self.line.drop_link(&e),
            }
        }
        let Ask::Input(msg, screen) = ask else { unreachable!() };
        self.local.apply(msg, screen)
    }

    fn release_all(&mut self) {
        if let Some(l) = &mut self.line.link {
            let _ = l.ask(&Ask::Release);
        }
        self.local.release_all();
    }
}
