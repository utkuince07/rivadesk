//! Metin panosunu iki yönde eşitler.
#[cfg(not(target_os = "android"))]
use crate::proto::MAX_CLIPBOARD;
#[cfg(not(target_os = "android"))]
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::{channel, Sender};
#[cfg(not(target_os = "android"))]
use std::time::Duration;

/// Pano iş parçacığını başlatır. Yerel değişiklikler `on_change` ile bildirilir;
/// dönen gönderici panoya yazar ve bırakıldığında iş parçacığı sonlanır.
/// Oturum öncesinde panoda bulunan içerik gönderilmez.
#[cfg(not(target_os = "android"))]
pub fn spawn(on_change: impl Fn(String) + Send + 'static) -> Sender<String> {
    let (tx, rx) = channel::<String>();
    std::thread::spawn(move || {
        let mut cb = match arboard::Clipboard::new() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("pano kullanılamıyor: {e}");
                return;
            }
        };
        let mut last = cb.get_text().unwrap_or_default();
        loop {
            match rx.recv_timeout(Duration::from_millis(400)) {
                Ok(t) => {
                    if t != last && cb.set_text(t.clone()).is_ok() {
                        last = t;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if let Ok(t) = cb.get_text() {
                        if t != last {
                            last = t.clone();
                            if !t.is_empty() && t.len() <= MAX_CLIPBOARD {
                                on_change(t);
                            }
                        }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    tx
}

/// Android panosuna yalnızca Java tarafı erişebilir. Uzaktan gelen metin `incoming`
/// ile alınır, telefonda kopyalanan metin `outgoing` ile bildirilir.
#[cfg(target_os = "android")]
mod phone {
    use super::*;
    use std::sync::mpsc::Receiver;
    use std::sync::Mutex;

    type OnChange = Box<dyn Fn(String) + Send>;
    static SESSION: Mutex<Option<(Receiver<String>, OnChange)>> = Mutex::new(None);

    pub fn spawn(on_change: impl Fn(String) + Send + 'static) -> Sender<String> {
        let (tx, rx) = channel();
        *SESSION.lock().unwrap() = Some((rx, Box::new(on_change)));
        tx
    }

    pub fn incoming() -> Option<String> {
        SESSION.lock().unwrap().as_ref()?.0.try_iter().last()
    }

    pub fn outgoing(text: String) {
        if let Some((_, f)) = &*SESSION.lock().unwrap() {
            f(text);
        }
    }
}
#[cfg(target_os = "android")]
pub use phone::{incoming, outgoing, spawn};
