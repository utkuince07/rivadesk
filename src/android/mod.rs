//! Android uygulamasının çekirdeği. Java tarafındaki karşılığı: `com.rivadesk.app.Core`.
pub mod share;

use crate::clip;
use crate::proto::{Button, InputMsg, Key, Mods, Power, Quality, ToHost};
use crate::viewer::{Session, Status, Update};
use jni::objects::{JClass, JObject, JShortArray, JString};
use jni::sys::{jboolean, jint, jlong, jstring};
use jni::JNIEnv;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

struct Live {
    /// Kapanmış oturuma ait gecikmiş çağrıları ayırt eder.
    id: jlong,
    session: Session,
    updates: VecDeque<Update>,
    dirty: Arc<AtomicBool>,
    /// Java'ya en son verilen durum (`ViewState::rev`).
    seen: Option<u64>,
}

/// Oturumda çizilecek ya da gösterilecek bir şey oldu.
static WOKEN: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

fn wake() {
    drop(WOKEN.0.lock().unwrap());
    WOKEN.1.notify_all();
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static NEXT: Mutex<jlong> = Mutex::new(1);

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Runtime::new().expect("iş parçacıkları başlatılamadı"))
}

fn text(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

fn with<T>(id: jlong, f: impl FnOnce(&mut Live) -> T) -> Option<T> {
    LIVE.lock().unwrap().as_mut().filter(|l| l.id == id).map(f)
}

fn send(id: jlong, m: ToHost) {
    with(id, |l| l.session.send(m));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_check<'a>(mut env: JNIEnv<'a>, _: JClass, address: JString) -> jstring {
    // Adres geçerliyse tek biçimi, değilse başında '!' olan hata.
    let a = text(&mut env, &address);
    let r = match crate::proto::parse_target(&a) {
        Ok(crate::proto::Target::Id(id)) => id.to_string(),
        Ok(crate::proto::Target::Direct(_)) => a.trim().to_string(),
        Err(e) => format!("!{e}"),
    };
    env.new_string(r).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_init(env: JNIEnv, _: JClass, app: JObject) {
    // Sistemin DNS sunucuları yalnızca Java üzerinden okunabiliyor.
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let (Ok(vm), Ok(app)) = (env.get_java_vm(), env.new_global_ref(&app)) else { return };
        // SAFETY: JavaVM süreç boyunca yaşar; genel başvuru bilerek hiç bırakılmaz.
        unsafe { iroh::dns::install_android_jni_context(vm.get_java_vm_pointer().cast(), app.as_raw().cast()) };
        std::mem::forget(app);
    });
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_start(
    mut env: JNIEnv,
    _: JClass,
    address: JString,
    password: JString,
    relay: JString,
    name: JString,
    downloads: JString,
) -> jlong {
    let [address, password, relay, name, downloads] = [&address, &password, &relay, &name, &downloads].map(|s| text(&mut env, s));
    let relay = crate::p2p::or_builtin(&relay);
    let dirty = Arc::new(AtomicBool::new(true));
    let d = dirty.clone();
    let wake = move || {
        d.store(true, Ordering::Release);
        wake();
    };
    let session = Session::start(runtime().handle(), address, password, relay, name, downloads.into(), wake);
    let mut next = NEXT.lock().unwrap();
    *next += 1;
    *LIVE.lock().unwrap() = Some(Live { id: *next, session, updates: VecDeque::new(), dirty, seen: None });
    *next
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_stop(_: JNIEnv, _: JClass, id: jlong) {
    let mut live = LIVE.lock().unwrap();
    if live.as_ref().is_some_and(|l| l.id == id) {
        *live = None;
    }
    drop(live);
    wake();
}

/// Yeni bir şey olana kadar bekler; oturum kapandıysa `false`.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_await(_: JNIEnv, _: JClass, id: jlong) -> jboolean {
    let mut g = WOKEN.0.lock().unwrap();
    loop {
        match with(id, |l| l.dirty.load(Ordering::Acquire)) {
            None => return 0,
            Some(true) => return 1,
            Some(false) => g = WOKEN.1.wait(g).unwrap(),
        }
    }
}

/// Gelen kareleri `draw` için sıraya koyar. Durum değiştiyse JSON, değişmediyse null.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_poll(env: JNIEnv, _: JClass, id: jlong) -> jstring {
    let json = with(id, |l| {
        if !l.dirty.swap(false, Ordering::AcqRel) {
            return None;
        }
        let mut s = l.session.state.lock().unwrap();
        let updates = std::mem::take(&mut s.updates);
        // Karelerde değişmeyen durumu yeniden yazıp okumak pil harcar.
        if l.seen.replace(s.rev) == Some(s.rev) {
            drop(s);
            l.updates.extend(updates);
            return None;
        }
        let (status, why) = match &s.status {
            Status::Connecting => ("connecting", String::new()),
            Status::WaitingApproval => ("waiting", String::new()),
            Status::Active => ("active", String::new()),
            Status::Reconnecting(n, e) => ("reconnecting", format!("{e} ({n}. deneme)")),
            Status::Ended(e) => ("ended", e.clone()),
        };
        let notices: Vec<String> = std::mem::take(&mut s.notices).into_iter().map(|(_, t)| t).collect();
        let json = serde_json::json!({
            "status": status,
            "why": why,
            "name": s.info.as_ref().map(|i| &i.name),
            "os": s.info.as_ref().map(|i| &i.os),
            "monitors": s.info.as_ref().map(|i| &i.monitors),
            "notices": notices,
            "latency": s.latency.map(|d| d.as_millis() as u64),
            "upload": s.upload.as_ref().map(|(n, _)| n),
            "progress": s.upload.as_ref().map(|(_, r)| r),
            "clipboard": clip::incoming(),
            "modern": s.features.is_some(),
            "chat": s.chat,
            "listing": s.listing.take(),
            "download": s.download.as_ref().map(|d| &d.0),
            "got": s.download.as_ref().map(|d| d.1 as f64 / d.2.max(1) as f64),
            "saved": std::mem::take(&mut s.saved),
        });
        // Bağlantı koptuysa eski kareler çizilmesin ve onaylanmasın.
        if matches!(s.status, Status::Reconnecting(..)) {
            l.updates.clear();
        }
        drop(s);
        l.updates.extend(updates);
        Some(json.to_string())
    })
    .flatten();
    json.and_then(|j| env.new_string(j).ok()).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

#[link(name = "jnigraphics")]
extern "C" {
    fn AndroidBitmap_getInfo(env: *mut jni::sys::JNIEnv, bitmap: jni::sys::jobject, info: *mut BitmapInfo) -> i32;
    fn AndroidBitmap_lockPixels(env: *mut jni::sys::JNIEnv, bitmap: jni::sys::jobject, px: *mut *mut u8) -> i32;
    fn AndroidBitmap_unlockPixels(env: *mut jni::sys::JNIEnv, bitmap: jni::sys::jobject) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct BitmapInfo {
    width: u32,
    height: u32,
    stride: u32,
    format: i32,
    flags: u32,
}
const RGBA_8888: i32 = 1;

/// Bekleyen kareleri bitmap'e işler. 0: değişiklik yok, 1: çizildi,
/// diğer: `genişlik << 32 | yükseklik` boyunda yeni bitmap ile yeniden çağrılmalı.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_draw(env: JNIEnv, _: JClass, id: jlong, bitmap: JObject) -> jlong {
    with(id, |l| {
        if l.updates.is_empty() {
            return 0;
        }
        let env = env.get_raw();
        let mut info = BitmapInfo::default();
        let mut px: *mut u8 = std::ptr::null_mut();
        if !bitmap.is_null() {
            // GÜVENLİK: env bu çağrıya ait, bitmap çağıranın yerel başvurusu.
            let ok = unsafe {
                AndroidBitmap_getInfo(env, bitmap.as_raw(), &mut info) == 0
                    && info.format == RGBA_8888
                    && AndroidBitmap_lockPixels(env, bitmap.as_raw(), &mut px) == 0
            };
            if !ok {
                // Kilitlenemeyen bitmap yokmuş gibi davranılır.
                info = BitmapInfo::default();
                px = std::ptr::null_mut();
            }
        }
        let (w, h, stride) = (info.width as usize, info.height as usize, info.stride as usize);
        let mut result = 0;
        while let Some(u) = l.updates.pop_front() {
            match u {
                Update::Resize { w: nw, h: nh } => {
                    if px.is_null() || (nw, nh) != (w, h) {
                        l.updates.push_front(Update::Resize { w: nw, h: nh });
                        result = ((nw as jlong) << 32) | nh as jlong;
                        break;
                    }
                }
                Update::Patch { x, y, w: pw, h: ph, rgba } => {
                    if px.is_null() || x + pw > w || y + ph > h || rgba.len() != pw * ph * 4 {
                        continue;
                    }
                    for (row, src) in rgba.chunks_exact(pw * 4).enumerate() {
                        // GÜVENLİK: bölge yukarıda bitmap sınırlarıyla karşılaştırıldı.
                        unsafe {
                            let dst = px.add((y + row) * stride + x * 4);
                            std::ptr::copy_nonoverlapping(src.as_ptr(), dst, src.len());
                        }
                    }
                    result = 1;
                }
                Update::FrameEnd(n) => l.session.send(ToHost::Ack(n)),
            }
        }
        if !px.is_null() {
            // GÜVENLİK: yukarıda başarıyla kilitlendi.
            unsafe { AndroidBitmap_unlockPixels(env, bitmap.as_raw()) };
        }
        result
    })
    .unwrap_or(0)
}

/// Java'daki `Core.CTRL | ALT | SHIFT` bitleri.
fn mods(bits: jint) -> Mods {
    Mods { command: bits & 1 != 0, ctrl: false, alt: bits & 2 != 0, shift: bits & 4 != 0 }
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_move(_: JNIEnv, _: JClass, id: jlong, x: jint, y: jint) {
    let c = |v: jint| v.clamp(0, 65535) as u16;
    send(id, ToHost::Input(InputMsg::Move { x: c(x), y: c(y) }));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_button(
    _: JNIEnv,
    _: JClass,
    id: jlong,
    button: jint,
    down: jboolean,
    bits: jint,
) {
    let button = match button {
        0 => Button::Left,
        1 => Button::Right,
        _ => Button::Middle,
    };
    send(id, ToHost::Input(InputMsg::Button { button, down: down != 0, mods: mods(bits) }));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_scroll(_: JNIEnv, _: JClass, id: jlong, dx: jint, dy: jint) {
    let c = |v: jint| v.clamp(-50, 50) as i16;
    send(id, ToHost::Input(InputMsg::Scroll { dx: c(dx), dy: c(dy) }));
}

/// `code`: pozitifse Unicode karakter, negatifse özel tuş.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_key(_: JNIEnv, _: JClass, id: jlong, code: jint, bits: jint) {
    let key = match code {
        -1 => Key::Enter,
        -2 => Key::Tab,
        -3 => Key::Backspace,
        -4 => Key::Escape,
        -5 => Key::Insert,
        -6 => Key::Delete,
        -7 => Key::Home,
        -8 => Key::End,
        -9 => Key::PageUp,
        -10 => Key::PageDown,
        -11 => Key::Left,
        -12 => Key::Right,
        -13 => Key::Up,
        -14 => Key::Down,
        -15 => Key::Meta,
        -112..=-101 => Key::F((-100 - code) as u8),
        c => match u32::try_from(c).ok().and_then(char::from_u32) {
            Some(c) => Key::Char(c),
            None => return,
        },
    };
    send(id, ToHost::Input(InputMsg::Tap { key, mods: mods(bits) }));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_text(mut env: JNIEnv, _: JClass, id: jlong, t: JString) {
    let t = text(&mut env, &t);
    if !t.is_empty() {
        send(id, ToHost::Input(InputMsg::Text(t)));
    }
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_quality(_: JNIEnv, _: JClass, id: jlong, q: jint) {
    let q = [Quality::Fast, Quality::Balanced, Quality::Best][q.clamp(0, 2) as usize];
    send(id, ToHost::Quality(q));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_monitor(_: JNIEnv, _: JClass, id: jlong, m: jint) {
    send(id, ToHost::Monitor(m.clamp(0, 255) as u8));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_file(mut env: JNIEnv, _: JClass, id: jlong, path: JString) {
    let p = PathBuf::from(text(&mut env, &path));
    with(id, |l| l.session.files.send(p, ""));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_clipboard(mut env: JNIEnv, _: JClass, t: JString) {
    let t = text(&mut env, &t);
    if !t.is_empty() && t.len() <= crate::proto::MAX_CLIPBOARD {
        clip::outgoing(t);
    }
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_limit(_: JNIEnv, _: JClass, id: jlong, n: jint) {
    send(id, ToHost::Limit(n.clamp(0, 16384) as u16));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_sound(_: JNIEnv, _: JClass, id: jlong, on: jboolean) {
    send(id, ToHost::Sound(on != 0));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_rate(_: JNIEnv, _: JClass, id: jlong, n: jint) {
    send(id, ToHost::Rate(n.clamp(0, 255) as u8));
}

/// Gelen sesi `out` dizisine aktarır; yazılan örnek sayısını döner. Ses yoksa yarım saniye bekler.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_pcm(env: JNIEnv, _: JClass, id: jlong, out: JShortArray) -> jint {
    let room = env.get_array_length(&out).unwrap_or(0) as usize;
    // Beklerken oturumun kilidi tutulmaz.
    let part = with(id, |l| l.session.state.clone()).map(|state| {
        let quiet = |s: &mut crate::viewer::ViewState| s.sound.is_empty();
        let wait = Duration::from_millis(500);
        let mut s = crate::viewer::HEARD.wait_timeout_while(state.lock().unwrap(), wait, quiet).unwrap().0;
        let n = s.sound.len().min(room);
        s.sound.drain(..n).collect::<Vec<_>>()
    });
    match part {
        Some(p) if !p.is_empty() && env.set_short_array_region(&out, 0, &p).is_ok() => p.len() as jint,
        _ => 0,
    }
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_chat(mut env: JNIEnv, _: JClass, id: jlong, t: JString) {
    let t = text(&mut env, &t);
    with(id, |l| l.session.chat(&t));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_power(_: JNIEnv, _: JClass, id: jlong, p: jint) {
    send(id, ToHost::Power([Power::Lock, Power::Restart, Power::ShutDown][p.clamp(0, 2) as usize]));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_list(mut env: JNIEnv, _: JClass, id: jlong, path: JString) {
    let path = text(&mut env, &path);
    send(id, ToHost::List(path));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_get(mut env: JNIEnv, _: JClass, id: jlong, path: JString) {
    let path = text(&mut env, &path);
    send(id, ToHost::Get(path));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_cancel(_: JNIEnv, _: JClass, id: jlong) {
    with(id, |l| l.session.cancel_files());
}

/// Bekler. Yeni sürüm varsa JSON, yoksa boş, hata olursa başında '!' olan metin.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_update(env: JNIEnv, _: JClass) -> jstring {
    let r = match runtime().block_on(crate::update::check()) {
        Ok(Some(u)) => serde_json::to_string(&u).unwrap_or_default(),
        Ok(None) => String::new(),
        Err(e) => format!("!{e:#}"),
    };
    env.new_string(r).map_or(std::ptr::null_mut(), |s| s.into_raw())
}

/// Bekler. `package`: `update` yanıtındaki paket. Başarılıysa boş, değilse hata metni.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_fetch(
    mut env: JNIEnv,
    _: JClass,
    package: JString,
    to: JString,
) -> jstring {
    let (package, to) = (text(&mut env, &package), text(&mut env, &to));
    let r = serde_json::from_str(&package).map_err(Into::into).and_then(|p| {
        runtime().block_on(crate::update::download(&p, to.as_ref(), |_| {}))
    });
    let r = r.err().map(|e: anyhow::Error| format!("{e:#}")).unwrap_or_default();
    env.new_string(r).map_or(std::ptr::null_mut(), |s| s.into_raw())
}
