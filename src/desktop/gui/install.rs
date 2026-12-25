//! Ayarlar sayfasındaki Windows kurulum bölümü (bkz. `setup`, `service`).
use super::theme::*;
use super::App;
use crate::setup::{self, Status};
use eframe::egui;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Install {
    /// Son bakılan durum.
    seen: Option<(Instant, Status)>,
    /// Süren kurulum; içi dolunca bitmiştir.
    work: Option<Arc<Mutex<Option<anyhow::Result<()>>>>>,
    failed: Option<String>,
}

impl Install {
    fn status(&mut self) -> Status {
        if self.seen.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(2)) {
            self.seen = Some((Instant::now(), setup::status()));
        }
        self.seen.as_ref().expect("az önce bakıldı").1.clone()
    }

    fn start(&mut self, ctx: &egui::Context) {
        let slot = Arc::new(Mutex::new(None));
        self.work = Some(slot.clone());
        self.failed = None;
        let ctx = ctx.clone();
        // Yönetici onayı beklenirken pencere donmasın.
        std::thread::spawn(move || {
            let r = std::env::current_exe().map_err(Into::into).and_then(|e| setup::ask_install(&e));
            *slot.lock().unwrap() = Some(r);
            ctx.request_repaint();
        });
    }
}

impl App {
    /// Biten kurulumu tamamlar: kurulu program açılır, bu kopya kapanır.
    pub(super) fn finish_install(&mut self, ctx: &egui::Context) {
        let Some(r) = self.install.work.as_ref().and_then(|w| w.lock().unwrap().take()) else { return };
        self.install.work = None;
        self.install.seen = None;
        let open = |_| if setup::installed() { Ok(false) } else { crate::update::launch(&setup::exe()?).map(|_| true) };
        match r.and_then(open) {
            Ok(true) => self.quit(ctx),
            Ok(false) => self.say("Kurulum onarıldı"),
            Err(e) => self.install.failed = Some(format!("{e:#}")),
        }
    }

    pub(super) fn install_settings(&mut self, ui: &mut egui::Ui) {
        heading(ui, "Yönetici pencereleri ve kilit ekranı");
        ui.add_space(4.0);
        let busy = self.install.work.is_some();
        let status = self.install.status();
        let (title, sub, action) = match &status {
            Status::None => (
                "Kurulu değil",
                "Riva Desk'i bu bilgisayara kurarsanız size bağlanan kişi yönetici onayı pencerelerini, yönetici olarak \
                 açılan programları ve kilit ekranını da görüp kullanabilir. Windows bir kez yönetici onayı ister."
                    .to_string(),
                Some("Kur"),
            ),
            Status::Older(v) => {
                ("Eski sürüm kurulu", format!("Bilgisayarda {v} kurulu, açık olan {}.", crate::update::CURRENT), Some("Yükselt"))
            }
            Status::Stopped => ("Hizmet çalışmıyor", "Onarmak için yönetici onayı gerekir.".into(), Some("Onar")),
            Status::Running => (
                "Kurulu ve çalışıyor",
                "Yönetici onayı pencereleri ve kilit ekranı da uzaktan görülüp kullanılabilir.".into(),
                None,
            ),
        };
        let sub = if busy { "Windows'un sorduğu yönetici onayı bekleniyor…".into() } else { sub };
        let ctx = ui.ctx().clone();
        row(ui, icon::SHIELD, title, &sub, |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                if let Some(a) = action {
                    if button(ui, Kind::Primary, None, a, None).clicked() {
                        self.install.start(&ctx);
                    }
                } else if button(ui, Kind::Plain, None, "Kaldır", None).clicked() {
                    if let Err(e) = setup::ask_uninstall() {
                        self.install.failed = Some(format!("{e:#}"));
                    }
                }
            });
        });
        if let Some(e) = &self.install.failed {
            ui.colored_label(pal(ui).red, e);
        }
        // Durum dışarıdan değişebilir.
        ctx.request_repaint_after(Duration::from_secs(2));
    }
}
