//! Android uygulamasının çekirdeği. Java tarafındaki karşılığı: `com.rivadesk.app.Core`.
use crate::clip;
use crate::proto::{Button, InputMsg, Key, Mods, Quality, ToHost};
use crate::viewer::{Session, Status, Update};
use jni::objects::{JClass, JObject, JString};
use jni::sys::{jboolean, jint, jlong, jstring};
use jni::JNIEnv;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

struct Live {
    /// Kapanmış oturuma ait gecikmiş çağrıları ayırt eder.
    id: jlong,
    session: Session,
    updates: VecDeque<Update>,
    dirty: Arc<AtomicBool>,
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
) -> jlong {
    let [address, password, relay, name] = [&address, &password, &relay, &name].map(|s| text(&mut env, s));
    let relay = crate::p2p::or_builtin(&relay);
    let dirty = Arc::new(AtomicBool::new(true));
    let d = dirty.clone();
    let wake = move || d.store(true, Ordering::Release);
    let session = Session::start(runtime().handle(), address, password, relay, name, wake);
    let mut next = NEXT.lock().unwrap();
    *next += 1;
    *LIVE.lock().unwrap() = Some(Live { id: *next, session, updates: VecDeque::new(), dirty });
    *next
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_stop(_: JNIEnv, _: JClass, id: jlong) {
    let mut live = LIVE.lock().unwrap();
    if live.as_ref().is_some_and(|l| l.id == id) {
        *live = None;
    }
}

/// Durum değiştiyse JSON, değişmediyse null.
#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_poll(env: JNIEnv, _: JClass, id: jlong) -> jstring {
    let json = with(id, |l| {
        if !l.dirty.swap(false, Ordering::AcqRel) {
            return None;
        }
        let mut s = l.session.state.lock().unwrap();
        let updates = std::mem::take(&mut s.updates);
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
    with(id, |l| l.session.send_file(p));
}

#[no_mangle]
extern "system" fn Java_com_rivadesk_app_Core_clipboard(mut env: JNIEnv, _: JClass, t: JString) {
    let t = text(&mut env, &t);
    if !t.is_empty() && t.len() <= crate::proto::MAX_CLIPBOARD {
        clip::outgoing(t);
    }
}
