//! Ana pencere: yan menü, sayfalar, gelen istek onayı.
mod chat;
mod explorer;
mod home;
#[cfg(windows)]
mod install;
mod session;
mod settings;
mod single;
mod theme;
mod tray;
mod update;

use crate::config::{random_password, Config};
use crate::host::{Host, RelayStatus};
use crate::p2p;
use crate::platform::{self, KeepAwake};
use crate::proto;
use crate::viewer::Session;
use eframe::egui::{self, Align2, Color32, Sense, Vec2};
use session::View;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::*;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    History,
    Settings,
}

struct App {
    rt: tokio::runtime::Handle,
    host: Arc<Host>,
    cfg: Config,
    /// Ayarlar sayfasında düzenlenen kopya.
    draft: Config,
    id_rx: std::sync::mpsc::Receiver<u32>,
    page: Page,
    address: String,
    password: String,
    show_password: bool,
    focus_password: bool,
    search: String,
    /// Yeniden adlandırılan bilgisayarın adresi ve yazılan ad.
    rename: Option<(String, String)>,
    previews: HashMap<String, Option<egui::TextureHandle>>,
    scroll_top: bool,
    page_since: Instant,
    view: Option<View>,
    error: Option<String>,
    toast: Option<(Instant, String)>,
    asked: bool,
    autostart: Option<bool>,
    awake: Option<KeepAwake>,
    local_ip: (Instant, Option<String>),
    missing: (Instant, Vec<platform::Missing>),
    logo: Option<egui::TextureHandle>,
    /// Bağlanan kişiyle sohbet.
    chat: chat::Chat,
    chat_count: usize,
    updates: update::Updates,
    #[cfg(windows)]
    install: install::Install,
    tray: Option<tray::Tray>,
    tray_tx: std::sync::mpsc::Sender<tray::Event>,
    tray_rx: std::sync::mpsc::Receiver<tray::Event>,
    /// Pencere kapalı, simge durumunda.
    hidden: bool,
    quitting: bool,
}

const RENDERER: &str = "RIVADESK_RENDERER";

pub fn run(rt: tokio::runtime::Handle, connect: Option<String>, password: String) -> anyhow::Result<()> {
    let gl = std::env::var(RENDERER).is_ok_and(|r| r == "gl");
    let old_version = std::env::var(crate::update::FROM).ok();
    // Güncellemeden sonra açılan kopya, kapanmakta olan eskisine takılmamalı.
    let first = connect.is_none() && !gl && old_version.is_none();
    if first && single::hand_over() {
        return Ok(());
    }
    #[cfg(windows)]
    if first && crate::setup::hand_over() {
        return Ok(());
    }
    std::thread::spawn(crate::update::clean);
    let cfg = Config::load()?;
    #[cfg(target_os = "linux")]
    if cfg.menu {
        platform::app_menu(true);
    }
    let fixed = !cfg.fixed_password.is_empty();
    let host = Arc::new(Host::new(
        if fixed { cfg.fixed_password.clone() } else { random_password() },
        fixed && cfg.auto_accept,
        p2p::or_builtin(&cfg.relay),
        cfg.direct,
    ));
    host.state.lock().unwrap().perms = cfg.perms;
    let icon = image::load_from_memory(include_bytes!("../../../assets/icon.png"))?.into_rgba8();
    let logo = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width() as usize, icon.height() as usize],
        &icon,
    );
    let alone = connect.is_none();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Riva Desk")
            .with_app_id("rivadesk")
            .with_icon(egui::IconData { width: icon.width(), height: icon.height(), rgba: icon.into_raw() })
            .with_inner_size([1120.0, 780.0])
            .with_min_inner_size([640.0, 480.0])
            .with_drag_and_drop(true),
        renderer: if gl { eframe::Renderer::Glow } else { eframe::Renderer::Wgpu },
        ..Default::default()
    };
    let result = eframe::run_native(
        "Riva Desk",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx, cfg.light, cfg.accent, cfg.scale);
            let ctx = cc.egui_ctx.clone();
            *host.on_change.lock().unwrap() = Box::new(move || ctx.request_repaint());
            let (id_tx, id_rx) = std::sync::mpsc::channel();
            *host.on_id.lock().unwrap() = Box::new(move |id| {
                // Kimliği hemen diske yaz: yeniden bağlanırken aynısı istensin.
                if let Ok(mut c) = Config::load() {
                    if c.id != Some(id) {
                        c.id = Some(id);
                        if let Err(e) = c.save() {
                            eprintln!("kimlik kaydedilemedi: {e:#}");
                        }
                    }
                }
                let _ = id_tx.send(id);
            });
            rt.spawn(host.clone().run());
            let (tray_tx, tray_rx) = std::sync::mpsc::channel();
            if alone {
                let (tx, ctx) = (tray_tx.clone(), cc.egui_ctx.clone());
                single::listen(move || {
                    let _ = tx.send(tray::Event::Open);
                    ctx.request_repaint();
                });
            }
            let mut app = App {
                address: connect.clone().unwrap_or_default(),
                password,
                show_password: false,
                focus_password: false,
                search: String::new(),
                rename: None,
                previews: HashMap::new(),
                scroll_top: false,
                page_since: Instant::now(),
                draft: cfg.clone(),
                awake: cfg.keep_awake.then(KeepAwake::new),
                updates: update::Updates::new(cc.egui_ctx.clone(), rt.clone(), cfg.updates),
                cfg,
                rt,
                host,
                id_rx,
                page: Page::Home,
                view: None,
                error: None,
                toast: old_version.map(|old| {
                    let text = match old == crate::update::CURRENT {
                        true => "Riva Desk bu bilgisayara kuruldu".into(),
                        false => format!("Riva Desk {} sürümüne güncellendi", crate::update::CURRENT),
                    };
                    (Instant::now(), text)
                }),
                asked: false,
                autostart: platform::autostart(),
                local_ip: (Instant::now(), local_ip()),
                missing: (Instant::now(), platform::missing_permissions()),
                logo: Some(cc.egui_ctx.load_texture("logo", logo, egui::TextureOptions::LINEAR)),
                chat: Default::default(),
                chat_count: 0,
                #[cfg(windows)]
                install: Default::default(),
                tray: None,
                tray_tx,
                tray_rx,
                hidden: false,
                quitting: false,
            };
            if alone {
                app.show_tray(&cc.egui_ctx);
            }
            if connect.is_some() && !app.password.is_empty() {
                app.connect(&cc.egui_ctx);
            }
            Ok(Box::new(app))
        }),
    );
    match result {
        Ok(()) => Ok(()),
        // Bazı sanal makinelerde ve eski sürücülerde ilk çizici açılmaz: OpenGL ile dene.
        Err(e) if !gl => {
            eprintln!("çizici açılamadı ({e}), OpenGL deneniyor");
            let s = std::process::Command::new(std::env::current_exe()?)
                .args(std::env::args_os().skip(1))
                .env(RENDERER, "gl")
                .status()?;
            anyhow::ensure!(s.success(), "pencere açılamadı: {e}");
            Ok(())
        }
        Err(e) => anyhow::bail!("Pencere açılamadı. Ekran kartı sürücünüzü güncelleyin.\n\n{e}"),
    }
}

/// Dışarıya giden yolun yerel adresi; UDP `connect` hiçbir paket göndermez.
fn local_ip() -> Option<String> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip().to_string())
}

impl eframe::App for App {
    /// Pencere simge durumundayken de çalışır: istekler gözden kaçmasın.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(id) = self.id_rx.try_recv() {
            self.cfg.id = Some(id);
        }
        while let Ok(e) = self.tray_rx.try_recv() {
            match e {
                tray::Event::Open => self.reveal(ctx),
                tray::Event::Quit => self.quit(ctx),
            }
        }
        if self.updates.state.lock().unwrap().stage == update::Stage::Done && !self.quitting {
            self.quit(ctx);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting && self.cfg.tray && self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            // Uzak oturum arka planda unutulmasın.
            if let Some(mut v) = self.view.take() {
                v.leave(ctx);
                self.keep_preview(&v);
            }
            if !std::mem::replace(&mut self.hidden, true) {
                platform::notify("Riva Desk arka planda çalışıyor", "Bilgisayarınıza bağlanılabilir. Kapatmak için saatin yanındaki simgeyi kullanın.");
            }
        }
        self.announce_update();
        #[cfg(windows)]
        self.finish_install(ctx);

        let focused = ctx.input(|i| i.focused);
        let (request, lines, who) = {
            let s = self.host.state.lock().unwrap();
            let last = s.chat.last().filter(|l| !l.0).map(|l| l.1.clone());
            (
                s.request.as_ref().map(|r| r.name.clone()),
                (s.chat.len(), last),
                s.active.as_ref().map(|a| a.name.clone()),
            )
        };
        if request.is_some() && !self.asked {
            use egui::ViewportCommand as V;
            self.reveal(ctx);
            ctx.send_viewport_cmd(V::RequestUserAttention(egui::UserAttentionType::Critical));
            if !focused {
                let name = request.as_deref().unwrap_or_default();
                platform::notify("Bağlantı isteği", &format!("{name} bu bilgisayara bağlanmak istiyor."));
            }
        }
        self.asked = request.is_some();
        if lines.0 != std::mem::replace(&mut self.chat_count, lines.0) {
            if let Some(text) = lines.1 {
                self.chat.open = true;
                if !focused {
                    platform::notify(&who.unwrap_or_default(), &text);
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.active_banner(ui);
        if let Some(mut v) = self.view.take() {
            if let Some((addr, name, os)) = v.newly_connected() {
                self.cfg.remember(&addr, &name, &os);
                self.save();
            }
            if let Some((addr, mac)) = v.mac() {
                if let Some(r) = self.cfg.history.iter_mut().find(|r| r.address == addr && r.mac != Some(mac)) {
                    r.mac = Some(mac);
                    self.save();
                }
            }
            match v.show(ui, &self.rt) {
                None => {
                    let old = (self.cfg.quality, self.cfg.limit, self.cfg.rate);
                    if (v.quality, v.limit, v.fps) != old {
                        (self.cfg.quality, self.cfg.limit, self.cfg.rate) = (v.quality, v.limit, v.fps);
                        self.save();
                    }
                    self.view = Some(v)
                }
                Some(end) => {
                    v.leave(&ctx);
                    self.keep_preview(&v);
                    self.error = end;
                    self.page = Page::Home;
                }
            }
        } else {
            self.sidebar(ui);
            let bg = pal(ui).bg;
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(bg).inner_margin(egui::Margin::symmetric(0, 0)))
                .show(ui, |ui| {
                    // Sayfa değişince içerik yumuşakça belirir.
                    let t = (self.page_since.elapsed().as_secs_f32() / 0.18).min(1.0);
                    if t < 1.0 {
                        ui.set_opacity(t);
                        ui.ctx().request_repaint();
                    }
                    let mut scroll = egui::ScrollArea::vertical().id_salt(self.page as u8).auto_shrink(false);
                    if std::mem::take(&mut self.scroll_top) {
                        scroll = scroll.vertical_scroll_offset(0.0);
                    }
                    scroll.show(ui, |ui| {
                        egui::Frame::new().inner_margin(egui::Margin::symmetric(32, 28)).show(ui, |ui| {
                            ui.set_width(ui.available_width().min(1040.0));
                            match self.page {
                                Page::Home => self.home(ui),
                                Page::History => self.history(ui),
                                Page::Settings => self.settings(ui),
                            }
                        });
                    });
                });
        }
        self.rename_dialog(&ctx);
        self.request_dialog(&ctx);
        self.update_dialog(&ctx);
        self.host_chat(&ctx);
        self.show_toast(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(mut v) = self.view.take() {
            v.leave(&egui::Context::default());
            self.keep_preview(&v);
        }
    }
}

impl App {
    fn show_tray(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        self.tray = if self.cfg.tray {
            tray::Tray::new(self.tray_tx.clone(), move || ctx.request_repaint())
        } else {
            None
        };
    }

    /// Gizlenmiş ya da küçültülmüş pencereyi öne getirir.
    fn reveal(&mut self, ctx: &egui::Context) {
        use egui::ViewportCommand as V;
        self.hidden = false;
        ctx.send_viewport_cmd(V::Visible(true));
        ctx.send_viewport_cmd(V::Minimized(false));
        ctx.send_viewport_cmd(V::Focus);
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn host_chat(&mut self, ctx: &egui::Context) {
        let (who, lines) = {
            let s = self.host.state.lock().unwrap();
            (s.active.as_ref().map(|a| a.name.clone()), s.chat.clone())
        };
        match who {
            Some(who) => {
                if let Some(text) = self.chat.show(ctx, &who, &lines) {
                    self.host.say(&text);
                }
            }
            None => self.chat = Default::default(),
        }
    }

    fn connect(&mut self, ctx: &egui::Context) {
        self.error = None;
        let addr = self.address.trim().to_string();
        // "123 456 789" ile "123456789" geçmişte aynı bilgisayar sayılmalı.
        let addr = match proto::parse_target(&addr) {
            Ok(proto::Target::Id(id)) => id.to_string(),
            Ok(proto::Target::Direct(_)) => addr,
            Err(e) => {
                self.error = Some(e.to_string());
                return;
            }
        };
        let wake = ctx.clone();
        let session = Session::start(
            &self.rt,
            addr,
            self.password.trim().to_string(),
            p2p::or_builtin(&self.cfg.relay),
            proto::device_name(),
            crate::files::download_dir(),
            // Gecikmesiz istek pencereyi iki kez çizdirir; video karesinde ikincisi boşunadır.
            move || wake.request_repaint_after(Duration::from_nanos(1)),
        );
        self.password.clear();
        self.view = Some(View::new(session, self.cfg.quality, self.cfg.limit, self.cfg.rate));
    }

    /// Oturumun son görüntüsünü bilgisayar kartında göstermek için saklar.
    fn keep_preview(&mut self, v: &View) {
        if !self.cfg.previews {
            return;
        }
        let Some((address, img)) = v.preview() else { return };
        let save = || -> anyhow::Result<()> {
            let path = crate::config::preview_path(&address)?;
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d)?;
                #[cfg(unix)]
                std::fs::set_permissions(d, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
            }
            Ok(img.save(path)?)
        };
        if let Err(e) = save() {
            eprintln!("önizleme kaydedilemedi: {e:#}");
        }
        self.previews.remove(&address);
    }

    fn save(&mut self) {
        if let Err(e) = self.cfg.save() {
            self.say(format!("Ayarlar kaydedilemedi: {e:#}"));
        }
    }

    fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((Instant::now(), text.into()));
    }

    fn copy(&mut self, ui: &egui::Ui, text: &str, what: &str) {
        ui.ctx().copy_text(text.into());
        self.say(format!("{what} kopyalandı"));
    }

    fn show_toast(&mut self, ctx: &egui::Context) {
        let Some((at, text)) = &self.toast else { return };
        let left = Duration::from_secs(3).saturating_sub(at.elapsed());
        if left.is_zero() {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(left);
        egui::Area::new(egui::Id::unique("toast"))
            .anchor(Align2::CENTER_BOTTOM, [0.0, -24.0])
            .order(egui::Order::Tooltip)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(12).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        dot(ui, pal(ui).accent);
                        ui.label(text);
                    });
                });
            });
    }

    /// Bu bilgisayar izlenirken her zaman görünen uyarı şeridi.
    fn active_banner(&mut self, ui: &mut egui::Ui) {
        let Some(a) = self.host.state.lock().unwrap().active.clone() else { return };
        // Pencere görünmüyorken süreyi saymanın anlamı yok.
        if !self.hidden && ui.input(|i| i.viewport().minimized) != Some(true) {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        let p = pal(ui);
        egui::Panel::top("banner")
            .frame(egui::Frame::new().fill(p.red).inner_margin(egui::Margin::symmetric(16, 8)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(38.0);
                    let white = |t: String, f| egui::RichText::new(t).font(f).color(Color32::WHITE);
                    ui.label(white(icon::EYE.into(), icons(18.0)));
                    let text = format!("{} bu bilgisayara bağlı", a.name);
                    ui.label(white(text, semi(14.0)));
                    ui.label(white(clock(a.since.elapsed().as_secs()), body(14.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, Kind::Plain, Some(icon::UNPLUG), "Bağlantıyı kes", None).clicked() {
                            self.host.disconnect();
                        }
                        if self.host.can_chat()
                            && button(ui, Kind::Plain, Some(icon::CHAT), "Sohbet", None).clicked()
                        {
                            self.chat.open ^= true;
                        }
                    });
                });
            });
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let slim = ui.available_width() < 860.0;
        egui::Panel::left("menu")
            .resizable(false)
            .exact_size(if slim { 72.0 } else { 216.0 })
            .frame(egui::Frame::new().fill(p.side).inner_margin(14))
            .show(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if let Some(l) = &self.logo {
                        ui.image((l.id(), Vec2::splat(34.0)));
                    }
                    if !slim {
                        ui.label(egui::RichText::new("Riva Desk").font(semi(18.0)).color(p.text));
                    }
                });
                ui.add_space(18.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                for (page, icon, name) in [
                    (Page::Home, icon::HOME, "Bağlan"),
                    (Page::History, icon::HISTORY, "Geçmiş"),
                    (Page::Settings, icon::SETTINGS, "Ayarlar"),
                ] {
                    if nav(ui, icon, name, self.page == page, slim).clicked() && self.page != page {
                        self.page = page;
                        self.page_since = Instant::now();
                        if page == Page::Settings {
                            self.draft = self.cfg.clone();
                        }
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let (relay, direct) = {
                        let s = self.host.state.lock().unwrap();
                        (s.relay.clone(), s.direct.clone())
                    };
                    let (color, text, sub) = match relay {
                        RelayStatus::Online(_) => (p.green, "Çevrimiçi", "Kimlikle bağlanılabilir".to_string()),
                        RelayStatus::Connecting => (p.amber, "Bağlanılıyor…", String::new()),
                        RelayStatus::Failed(e) => (p.red, "Sunucuya ulaşılamıyor", e),
                        RelayStatus::Off if self.cfg.direct && direct.is_err() => {
                            (p.red, "Bağlantı alınamıyor", direct.unwrap_err())
                        }
                        RelayStatus::Off if self.cfg.direct => {
                            (p.green, "Yerel ağda hazır", "IP ile bağlanılabilir".into())
                        }
                        RelayStatus::Off => (p.muted, "Kapalı", "Gelen bağlantı alınmıyor".into()),
                    };
                    let tip = if slim { format!("{text}. {sub}") } else { sub.clone() };
                    if !sub.is_empty() && !slim {
                        ui.add(egui::Label::new(egui::RichText::new(sub).size(12.0).color(p.muted)).truncate());
                    }
                    ui.horizontal(|ui| {
                        ui.set_min_height(32.0);
                        dot(ui, color);
                        if !slim {
                            ui.label(egui::RichText::new(text).font(semi(13.0)).color(p.text));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (ico, tip) =
                                if self.cfg.light { (icon::MOON, "Koyu tema") } else { (icon::SUN, "Açık tema") };
                            if icon_button(ui, ico, tip).clicked() {
                                self.cfg.light ^= true;
                                self.look(ui.ctx());
                            }
                        });
                    })
                    .response
                    .on_hover_text(tip);
                    self.update_badge(ui, slim);
                });
            });
    }

    /// Görünüm ayarlarını uygular ve saklar.
    fn look(&mut self, ctx: &egui::Context) {
        theme::apply(ctx, self.cfg.light, self.cfg.accent, self.cfg.scale);
        self.save();
    }

    fn request_dialog(&mut self, ctx: &egui::Context) {
        let who = {
            let s = self.host.state.lock().unwrap();
            s.request.as_ref().map(|r| (r.name.clone(), r.address.clone(), r.at))
        };
        let Some((name, address, at)) = who else { return };
        egui::Modal::new(egui::Id::unique("istek")).show(ctx, |ui| {
            let p = pal(ui);
            egui::Frame::new().inner_margin(14).show(ui, |ui| {
                ui.set_width(400.0);
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 28.0, p.accent_soft);
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::USER, icons(28.0), p.accent_text);
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(&name).font(semi(19.0)).color(p.text));
                    muted(ui, "bu bilgisayara bağlanmak istiyor");
                    muted(ui, address);
                });
                ui.add_space(12.0);
                // Küçük pencerede düğmeler hep görünür kalsın.
                let h = (ctx.content_rect().height() - 360.0).max(90.0);
                egui::ScrollArea::vertical().max_height(h).show(ui, |ui| self.perm_rows(ui));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(icon::WARNING).font(icons(17.0)).color(p.amber));
                    muted(ui, "Yalnızca tanıdığınız kişilere izin verin.");
                });
                let left = crate::host::APPROVAL_TIMEOUT.saturating_sub(at.elapsed());
                ctx.request_repaint_after(Duration::from_millis(250));
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
                ui.painter().rect_filled(r, 2, p.hover);
                let part = left.as_secs_f32() / crate::host::APPROVAL_TIMEOUT.as_secs_f32();
                let done = egui::Rect::from_min_size(r.min, Vec2::new(r.width() * part, 4.0));
                ui.painter().rect_filled(done, 2, p.accent);
                muted(ui, format!("{} saniye içinde yanıtlanmazsa reddedilir.", left.as_secs()));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 8.0) / 2.0;
                    let no = button(ui, Kind::Plain, None, "Reddet", Some(w)).clicked();
                    let yes = button(ui, Kind::Primary, Some(icon::CHECK), "Kabul et", Some(w)).clicked();
                    if yes || no {
                        if let Some(r) = self.host.update(|s| s.request.take()) {
                            let _ = r.reply.send(yes);
                        }
                    }
                });
            });
        });
    }

    fn perm_rows(&mut self, ui: &mut egui::Ui) {
        let mut p = self.host.state.lock().unwrap().perms;
        let old = p;
        for (ico, name, on) in [
            (icon::MOUSE, "Fare ve klavye", &mut p.input),
            (icon::CLIPBOARD, "Pano paylaşımı", &mut p.clipboard),
            (icon::FILE_UP, "Dosya gönderebilsin", &mut p.files),
            (icon::FOLDER, "Dosyalarımı görüp alabilsin", &mut p.browse),
            (icon::SOUND, "Bilgisayarın sesi", &mut p.sound),
            (icon::POWER, "Kilitleme ve kapatma", &mut p.power),
        ] {
            row(ui, ico, name, "", |ui| toggle(ui, on, name));
        }
        if p != old {
            self.host.update(|s| s.perms = p);
            self.cfg.perms = p;
            self.save();
        }
    }
}

fn nav(ui: &mut egui::Ui, ico: char, name: &str, on: bool, slim: bool) -> egui::Response {
    let p = pal(ui);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    if on || resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 9, if on { p.accent_soft } else { p.hover });
    }
    let color = if on { p.accent_text } else { p.muted };
    let y = r.center().y;
    let x = if slim { r.center().x } else { r.left() + 24.0 };
    ui.painter().text(egui::pos2(x, y), Align2::CENTER_CENTER, ico, icons(19.0), color);
    let (font, color) = if on { (semi(14.0), p.accent_text) } else { (body(14.0), p.text) };
    if slim {
        return resp.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    ui.painter().text(egui::pos2(r.left() + 46.0, y), Align2::LEFT_CENTER, name, font, color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
