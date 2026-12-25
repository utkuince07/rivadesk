//! Bağlan ve Geçmiş sayfaları.
use super::theme::*;
use super::App;
use crate::config::{forget_preview, now, preview_path, random_password, Recent};
use crate::host::RelayStatus;
use crate::platform;
use crate::proto::format_id;
use eframe::egui::{self, Align2, Color32, RichText, Sense, Vec2};
use std::time::{Duration, Instant};

/// Kimlikleri üçerli gruplar, IP adreslerini olduğu gibi bırakır.
fn pretty(address: &str) -> String {
    match crate::proto::parse_target(address) {
        Ok(crate::proto::Target::Id(id)) => format_id(id),
        _ => address.into(),
    }
}

fn shown_name(r: &Recent) -> String {
    match (r.alias.is_empty(), r.name.is_empty()) {
        (false, _) => r.alias.clone(),
        (_, false) => r.name.clone(),
        _ => pretty(&r.address),
    }
}

/// Türkçe büyük/küçük harf farkını (I/ı, İ/i) yok sayan arama biçimi.
fn fold(s: &str) -> String {
    s.chars()
        .map(|c| if matches!(c, 'I' | 'ı' | 'İ') { 'i' } else { c })
        .flat_map(char::to_lowercase)
        .collect()
}

fn matches(r: &Recent, query: &str) -> bool {
    let q = fold(query.trim());
    let digits: String = q.chars().filter(|c| !c.is_whitespace()).collect();
    q.is_empty()
        || fold(&r.alias).contains(&q)
        || fold(&r.name).contains(&q)
        || r.address.replace(' ', "").contains(&digits)
}

impl App {
    pub(super) fn home(&mut self, ui: &mut egui::Ui) {
        title(ui, "Uzak cihaza bağlan", "Karşı bilgisayarın ya da telefonun ekranındaki adresi ve parolayı yazın.");
        self.missing_permissions(ui);
        card(ui, |ui| self.connect_form(ui));
        ui.add_space(8.0);
        if ui.available_width() >= 620.0 {
            // İki kart, geçen karede ölçülen en yüksek içeriğe göre eşitlenir.
            let id = ui.scope_id().with("yukseklik");
            let min = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
            let h = ui.columns(2, |c| {
                let a = card_min(&mut c[0], min, true, |ui| self.this_computer(ui)).1;
                let b = card_min(&mut c[1], min, false, |ui| self.permissions(ui)).1;
                a.max(b)
            });
            if (h - min).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(id, h));
                ui.ctx().request_repaint();
            }
        } else {
            card_min(ui, 0.0, true, |ui| self.this_computer(ui));
            ui.add_space(4.0);
            card(ui, |ui| self.permissions(ui));
        }
        ui.add_space(12.0);
        if self.cfg.history.is_empty() {
            self.how_to(ui);
        } else {
            self.recents(ui);
        }
    }

    /// macOS, ekran paylaşımı için kullanıcının ayarlardan izin vermesini ister.
    fn missing_permissions(&mut self, ui: &mut egui::Ui) {
        if self.missing.0.elapsed() > Duration::from_secs(2) {
            self.missing = (Instant::now(), platform::missing_permissions());
        }
        if self.missing.1.is_empty() {
            return;
        }
        ui.ctx().request_repaint_after(Duration::from_secs(2));
        card(ui, |ui| {
            heading(ui, "Paylaşım için izin gerekli");
            muted(ui, "Başkaları bu bilgisayara bağlanabilsin diye izin verin, sonra programı yeniden açın.");
            for m in &self.missing.1 {
                ui.horizontal(|ui| {
                    ui.set_min_height(38.0);
                    ui.label(RichText::new(icon::WARNING).font(icons(17.0)).color(pal(ui).amber));
                    ui.label(format!("{}: {}", m.name, m.why));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, Kind::Plain, None, "İzin ver", None).clicked() {
                            (m.ask)();
                        }
                    });
                });
            }
        });
        ui.add_space(8.0);
    }

    fn connect_form(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let ready = !self.address.trim().is_empty() && !self.password.trim().is_empty();
        let (mut go, mut enter) = (false, false);
        ui.horizontal(|ui| {
            const BTN: f32 = 124.0;
            let w = ui.available_width() - BTN - 16.0;
            let a = field(ui, &mut self.address, "123 456 789 veya 192.168.1.20", false, w * 0.6);
            let pw = field(ui, &mut self.password, "Parola", true, w * 0.4);
            if std::mem::take(&mut self.focus_password) {
                pw.request_focus();
            }
            let pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
            if a.lost_focus() && pressed && !ready {
                pw.request_focus();
            }
            enter = (a.lost_focus() || pw.lost_focus()) && pressed;
            go = ui
                .add_enabled_ui(ready, |ui| {
                    button(ui, Kind::Primary, Some(icon::ARROW), "Bağlan", Some(BTN)).clicked()
                })
                .inner;
        });
        if ready && (go || enter) {
            let ctx = ui.ctx().clone();
            self.connect(&ctx);
        }
        if let Some(e) = &self.error {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::WARNING).font(icons(17.0)).color(p.red));
                ui.add(egui::Label::new(RichText::new(e).color(p.red)).wrap());
            });
        }
    }

    /// Vurgu renkli kart: başkasının bu bilgisayara bağlanması için gerekenler.
    fn this_computer(&mut self, ui: &mut egui::Ui) {
        if self.local_ip.0.elapsed() > Duration::from_secs(10) {
            self.local_ip = (Instant::now(), super::local_ip());
        }
        let (relay, direct, password) = {
            let s = self.host.state.lock().unwrap();
            (s.relay.clone(), s.direct.clone(), s.password.clone())
        };
        let soft = Color32::from_white_alpha(215);
        let small = |ui: &mut egui::Ui, t: &str| {
            ui.add(egui::Label::new(RichText::new(t).size(12.5).color(soft)).wrap())
        };
        let big = |t: &str| RichText::new(t).font(semi(26.0)).color(Color32::WHITE);
        let id = match relay {
            RelayStatus::Online(id) => Some(id),
            _ => None,
        };
        let ip = self.local_ip.1.clone().filter(|_| self.cfg.direct && direct.is_ok());

        ui.label(RichText::new("Bu bilgisayar").font(semi(15.5)).color(Color32::WHITE));
        if let Some(id) = id {
            small(ui, "Kimlik");
            ui.horizontal(|ui| {
                ui.label(big(&format_id(id)));
                if glass_icon(ui, icon::COPY, "Kimliği kopyala").clicked() {
                    self.copy(ui, &id.to_string(), "Kimlik");
                }
            });
        }
        if let Some(ip) = &ip {
            small(ui, "Yerel ağ adresi");
            ui.horizontal(|ui| {
                if id.is_some() {
                    ui.label(RichText::new(ip).size(15.0).color(Color32::WHITE));
                } else {
                    ui.label(big(ip));
                }
                if glass_icon(ui, icon::COPY, "Adresi kopyala").clicked() {
                    self.copy(ui, ip, "Adres");
                }
            });
        }
        if let (true, Err(e)) = (self.cfg.direct, &direct) {
            small(ui, e);
        } else if id.is_none() && ip.is_none() {
            small(ui, "Şu anda kimse bağlanamaz. Ağ bağlantınızı ve Ayarlar > Bağlantı bölümünü kontrol edin.");
        }
        small(ui, "Parola");
        let fixed = !self.cfg.fixed_password.is_empty();
        ui.horizontal(|ui| {
            ui.set_min_height(34.0);
            if fixed {
                ui.label(RichText::new(icon::LOCK).font(icons(17.0)).color(soft));
                ui.label(RichText::new("Sabit parola kullanılıyor").color(Color32::WHITE));
                return;
            }
            ui.label(big(&password));
            if glass_icon(ui, icon::COPY, "Parolayı kopyala").clicked() {
                self.copy(ui, &password, "Parola");
            }
            if glass_icon(ui, icon::REFRESH, "Yeni parola üret").clicked() {
                self.host.update(|s| s.password = random_password());
            }
        });
        if id.is_some() || ip.is_some() {
            ui.add_space(4.0);
            if button(ui, Kind::Glass, Some(icon::SEND), "Daveti kopyala", None)
                .on_hover_text("Adresi ve parolayı mesajla göndermeye hazır biçimde kopyalar")
                .clicked()
            {
                let mut t = String::from("Riva Desk ile bilgisayarıma bağlanabilirsin.\n");
                if let Some(id) = id {
                    t += &format!("Kimlik: {}\n", format_id(id));
                }
                if let Some(ip) = &ip {
                    t += &format!("Aynı ağdaysan: {ip}\n");
                }
                if !fixed {
                    t += &format!("Parola: {password}\n");
                }
                self.copy(ui, &t, "Davet");
            }
        }
    }

    fn permissions(&mut self, ui: &mut egui::Ui) {
        heading(ui, "İzinler");
        muted(ui, "Bağlanan kişinin bu bilgisayarda yapabilecekleri.");
        ui.add_space(6.0);
        self.perm_rows(ui);
    }

    /// İlk kullanımda, henüz bağlantı yokken.
    fn how_to(&mut self, ui: &mut egui::Ui) {
        heading(ui, "Nasıl çalışır?");
        ui.columns(3, |c| {
            for (ui, (n, name, text)) in c.iter_mut().zip([
                ("1", "Adresi alın", "Karşı taraf da Riva Desk'i açar ve size daveti gönderir."),
                ("2", "Bağlanın", "Adresi ve parolayı yukarıya yazıp Bağlan'a basın."),
                ("3", "Onay bekleyin", "Karşı taraf kabul edince ekranı burada açılır."),
            ]) {
                card_min(ui, 78.0, false, |ui| {
                    let p = pal(ui);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 13.0, p.accent_soft);
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, n, semi(13.0), p.accent_text);
                        ui.label(RichText::new(name).font(semi(14.0)).color(p.text));
                    });
                    muted(ui, text);
                });
            }
        });
    }

    fn recents(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(38.0);
            heading(ui, "Cihazlarım");
            if self.cfg.history.len() > 3 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    field(ui, &mut self.search, "Ad veya adres ara", false, 220.0);
                });
            } else {
                self.search.clear();
            }
        });
        let mut order: Vec<usize> =
            (0..self.cfg.history.len()).filter(|&i| matches(&self.cfg.history[i], &self.search)).collect();
        order.sort_by_key(|&i| !self.cfg.history[i].pinned);
        if order.is_empty() {
            muted(ui, "Aramanızla eşleşen bilgisayar yok.");
        }
        let cols = ((ui.available_width() + 12.0) / 250.0).floor().clamp(2.0, 4.0) as usize;
        const GAP: f32 = 12.0;
        let w = (ui.available_width() - GAP * (cols - 1) as f32) / cols as f32;
        let mut act = None;
        for line in order.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for &i in line {
                    if let Some(a) = self.device(ui, i, w) {
                        act = Some((i, a));
                    }
                }
            });
            ui.add_space(4.0);
        }
        let Some((i, act)) = act else { return };
        match act {
            Act::Pick => {
                self.address = pretty(&self.cfg.history[i].address);
                self.error = None;
                self.focus_password = true;
                self.scroll_top = true;
            }
            Act::Pin => {
                self.cfg.history[i].pinned ^= true;
                self.save();
            }
            Act::Rename => {
                let r = &self.cfg.history[i];
                self.rename = Some((r.address.clone(), shown_name(r)));
            }
            Act::Wake => {
                let mac = self.cfg.history[i].mac;
                match mac.map(platform::wake) {
                    Some(Ok(())) => self.say("Uyandırma isteği gönderildi, bilgisayarın açılması biraz sürebilir"),
                    _ => self.say("Uyandırma isteği gönderilemedi"),
                }
            }
            Act::Remove => {
                let r = self.cfg.history.remove(i);
                forget_preview(&r.address);
                self.previews.remove(&r.address);
                self.save();
            }
        }
    }

    /// Önizlemeli bilgisayar kartı.
    fn device(&mut self, ui: &mut egui::Ui, i: usize, w: f32) -> Option<Act> {
        let p = pal(ui);
        let r = self.cfg.history[i].clone();
        let tex = self.preview(ui.ctx(), &r.address);
        let shot_h = (w * 0.52).round();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, shot_h + 62.0), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let name = shown_name(&r);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        let hot = ui.ctx().animate_bool_with_time(
            resp.id,
            resp.contains_pointer() || resp.has_focus(),
            0.12,
        );
        ui.painter().rect_filled(rect, 14, p.card);

        let shot = egui::Rect::from_min_size(rect.min, Vec2::new(w, shot_h));
        let round = egui::CornerRadius { nw: 14, ne: 14, sw: 0, se: 0 };
        if let Some(t) = &tex {
            // Kartı dolduracak biçimde ortadan kırp.
            let s = t.resolution_vec2();
            let k = (s.x / s.y) / (shot.width() / shot.height());
            let part = if k > 1.0 { Vec2::new(1.0 / k, 1.0) } else { Vec2::new(1.0, k) };
            let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), part);
            let shape = egui::epaint::RectShape::filled(shot, round, Color32::WHITE);
            ui.painter().add(shape.with_texture(t.id(), uv));
        } else {
            ui.painter().rect_filled(shot, round, p.accent_soft);
            ui.painter().text(shot.center(), Align2::CENTER_CENTER, os_icon(&r.os), icons(42.0), p.accent_text);
        }
        ui.painter().rect_filled(shot, round, Color32::from_black_alpha((hot * 110.0) as u8));
        if hot > 0.0 {
            ui.painter().circle_filled(shot.center(), 22.0, p.accent.gamma_multiply(hot));
            let white = Color32::WHITE.gamma_multiply(hot);
            ui.painter().text(shot.center(), Align2::CENTER_CENTER, icon::ARROW, icons(22.0), white);
        }
        if r.pinned {
            let c = shot.left_top() + Vec2::splat(20.0);
            ui.painter().circle_filled(c, 13.0, Color32::from_black_alpha(150));
            ui.painter().text(c, Align2::CENTER_CENTER, icon::PIN, icons(15.0), Color32::WHITE);
        }
        let line = p.line.lerp_to_gamma(p.accent_text, hot);
        ui.painter().rect_stroke(rect, 14, egui::Stroke::new(1.0, line), egui::StrokeKind::Inside);

        let y = shot.bottom();
        let clip = egui::Rect::from_min_max(egui::pos2(rect.left(), y), rect.max - egui::vec2(44.0, 0.0));
        let text = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        let icon_at = egui::pos2(rect.left() + 24.0, y + 22.0);
        text.text(icon_at, Align2::CENTER_CENTER, os_icon(&r.os), icons(18.0), p.accent_text);
        text.text(egui::pos2(rect.left() + 42.0, y + 22.0), Align2::LEFT_CENTER, &name, semi(14.0), p.text);
        let sub = format!("{} · {}", pretty(&r.address), ago(now().saturating_sub(r.last)));
        text.text(egui::pos2(rect.left() + 15.0, y + 43.0), Align2::LEFT_CENTER, sub, body(12.0), p.muted);

        let mut act = resp.clicked().then_some(Act::Pick);
        let at = egui::Rect::from_center_size(egui::pos2(rect.right() - 24.0, y + 31.0), Vec2::splat(32.0));
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(&r.address));
        let dots = icon_button(&mut c, icon::DOTS, "Seçenekler");
        let mut menu = |ui: &mut egui::Ui| {
            ui.set_width(190.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            let pin = if r.pinned { "Sabitlemeyi kaldır" } else { "Başa sabitle" };
            if r.mac.is_some()
                && menu_item(ui, icon::WAKE, "Uyandır", false)
                    .on_hover_text("Aynı yerel ağdaysa ve ağdan uyandırma (Wake-on-LAN) açıksa çalışır")
                    .clicked()
            {
                act = Some(Act::Wake);
            }
            for (ico, name, a) in [
                (icon::PIN, pin, Act::Pin),
                (icon::PENCIL, "Yeniden adlandır", Act::Rename),
                (icon::TRASH, "Listeden kaldır", Act::Remove),
            ] {
                if menu_item(ui, ico, name, matches!(a, Act::Remove)).clicked() {
                    act = Some(a);
                }
            }
        };
        egui::Popup::menu(&dots).show(&mut menu);
        egui::Popup::context_menu(&resp).show(&mut menu);
        act
    }

    /// Saklanan önizleme; ilk istendiğinde diskten okunur.
    fn preview(&mut self, ctx: &egui::Context, address: &str) -> Option<egui::TextureHandle> {
        if !self.cfg.previews {
            return None;
        }
        if let Some(t) = self.previews.get(address) {
            return t.clone();
        }
        let tex = preview_path(address)
            .ok()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| image::load_from_memory(&b).ok())
            .map(|img| {
                let img = img.into_rgba8();
                let size = [img.width() as usize, img.height() as usize];
                let img = egui::ColorImage::from_rgba_unmultiplied(size, &img);
                ctx.load_texture("onizleme", img, egui::TextureOptions::LINEAR)
            });
        self.previews.insert(address.into(), tex.clone());
        tex
    }

    pub(super) fn rename_dialog(&mut self, ctx: &egui::Context) {
        let Some((address, mut name)) = self.rename.take() else { return };
        let mut done = false;
        let modal = egui::Modal::new(egui::Id::unique("adlandir")).show(ctx, |ui| {
            egui::Frame::new().inner_margin(12).show(ui, |ui| {
                ui.set_width(340.0);
                heading(ui, "Yeniden adlandır");
                muted(ui, "Boş bırakırsanız bilgisayarın kendi adı gösterilir.");
                let f = field(ui, &mut name, "Örneğin: Annemin bilgisayarı", false, 340.0);
                // Önce Enter: odağı geri istemek `lost_focus` bilgisini siler.
                let enter = f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if !ui.memory(|m| m.focused().is_some()) {
                    f.request_focus();
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 8.0) / 2.0;
                    done = button(ui, Kind::Plain, None, "Vazgeç", Some(w)).clicked();
                    if button(ui, Kind::Primary, Some(icon::CHECK), "Kaydet", Some(w)).clicked() || enter {
                        if let Some(r) = self.cfg.history.iter_mut().find(|r| r.address == address) {
                            r.alias = name.trim().chars().take(60).collect();
                        }
                        self.save();
                        done = true;
                    }
                });
            });
        });
        if !done && !modal.should_close() {
            self.rename = Some((address, name));
        }
    }

    pub(super) fn history(&mut self, ui: &mut egui::Ui) {
        title(ui, "Geçmiş", "Program açıldığından beri bu bilgisayara gelen bağlantılar.");
        let log = self.host.state.lock().unwrap().log.clone();
        card(ui, |ui| {
            let p = pal(ui);
            if log.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(30.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(76.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 38.0, p.accent_soft);
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, icon::HISTORY, icons(34.0), p.accent_text);
                    ui.add_space(6.0);
                    heading(ui, "Henüz bağlantı yok");
                    muted(ui, "Biri bu bilgisayara bağlandığında burada görünür.");
                    ui.add_space(30.0);
                });
            }
            for (i, l) in log.iter().rev().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    dot(ui, if l.good { p.green } else { p.amber });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(ago(l.at.elapsed().as_secs())).size(12.5).color(p.muted));
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(&l.text).wrap());
                        });
                    });
                });
            }
        });
    }
}

#[derive(Clone, Copy)]
enum Act {
    Pick,
    Pin,
    Rename,
    Wake,
    Remove,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_ignores_turkish_case_and_spaces() {
        let r = Recent {
            address: "104927053".into(),
            name: "MUHASEBE-PC".into(),
            alias: "IŞIK Hanım".into(),
            ..Default::default()
        };
        for q in ["", "ışık", "işik HANIM", "muhasebe", "104 927", "MUHASEBE"] {
            assert!(matches(&r, q), "{q}");
        }
        assert!(!matches(&r, "depo"));
        assert_eq!(shown_name(&r), "IŞIK Hanım");
    }
}
