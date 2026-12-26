//! Pencere programı ile Windows hizmetinin yardımcısı arasındaki konuşma (bkz. `service`).
//! Kare pikselleri buradan geçmez; paylaşılan bellektedir.
use crate::capture::Geometry;
use crate::proto::InputMsg;
use anyhow::{ensure, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{Read, Write};

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Ask {
    Monitors,
    /// `wait`: değişiklik için beklenecek milisaniye.
    Grab { monitor: u32, wait: u32 },
    Input(InputMsg, Geometry),
    /// Basılı kalan her şeyi bırak.
    Release,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Reply {
    Done,
    Failed(String),
    Monitors(Vec<String>),
    /// Ekran değişmedi.
    Same,
    Frame(Frame),
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub bgra: bool,
    pub geometry: Geometry,
    /// Yeni paylaşılan bellek: isteyen tarafın tanıtıcısı ve boyutu. Yoksa öncekiyle sürer.
    pub map: Option<(u64, u64)>,
}

/// En büyük ileti; pano büyüklüğündeki yazılar sığar.
const MAX: usize = 32 << 20;

pub fn send(to: &mut impl Write, m: &impl Serialize) -> Result<()> {
    let body = postcard::to_stdvec(m)?;
    ensure!(body.len() <= MAX, "ileti çok büyük");
    // Tek yazma: karşı taraf boyuttan sonra bir daha beklemesin.
    let mut all = (body.len() as u32).to_le_bytes().to_vec();
    all.extend(body);
    Ok(to.write_all(&all)?)
}

/// `None`: karşı taraf iletiler arasında kapandı.
pub fn receive<T: DeserializeOwned>(from: &mut impl Read) -> Result<Option<T>> {
    let mut head = [0; 4];
    match from.read_exact(&mut head) {
        Err(e) if matches!(e.kind(), std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::BrokenPipe) => return Ok(None),
        r => r?,
    }
    let len = u32::from_le_bytes(head) as usize;
    ensure!(len <= MAX, "ileti çok büyük");
    let mut body = Vec::new();
    from.take(len as u64).read_to_end(&mut body)?;
    ensure!(body.len() == len, "ileti yarım kaldı");
    Ok(Some(postcard::from_bytes(&body)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_and_bad_ones_are_refused() {
        let g = Geometry { x: -1920, y: 3, w: 1920, h: 1080 };
        let list = [
            Ask::Monitors,
            Ask::Grab { monitor: 2, wait: 16 },
            Ask::Input(InputMsg::Text("şifre€😀".into()), g),
            Ask::Release,
        ];
        let mut wire = vec![];
        list.iter().for_each(|m| send(&mut wire, m).unwrap());
        let mut r = &wire[..];
        for m in &list {
            assert_eq!(receive::<Ask>(&mut r).unwrap().as_ref(), Some(m));
        }
        assert_eq!(receive::<Ask>(&mut r).unwrap(), None);

        wire.clear();
        let f = Reply::Frame(Frame { w: 1, h: 2, bgra: true, geometry: g, map: Some((u64::MAX, 8)) });
        send(&mut wire, &f).unwrap();
        assert_eq!(receive::<Reply>(&mut &wire[..]).unwrap(), Some(f));
        assert!(receive::<Reply>(&mut &wire[..wire.len() - 1]).is_err(), "yarım ileti");
        assert!(receive::<Reply>(&mut &[255u8; 8][..]).is_err(), "aşırı boyut");
        assert!(receive::<Ask>(&mut &[1u8, 0, 0, 0, 99][..]).is_err(), "bilinmeyen istek");
    }
}
