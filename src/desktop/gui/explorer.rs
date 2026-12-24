//! Karşı bilgisayarın dosyaları: gezinme, alma ve gönderme.
use super::theme::*;
use crate::proto::{Listing, ToHost};
use crate::viewer::Session;
use eframe::egui::{self, Align2, RichText, Sense, Vec2};

#[derive(Default)]
pub struct Explorer {
    pub open: bool,
    shown: Listing,
    waiting: bool,
    search: String,
}

pub fn bytes(n: u64) -> String {
    let mut v = n as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if v < 1000.0 {
            let text = if unit == "B" || v >= 100.0 { format!("{v:.0} {unit}") } else { format!("{v:.1} {unit}") };
            return text.replace('.', ",");
        }
        v /= 1000.0;
    }
    format!("{v:.1} TB").replace('.', ",")
}

impl Explorer {
    /// Açık klasör; başlangıç yerlerinde boş.
    pub fn folder(&self) -> &str {
        if self.open { &self.shown.path } else { "" }
    }

    fn go(&mut self, s: &Session, path: String) {
        self.waiting = true;
        self.search.clear();
        s.send(ToHost::List(path));
    }

    pub fn refresh(&mut self, s: &Session) {
        self.go(s, self.shown.path.clone());
    }

    pub fn show(&mut self, ctx: &egui::Context, s: &Session, rt: &tokio::runtime::Handle) {
        if let Some(l) = s.state.lock().unwrap().listing.take() {
            self.waiting = false;
            // Açılamayan klasör için eskisi yerinde kalır, neden üstte yazar.
            if l.error.is_some() && !self.shown.entries.is_empty() {
                self.shown.error = l.error;
            } else {
                self.shown = l;
            }
        }
        if !self.open {
            return;
        }
        let mut open = true;
        let screen = ctx.content_rect().size();
        egui::Window::new("Karşı bilgisayarın dosyaları")
            .id(egui::Id::unique("dosyalar"))
            .open(&mut open)
            .collapsible(false)
            .default_size([620.0f32.min(screen.x - 40.0), 460.0f32.min(screen.y - 120.0)])
            .min_size([380.0, 260.0])
            .default_pos([24.0, 72.0])
            .show(ctx, |ui| self.body(ui, s, rt));
        self.open = open;
    }

    fn body(&mut self, ui: &mut egui::Ui, s: &Session, rt: &tokio::runtime::Handle) {
        let p = pal(ui);
        let mut go = None;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(self.shown.parent.is_some(), |ui| {
                if icon_button(ui, icon::UP, "Üst klasör").clicked() {
                    go = self.shown.parent.clone();
                }
            });
            if icon_button(ui, icon::HOUSE, "Başlangıç yerleri").clicked() {
                go = Some(String::new());
            }
            if icon_button(ui, icon::REFRESH, "Yenile").clicked() {
                go = Some(self.shown.path.clone());
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                field(ui, &mut self.search, "Bu klasörde ara", false, 150.0);
                if self.waiting {
                    ui.add(egui::Spinner::new().size(18.0).color(p.accent));
                }
                let at = if self.shown.path.is_empty() { "Başlangıç yerleri" } else { &self.shown.path };
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(at).font(semi(13.5)).color(p.text)).truncate());
                });
            });
        });
        if let Some(e) = &self.shown.error {
            ui.colored_label(p.red, e);
        }
        ui.separator();

        let q = self.search.to_lowercase();
        let rows: Vec<_> = self.shown.entries.iter().filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q)).collect();
        let height = ui.available_height() - 58.0;
        const ROW: f32 = 34.0;
        if rows.is_empty() && !self.waiting && self.shown.error.is_none() {
            muted(ui, if q.is_empty() { "Klasör boş." } else { "Eşleşen dosya yok." });
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink(false).show_rows(
            ui,
            ROW,
            rows.len(),
            |ui, range| {
                for e in &rows[range] {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &e.name));
                    if resp.contains_pointer() || resp.has_focus() {
                        ui.painter().rect_filled(r, 7, p.hover);
                    }
                    let y = r.center().y;
                    let (ico, color) = if e.dir { (icon::FOLDER, p.accent_text) } else { (icon::FILE, p.muted) };
                    ui.painter().text(egui::pos2(r.left() + 18.0, y), Align2::CENTER_CENTER, ico, icons(18.0), color);
                    let info = r.right() - 220.0;
                    let clip = egui::Rect::from_min_max(r.min, egui::pos2(info - 8.0, r.bottom()));
                    ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).text(
                        egui::pos2(r.left() + 38.0, y),
                        Align2::LEFT_CENTER,
                        &e.name,
                        body(14.0),
                        p.text,
                    );
                    if e.modified > 0 {
                        let old = crate::config::now().saturating_sub(e.modified);
                        ui.painter().text(egui::pos2(info, y), Align2::LEFT_CENTER, ago(old), body(12.0), p.muted);
                    }
                    if !e.dir {
                        let at = egui::pos2(r.right() - 44.0, y);
                        ui.painter().text(at, Align2::RIGHT_CENTER, bytes(e.size), body(12.0), p.muted);
                    }
                    // Başlangıç yerleri bütün hâlinde indirilmez.
                    if !self.shown.path.is_empty() {
                        let at = egui::Rect::from_center_size(egui::pos2(r.right() - 20.0, y), Vec2::splat(30.0));
                        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(&e.path));
                        let tip = if e.dir { "Klasörü bu bilgisayara indir" } else { "Bu bilgisayara indir" };
                        if icon_button(&mut c, icon::DOWNLOAD, tip).clicked() {
                            s.send(ToHost::Get(e.path.clone()));
                        }
                    }
                    if e.dir && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        go = Some(e.path.clone());
                    }
                }
            },
        );
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal(|ui| {
            let to = self.shown.path.clone();
            for (ico, name, dir) in [(icon::FILE_UP, "Dosya gönder", false), (icon::FOLDER, "Klasör gönder", true)] {
                if button(ui, Kind::Plain, Some(ico), name, None).on_hover_text("Açık olan klasöre gönderir").clicked() {
                    pick(s, rt, &to, dir);
                }
            }
            if button(ui, Kind::Plain, Some(icon::DOWNLOAD), "İndirilenleri aç", None).clicked() {
                crate::platform::open(crate::files::download_dir().as_os_str());
            }
        });
        if let Some(path) = go {
            self.go(s, path);
        }
    }
}

/// Seçim penceresini açar, seçilenleri karşı taraftaki `to` klasörüne gönderir.
pub fn pick(s: &Session, rt: &tokio::runtime::Handle, to: &str, dir: bool) {
    let (files, to) = (s.files.clone(), to.to_string());
    let d = rfd::AsyncFileDialog::new();
    let pick = async move {
        if dir {
            d.set_title("Gönderilecek klasör").pick_folder().await.into_iter().collect()
        } else {
            d.set_title("Gönderilecek dosyalar").pick_files().await.unwrap_or_default()
        }
    };
    rt.spawn(async move {
        for f in pick.await {
            files.send(f.path().to_path_buf(), &to);
        }
    });
}
