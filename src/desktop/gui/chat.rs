//! Sohbet penceresi; bağlanan ve bağlanılan tarafta aynıdır.
use super::theme::*;
use eframe::egui::{self, Color32, RichText};

#[derive(Default)]
pub struct Chat {
    pub open: bool,
    text: String,
    seen: usize,
    /// Bir önceki karede ekrandaydı.
    shown: bool,
    told: usize,
}

impl Chat {
    /// Okunmamış mesaj sayısı.
    pub fn unread(&self, lines: &[(bool, String)]) -> usize {
        lines.get(self.seen.min(lines.len())..).unwrap_or(&[]).iter().filter(|l| !l.0).count()
    }

    /// Pencere kapalıyken yeni gelen son mesaj; her biri bir kez verilir.
    pub fn news<'a>(&mut self, lines: &'a [(bool, String)]) -> Option<&'a str> {
        let from = std::mem::replace(&mut self.told, lines.len()).min(lines.len());
        lines[from..].iter().rfind(|l| !l.0 && !self.open).map(|l| l.1.as_str())
    }

    /// Gönderilecek metin varsa döndürür.
    pub fn show(&mut self, ctx: &egui::Context, with: &str, lines: &[(bool, String)]) -> Option<String> {
        // Yeni oturumda liste baştan başlar.
        self.seen = self.seen.min(lines.len());
        let first = !std::mem::replace(&mut self.shown, self.open);
        if !self.open {
            return None;
        }
        self.seen = lines.len();
        let mut send = None;
        let mut open = true;
        egui::Window::new(format!("Sohbet: {with}"))
            .id(egui::Id::unique("sohbet"))
            .open(&mut open)
            .collapsible(false)
            .default_size([330.0, 380.0])
            .min_size([260.0, 220.0])
            .anchor(egui::Align2::RIGHT_TOP, [-16.0, 70.0])
            .show(ctx, |ui| {
                let p = pal(ui);
                let list = ui.available_height() - 52.0;
                egui::ScrollArea::vertical().max_height(list).stick_to_bottom(true).auto_shrink(false).show(ui, |ui| {
                    if lines.is_empty() {
                        muted(ui, "Yazdıklarınızı yalnızca ikiniz görürsünüz. Oturum bitince silinir.");
                    }
                    for (mine, text) in lines {
                        let side = if *mine { egui::Align::Max } else { egui::Align::Min };
                        ui.with_layout(egui::Layout::top_down(side), |ui| {
                            ui.set_max_width(ui.available_width());
                            let (fill, fg) = if *mine { (p.accent, Color32::WHITE) } else { (p.hover, p.text) };
                            egui::Frame::new().fill(fill).corner_radius(11).inner_margin(9).show(ui, |ui| {
                                ui.set_max_width(ui.available_width().min(240.0));
                                ui.add(egui::Label::new(RichText::new(text).color(fg)).wrap().selectable(true));
                            });
                        });
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 48.0;
                    let f = field(ui, &mut self.text, "Mesaj yazın", false, w);
                    if first {
                        f.request_focus();
                    }
                    let enter = f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (icon_button(ui, icon::SEND, "Gönder").clicked() || enter) && !self.text.trim().is_empty() {
                        send = Some(std::mem::take(&mut self.text));
                        f.request_focus();
                    }
                });
            });
        self.open = open;
        send
    }
}
