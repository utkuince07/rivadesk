//! Bu telefonun ekranını paylaşma. `crate::host` ile Java'daki `Share` ve `Control` arasındaki köprü:
//! kareler ve durum Java'dan gelir, yapılacaklar kısa metinler olarak `hostNext` ile Java'ya gider.
use super::{runtime, text};
use crate::frames::{Geometry, ScreenSource, Shot};
use crate::host::{random_password, Host, InputSink, Perms, RelayStatus, APPROVAL_TIMEOUT};
use crate::proto::{format_id, Button, InputMsg, Key, Mods, Power};
use anyhow::{bail, Context, Result};
use jni::objects::{JByteBuffer, JClass, JShortArray, JString};
use jni::sys::{jboolean, jint, jstring};
use jni::JNIEnv;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

// ---- `crate::host` için telefonun karşılıkları ----

struct Setup {
    /// Uygulamanın gizli klasörü.
    dir: PathBuf,
    downloads: PathBuf,
    name: String,
    /// Gelen dosyalar doğrudan herkese açık klasöre yazılabiliyor.
    storage: bool,
}

static SETUP: Mutex<Option<Setup>> = Mutex::new(None);
static HOST: Mutex<Option<(Arc<Host>, tokio::task::JoinHandle<()>)>> = Mutex::new(None);
/// Uzaktan dokunma izni açık mı?
static TOUCH: AtomicBool = AtomicBool::new(false);

fn setup<T>(f: impl FnOnce(&Setup) -> T) -> Option<T> {
    SETUP.lock().unwrap().as_ref().map(f)
}

pub fn download_dir() -> PathBuf {
    setup(|s| s.downloads.clone()).unwrap_or_default()
}

pub fn name() -> String {
    setup(|s| s.name.clone()).unwrap_or_default()
}

pub async fn network_identity() -> Result<crate::p2p::Identity> {
    let dir = setup(|s| s.dir.clone()).context("paylaşım kapalı")?;
    crate::p2p::identity(&dir.join("ag-kimligi.json")).await
}

/// Kullanıcının kendi aktarıcısına kaydolurken gösterilen belirteç ve son kimlik.
pub fn relay_identity() -> Result<([u8; 32], Option<u32>)> {
    let file = relay_file().context("paylaşım kapalı")?;
    if let Some(v) = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        return Ok(v);
    }
    let v = (rand::random(), None);
    crate::files::write_private(&file, &serde_json::to_vec(&v)?)?;
    Ok(v)
}

fn relay_file() -> Option<PathBuf> {
    setup(|s| s.dir.join("aktarici.json"))
}

pub fn mac() -> Option<[u8; 6]> {
    None
}

pub fn saved(p: &Path) -> String {
    if setup(|s| s.storage) != Some(true) {
        post(format!("f{}", p.display()));
    }
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    format!("Dosya telefona kaydedildi: {name}")
}

pub fn places() -> Vec<(String, PathBuf)> {
    let root = Path::new("/storage/emulated/0");
    let mut out: Vec<(String, PathBuf)> = [
        ("Telefon belleği", root.to_path_buf()),
        ("İndirilenler", root.join("Download")),
        ("Kamera", root.join("DCIM")),
        ("Resimler", root.join("Pictures")),
        ("Belgeler", root.join("Documents")),
    ]
    .into_iter()
    .filter(|(_, p)| p.is_dir())
    .map(|(n, p)| (n.to_string(), p))
    .collect();
    for d in std::fs::read_dir("/storage").into_iter().flatten().flatten() {
        let name = d.file_name().to_string_lossy().into_owned();
        if name != "emulated" && name != "self" {
            out.push((format!("Hafıza kartı ({name})"), d.path()));
        }
    }
    out
}

/// Ekranı açık tutmak Java tarafının işi: oturum sürerken bunu kendisi yapar.
pub struct KeepAwake;
impl KeepAwake {
    pub fn new() -> Self {
        Self
    }
}

pub fn power(p: Power) -> Result<()> {
    match p {
        Power::Lock if TOUCH.load(Ordering::Relaxed) => post("l".into()),
        Power::Lock => bail!("telefonda uzaktan dokunma izni kapalı"),
        _ => bail!("Android buna izin vermiyor"),
    }
    Ok(())
}

// ---- Java'ya giden işler ----

static JOBS: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static JOB: Condvar = Condvar::new();

fn post(job: String) {
    JOBS.lock().unwrap().push_back(job);
    JOB.notify_all();
}

/// Durum değişti; Java `hostState` ile okur.
fn changed() {
    let mut jobs = JOBS.lock().unwrap();
    if jobs.back().is_none_or(|j| j != "!") {
        jobs.push_back("!".into());
        JOB.notify_all();
    }
}

// ---- Ekran ----

#[derive(Default)]
struct Frame {
    px: Vec<u8>,
    w: u32,
    h: u32,
    fresh: bool,
}
static FRAME: Mutex<Frame> = Mutex::new(Frame { px: vec![], w: 0, h: 0, fresh: false });
static ARRIVED: Condvar = Condvar::new();
static OPEN: AtomicUsize = AtomicUsize::new(0);

struct Phone;

pub fn screen() -> Result<Box<dyn ScreenSource>> {
    OPEN.fetch_add(1, Ordering::SeqCst);
    let phone = Phone;
    FRAME.lock().unwrap().fresh = false;
    post("v1".into());
    Ok(Box::new(phone))
}

impl Drop for Phone {
    fn drop(&mut self) {
        if OPEN.fetch_sub(1, Ordering::SeqCst) == 1 {
            post("v0".into());
        }
    }
}

impl ScreenSource for Phone {
    fn monitors(&mut self) -> Result<Vec<String>> {
        // İlk kare gelmeden oturum açılmaz: karşı taraf siyah ekrana bakmasın.
        let (f, wait) =
            ARRIVED.wait_timeout_while(FRAME.lock().unwrap(), Duration::from_secs(20), |f| !f.fresh).unwrap();
        if wait.timed_out() {
            bail!("telefon görüntü vermedi");
        }
        Ok(vec![format!("1: {}×{}", f.w, f.h)])
    }

    fn grab(&mut self, _: usize, buf: Vec<u8>, wait: Duration) -> Result<Option<Shot>> {
        let mut f = ARRIVED.wait_timeout_while(FRAME.lock().unwrap(), wait, |f| !f.fresh).unwrap().0;
        if !std::mem::take(&mut f.fresh) {
            return Ok(None);
        }
        let px = std::mem::replace(&mut f.px, buf);
        let geometry = Geometry { x: 0, y: 0, w: f.w, h: f.h };
        Ok(Some(Shot { w: f.w, h: f.h, px, bgra: false, geometry }))
    }

    /// Küçültmeyi ekranı çizen donanım yapar; işlemciye yük olmaz.
    fn limit(&mut self, n: u32) {
        post(format!("n{n}"));
    }
}

/// Önceki kare alındı mı? Alınmadıysa yenisini kopyalamak boşunadır.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostReady(_: JNIEnv, _: JClass) -> jboolean {
    !FRAME.lock().unwrap().fresh as jboolean
}

/// `image`: RGBA satırlar, satır başına `stride` bayt.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostFrame(
    env: JNIEnv,
    _: JClass,
    image: JByteBuffer,
    w: jint,
    h: jint,
    stride: jint,
) {
    let (Ok(at), Ok(len)) = (env.get_direct_buffer_address(&image), env.get_direct_buffer_capacity(&image)) else {
        return;
    };
    let (w, h, stride) = (w.max(0) as usize, h.max(0) as usize, stride.max(0) as usize);
    // Son satırın sonunda dolgu bulunmayabilir.
    if at.is_null() || w == 0 || h == 0 || stride < w * 4 || len < stride * (h - 1) + w * 4 {
        return;
    }
    // GÜVENLİK: tampon bu çağrı boyunca Java tarafından açık tutulur, uzunluğu yukarıda denetlendi.
    let src = unsafe { std::slice::from_raw_parts(at, stride * (h - 1) + w * 4) };
    let mut f = FRAME.lock().unwrap();
    f.px.clear();
    f.px.reserve_exact(w * h * 4);
    for row in src.chunks(stride) {
        f.px.extend_from_slice(&row[..w * 4]);
    }
    (f.w, f.h, f.fresh) = (w as u32, h as u32, true);
    ARRIVED.notify_all();
}

// ---- Dokunma ve klavye ----

struct Touch;

pub fn input() -> Result<Box<dyn InputSink>> {
    Ok(Box::new(Touch))
}

impl InputSink for Touch {
    fn apply(&mut self, msg: InputMsg, _: Geometry) -> Result<()> {
        if !TOUCH.load(Ordering::Relaxed) {
            bail!("telefonda uzaktan dokunma izni kapalı, yalnızca izleyebilirsiniz");
        }
        post(match msg {
            InputMsg::Move { x, y } => format!("m{x} {y}"),
            InputMsg::Button { button, down, .. } => {
                let b = match button {
                    Button::Left => 0,
                    Button::Right | Button::Back => 1,
                    Button::Middle => 2,
                    Button::Forward => return Ok(()),
                };
                format!("b{b} {}", down as u8)
            }
            InputMsg::Scroll { dx, dy } => format!("s{dx} {dy}"),
            InputMsg::Tap { key, mods } => format!("k{} {}", code(key), bits(mods)),
            InputMsg::Text(t) => format!("t{t}"),
        });
        Ok(())
    }

    fn release_all(&mut self) {
        post("r".into());
    }
}

/// `super::key` ile aynı numaralar.
fn code(k: Key) -> i32 {
    match k {
        Key::Char(c) => c as i32,
        Key::F(n) => -100 - n as i32,
        Key::Enter => -1,
        Key::Tab => -2,
        Key::Backspace => -3,
        Key::Escape => -4,
        Key::Insert => -5,
        Key::Delete => -6,
        Key::Home => -7,
        Key::End => -8,
        Key::PageUp => -9,
        Key::PageDown => -10,
        Key::Left => -11,
        Key::Right => -12,
        Key::Up => -13,
        Key::Down => -14,
        Key::Meta => -15,
    }
}

fn bits(m: Mods) -> i32 {
    (m.command || m.ctrl) as i32 | (m.alt as i32) << 1 | (m.shift as i32) << 2
}

// ---- Pano ----

type OnCopy = Box<dyn Fn(String) + Send>;
static COPIED: Mutex<Option<OnCopy>> = Mutex::new(None);

pub fn clipboard(on_change: impl Fn(String) + Send + 'static) -> Sender<String> {
    *COPIED.lock().unwrap() = Some(Box::new(on_change));
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || rx.iter().for_each(|t| post(format!("c{t}"))));
    tx
}

/// Uzaktan Ctrl+C ile kopyalanan metin.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostCopied(mut env: JNIEnv, _: JClass, t: JString) {
    let t = text(&mut env, &t);
    if t.is_empty() || t.len() > crate::proto::MAX_CLIPBOARD {
        return;
    }
    if let Some(f) = &*COPIED.lock().unwrap() {
        f(t);
    }
}

// ---- Ses ----

static SOUND: Mutex<Option<Sender<Result<Vec<i16>, String>>>> = Mutex::new(None);

pub fn sound(stop: &AtomicBool, mut out: impl FnMut(&[i16]) + Send + 'static) -> Result<()> {
    let (tx, rx) = channel();
    *SOUND.lock().unwrap() = Some(tx);
    post("a1".into());
    while !stop.load(Ordering::Relaxed) {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(Ok(pcm)) => out(&pcm),
            Ok(Err(e)) => bail!(e),
            Err(RecvTimeoutError::Timeout) => {}
            // Yerini yeni bir dinleme aldı.
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
    post("a0".into());
    Ok(())
}

/// 48 kHz çift kanal ses; `n` eksiyse ses alınamıyor.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostSound(env: JNIEnv, _: JClass, pcm: JShortArray, n: jint) {
    let block = if n < 0 {
        Err("telefonda ses izni verilmemiş ya da Android sürümü eski (en az 10)".into())
    } else {
        let mut b = vec![0; n as usize];
        if env.get_short_array_region(&pcm, 0, &mut b).is_err() {
            return;
        }
        Ok(b)
    };
    if let Some(tx) = &*SOUND.lock().unwrap() {
        let _ = tx.send(block);
    }
}

// ---- Yönetim ----

fn with_host<T>(f: impl FnOnce(&Host) -> T) -> Option<T> {
    // Kilit, `f` durum değişikliğini bildirirken tutulmaz.
    let h = HOST.lock().unwrap().as_ref().map(|h| h.0.clone());
    h.map(|h| f(&h))
}

fn perms(storage: bool) -> Perms {
    Perms { browse: storage, ..Perms::ALL }
}

/// Paylaşımı açar: telefon ağda kimliğiyle bulunur olur.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostStart(
    mut env: JNIEnv,
    _: JClass,
    dir: JString,
    downloads: JString,
    name: JString,
    relay: JString,
    storage: jboolean,
) {
    let [dir, downloads, name, relay] = [&dir, &downloads, &name, &relay].map(|s| text(&mut env, s));
    stop();
    let storage = storage != 0;
    *SETUP.lock().unwrap() = Some(Setup { dir: dir.into(), downloads: downloads.into(), name, storage });
    JOBS.lock().unwrap().clear();
    let host = Host::new(random_password(), false, crate::p2p::or_builtin(&relay), true);
    // Dokunma izni sonradan açılabilir: kapalıyken nedenini `Touch` söyler.
    host.state.lock().unwrap().perms = perms(storage);
    *host.on_change.lock().unwrap() = Box::new(changed);
    *host.on_id.lock().unwrap() = Box::new(|id| {
        let save = || {
            let (token, old) = relay_identity()?;
            if old != Some(id) {
                let file = relay_file().context("paylaşım kapalı")?;
                crate::files::write_private(&file, &serde_json::to_vec(&(token, Some(id)))?)?;
            }
            Ok::<_, anyhow::Error>(())
        };
        if let Err(e) = save() {
            eprintln!("kimlik kaydedilemedi: {e:#}");
        }
    });
    let host = Arc::new(host);
    let task = runtime().spawn(host.clone().run());
    *HOST.lock().unwrap() = Some((host, task));
    changed();
}

fn stop() {
    let Some((host, task)) = HOST.lock().unwrap().take() else { return };
    // Süren oturum karşı tarafa haber vererek biter, bekleyen istek reddedilir.
    host.disconnect();
    host.update(|s| s.request = None);
    task.abort();
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostStop(_: JNIEnv, _: JClass) {
    stop();
    changed();
}

/// En çok `ms` bekler; iş yoksa null. İlk harf türüdür, gerisi ona aittir (bkz. `Share.run`).
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostNext(env: JNIEnv, _: JClass, ms: jint) -> jstring {
    let wait = Duration::from_millis(ms.max(0) as u64);
    let job = JOB.wait_timeout_while(JOBS.lock().unwrap(), wait, |j| j.is_empty()).unwrap().0.pop_front();
    job.and_then(|j| env.new_string(j).ok()).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

/// Paylaşımın durumu (JSON); kapalıysa null.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostState(env: JNIEnv, _: JClass) -> jstring {
    let json = with_host(|h| {
        let talk = h.can_chat();
        let s = h.state.lock().unwrap();
        let (net, id, why) = match &s.relay {
            RelayStatus::Off => ("off", None, ""),
            RelayStatus::Connecting => ("connecting", None, ""),
            RelayStatus::Online(id) => ("online", Some(format_id(*id)), ""),
            RelayStatus::Failed(e) => ("failed", None, e.as_str()),
        };
        serde_json::json!({
            "net": net,
            "id": id,
            "why": why,
            "password": s.password,
            "request": s.request.as_ref().map(|r| serde_json::json!({
                "name": r.name,
                "address": r.address,
                "left": APPROVAL_TIMEOUT.saturating_sub(r.at.elapsed()).as_secs(),
            })),
            "active": s.active.as_ref().map(|a| serde_json::json!({
                "name": a.name,
                "address": a.address,
                "seconds": a.since.elapsed().as_secs(),
            })),
            "chat": s.chat,
            "talk": talk,
        })
        .to_string()
    });
    json.and_then(|j| env.new_string(j).ok()).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostAnswer(_: JNIEnv, _: JClass, yes: jboolean) {
    with_host(|h| {
        if let Some(r) = h.update(|s| s.request.take()) {
            let _ = r.reply.send(yes != 0);
        }
    });
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostKick(_: JNIEnv, _: JClass) {
    with_host(|h| h.disconnect());
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostPassword(_: JNIEnv, _: JClass) {
    with_host(|h| h.update(|s| s.password = random_password()));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostSay(mut env: JNIEnv, _: JClass, t: JString) {
    let t = text(&mut env, &t);
    with_host(|h| h.say(&t));
}

/// Uzaktan dokunma izni açıldı ya da kapandı.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_hostTouch(_: JNIEnv, _: JClass, on: jboolean) {
    TOUCH.store(on != 0, Ordering::Relaxed);
    changed();
}
