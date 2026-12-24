//! Oturumun VP9/WebM videosuna kaydı. Yalnızca görüntü kaydedilir.
use crate::video::Encoder;
use anyhow::{ensure, Context, Result};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::time::{Duration, Instant};

/// Bu aralıkla yeni bir ana kare yazılır: oynatıcıda ileri sarma bu noktalara gider.
const CLUSTER: Duration = Duration::from_secs(10);
pub const FRAME: Duration = Duration::from_millis(50);

struct Shot {
    at: Duration,
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

/// Bırakılınca kayıt tamamlanır.
pub struct Recorder {
    tx: Option<SyncSender<Shot>>,
    thread: Option<std::thread::JoinHandle<()>>,
    pub since: Instant,
    last: Option<Instant>,
}

impl Recorder {
    /// `done`: kayıt bitince yazılan dosyalar ya da hata.
    pub fn start(dir: PathBuf, name: String, done: impl FnOnce(Result<Vec<PathBuf>>) + Send + 'static) -> Self {
        let (tx, rx) = sync_channel(2);
        let thread = Some(std::thread::spawn(move || done(write_all(&dir, &name, rx))));
        Self { tx: Some(tx), thread, since: Instant::now(), last: None }
    }

    /// Yeni kare gerekiyorsa görüntüyü kopyalayıp kuyruğa koyar; kodlayıcı yetişemiyorsa atlar.
    /// Kayıt durduysa (ör. disk doldu) `false`.
    pub fn frame(&mut self, w: usize, h: usize, rgba: &[u8]) -> bool {
        if w == 0 || self.last.is_some_and(|t| t.elapsed() < FRAME) {
            return true;
        }
        self.last = Some(Instant::now());
        let shot = Shot { at: self.since.elapsed(), w, h, rgba: rgba.to_vec() };
        let r = self.tx.as_ref().expect("yalnızca bırakılırken alınır").try_send(shot);
        !matches!(r, Err(TrySendError::Disconnected(_)))
    }
}

impl Drop for Recorder {
    /// Kuyruktaki son kareler yazılır ve dosya tamamlanır.
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn write_all(dir: &Path, name: &str, rx: Receiver<Shot>) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut files: Vec<PathBuf> = vec![];
    let mut now: Option<(Webm, usize, usize, Duration)> = None;
    for s in rx {
        // Ekran boyutu değişince yeni dosyaya geçilir: WebM'in boyutu sabittir.
        if now.as_ref().is_none_or(|n| (n.1, n.2) != (s.w, s.h)) {
            if let Some((v, _, _, start)) = now.take() {
                v.finish(s.at - start)?;
            }
            let part = if files.is_empty() { String::new() } else { format!(" ({})", files.len() + 1) };
            let path = dir.join(crate::files::safe_name(&format!("{name}{part}.webm")));
            let v = Webm::create(&path, s.w, s.h)?;
            files.push(path);
            now = Some((v, s.w, s.h, s.at));
        }
        let (v, _, _, start) = now.as_mut().unwrap();
        v.frame(s.at - *start, &s.rgba)?;
    }
    if let Some((v, ..)) = now {
        let end = v.last + FRAME;
        v.finish(end)?;
    }
    ensure!(!files.is_empty(), "kaydedilecek görüntü yoktu");
    Ok(files)
}

struct Webm {
    out: BufWriter<File>,
    w: usize,
    h: usize,
    enc: Option<Encoder>,
    cluster: Duration,
    last: Duration,
    /// Ana kareler: zaman ve küme konumu (Segment içinde).
    cues: Vec<(u64, u64)>,
    /// Sonradan doldurulacak yerler.
    seek_at: u64,
    duration_at: u64,
    body: u64,
    /// Açık kümenin içeriğinin başladığı yer.
    open: Option<u64>,
}

fn id(out: &mut Vec<u8>, id: u32) {
    let b = id.to_be_bytes();
    out.extend(&b[(id.leading_zeros() / 8) as usize..]);
}

/// Her zaman 8 baytlık uzunluk: basit ve sonradan değiştirilebilir.
fn element(out: &mut Vec<u8>, tag: u32, data: &[u8]) {
    id(out, tag);
    out.extend((data.len() as u64 | 1 << 56).to_be_bytes());
    out.extend(data);
}

fn uint(out: &mut Vec<u8>, tag: u32, v: u64) {
    element(out, tag, &v.to_be_bytes());
}

const SEEK_SIZE: usize = 96;

impl Webm {
    fn create(path: &Path, w: usize, h: usize) -> Result<Self> {
        let mut out = BufWriter::new(File::options().write(true).create_new(true).open(path).context("dosya açılamadı")?);
        let mut b = vec![];
        let mut head = vec![];
        for (t, v) in [(0x4286, 1), (0x42F7, 1), (0x42F2, 4), (0x42F3, 8)] {
            uint(&mut head, t, v);
        }
        element(&mut head, 0x4282, b"webm");
        uint(&mut head, 0x4287, 4);
        uint(&mut head, 0x4285, 2);
        element(&mut b, 0x1A45DFA3, &head);
        // Segment: uzunluğu bilinmiyor. Program aniden kapansa da dosya oynatılabilir.
        id(&mut b, 0x18538067);
        b.extend([0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        let body = b.len() as u64;
        let seek_at = body;
        element(&mut b, 0xEC, &[0; SEEK_SIZE - 9]);
        let mut info = vec![];
        uint(&mut info, 0x2AD7B1, 1_000_000);
        element(&mut info, 0x4D80, b"Riva Desk");
        element(&mut info, 0x5741, b"Riva Desk");
        element(&mut info, 0x4489, &0f64.to_be_bytes());
        element(&mut b, 0x1549A966, &info);
        let duration_at = b.len() as u64 - 8;
        let (mut video, mut color) = (vec![], vec![]);
        uint(&mut video, 0xB0, w as u64);
        uint(&mut video, 0xBA, h as u64);
        // BT.709, tam aralık: `video` modülünün ürettiği.
        for (t, v) in [(0x55B1, 1), (0x55B9, 2), (0x55BA, 1), (0x55BB, 1)] {
            uint(&mut color, t, v);
        }
        element(&mut video, 0x55B0, &color);
        let mut track = vec![];
        for (t, v) in [(0xD7, 1), (0x73C5, 1), (0x9C, 0), (0x83, 1)] {
            uint(&mut track, t, v);
        }
        element(&mut track, 0x86, b"V_VP9");
        element(&mut track, 0xE0, &video);
        let mut tracks = vec![];
        element(&mut tracks, 0xAE, &track);
        element(&mut b, 0x1654AE6B, &tracks);
        out.write_all(&b)?;
        Ok(Self {
            out, w, h, body, seek_at, duration_at,
            open: None, enc: None, cluster: Duration::ZERO, last: Duration::ZERO, cues: vec![],
        })
    }

    fn frame(&mut self, at: Duration, rgba: &[u8]) -> Result<()> {
        let key = self.enc.is_none() || at - self.cluster >= CLUSTER;
        if key {
            self.close()?;
            // Yeni kodlayıcının ilk karesi ana karedir.
            self.enc = Some(Encoder::new(self.w, self.h, 6000, 48)?);
            self.cluster = at;
            let mut b = vec![];
            id(&mut b, 0x1F43B675);
            b.extend([0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
            uint(&mut b, 0xE7, at.as_millis() as u64);
            let pos = self.out.stream_position()? - self.body;
            self.cues.push((at.as_millis() as u64, pos));
            self.open = Some(self.body + pos + 12);
            self.out.write_all(&b)?;
        }
        let rows = vec![true; self.h.div_ceil(64)];
        let data = self.enc.as_mut().unwrap().frame(rgba, false, &rows, 64, 6000)?;
        let mut block = vec![0x81];
        block.extend(((at.as_millis() - self.cluster.as_millis()) as i16).to_be_bytes());
        block.push(if key { 0x80 } else { 0 });
        block.extend(data);
        let mut b = vec![];
        element(&mut b, 0xA3, &block);
        self.out.write_all(&b)?;
        self.last = at;
        Ok(())
    }

    /// Biten kümenin uzunluğunu yazar.
    fn close(&mut self) -> Result<()> {
        if let Some(from) = self.open.take() {
            let end = self.out.stream_position()?;
            self.out.seek(SeekFrom::Start(from - 8))?;
            self.out.write_all(&((end - from) | 1 << 56).to_be_bytes())?;
            self.out.seek(SeekFrom::Start(end))?;
        }
        Ok(())
    }

    fn finish(mut self, end: Duration) -> Result<()> {
        self.close()?;
        let mut list = vec![];
        for (time, pos) in &self.cues {
            let (mut at, mut point) = (vec![], vec![]);
            uint(&mut at, 0xF7, 1);
            uint(&mut at, 0xF1, *pos);
            uint(&mut point, 0xB3, *time);
            element(&mut point, 0xB7, &at);
            element(&mut list, 0xBB, &point);
        }
        let cues = self.out.stream_position()?;
        let mut b = vec![];
        element(&mut b, 0x1C53BB6B, &list);
        self.out.write_all(&b)?;
        let total = self.out.stream_position()?;

        let (mut entry, mut seek, mut head) = (vec![], vec![], vec![]);
        element(&mut entry, 0x53AB, &0x1C53BB6Bu32.to_be_bytes());
        uint(&mut entry, 0x53AC, cues - self.body);
        element(&mut seek, 0x4DBB, &entry);
        element(&mut head, 0x114D9B74, &seek);
        let pad = SEEK_SIZE - head.len() - 9;
        element(&mut head, 0xEC, &vec![0; pad]);
        self.out.seek(SeekFrom::Start(self.seek_at))?;
        self.out.write_all(&head)?;
        self.out.seek(SeekFrom::Start(self.duration_at))?;
        self.out.write_all(&(end.as_millis() as f64).to_be_bytes())?;
        self.out.seek(SeekFrom::Start(self.body - 8))?;
        self.out.write_all(&((total - self.body) | 1 << 56).to_be_bytes())?;
        self.out.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ffprobe` varsa dosyayı ona da okutur.
    #[test]
    fn recording_is_a_valid_webm() {
        let d = std::env::temp_dir().join(format!("riva-kayit-{:x}", rand::random::<u64>()));
        let (tx, rx) = sync_channel(100);
        for i in 0..60u64 {
            // Boyut değişince ikinci dosya; 10 saniyede bir ana kare.
            let (w, h) = if i < 40 { (320, 200) } else { (160, 100) };
            let rgba = [i as u8 * 4, 90, 30, 255].repeat(w * h);
            tx.send(Shot { at: Duration::from_millis(i * 500), w, h, rgba }).unwrap();
        }
        drop(tx);
        let files = write_all(&d, "Oda: 1", rx).unwrap();
        assert_eq!(files.len(), 2);
        let probe = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-count_frames", "-select_streams", "v", "-of", "csv=p=0"])
            .args(["-show_entries", "stream=codec_name,width,height,nb_read_frames:format=duration"])
            .arg(&files[0])
            .output();
        if let Ok(o) = probe {
            let (out, err) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            assert!(err.is_empty(), "{err}");
            assert_eq!(out.trim(), "vp9,320,200,40\n20.000000");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
