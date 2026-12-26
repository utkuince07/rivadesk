//! Aktarıcı + sahte ekranlı host + gerçek istemci, gerçek TCP üzerinden.
use std::sync::mpsc::{channel, Receiver};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use rivadesk::capture::{Geometry, ScreenSource, Shot};
use rivadesk::host::{Host, RelayStatus};
use rivadesk::input::InputSink;
use rivadesk::proto::*;
use rivadesk::relay::Relay;
use rivadesk::viewer::{Session, Status, Update};

struct FakeScreen;
impl ScreenSource for FakeScreen {
    fn monitors(&mut self) -> anyhow::Result<Vec<String>> {
        Ok(vec!["1".into(), "2".into()])
    }
    fn grab(&mut self, monitor: usize, _: Vec<u8>, _: std::time::Duration) -> anyhow::Result<Option<Shot>> {
        let (w, h) = [(300, 200), (100, 50)][monitor];
        let px = [200, 30, 30, 255].repeat((w * h) as usize);
        Ok(Some(Shot { w, h, px, bgra: false, geometry: Geometry { x: 0, y: 0, w, h } }))
    }
}

struct FakeInput(std::sync::mpsc::Sender<InputMsg>);
impl InputSink for FakeInput {
    fn apply(&mut self, msg: InputMsg, _: Geometry) -> anyhow::Result<()> {
        Ok(self.0.send(msg)?)
    }
    fn release_all(&mut self) {}
}

fn config_dir() -> &'static std::path::PathBuf {
    static DIR: OnceLock<std::path::PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("rivadesk-test-{:x}", rand::random::<u64>()));
        std::env::set_var("RIVADESK_CONFIG", d.join("config.json"));
        d
    })
}

fn host(auto: bool, relay: String) -> (Arc<Host>, Receiver<InputMsg>) {
    let dir = config_dir();
    let (tx, rx) = channel();
    let tx = Mutex::new(tx);
    let mut h = Host::new("dogru-parola".into(), auto, relay, false).with_devices(
        Box::new(|| Ok(Box::new(FakeScreen))),
        Box::new(move || Ok(Box::new(FakeInput(tx.lock().unwrap().clone())))),
    );
    h.download_dir = dir.join(format!("{:x}", rand::random::<u64>()));
    (Arc::new(h), rx)
}

async fn direct(h: &Arc<Host>) -> String {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(h.clone().accept_direct(l));
    addr
}

fn connect(addr: &str, pw: &str, relay: &str) -> Session {
    let rt = tokio::runtime::Handle::current();
    Session::start(&rt, addr.into(), pw.into(), relay.into(), "test".into(), config_dir().join("indirilen"), || {})
}

async fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let t = Instant::now();
    loop {
        if let Some(x) = f() {
            return x;
        }
        assert!(t.elapsed() < Duration::from_secs(15), "zaman aşımı: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn ended(s: &Session) -> String {
    until("oturum sonu", || match &s.state.lock().unwrap().status {
        Status::Ended(e) => Some(e.clone()),
        _ => None,
    })
    .await
}

/// Bir kare tamamlanana dek bekler; (boyut, toplam alan, ilk piksel) döner.
async fn frame(s: &Session) -> ((usize, usize), usize, [u8; 4]) {
    let (mut size, mut area, mut px) = ((0, 0), 0, [0; 4]);
    until("kare", || {
        let ups = std::mem::take(&mut s.state.lock().unwrap().updates);
        let mut done = false;
        for u in ups {
            match u {
                Update::Resize { w, h } => (size, area) = ((w, h), 0),
                Update::Patch { w, h, rgba, .. } => {
                    area += w * h;
                    px = rgba[..4].try_into().unwrap();
                }
                Update::FrameEnd(n) => {
                    s.send(ToHost::Ack(n));
                    done = size != (0, 0);
                }
            }
        }
        done.then_some((size, area, px))
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn full_session_through_relay() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = l.local_addr().unwrap().to_string();
    tokio::spawn(Relay::new(None).unwrap().serve(l));
    let (h, input) = host(false, relay.clone());
    tokio::spawn(h.clone().run());
    let id = until("kimlik", || match h.state.lock().unwrap().relay {
        RelayStatus::Online(id) => Some(id),
        _ => None,
    })
    .await;

    let s = connect(&format_id(id), "dogru-parola", &relay);
    let req = until("istek", || h.state.lock().unwrap().request.take()).await;
    assert!(h.state.lock().unwrap().active.is_none(), "onaydan önce oturum açılmamalı");
    assert!(s.state.lock().unwrap().updates.is_empty(), "onaydan önce görüntü gitmemeli");
    req.reply.send(true).unwrap();

    let (size, area, px) = frame(&s).await;
    assert_eq!((size, area), ((300, 200), 60000));
    assert!(px[0].abs_diff(200) < 6 && px[1].abs_diff(30) < 6, "{px:?}");

    s.send(ToHost::Monitor(1));
    until("ikinci monitör", || {
        let ups = std::mem::take(&mut s.state.lock().unwrap().updates);
        let mut hit = false;
        for u in ups {
            match u {
                Update::Resize { w: 100, h: 50 } => hit = true,
                Update::FrameEnd(n) => s.send(ToHost::Ack(n)),
                _ => {}
            }
        }
        hit.then_some(())
    })
    .await;

    // Girdi, sırası bozulmadan ulaşır; izin kapanınca kesilir.
    let text = InputMsg::Text("ığüşöç İ".into());
    s.send(ToHost::Input(text.clone()));
    assert_eq!(input.recv_timeout(Duration::from_secs(5)).unwrap(), text);
    h.update(|s| s.perms.input = false);
    s.send(ToHost::Input(text));
    let up = InputMsg::Button { button: Button::Left, down: false, mods: Mods::default() };
    s.send(ToHost::Input(up.clone()));
    assert_eq!(input.recv_timeout(Duration::from_secs(5)).unwrap(), up);

    // Birden çok parçaya bölünen dosya.
    let data: Vec<u8> = (0..700_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let src = config_dir().join("örnek dosya.bin");
    std::fs::write(&src, &data).unwrap();
    s.files.send(src, "");
    let dst = h.download_dir.join("örnek dosya.bin");
    until("dosya bildirimi", || {
        let st = s.state.lock().unwrap();
        st.notices.iter().any(|(_, n)| n.starts_with("Dosya kaydedildi")).then_some(())
    })
    .await;
    assert_eq!(std::fs::read(dst).unwrap(), data);

    // İkinci bağlantı meşgul yanıtı alır.
    let s2 = connect(&id.to_string(), "dogru-parola", &relay);
    assert!(ended(&s2).await.contains("başka bir oturumda"));

    h.disconnect();
    assert_eq!(ended(&s).await, "Karşı taraf bağlantıyı kesti");
    until("oturum kapanışı", || h.state.lock().unwrap().active.is_none().then_some(())).await;

    let s3 = connect("100000000", "x", &relay);
    assert!(ended(&s3).await.contains("çevrimdışı"));
}

#[tokio::test(flavor = "multi_thread")]
async fn rejection_reaches_viewer() {
    let (h, _i) = host(false, String::new());
    let s = connect(&direct(&h).await, "dogru-parola", "");
    let req = until("istek", || h.state.lock().unwrap().request.take()).await;
    req.reply.send(false).unwrap();
    assert!(ended(&s).await.contains("reddetti"));
    assert!(h.state.lock().unwrap().active.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_passwords_lock_out_even_the_right_one() {
    let (h, _i) = host(true, String::new());
    let addr = direct(&h).await;
    for _ in 0..5 {
        assert_eq!(ended(&connect(&addr, "yanlis", "")).await, "Parola yanlış");
    }
    let s = connect(&addr, "dogru-parola", "");
    assert!(ended(&s).await.contains("çok fazla hatalı"));
    assert!(h.state.lock().unwrap().active.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn viewer_leaving_frees_the_host() {
    let (h, _i) = host(true, String::new());
    let addr = direct(&h).await;
    for _ in 0..2 {
        let s = connect(&addr, "dogru-parola", "");
        frame(&s).await;
        drop(s);
        until("boşalma", || h.state.lock().unwrap().active.is_none().then_some(())).await;
    }
}

/// Kesilebilen TCP vekili: internet kopmasını taklit eder.
async fn flaky(target: String) -> (String, Arc<tokio::sync::Notify>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let cut = Arc::new(tokio::sync::Notify::new());
    let c = cut.clone();
    tokio::spawn(async move {
        loop {
            let (mut a, _) = l.accept().await.unwrap();
            let mut b = tokio::net::TcpStream::connect(&target).await.unwrap();
            tokio::select! {
                _ = tokio::io::copy_bidirectional(&mut a, &mut b) => {}
                _ = c.notified() => {}
            }
        }
    });
    (addr, cut)
}

#[tokio::test(flavor = "multi_thread")]
async fn dropped_connection_resumes_without_asking_again() {
    let (h, _i) = host(false, String::new());
    let (addr, cut) = flaky(direct(&h).await).await;
    let s = connect(&addr, "dogru-parola", "");
    let req = until("istek", || h.state.lock().unwrap().request.take()).await;
    req.reply.send(true).unwrap();
    frame(&s).await;
    for _ in 0..2 {
        cut.notify_one();
        until("kopma", || {
            matches!(s.state.lock().unwrap().status, Status::Reconnecting(..)).then_some(())
        })
        .await;
        assert_eq!(frame(&s).await.0, (300, 200));
        assert!(h.state.lock().unwrap().request.is_none(), "yeniden onay istenmemeli");
        assert_eq!(s.state.lock().unwrap().status, Status::Active);
    }
    // Kullanıcı kesince istemci kendiliğinden geri gelemez.
    h.disconnect();
    assert_eq!(ended(&s).await, "Karşı taraf bağlantıyı kesti");
    // Yeni bir oturum yeniden onay ister.
    let _s2 = connect(&addr, "dogru-parola", "");
    until("yeni istek", || h.state.lock().unwrap().request.take()).await;
}

/// Eski bağlantının koptuğunu host henüz bilmezken de istemci yerini alabilir.
#[tokio::test(flavor = "multi_thread")]
async fn resume_replaces_a_stale_session() {
    let (h, _i) = host(false, String::new());
    let addr = direct(&h).await;
    let open = |resume| {
        let addr = addr.clone();
        async move {
            let (r, w) = tokio::net::TcpStream::connect(addr).await.unwrap().into_split();
            let (r, mut w) = rivadesk::crypto::handshake_viewer(r, w, "dogru-parola").await.unwrap();
            let hello = ToHost::Hello { version: VERSION, name: "x".into(), resume };
            w.send(&hello).await.unwrap();
            (r, w)
        }
    };
    let (mut r1, _w1) = open(None).await;
    let req = until("istek", || h.state.lock().unwrap().request.take()).await;
    req.reply.send(true).unwrap();
    let ToViewer::Accepted(info) = r1.recv().await.unwrap() else { panic!() };
    // Yanlış anahtar meşgul yanıtı alır, doğrusu eskisinin yerine geçer.
    let (mut bad, _w) = open(Some([0; 16])).await;
    assert!(matches!(bad.recv().await.unwrap(), ToViewer::Rejected(_)));
    let (mut r2, _w2) = open(Some(info.resume)).await;
    assert!(matches!(r2.recv().await.unwrap(), ToViewer::Accepted(_)));
}

/// Riva Desk ağı: aynı makinede, dış sunucu olmadan.
#[tokio::test(flavor = "multi_thread")]
async fn session_over_p2p() {
    use rivadesk::{crypto::handshake_viewer, p2p};
    let bare = || iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).relay_mode(iroh::RelayMode::Disabled);
    let me = p2p::Identity { id: 123_456_789, key: rand::random() };
    let ep = p2p::listen_on(bare(), &me).await.unwrap();
    let mut to = iroh::EndpointAddr::new(ep.id());
    let port = ep.bound_sockets().iter().find(|a| a.is_ipv4()).unwrap().port();
    to.addrs.insert(iroh::TransportAddr::Ip(([127, 0, 0, 1], port).into()));
    let (h, _i) = host(false, String::new());
    tokio::spawn(h.clone().serve_p2p(ep, me.id));

    let (r, w) = p2p::dial_on(bare(), to.clone()).await.unwrap();
    let wrong = handshake_viewer(r, w, "yanlis").await.err().unwrap();
    assert_eq!(wrong.to_string(), "Parola yanlış");

    for answer in [false, true] {
        let (r, w) = p2p::dial_on(bare(), to.clone()).await.unwrap();
        let (mut r, mut w) = rivadesk::crypto::handshake_viewer(r, w, "dogru-parola").await.unwrap();
        w.send(&ToHost::Hello { version: VERSION, name: "x".into(), resume: None }).await.unwrap();
        let req = until("istek", || h.state.lock().unwrap().request.take()).await;
        assert_eq!(req.address, "internet üzerinden");
        req.reply.send(answer).unwrap();
        let first = r.recv().await.unwrap();
        if !answer {
            // Bağlantı kapanırken son mesaj kaybolmamalı.
            assert!(matches!(first, ToViewer::Rejected(_)));
            continue;
        }
        assert!(matches!(first, ToViewer::Accepted(_)));
        while !matches!(r.recv().await.unwrap(), ToViewer::FrameEnd(_)) {}
        h.disconnect();
        while !matches!(r.recv().await.unwrap(), ToViewer::Rejected(_)) {}
    }
    until("oturum kapanışı", || h.state.lock().unwrap().active.is_none().then_some(())).await;
}

type RawIn = rivadesk::crypto::SecureReader<tokio::net::tcp::OwnedReadHalf>;
type RawOut = rivadesk::crypto::SecureWriter<tokio::net::tcp::OwnedWriteHalf>;

/// Mesajları tek tek denetleyen istemci; `modern`: sürüm 4 özelliklerini duyurur.
async fn raw(addr: &str, modern: bool) -> (RawIn, RawOut) {
    let (r, w) = tokio::net::TcpStream::connect(addr).await.unwrap().into_split();
    let (mut r, mut w) = rivadesk::crypto::handshake_viewer(r, w, "dogru-parola").await.unwrap();
    w.send(&ToHost::Hello { version: VERSION, name: "ham".into(), resume: None }).await.unwrap();
    assert!(matches!(r.recv().await.unwrap(), ToViewer::Accepted(_)));
    if modern {
        w.send(&hello()).await.unwrap();
    }
    (r, w)
}

/// `f` bir değer verene dek gelen mesajlara bakar; kareleri onaylar.
async fn wait_msg<T>(r: &mut RawIn, w: &mut RawOut, what: &str, mut f: impl FnMut(ToViewer) -> Option<T>) -> T {
    let look = async {
        loop {
            let m: ToViewer = r.recv().await.unwrap();
            if let ToViewer::FrameEnd(n) = m {
                w.send(&ToHost::Ack(n)).await.unwrap();
            }
            if let Some(x) = f(m) {
                return x;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(15), look).await.unwrap_or_else(|_| panic!("gelmedi: {what}"))
}

fn notice(m: ToViewer) -> Option<String> {
    match m {
        ToViewer::Notice(t) => Some(t),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn new_features_work_and_respect_permissions() {
    let dir = config_dir().join(format!("{:x}", rand::random::<u64>()));
    std::fs::create_dir_all(dir.join("proje/alt")).unwrap();
    std::fs::write(dir.join("proje/alt/a.bin"), vec![9u8; 300_000]).unwrap();
    std::fs::write(dir.join("proje/b.txt"), "merhaba").unwrap();

    let (h, _i) = host(true, String::new());
    let mut h = Arc::into_inner(h).unwrap();
    let powers = Arc::new(Mutex::new(vec![]));
    let p = powers.clone();
    h.power = Box::new(move |x| {
        p.lock().unwrap().push(x);
        Ok(())
    });
    h.sound = Box::new(|stop, mut out| {
        while !stop.load(std::sync::atomic::Ordering::Relaxed) {
            out(&[1000; rivadesk::sound::BLOCK * 2]);
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    });
    let h = Arc::new(h);
    let (mut r, mut w) = raw(&direct(&h).await, true).await;
    wait_msg(&mut r, &mut w, "tanıtım", |m| match m {
        ToViewer::Features(f) => Some(assert_eq!(f.version, LEVEL)),
        _ => None,
    })
    .await;

    // Çözünürlük: 300×200 ekran, kısa kenar 100.
    w.send(&ToHost::Limit(100)).await.unwrap();
    let size = |m| match m {
        ToViewer::Resize { w, h } if (w, h) != (300, 200) => Some((w, h)),
        _ => None,
    };
    assert_eq!(wait_msg(&mut r, &mut w, "küçük görüntü", size).await, (150, 100));

    // Sohbet iki yönde.
    w.send(&ToHost::Chat("selam".into())).await.unwrap();
    until("sohbet", || h.state.lock().unwrap().chat.contains(&(false, "selam".into())).then_some(())).await;
    assert!(h.say(" aleyküm selam "));
    let text = |m| match m {
        ToViewer::Chat(t) => Some(t),
        _ => None,
    };
    assert_eq!(wait_msg(&mut r, &mut w, "yanıt", text).await, "aleyküm selam");

    // Ses.
    w.send(&ToHost::Sound(true)).await.unwrap();
    let pcm = |m| match m {
        ToViewer::Sound(d) => rivadesk::sound::decode(&d).ok(),
        _ => None,
    };
    assert_eq!(wait_msg(&mut r, &mut w, "ses", pcm).await.len(), rivadesk::sound::BLOCK * 2);
    w.send(&ToHost::Sound(false)).await.unwrap();

    w.send(&ToHost::Power(Power::Lock)).await.unwrap();
    until("kilitleme", || powers.lock().unwrap().contains(&Power::Lock).then_some(())).await;

    // Klasör listesi ve klasörün bütünüyle alınması.
    let path = dir.join("proje").to_string_lossy().into_owned();
    w.send(&ToHost::List(path.clone())).await.unwrap();
    let list = |m| match m {
        ToViewer::Listing(l) => Some(l),
        _ => None,
    };
    let l = wait_msg(&mut r, &mut w, "liste", list).await;
    assert_eq!(l.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["alt", "b.txt"]);
    w.send(&ToHost::Get(path.clone())).await.unwrap();
    let (mut names, mut bytes) = (vec![], 0);
    let done = wait_msg(&mut r, &mut w, "klasör", |m| match m {
        ToViewer::FileBegin { name, .. } => {
            names.push(name);
            None
        }
        ToViewer::FileChunk(d) => {
            bytes += d.len();
            None
        }
        ToViewer::GetDone(e) => Some(e),
        _ => None,
    })
    .await;
    names.sort();
    assert_eq!((done, bytes), (None, 300_007));
    assert_eq!(names, ["proje/alt/a.bin", "proje/b.txt"]);

    // Seçilen klasöre gönderme.
    let put = |name: &str| ToHost::Put { dir: path.clone(), name: name.into(), size: 3 };
    for m in [put("yeni/c.txt"), ToHost::FileChunk(b"abc".to_vec()), ToHost::FileEnd] {
        w.send(&m).await.unwrap();
    }
    assert!(wait_msg(&mut r, &mut w, "kayıt", notice).await.starts_with("Dosya kaydedildi"));
    assert_eq!(std::fs::read(dir.join("proje/yeni/c.txt")).unwrap(), b"abc");

    // İzinler kapanınca hiçbiri çalışmaz ama bağlantı sürer.
    h.update(|s| (s.perms.browse, s.perms.sound, s.perms.power) = (false, false, false));
    w.send(&ToHost::List(path.clone())).await.unwrap();
    let l = wait_msg(&mut r, &mut w, "ret", list).await;
    assert!(l.entries.is_empty() && l.error.is_some());
    for m in [ToHost::Get(path.clone()), ToHost::Power(Power::ShutDown), ToHost::Sound(true), put("d.txt")] {
        w.send(&m).await.unwrap();
        let t = wait_msg(&mut r, &mut w, "ret bildirimi", notice).await;
        assert!(t.contains("izin vermiyor"), "{t}");
    }
    assert_eq!(*powers.lock().unwrap(), [Power::Lock]);
    assert!(!dir.join("proje/d.txt").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn old_viewer_never_gets_unknown_messages() {
    let (h, _i) = host(true, String::new());
    let (mut r, mut w) = raw(&direct(&h).await, false).await;
    wait_msg(&mut r, &mut w, "kare", |m| matches!(m, ToViewer::FrameEnd(_)).then_some(())).await;
    assert!(!h.can_chat() && !h.say("duyar mısın"));
    w.send(&ToHost::Ping(7)).await.unwrap();
    wait_msg(&mut r, &mut w, "pong", |m| match m {
        ToViewer::Pong(t) => Some(assert_eq!(t, 7)),
        ToViewer::Features(_) | ToViewer::Chat(_) => panic!("eski istemciye yeni mesaj gitti"),
        _ => None,
    })
    .await;
}

/// 0.6 gibi davranan bilgisayar: duyuruyu sıradan ping sanır, yeni mesaj gelirse kopar.
#[tokio::test(flavor = "multi_thread")]
async fn old_host_never_gets_unknown_messages() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let old = tokio::spawn(async move {
        let (r, w) = l.accept().await.unwrap().0.into_split();
        let Ok(rivadesk::crypto::HostHandshake::Ok(mut r, mut w)) =
            rivadesk::crypto::handshake_host(r, w, "dogru-parola").await
        else {
            panic!()
        };
        let ToHost::Hello { version, .. } = r.recv().await.unwrap() else { panic!() };
        assert!((2..=3).contains(&version), "0.6 bu sürümü geri çevirirdi");
        let info = HostInfo { name: "eski".into(), os: "linux".into(), monitors: vec!["1".into()], resume: [1; 16] };
        w.send(&ToViewer::Accepted(info)).await.unwrap();
        loop {
            match r.recv::<ToHost>().await.unwrap() {
                ToHost::Ping(t) => w.send(&ToViewer::Pong(t)).await.unwrap(),
                ToHost::Quality(_) => return,
                m => assert!(m.level() == 0, "eski bilgisayara yeni mesaj gitti: {m:?}"),
            }
        }
    });
    let s = connect(&addr, "dogru-parola", "");
    until("bağlantı", || (s.state.lock().unwrap().status == Status::Active).then_some(())).await;
    s.send(ToHost::Limit(720));
    s.chat("selam");
    s.send(ToHost::Sound(true));
    s.cancel_files();
    until("gecikme", || s.state.lock().unwrap().latency).await;
    assert!(s.state.lock().unwrap().features.is_none());
    s.send(ToHost::Quality(Quality::Fast));
    tokio::time::timeout(Duration::from_secs(10), old).await.unwrap().unwrap();
}

/// Gerçek istemciyle: dosya alma, klasör gönderme ve iptal.
#[tokio::test(flavor = "multi_thread")]
async fn viewer_downloads_uploads_and_cancels() {
    let dir = config_dir().join(format!("{:x}", rand::random::<u64>()));
    std::fs::create_dir_all(dir.join("k")).unwrap();
    std::fs::write(dir.join("k/x.bin"), vec![3u8; 200_000]).unwrap();
    std::fs::write(dir.join("dev"), vec![1u8; 40_000_000]).unwrap();
    let (h, _i) = host(true, String::new());
    let s = connect(&direct(&h).await, "dogru-parola", "");
    until("özellikler", || s.state.lock().unwrap().features.clone()).await;
    let pump = || {
        for u in std::mem::take(&mut s.state.lock().unwrap().updates) {
            if let Update::FrameEnd(n) = u {
                s.send(ToHost::Ack(n));
            }
        }
    };
    s.send(ToHost::Get(dir.join("k").to_string_lossy().into_owned()));
    let got = until("indirme", || {
        pump();
        s.state.lock().unwrap().saved.pop()
    })
    .await;
    assert!(got.ends_with("k/x.bin"), "{}", got.display());
    assert_eq!(std::fs::read(got).unwrap().len(), 200_000);

    let to = dir.join("gelen");
    s.files.send(dir.join("k"), &to.to_string_lossy());
    until("klasör gönderme", || {
        pump();
        to.join("k/x.bin").metadata().ok().filter(|m| m.len() == 200_000)
    })
    .await;

    // Büyük dosya yarıda bırakılır; ardından gönderilen küçük dosya yine ulaşır.
    s.files.send(dir.join("dev"), &to.to_string_lossy());
    until("başlama", || {
        pump();
        s.state.lock().unwrap().upload.clone()
    })
    .await;
    s.cancel_files();
    s.files.send(dir.join("k/x.bin"), &to.to_string_lossy());
    until("iptalden sonra", || {
        pump();
        to.join("x.bin").metadata().ok().filter(|m| m.len() == 200_000)
    })
    .await;
    assert!(!to.join("dev").exists(), "iptal edilen dosya kalmamalı");
}

/// Değişikliği haber veremeyen ekran: her soruşta görüntüyü verir ve kaç kez sorulduğunu sayar.
struct Counted {
    asked: Arc<AtomicU32>,
    color: Arc<AtomicU32>,
}
impl ScreenSource for Counted {
    fn monitors(&mut self) -> anyhow::Result<Vec<String>> {
        Ok(vec!["1".into()])
    }
    fn grab(&mut self, _: usize, _: Vec<u8>, _: Duration) -> anyhow::Result<Option<Shot>> {
        self.asked.fetch_add(1, Relaxed);
        let (w, h) = (128, 64);
        let c = self.color.load(Relaxed) as u8;
        let px = [c, c, c, 255].repeat((w * h) as usize);
        Ok(Some(Shot { w, h, px, bgra: false, geometry: Geometry { x: 0, y: 0, w, h } }))
    }
}

/// Duran ekrana seyrek bakılır, izleyen bir şey yapınca hemen hızlanılır; istenen kare hızı aşılmaz.
#[tokio::test(flavor = "multi_thread")]
async fn still_screen_rests_and_rate_is_respected() {
    let (asked, color) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicU32::new(0)));
    let (a, c) = (asked.clone(), color.clone());
    let h = Host::new("dogru-parola".into(), true, String::new(), false).with_devices(
        Box::new(move || Ok(Box::new(Counted { asked: a.clone(), color: c.clone() }))),
        Box::new(|| Ok(Box::new(FakeInput(channel().0)))),
    );
    let s = connect(&direct(&Arc::new(h)).await, "dogru-parola", "");
    until("özellikler", || s.state.lock().unwrap().features.clone()).await;
    // Verilen sürede kaç kez soruldu, kaç kare geldi.
    let count = async |ms: u64, moving: bool| {
        let (from, start, mut frames) = (asked.load(Relaxed), Instant::now(), 0);
        while start.elapsed() < Duration::from_millis(ms) {
            if moving {
                color.fetch_add(40, Relaxed);
            }
            for u in std::mem::take(&mut s.state.lock().unwrap().updates) {
                if let Update::FrameEnd(n) = u {
                    s.send(ToHost::Ack(n));
                    frames += 1;
                }
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        (asked.load(Relaxed) - from, frames)
    };
    count(6500, false).await;
    let (still, _) = count(1000, false).await;
    assert!((5..=20).contains(&still), "duran ekrana saniyede {still} kez bakıldı");
    s.send(ToHost::Input(InputMsg::Move { x: 1, y: 1 }));
    let (busy, _) = count(700, false).await;
    assert!(busy >= 25, "girdiden sonra yalnızca {busy} kez bakıldı");

    s.send(ToHost::Rate(10));
    count(300, true).await;
    let (_, slow) = count(2000, true).await;
    s.send(ToHost::Rate(0));
    count(300, true).await;
    let (_, fast) = count(2000, true).await;
    assert!((10..=22).contains(&slow), "10 kare/sn istendi, 2 saniyede {slow} geldi");
    assert!(fast > 2 * slow, "sınır kalkınca {fast}");
}
