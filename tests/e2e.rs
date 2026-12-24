//! Aktarıcı + sahte ekranlı host + gerçek istemci, gerçek TCP üzerinden.
use std::sync::mpsc::{channel, Receiver};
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
    fn grab(&mut self, monitor: usize, _: Vec<u8>) -> anyhow::Result<Option<Shot>> {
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
    Session::start(&rt, addr.into(), pw.into(), relay.into(), "test".into(), || {})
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
    s.send_file(src);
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
    use rivadesk::crypto::handshake_viewer;
    let (h, _i) = host(false, String::new());
    let addr = direct(&h).await;
    let open = |resume| {
        let addr = addr.clone();
        async move {
            let (r, w) = tokio::net::TcpStream::connect(addr).await.unwrap().into_split();
            let (r, mut w) = handshake_viewer(r, w, "dogru-parola").await.unwrap();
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
        let (mut r, mut w) = handshake_viewer(r, w, "dogru-parola").await.unwrap();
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
