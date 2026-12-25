//! Uzaktan gelen fare ve klavye olaylarının uygulanması.
use crate::capture::Geometry;
use crate::proto::{Button, InputMsg, Key, Mods};
use anyhow::{anyhow, Result};
use enigo::{Axis, Coordinate, Direction, Enigo, Keyboard, Mouse, Settings};

pub trait InputSink {
    fn apply(&mut self, msg: InputMsg, screen: Geometry) -> Result<()>;
    /// Bağlantı koparsa basılı kalan her şeyi bırakır.
    fn release_all(&mut self);
}

/// Bu oturumda çalışan girdi yolu.
pub fn open() -> Result<Box<dyn InputSink>> {
    #[cfg(target_os = "linux")]
    if crate::wayland::active() {
        return Ok(Box::new(crate::wayland::PortalInput::new()?));
    }
    #[cfg(target_os = "macos")]
    return Ok(Box::new(main_thread::MainInput::new()?));
    #[cfg(windows)]
    return Ok(Box::new(crate::service::Input::new()?));
    #[cfg(not(any(windows, target_os = "macos")))]
    Ok(Box::new(RealInput::new()?))
}

/// macOS klavye düzenini yalnızca ana iş parçacığından okutur; başka yerden
/// çağrılırsa programı kapatır. Bu yüzden bütün girdi oraya taşınır.
#[cfg(target_os = "macos")]
mod main_thread {
    use super::*;
    use std::cell::RefCell;

    thread_local!(static INPUT: RefCell<Option<RealInput>> = const { RefCell::new(None) });

    fn on_main<T: Send>(f: impl FnOnce(&mut Option<RealInput>) -> T + Send) -> T {
        let mut out = None;
        dispatch2::DispatchQueue::main().exec_sync(|| {
            out = Some(INPUT.with(|i| f(&mut i.borrow_mut())));
        });
        out.expect("exec_sync işi bitirmeden dönmez")
    }

    pub struct MainInput(());
    impl MainInput {
        pub fn new() -> Result<Self> {
            on_main(|i| {
                *i = Some(RealInput::new()?);
                Ok(Self(()))
            })
        }
    }
    impl InputSink for MainInput {
        fn apply(&mut self, msg: InputMsg, screen: Geometry) -> Result<()> {
            on_main(|i| i.as_mut().map_or(Ok(()), |i| i.apply(msg, screen)))
        }
        fn release_all(&mut self) {
            on_main(|i| {
                if let Some(mut i) = i.take() {
                    i.release_all();
                }
            });
        }
    }
}

pub struct RealInput {
    enigo: Enigo,
    held: Vec<(Button, Mods)>,
}

impl RealInput {
    pub fn new() -> Result<Self> {
        let enigo = Enigo::new(&Settings { linux_delay: 2, ..Default::default() })
            .map_err(|e| anyhow!("girdi aygıtı açılamadı: {e}"))?;
        Ok(Self { enigo, held: vec![] })
    }

    /// İstenen tuşlara basar; hata olursa basılanları geri bırakır.
    fn mods(&mut self, m: Mods, dir: Direction) -> Result<()> {
        let mac = cfg!(target_os = "macos");
        let list = [
            (m.ctrl || (m.command && !mac), enigo::Key::Control),
            (m.command && mac, enigo::Key::Meta),
            (m.alt, enigo::Key::Alt),
            (m.shift, enigo::Key::Shift),
        ];
        let mut result = Ok(());
        for (_, k) in list.into_iter().filter(|(on, _)| *on) {
            if let Err(e) = self.enigo.key(k, dir) {
                result = Err(e.into());
            }
        }
        if result.is_err() && dir == Direction::Press {
            let _ = self.mods(m, Direction::Release);
        }
        result
    }

    fn button(&mut self, b: Button, dir: Direction) -> Result<()> {
        let b = match b {
            Button::Left => enigo::Button::Left,
            Button::Right => enigo::Button::Right,
            Button::Middle => enigo::Button::Middle,
            #[cfg(not(target_os = "macos"))]
            Button::Back => enigo::Button::Back,
            #[cfg(not(target_os = "macos"))]
            Button::Forward => enigo::Button::Forward,
            #[cfg(target_os = "macos")]
            Button::Back | Button::Forward => return Ok(()),
        };
        Ok(self.enigo.button(b, dir)?)
    }

    fn release(&mut self, button: Button) -> Result<()> {
        let Some(i) = self.held.iter().position(|(b, _)| *b == button) else {
            return Ok(());
        };
        let (_, mods) = self.held.remove(i);
        let r = self.button(button, Direction::Release);
        self.mods(mods, Direction::Release)?;
        r
    }
}

pub fn to_screen(x: u16, y: u16, g: Geometry) -> (i32, i32) {
    let f = |n: u16, len: u32| {
        (n as u64 * len.saturating_sub(1) as u64 + 32767) as i64 / 65535
    };
    (g.x + f(x, g.w) as i32, g.y + f(y, g.h) as i32)
}

impl InputSink for RealInput {
    fn apply(&mut self, msg: InputMsg, screen: Geometry) -> Result<()> {
        match msg {
            InputMsg::Move { x, y } => {
                let (x, y) = to_screen(x, y, screen);
                self.enigo.move_mouse(x, y, Coordinate::Abs)?;
            }
            InputMsg::Button { button, down: true, mods } => {
                self.release(button)?;
                self.mods(mods, Direction::Press)?;
                self.held.push((button, mods));
                self.button(button, Direction::Press)?;
            }
            InputMsg::Button { button, down: false, .. } => self.release(button)?,
            InputMsg::Scroll { dx, dy } => {
                let clamp = |v: i16| v.clamp(-50, 50) as i32;
                if dy != 0 {
                    self.enigo.scroll(clamp(dy), Axis::Vertical)?;
                }
                if dx != 0 {
                    self.enigo.scroll(clamp(dx), Axis::Horizontal)?;
                }
            }
            InputMsg::Tap { key, mods } => {
                let Some(key) = map_key(key) else { return Ok(()) };
                self.mods(mods, Direction::Press)?;
                let r = self.enigo.key(key, Direction::Click);
                self.mods(mods, Direction::Release)?;
                r?;
            }
            InputMsg::Text(t) => self.enigo.text(&t)?,
        }
        Ok(())
    }

    fn release_all(&mut self) {
        while let Some(&(b, _)) = self.held.first() {
            let _ = self.release(b);
        }
    }
}

fn map_key(k: Key) -> Option<enigo::Key> {
    use enigo::Key as E;
    Some(match k {
        Key::Char(c) => E::Unicode(c),
        Key::F(n) => {
            const F: [E; 12] = [
                E::F1, E::F2, E::F3, E::F4, E::F5, E::F6, E::F7, E::F8, E::F9, E::F10, E::F11,
                E::F12,
            ];
            *F.get((n as usize).checked_sub(1)?)?
        }
        Key::Enter => E::Return,
        Key::Tab => E::Tab,
        Key::Backspace => E::Backspace,
        Key::Escape => E::Escape,
        #[cfg(not(target_os = "macos"))]
        Key::Insert => E::Insert,
        #[cfg(target_os = "macos")]
        Key::Insert => return None,
        Key::Delete => E::Delete,
        Key::Home => E::Home,
        Key::End => E::End,
        Key::PageUp => E::PageUp,
        Key::PageDown => E::PageDown,
        Key::Left => E::LeftArrow,
        Key::Right => E::RightArrow,
        Key::Up => E::UpArrow,
        Key::Down => E::DownArrow,
        Key::Meta => E::Meta,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_map_to_corners() {
        let g = Geometry { x: -1920, y: 100, w: 1920, h: 1080 };
        assert_eq!(to_screen(0, 0, g), (-1920, 100));
        assert_eq!(to_screen(65535, 65535, g), (-1, 1179));
    }
}
