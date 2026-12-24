//! Bildirim alanı simgesi: pencere kapalıyken program bağlantı kabul etmeyi ve haber vermeyi sürdürür.
use std::sync::mpsc::Sender;

#[derive(Clone, Copy, PartialEq, Debug)]
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub enum Event {
    Open,
    Quit,
}

/// Bırakılınca simge kalkar.
pub struct Tray(#[allow(dead_code)] imp::Icon);

impl Tray {
    /// Masaüstünde simge yeri yoksa (ör. eklentisiz GNOME) `None`: o zaman pencere kapanınca program da kapanır.
    pub fn new(tx: Sender<Event>, wake: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        match imp::Icon::new(tx, Box::new(wake)) {
            Ok(i) => Some(Self(i)),
            Err(e) => {
                eprintln!("bildirim alanı simgesi yok: {e}");
                None
            }
        }
    }
}

type Wake = Box<dyn Fn() + Send + Sync>;

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use ksni::blocking::TrayMethods;

    pub struct Icon(ksni::blocking::Handle<Item>);
    impl Icon {
        pub fn new(tx: Sender<Event>, wake: Wake) -> Result<Self, String> {
            Item { tx, wake }.spawn().map(Self).map_err(|e| e.to_string())
        }
    }
    impl Drop for Icon {
        fn drop(&mut self) {
            self.0.shutdown();
        }
    }

    struct Item {
        tx: Sender<Event>,
        wake: Wake,
    }
    impl Item {
        fn tell(&self, e: Event) {
            let _ = self.tx.send(e);
            (self.wake)();
        }
    }
    impl ksni::Tray for Item {
        fn id(&self) -> String {
            "rivadesk".into()
        }
        fn title(&self) -> String {
            "Riva Desk".into()
        }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            let img = image::load_from_memory(include_bytes!("../../../assets/icons/48.png"));
            let Ok(img) = img.map(|i| i.into_rgba8()) else { return vec![] };
            let argb = img.pixels().flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
            vec![ksni::Icon { width: img.width() as i32, height: img.height() as i32, data: argb }]
        }
        fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
            self.tell(Event::Open);
        }
        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            let item = |label: &str, e| {
                let activate = Box::new(move |t: &mut Self, _: Option<String>| t.tell(e));
                ksni::menu::StandardItem { label: label.into(), activate, ..Default::default() }.into()
            };
            vec![item("Riva Desk'i aç", Event::Open), item("Çık", Event::Quit)]
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    pub struct Icon(#[allow(dead_code)] TrayIcon);
    impl Icon {
        pub fn new(tx: Sender<Event>, wake: Wake) -> Result<Self, String> {
            let img = image::load_from_memory(include_bytes!("../../../assets/icons/32.png")).map_err(|e| e.to_string())?;
            let img = img.into_rgba8();
            let (w, h) = img.dimensions();
            let icon = tray_icon::Icon::from_rgba(img.into_raw(), w, h).map_err(|e| e.to_string())?;
            let menu = Menu::new();
            let (open, quit) = (MenuItem::with_id("ac", "Riva Desk'i aç", true, None), MenuItem::with_id("cik", "Çık", true, None));
            menu.append_items(&[&open, &quit]).map_err(|e| e.to_string())?;
            let tell = std::sync::Arc::new(move |e| {
                let _ = tx.send(e);
                wake();
            });
            // Dinleyici bir kez kurulabilir; simge kapatılıp açılınca da aynı adlarla çalışır.
            let t = tell.clone();
            MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
                t(if e.id == "ac" { Event::Open } else { Event::Quit });
            })));
            TrayIconEvent::set_event_handler(Some(move |e| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                    tell(Event::Open);
                }
            }));
            TrayIconBuilder::new()
                .with_tooltip("Riva Desk")
                .with_icon(icon)
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .build()
                .map(Self)
                .map_err(|e| e.to_string())
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::*;
    pub struct Icon;
    impl Icon {
        pub fn new(_: Sender<Event>, _: Wake) -> Result<Self, String> {
            Err("bu sistemde pencere kapanınca program da kapanır".into())
        }
    }
}
