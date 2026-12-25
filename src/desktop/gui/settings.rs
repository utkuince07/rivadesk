//! Ayarlar sayfası.
use super::theme::*;
use super::App;
use crate::config::{random_password, MIN_FIXED_PASSWORD};
use crate::platform::{self, KeepAwake};
use crate::proto::DIRECT_PORT;
use eframe::egui;

impl App {
    pub(super) fn settings(&mut self, ui: &mut egui::Ui) {
        title(ui, "Ayarlar", "Değişiklikler hemen uygulanır.");

        card(ui, |ui| {
            heading(ui, "Görünüm");
            ui.add_space(4.0);
            let mut look = false;
            row(ui, if self.cfg.light { icon::SUN } else { icon::MOON }, "Tema", "", |ui| {
                look |= segmented(ui, &mut self.cfg.light, &[(false, "Koyu"), (true, "Açık")]);
            });
            row(ui, icon::PALETTE, "Vurgu rengi", "", |ui| {
                for (i, (name, fill, _)) in ACCENTS.iter().enumerate().rev() {
                    let (r, resp) = ui.allocate_exact_size(egui::Vec2::splat(28.0), egui::Sense::click());
                    let on = self.cfg.accent == i;
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *name));
                    ui.painter().circle_filled(r.center(), 11.0, *fill);
                    if on || resp.hovered() || resp.has_focus() {
                        let line = egui::Stroke::new(2.0, if on { pal(ui).text } else { pal(ui).muted });
                        ui.painter().circle_stroke(r.center(), 13.0, line);
                    }
                    if on {
                        let c = egui::Color32::WHITE;
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, icon::CHECK, icons(13.0), c);
                    }
                    let resp = resp.on_hover_text(*name).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() && !on {
                        self.cfg.accent = i;
                        look = true;
                    }
                }
            });
            row(ui, icon::TEXT, "Yazı ve düğme boyutu", "", |ui| {
                let sizes = [(0.9, "Küçük"), (1.0, "Normal"), (1.15, "Büyük"), (1.35, "Çok büyük")];
                look |= segmented(ui, &mut self.cfg.scale, &sizes);
            });
            if look {
                self.look(&ui.ctx().clone());
            }
            let sub = "Bağlandığınız bilgisayarların son görüntüsü kartlarda görünür; yalnızca bu bilgisayarda saklanır.";
            let on = &mut self.cfg.previews;
            if row(ui, icon::IMAGE, "Ekran önizlemeleri", sub, |ui| toggle(ui, on, "Önizlemeler")).changed() {
                if !self.cfg.previews {
                    for r in &self.cfg.history {
                        crate::config::forget_preview(&r.address);
                    }
                }
                self.previews.clear();
                self.save();
            }
        });
        ui.add_space(12.0);

        card(ui, |ui| {
            heading(ui, "Bilgisayar");
            ui.add_space(4.0);
            let sub = "Program açıkken bilgisayar uyumaz, ekran kapanmaz. Oturum sırasında bu her zaman geçerlidir.";
            let on = &mut self.cfg.keep_awake;
            if row(ui, icon::POWER, "Bilgisayarı uyanık tut", sub, |ui| toggle(ui, on, "Uyanık tut")).changed() {
                self.awake = self.cfg.keep_awake.then(KeepAwake::new);
                self.save();
            }
            if let Some(mut on) = self.autostart {
                let name = "Bilgisayarla birlikte başlat";
                let ico = if cfg!(windows) { icon::WINDOWS } else { icon::MONITOR };
                let sub = "Oturum açınca Riva Desk kendiliğinden açılır.";
                if row(ui, ico, name, sub, |ui| toggle(ui, &mut on, name)).changed() {
                    if platform::set_autostart(on) {
                        self.autostart = Some(on);
                    } else {
                        self.say("Başlangıç ayarı değiştirilemedi");
                    }
                }
            }
            if self.tray.is_some() || !self.cfg.tray {
                let name = "Kapatınca arka planda çalışsın";
                let sub = "Pencere kapansa da bilgisayarınıza bağlanılabilir; simgesi saatin yanında durur.";
                let on = &mut self.cfg.tray;
                if row(ui, icon::BELL, name, sub, |ui| toggle(ui, on, name)).changed() {
                    self.show_tray(&ui.ctx().clone());
                    self.save();
                }
            }
            #[cfg(target_os = "linux")]
            if std::env::var_os("APPIMAGE").is_some() {
                let name = "Uygulama menüsünde göster";
                let on = &mut self.cfg.menu;
                if row(ui, icon::LINUX, name, "", |ui| toggle(ui, on, name)).changed() {
                    platform::app_menu(self.cfg.menu);
                    self.save();
                }
            }
        });
        ui.add_space(12.0);

        #[cfg(windows)]
        {
            card(ui, |ui| self.install_settings(ui));
            ui.add_space(12.0);
        }

        card(ui, |ui| self.update_settings(ui));
        ui.add_space(12.0);

        card(ui, |ui| {
            heading(ui, "Bağlantı");
            ui.add_space(4.0);
            let sub = format!("Aynı ağdaki bilgisayarlar IP adresinizle bağlanabilir (TCP {DIRECT_PORT}).");
            let on = &mut self.cfg.direct;
            if row(ui, icon::MONITOR, "IP ile doğrudan bağlantı", &sub, |ui| toggle(ui, on, "Doğrudan")).changed() {
                self.host.direct_on.send_replace(self.cfg.direct);
                self.save();
            }
            row(
                ui,
                icon::GLOBE,
                "Aktarıcı sunucu",
                "Gerekmez, boş bırakın. Kendi sunucunuzu kullanacaksanız iki tarafa da yazın.",
                |_| (),
            );
            let mut apply = false;
            ui.horizontal(|ui| {
                let w = ui.available_width() - 108.0;
                let f = field(ui, &mut self.draft.relay, "ornek.com veya 203.0.113.5:7419", false, w);
                let dirty = self.draft.relay.trim() != self.cfg.relay;
                apply = dirty && f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.add_enabled_ui(dirty, |ui| {
                    apply |= button(ui, Kind::Primary, None, "Kaydet", Some(100.0)).clicked();
                });
            });
            if apply {
                self.cfg.relay = self.draft.relay.trim().into();
                self.save();
                self.host.relay_addr.send_replace(crate::p2p::or_builtin(&self.cfg.relay));
                self.say("Sunucu adresi kaydedildi");
            }
        });
        ui.add_space(12.0);

        card(ui, |ui| {
            heading(ui, "Güvenlik");
            ui.add_space(4.0);
            row(
                ui,
                icon::LOCK,
                "Sabit parola",
                "Boş bırakılırsa her açılışta yeni bir rastgele parola üretilir.",
                |_| (),
            );
            let len = self.draft.fixed_password.trim().chars().count();
            let valid = len == 0 || len >= MIN_FIXED_PASSWORD;
            let mut apply = false;
            ui.horizontal(|ui| {
                let w = ui.available_width() - 148.0;
                let hint = format!("En az {MIN_FIXED_PASSWORD} karakter");
                field(ui, &mut self.draft.fixed_password, &hint, !self.show_password, w);
                let (ico, tip) = if self.show_password {
                    (icon::EYE_OFF, "Parolayı gizle")
                } else {
                    (icon::EYE, "Parolayı göster")
                };
                if icon_button(ui, ico, tip).clicked() {
                    self.show_password ^= true;
                }
                let dirty = self.draft.fixed_password.trim() != self.cfg.fixed_password;
                ui.add_enabled_ui(valid && dirty, |ui| {
                    apply = button(ui, Kind::Primary, None, "Kaydet", Some(100.0)).clicked();
                });
            });
            if !valid {
                ui.colored_label(pal(ui).red, format!("En az {MIN_FIXED_PASSWORD} karakter olmalı"));
            }
            if apply {
                self.apply_password();
            }
            let has = !self.cfg.fixed_password.is_empty();
            ui.add_enabled_ui(has, |ui| {
                let sub = "Sabit parolayı bilen herkes, siz onaylamadan bağlanabilir.";
                let on = &mut self.cfg.auto_accept;
                if row(ui, icon::SHIELD, "Gözetimsiz erişim", sub, |ui| toggle(ui, on, "Gözetimsiz")).changed() {
                    let on = self.cfg.auto_accept;
                    self.host.update(|s| s.auto_accept = on);
                    self.save();
                }
            });
        });
        ui.add_space(12.0);
        muted(
            ui,
            format!(
                "Riva Desk {} · Bağlantılar uçtan uca şifrelidir · Yazı tipi Inter (OFL), simgeler Phosphor (MIT)",
                env!("CARGO_PKG_VERSION")
            ),
        );
    }

    fn apply_password(&mut self) {
        let new = self.draft.fixed_password.trim().to_string();
        self.cfg.fixed_password = new.clone();
        if new.is_empty() {
            self.cfg.auto_accept = false;
        }
        let auto = self.cfg.auto_accept;
        self.host.update(|s| {
            s.auto_accept = auto;
            s.password = if new.is_empty() { random_password() } else { new };
        });
        self.save();
        self.say("Parola ayarı kaydedildi");
    }
}
