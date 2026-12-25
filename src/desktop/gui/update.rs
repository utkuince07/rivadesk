//! Güncelleme penceresi ve arka plan denetimi.
use super::theme::*;
use super::App;
use crate::update::{self, Update, CURRENT};
use eframe::egui::{self, RichText};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, PartialEq)]
pub enum Stage {
    Idle,
    Checking,
    Latest,
    Installing(f32),
    /// Yeni sürüm açıldı, bu kopya kapanıyor.
    Done,
    Failed(String),
}

pub struct State {
    pub found: Option<Update>,
    pub stage: Stage,
}

pub struct Updates {
    pub state: Arc<Mutex<State>>,
    /// Kendiliğinden denetim açık mı.
    pub auto: Arc<AtomicBool>,
    pub open: bool,
    ctx: egui::Context,
    rt: tokio::runtime::Handle,
}

const EVERY: Duration = Duration::from_secs(6 * 3600);
pub const SITE: &str = "https://rivadesk.vercel.app";

async fn look(state: &Mutex<State>, ctx: &egui::Context, quiet: bool) {
    let set = |f: &dyn Fn(&mut State)| {
        f(&mut state.lock().unwrap());
        ctx.request_repaint();
    };
    if matches!(state.lock().unwrap().stage, Stage::Installing(_) | Stage::Checking) {
        return;
    }
    if !quiet {
        set(&|s| s.stage = Stage::Checking);
    }
    match update::check().await {
        Ok(Some(u)) => set(&|s| (s.found, s.stage) = (Some(u.clone()), Stage::Idle)),
        Ok(None) => set(&|s| (s.found, s.stage) = (None, Stage::Latest)),
        Err(e) if !quiet => set(&|s| s.stage = Stage::Failed(format!("{e:#}"))),
        Err(_) => {}
    }
}

impl Updates {
    pub fn new(ctx: egui::Context, rt: tokio::runtime::Handle, on: bool) -> Self {
        let state = Arc::new(Mutex::new(State { found: None, stage: Stage::Idle }));
        let auto = Arc::new(AtomicBool::new(on));
        let (s, a, c) = (state.clone(), auto.clone(), ctx.clone());
        rt.spawn(async move {
            // Açılışta ağ henüz hazır olmayabilir.
            tokio::time::sleep(Duration::from_secs(5)).await;
            loop {
                if a.load(Ordering::Relaxed) {
                    look(&s, &c, true).await;
                }
                tokio::time::sleep(EVERY).await;
            }
        });
        Self { state, auto, open: false, ctx, rt }
    }

    pub fn check(&self) {
        let (s, c) = (self.state.clone(), self.ctx.clone());
        self.rt.spawn(async move { look(&s, &c, false).await });
    }

    fn install(&self, u: Update) {
        let (state, ctx) = (self.state.clone(), self.ctx.clone());
        state.lock().unwrap().stage = Stage::Installing(0.0);
        self.rt.spawn(async move {
            let r = update::install(&u, |p| {
                state.lock().unwrap().stage = Stage::Installing(p);
                ctx.request_repaint();
            })
            .await;
            state.lock().unwrap().stage = match r {
                Ok(()) => Stage::Done,
                Err(e) => Stage::Failed(format!("{e:#}")),
            };
            ctx.request_repaint();
        });
    }
}

impl App {
    /// Yeni sürüm bulunduysa bir kez bildirim gösterir.
    pub(super) fn announce_update(&mut self) {
        let Some(v) = self.updates.state.lock().unwrap().found.as_ref().map(|u| u.version.clone()) else { return };
        if self.cfg.updates && self.cfg.seen_update != v {
            crate::platform::notify(
                &format!("Riva Desk {v} çıktı"),
                "Yenilikleri görmek ve güncellemek için Riva Desk'i açın.",
            );
            self.cfg.seen_update = v;
            self.save();
        }
    }

    /// Yan menüdeki haber; dar menüde yalnızca simge.
    pub(super) fn update_badge(&mut self, ui: &mut egui::Ui, slim: bool) {
        let Some(v) = self.updates.state.lock().unwrap().found.as_ref().map(|u| u.version.clone()) else { return };
        let text = if slim { String::new() } else { format!("{v} hazır") };
        let w = ui.available_width();
        let r = button(ui, Kind::Primary, Some(icon::DOWNLOAD), &text, Some(w));
        if r.on_hover_text(format!("Riva Desk {v} çıktı, görmek için tıklayın")).clicked() {
            self.updates.open = true;
        }
    }

    pub(super) fn update_dialog(&mut self, ctx: &egui::Context) {
        if !self.updates.open {
            return;
        }
        let (found, stage) = {
            let s = self.updates.state.lock().unwrap();
            (s.found.clone(), s.stage.clone())
        };
        let Some(u) = found else {
            self.updates.open = false;
            return;
        };
        let busy = matches!(stage, Stage::Installing(_) | Stage::Done);
        let connected = self.view.is_some() || self.host.state.lock().unwrap().active.is_some();
        let modal = egui::Modal::new(egui::Id::unique("guncelleme")).show(ctx, |ui| {
            egui::Frame::new().inner_margin(14).show(ui, |ui| {
                let p = pal(ui);
                ui.set_width(440.0);
                ui.label(RichText::new(format!("Riva Desk {}", u.version)).font(semi(21.0)).color(p.text));
                muted(ui, format!("Kurulu sürüm: {CURRENT} · İndirme: {}", super::explorer::bytes(u.package.boyut)));
                ui.add_space(6.0);
                let h = (ctx.content_rect().height() - 330.0).clamp(90.0, 320.0);
                egui::ScrollArea::vertical().max_height(h).auto_shrink([false, true]).show(ui, |ui| {
                    for r in &u.releases {
                        if u.releases.len() > 1 {
                            heading(ui, &format!("{} · {}", r.surum, r.tarih));
                        }
                        for n in &r.notlar {
                            ui.horizontal_top(|ui| {
                                ui.label(RichText::new("•").color(p.accent_text));
                                ui.add(egui::Label::new(n).wrap());
                            });
                        }
                        ui.add_space(4.0);
                    }
                });
                ui.add_space(8.0);
                match &stage {
                    Stage::Installing(r) => {
                        ui.add(egui::ProgressBar::new(*r).show_percentage().fill(p.accent));
                        muted(ui, if *r < 1.0 {
                            "İndiriliyor. Bitince program kendiliğinden yeniden açılır."
                        } else {
                            "Kuruluyor…"
                        });
                    }
                    Stage::Done => muted(ui, "Yeni sürüm açılıyor…"),
                    Stage::Failed(e) => {
                        ui.add(egui::Label::new(RichText::new(e).color(p.red)).wrap());
                    }
                    #[cfg(windows)]
                    _ if crate::setup::installed() => {
                        muted(ui, "Kurulu olduğu için Windows yönetici onayı isteyecek. Açık olan bağlantı kapanır.")
                    }
                    _ if connected => muted(ui, "Güncelleyince açık olan bağlantı kapanır."),
                    _ => muted(ui, "Ayarlarınız, kimliğiniz ve bilgisayar listeniz aynen kalır."),
                }
                ui.add_space(8.0);
                if busy {
                    return;
                }
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 8.0) / 2.0;
                    if button(ui, Kind::Plain, None, "Sonra", Some(w)).clicked() {
                        self.updates.open = false;
                        // Yeniden açınca "Güncelle" bir daha denenebilsin.
                        self.updates.state.lock().unwrap().stage = Stage::Idle;
                    }
                    if matches!(stage, Stage::Failed(_)) {
                        if button(ui, Kind::Primary, Some(icon::GLOBE), "Siteden indir", Some(w)).clicked() {
                            crate::platform::open(SITE.as_ref());
                        }
                    } else if button(ui, Kind::Primary, Some(icon::DOWNLOAD), "Güncelle", Some(w)).clicked() {
                        self.updates.install(u.clone());
                    }
                });
            });
        });
        if modal.should_close() && !busy {
            self.updates.open = false;
        }
    }

    pub(super) fn update_settings(&mut self, ui: &mut egui::Ui) {
        heading(ui, "Güncelleme");
        ui.add_space(4.0);
        let (found, stage) = {
            let s = self.updates.state.lock().unwrap();
            (s.found.as_ref().map(|u| u.version.clone()), s.stage.clone())
        };
        let sub = match (&found, &stage) {
            (_, Stage::Checking) => "Denetleniyor…".into(),
            (Some(v), _) => format!("{v} sürümü hazır."),
            (_, Stage::Latest) => "En yeni sürümü kullanıyorsunuz.".into(),
            (_, Stage::Failed(e)) => e.clone(),
            _ => String::new(),
        };
        row(ui, icon::DOWNLOAD, &format!("Riva Desk {CURRENT}"), &sub, |ui| {
            if found.is_some() {
                if button(ui, Kind::Primary, None, "Yenilikler ve kurulum", None).clicked() {
                    self.updates.open = true;
                }
            } else if button(ui, Kind::Plain, Some(icon::REFRESH), "Denetle", None).clicked() {
                self.updates.check();
            }
        });
        let name = "Yeni sürüm çıkınca haber ver";
        let sub = "Birkaç saatte bir bakılır. Siz istemeden hiçbir şey indirilmez.";
        let on = &mut self.cfg.updates;
        if row(ui, icon::BELL, name, sub, |ui| toggle(ui, on, name)).changed() {
            self.updates.auto.store(self.cfg.updates, Ordering::Relaxed);
            self.save();
        }
    }
}
