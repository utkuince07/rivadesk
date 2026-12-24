//! Tek kopya: program zaten açıksa ikinci açılış var olan pencereyi öne getirir.
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::Duration;

const OK: &[u8] = b"tamam";

fn talk(note: &str) -> Option<()> {
    let (port, key) = note.split_once(' ')?;
    let at = (Ipv4Addr::LOCALHOST, port.parse().ok()?).into();
    let mut s = TcpStream::connect_timeout(&at, Duration::from_millis(400)).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(800))).ok()?;
    s.write_all(key.as_bytes()).ok()?;
    let mut answer = [0; OK.len()];
    s.read_exact(&mut answer).ok()?;
    (answer == OK).then_some(())
}

/// Çalışan kopyaya haber verir; verebildiyse bu kopya kapanmalıdır.
pub fn hand_over() -> bool {
    let Ok(p) = crate::config::instance_path() else { return false };
    std::fs::read_to_string(p).ok().and_then(|n| talk(&n)).is_some()
}

/// Sonraki açılışları dinler; her birinde `show` çağrılır.
pub fn listen(show: impl Fn() + Send + 'static) {
    let start = || -> anyhow::Result<()> {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let key = crate::relay::hex(&rand::random::<[u8; 16]>());
        let note = format!("{} {key}", l.local_addr()?.port());
        crate::config::write_private(&crate::config::instance_path()?, note.as_bytes())?;
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
                let mut got = [0; 32];
                if s.read_exact(&mut got).is_ok() && got == key.as_bytes() {
                    let _ = s.write_all(OK);
                    show();
                }
            }
        });
        Ok(())
    };
    if let Err(e) = start() {
        eprintln!("tek kopya denetimi kapalı: {e:#}");
    }
}
