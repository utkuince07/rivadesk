//! Uzak masaüstü görünümü: çizim, araç çubuğu, fare ve klavye iletimi.
use super::chat::Chat;
use super::explorer::{bytes, pick, Explorer};
use super::theme::*;
use crate::frames::{regions, TILE};
use crate::platform::KeepAwake;
use crate::proto::{self, Button, InputMsg, Key, Mods, Power, Quality, ToHost};
use crate::record::Recorder;
use crate::viewer::{Session, Status, Update};
use eframe::egui::{self, Color32, RichText, Vec2};
use rayon::prelude::*;
use std::time::{Duration, Instant};

pub struct View {
    session: Session,
    tex: Option<egui::TextureHandle>,
    size: (usize, usize),
    /// Ekranın RGBA kopyası: ekran görüntüsü ve önizleme için.
    pixels: Vec<u8>,
    /// Pencere hâlindeyken de araç çubuğunu gizle.
    hide_bar: bool,
    bar_open: bool,
    /// Kare başında açık bir menü vardı.
    menu: bool,
    canvas_top: f32,
    hint_until: Option<Instant>,
    pub quality: Quality,
    /// Kısa kenar için piksel sınırı; 0: karşı ekranın kendi çözünürlüğü.
    pub limit: u16,
    /// En yüksek kare hızı; 0: sınırsız.
    pub fps: u8,
    /// Son ölçümde hiç kare gelmedi.
    still: bool,
    /// Pencerenin başlığı.
    title: String,
    /// Karşı tarafın sürüm 4 özellikleri bu bağlantıda duyuruldu.
    greeted: bool,
    sound: bool,
    /// Yalnızca izle: fare ve klavye gönderilmez.
    watch: bool,
    chat: Chat,
    files: Explorer,
    recorder: Option<Recorder>,
    /// Onay bekleyen kapatma isteği.
    power: Option<Power>,
    monitor: usize,
    /// Küçültmeden, piksel piksel göster; taşan kısım fareyle kaydırılır.
    original: bool,
    fullscreen: bool,
    connected: Option<Instant>,
    last_move: Option<(u16, u16)>,
    held: Vec<Button>,
    scroll: egui::Vec2,
    rate: (Instant, u64, u32, String),
    was_active: bool,
    _awake: KeepAwake,
}

impl View {
    pub fn new(session: Session, quality: Quality, limit: u16, fps: u8) -> Self {
        Self {
            session,
            tex: None,
            size: (0, 0),
            pixels: vec![],
            hide_bar: false,
            bar_open: false,
            menu: false,
            canvas_top: 0.0,
            hint_until: None,
            quality,
            limit,
            fps,
            still: false,
            title: String::new(),
            greeted: false,
            sound: false,
            watch: false,
            chat: Chat::default(),
            files: Explorer::default(),
            recorder: None,
            power: None,
            monitor: 0,
            original: false,
            fullscreen: false,
            connected: None,
            last_move: None,
            held: vec![],
            scroll: egui::Vec2::ZERO,
            rate: (Instant::now(), 0, 0, String::new()),
            was_active: false,
            _awake: KeepAwake::new(),
        }
    }

    /// İlk kez bağlanıldıysa adres, bilgisayar adı ve sistemi.
    pub fn newly_connected(&mut self) -> Option<(String, String, String)> {
        if self.connected.is_some() {
            return None;
        }
        let info = self.session.state.lock().unwrap().info.clone()?;
        self.connected = Some(Instant::now());
        Some((self.session.address.clone(), info.name, info.os))
    }

    /// Karşı bilgisayarın bildirdiği ağ kartı adresi.
    pub fn mac(&self) -> Option<(String, [u8; 6])> {
        let mac = self.session.state.lock().unwrap().features.as_ref()?.mac?;
        Some((self.session.address.clone(), mac))
    }

    fn image(&self) -> Option<image::RgbaImage> {
        image::RgbaImage::from_raw(self.size.0 as u32, self.size.1 as u32, self.pixels.clone())
            .filter(|i| i.width() > 0)
    }

    /// Adres ve küçültülmüş son görüntü; hiç görüntü gelmediyse yok.
    pub fn preview(&self) -> Option<(String, image::RgbaImage)> {
        let img = self.image()?;
        let w = img.width().min(640);
        let h = (img.height() * w / img.width()).max(1);
        Some((self.session.address.clone(), image::imageops::thumbnail(&img, w, h)))
    }

    /// Uzak ekranın görüntüsünü Resimler klasörüne kaydeder.
    fn screenshot(&self, name: &str) {
        let Some(img) = self.image() else { return };
        let dir = dirs::picture_dir().unwrap_or_else(crate::files::download_dir);
        let file = crate::files::safe_name(&format!("Riva Desk {name} {}.png", crate::config::now()));
        let state = self.session.state.clone();
        std::thread::spawn(move || {
            let path = dir.join(file);
            let text = match std::fs::create_dir_all(&dir).map_err(Into::into).and_then(|_| img.save(&path)) {
                Ok(()) => format!("Ekran görüntüsü kaydedildi: {}", path.display()),
                Err(e) => format!("Ekran görüntüsü kaydedilemedi: {e}"),
            };
            state.lock().unwrap().notices.push((Instant::now(), text));
        });
    }

    pub fn leave(&mut self, ctx: &egui::Context) {
        // Kayıt dosyası tamamlanmadan dönülmez.
        self.recorder = None;
        if self.fullscreen {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title("Riva Desk".into()));
    }

    /// Oturum bittiyse gösterilecek hata ile (`Some(None)`: kullanıcı kapattı) döner.
    pub fn show(&mut self, ui: &mut egui::Ui, rt: &tokio::runtime::Handle) -> Option<Option<String>> {
        let ctx = ui.ctx().clone();
        let (status, info, updates, notices, received, upload, download, latency, modern, chat) = {
            let mut s = self.session.state.lock().unwrap();
            for f in std::mem::take(&mut s.saved) {
                s.notices.push((Instant::now(), format!("İndirildi: {}", f.display())));
            }
            // Klasör indirilirken her dosya için ayrı satır birikmesin.
            let extra = s.notices.len().saturating_sub(4);
            s.notices.drain(..extra);
            s.notices.retain(|(t, _)| t.elapsed() < Duration::from_secs(7));
            (
                s.status.clone(),
                s.info.clone(),
                std::mem::take(&mut s.updates),
                s.notices.clone(),
                s.bytes,
                s.upload.clone(),
                s.download.clone(),
                s.latency,
                s.features.is_some(),
                s.chat.clone(),
            )
        };
        self.apply(&ctx, updates);
        let active = status == Status::Active;
        if active && !self.was_active {
            // Her bağlantıda karşı taraf varsayılanlarla başlar; seçimleri yükle.
            if self.quality != Quality::default() {
                self.session.send(ToHost::Quality(self.quality));
            }
            if self.monitor > 0 {
                self.session.send(ToHost::Monitor(self.monitor.min(255) as u8));
            }
        }
        self.was_active = active;
        if modern && !self.greeted {
            if self.limit != 0 {
                self.session.send(ToHost::Limit(self.limit));
            }
            if self.fps != 0 {
                self.session.send(ToHost::Rate(self.fps));
            }
            if self.sound {
                self.session.send(ToHost::Sound(true));
            }
            if self.files.open {
                self.files.refresh(&self.session);
            }
        }
        self.greeted = modern;
        if let Some(rec) = &mut self.recorder {
            ctx.request_repaint_after(crate::record::FRAME);
            if !rec.frame(self.size.0, self.size.1, &self.pixels) {
                self.recorder = None;
            }
        }

        let wait = match &status {
            Status::Ended(e) => return Some(Some(e.clone())),
            Status::Connecting => Some("Bağlanılıyor…"),
            Status::WaitingApproval => Some("Karşı tarafın onayı bekleniyor…"),
            Status::Active if self.tex.is_none() => Some("Görüntü bekleniyor…"),
            Status::Active | Status::Reconnecting(..) => None,
        };
        if let Some(text) = wait {
            return self.waiting(ui, text).then_some(None);
        }
        let info = info?;
        if self.rate.0.elapsed() >= Duration::from_secs(1) {
            let s = self.rate.0.elapsed().as_secs_f64();
            let mbit = received.saturating_sub(self.rate.1) as f64 * 8e-6 / s;
            let ms = latency.map(|l| format!("{} ms · ", l.as_millis())).unwrap_or_default();
            let text = format!("{ms}{:.0} kare/sn · {mbit:.1} Mbit/sn", self.rate.2 as f64 / s);
            self.still = self.rate.2 == 0;
            self.rate = (Instant::now(), received, 0, text);
            let title = format!("{} - Riva Desk", info.name);
            if self.title != title {
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
                self.title = title;
            }
        }
        // Görüntü durduysa yazacak yeni bir şey yok; gecikme ölçümü geldikçe zaten çizilir.
        if !self.still || status != Status::Active {
            ctx.request_repaint_after(Duration::from_secs(1));
        }

        // Çubuk çizilirken Esc menüyü kapatır; o basış karşı tarafa gitmez.
        self.menu = egui::Popup::is_any_open(&ctx);

        // Olayın kendi `modifiers` alanı: Shift aynı karede bırakılmış olabilir.
        let toggle = ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { key: egui::Key::F11, pressed: true, repeat: false, modifiers, .. } if modifiers.shift)
            })
        });
        if toggle {
            self.toggle_fullscreen(&ctx);
        }
        let mut close = false;
        let p = pal(ui);
        let frame = egui::Frame::new().fill(p.side).inner_margin(egui::Margin::symmetric(12, 8));
        let floating = self.fullscreen || self.hide_bar;
        if !floating {
            egui::Panel::top("tools").frame(frame).show(ui, |ui| {
                close = self.toolbar(ui, &info, rt, latency);
            });
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_gray(8)))
            .show(ui, |ui| self.canvas(ui, active));

        if floating {
            close |= self.floating_bar(&ctx, frame, &info, rt, latency, active);
        }
        if let Status::Reconnecting(n, why) = &status {
            close |= reconnecting(&ctx, *n, why);
        }
        if active {
            self.files.show(&ctx, &self.session, rt);
            if let Some(text) = self.chat.news(&chat) {
                let short: String = text.chars().take(120).collect();
                self.session.state.lock().unwrap().notices.push((Instant::now(), format!("{}: {short}", info.name)));
            }
            if let Some(text) = self.chat.show(&ctx, &info.name, &chat) {
                self.session.chat(&text);
            }
        }
        self.power_dialog(&ctx, &info.name);
        let moving = upload.is_some() || download.is_some();
        if !notices.is_empty() || moving {
            egui::Area::new(egui::Id::unique("bildirim"))
                .anchor(egui::Align2::RIGHT_BOTTOM, [-14.0, -14.0])
                .order(egui::Order::Foreground)
                .interactable(moving)
                .show(&ctx, |ui| {
                    egui::Frame::popup(ui.style()).inner_margin(12).show(ui, |ui| {
                        ui.set_max_width(340.0);
                        if let Some((name, r)) = upload {
                            ui.add(egui::Label::new(format!("Gönderiliyor: {name}")).truncate());
                            ui.add(egui::ProgressBar::new(r).show_percentage().fill(p.accent));
                        }
                        if let Some((name, got, size)) = download {
                            ui.add(egui::Label::new(format!("Alınıyor: {name}")).truncate());
                            let part = got as f32 / size.max(1) as f32;
                            let text = format!("{} / {}", bytes(got), bytes(size));
                            ui.add(egui::ProgressBar::new(part).text(text).fill(p.accent));
                        }
                        if moving && modern && button(ui, Kind::Plain, Some(icon::CLOSE), "Aktarımı iptal et", None).clicked() {
                            self.session.cancel_files();
                        }
                        for (_, n) in notices {
                            ui.label(n);
                        }
                    });
                });
        }
        close.then_some(None)
    }

    /// Tam ekranda ve gizli modda çubuk, fare üst kenara değince iner.
    fn floating_bar(
        &mut self,
        ctx: &egui::Context,
        frame: egui::Frame,
        info: &proto::HostInfo,
        rt: &tokio::runtime::Handle,
        latency: Option<Duration>,
        active: bool,
    ) -> bool {
        let y = ctx.pointer_latest_pos().map_or(f32::MAX, |p| p.y - self.canvas_top);
        let reach = if self.bar_open { 64.0 } else { 3.0 };
        self.bar_open = !active || y < reach || egui::Popup::is_any_open(ctx);
        let id = egui::Id::unique("araclar");
        let t = ctx.animate_bool_with_time(id, self.bar_open, 0.14);
        let mut close = false;
        if t > 0.0 {
            let at = [0.0, self.canvas_top - (1.0 - t) * 60.0];
            egui::Area::new(id).anchor(egui::Align2::CENTER_TOP, at).constrain(false).show(ctx, |ui| {
                frame.corner_radius(egui::CornerRadius { nw: 0, ne: 0, sw: 14, se: 14 }).show(ui, |ui| {
                    ui.set_width(ctx.content_rect().width().min(1160.0) - 60.0);
                    close = self.toolbar(ui, info, rt, latency);
                });
            });
        }
        let hint = self.hint_until.is_some_and(|t| t > Instant::now());
        let id = egui::Id::unique("tutamac");
        egui::Area::new(id).anchor(egui::Align2::CENTER_TOP, [0.0, self.canvas_top + 4.0]).interactable(false).show(
            ctx,
            |ui| {
                ui.set_opacity(1.0 - t);
                if hint {
                    egui::Frame::popup(ui.style()).inner_margin(10).show(ui, |ui| {
                        let exit = if self.fullscreen { " Çıkmak için Shift + F11." } else { "" };
                        ui.label(format!("Araç çubuğu için fareyi üst kenara götürün.{exit}"));
                    });
                } else {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(56.0, 4.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 2, Color32::from_white_alpha(110));
                    ui.painter().rect_stroke(r, 2, egui::Stroke::new(0.5, Color32::from_black_alpha(120)), egui::StrokeKind::Outside);
                }
            },
        );
        close
    }

    /// Bağlantı kurulurken gösterilen ekran; vazgeçilirse `true`.
    fn waiting(&self, ui: &mut egui::Ui, text: &str) -> bool {
        egui::CentralPanel::default()
            .show(ui, |ui| {
                let p = pal(ui);
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.24);
                    pulse(ui, icon::MONITOR);
                    ui.add_space(10.0);
                    ui.label(RichText::new(text).font(semi(18.0)).color(p.text));
                    muted(ui, &self.session.address);
                    ui.add_space(10.0);
                    button(ui, Kind::Plain, None, "Vazgeç", Some(120.0)).clicked()
                })
                .inner
            })
            .inner
    }

    fn apply(&mut self, ctx: &egui::Context, updates: Vec<Update>) {
        // Birden çok kare birikmişse her karo ekran kartına bir kez, son hâliyle yüklenir.
        let mut dirty: Vec<bool> = vec![];
        for u in updates {
            match u {
                Update::Resize { w, h } => {
                    let max = ctx.input(|i| i.max_texture_side);
                    if w > max || h > max {
                        let mut s = self.session.state.lock().unwrap();
                        s.status = Status::Ended(format!("Uzak ekran çok büyük: {w}×{h}"));
                        return;
                    }
                    let img = egui::ColorImage::filled([w, h], Color32::BLACK);
                    self.tex = Some(ctx.load_texture("uzak", img, egui::TextureOptions::LINEAR));
                    self.size = (w, h);
                    dirty.clear();
                    self.pixels = [0, 0, 0, 255].repeat(w * h);
                }
                Update::Patch { x, y, w, h, rgba } => {
                    // Bölgenin ekrana sığdığını `viewer` doğruladı.
                    for (row, src) in rgba.chunks_exact(w * 4).enumerate() {
                        let at = ((y + row) * self.size.0 + x) * 4;
                        self.pixels[at..at + w * 4].copy_from_slice(src);
                    }
                    let cols = self.size.0.div_ceil(TILE);
                    dirty.resize(cols * self.size.1.div_ceil(TILE), false);
                    for row in y / TILE..(y + h).div_ceil(TILE) {
                        dirty[row * cols + x / TILE..row * cols + (x + w).div_ceil(TILE)].fill(true);
                    }
                }
                Update::FrameEnd(n) => {
                    self.rate.2 += 1;
                    self.session.send(ToHost::Ack(n));
                }
            }
        }
        let Some(t) = &mut self.tex else { return };
        if dirty.is_empty() {
            return;
        }
        let cols = self.size.0.div_ceil(TILE);
        let parts: Vec<_> = regions(&dirty, cols, self.size.1.div_ceil(TILE))
            .into_par_iter()
            .map(|r| {
                let (x, y) = (r.x * TILE, r.y * TILE);
                let (w, h) = ((r.w * TILE).min(self.size.0 - x), (r.h * TILE).min(self.size.1 - y));
                let mut px = Vec::with_capacity(w * h);
                for row in y..y + h {
                    let line = &self.pixels[(row * self.size.0 + x) * 4..][..w * 4];
                    px.extend(line.chunks_exact(4).map(|p| Color32::from_rgb(p[0], p[1], p[2])));
                }
                ([x, y], egui::ColorImage::new([w, h], px))
            })
            .collect();
        for (at, img) in parts {
            t.set_partial(at, img, egui::TextureOptions::LINEAR);
        }
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        self.fullscreen = !self.fullscreen;
        self.hint_until = self.fullscreen.then(|| Instant::now() + Duration::from_secs(4));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
    }

    fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        info: &proto::HostInfo,
        rt: &tokio::runtime::Handle,
        latency: Option<Duration>,
    ) -> bool {
        let p = pal(ui);
        let mut close = false;
        ui.horizontal(|ui| {
            ui.set_min_height(38.0);
            // Dar pencerede yazılar kalkar, simgeler ve ipuçları kalır.
            let wide = ui.available_width() > 900.0;
            let label = |t: &'static str| if wide { t } else { "" };
            ui.label(RichText::new(os_icon(&info.os)).font(icons(20.0)).color(p.accent_text));
            ui.label(RichText::new(&info.name).font(semi(14.5)).color(p.text));
            if let Some(t) = self.connected {
                ui.label(RichText::new(clock(t.elapsed().as_secs())).color(p.muted));
            }
            ui.separator();
            self.quality_menu(ui, wide);
            if info.monitors.len() > 1 {
                self.monitor_menu(ui, info);
            }
            let phone = info.os == "android";
            if phone {
                self.phone_keys(ui);
            } else {
                self.keys_menu(ui, wide);
            }
            if button(ui, Kind::Plain, Some(icon::FOLDER), label("Dosyalar"), None)
                .on_hover_text("Dosya al ve gönder (pencereye de sürükleyebilirsiniz)")
                .clicked()
            {
                if self.greeted {
                    self.files.open ^= true;
                    if self.files.open {
                        self.files.refresh(&self.session);
                    }
                } else {
                    // Eski sürüm yalnızca dosya kabul eder.
                    pick(&self.session, rt, "", false);
                }
            }
            if self.greeted {
                let (ico, tip) = if self.sound {
                    (icon::SOUND, "Karşı tarafın sesini kapat")
                } else {
                    (icon::MUTE, "Karşı tarafın sesini aç")
                };
                if icon_button(ui, ico, tip).clicked() {
                    self.sound ^= true;
                    self.session.send(ToHost::Sound(self.sound));
                }
                let unread = self.chat.unread(&self.session.state.lock().unwrap().chat);
                let b = icon_button(ui, icon::CHAT, "Sohbet");
                if unread > 0 {
                    ui.painter().circle_filled(b.rect.right_top() + Vec2::new(-7.0, 7.0), 5.0, p.red);
                }
                if b.clicked() {
                    self.chat.open ^= true;
                }
            }
            self.more_menu(ui, info);
            if let Some(rec) = &self.recorder {
                let b = button(ui, Kind::Danger, Some(icon::STOP), &clock(rec.since.elapsed().as_secs()), None);
                if b.on_hover_text("Kaydı bitir").clicked() {
                    self.recorder = None;
                }
            }
            let (ico, tip) = if self.fullscreen {
                (icon::SHRINK, "Tam ekrandan çık (Shift + F11)")
            } else {
                (icon::EXPAND, "Tam ekran (Shift + F11)")
            };
            if icon_button(ui, ico, tip).clicked() {
                self.toggle_fullscreen(ui.ctx());
            }
            if !self.fullscreen {
                let (ico, tip) = if self.hide_bar {
                    (icon::PIN, "Araç çubuğunu sabitle")
                } else {
                    (icon::EYE_OFF, "Araç çubuğunu gizle")
                };
                if icon_button(ui, ico, tip).clicked() {
                    self.hide_bar ^= true;
                    self.hint_until = self.hide_bar.then(|| Instant::now() + Duration::from_secs(4));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = button(ui, Kind::Danger, Some(icon::CLOSE), label("Kapat"), None)
                    .on_hover_text("Oturumu kapat")
                    .clicked();
                let color = match latency.map(|l| l.as_millis()) {
                    None => p.muted,
                    Some(0..=80) => p.green,
                    Some(81..=200) => p.amber,
                    Some(_) => p.red,
                };
                ui.add(egui::Label::new(RichText::new(&self.rate.3).size(12.5).color(p.muted)).truncate());
                dot(ui, color);
            });
        });
        close
    }

    fn quality_menu(&mut self, ui: &mut egui::Ui, wide: bool) {
        let old = (self.quality, self.limit, self.fps);
        let name = match (if self.greeted { self.limit } else { 0 }, old.0) {
            (0, Quality::Fast) => "Hızlı".into(),
            (0, Quality::Balanced) => "Dengeli".into(),
            (0, Quality::Best) => "En iyi".into(),
            (n, _) => format!("{n}p"),
        };
        let b = menu_button(ui, icon::GAUGE, if wide { &name } else { "" }, "Çözünürlük ve görüntü kalitesi");
        egui::Popup::menu(&b).show(|ui| {
            ui.set_min_width(290.0);
            muted(ui, "Çözünürlük");
            if self.greeted {
                for (n, sub) in [
                    (0, "Karşı ekranın kendi çözünürlüğü"),
                    (1440, "2K"),
                    (1080, "Full HD"),
                    (720, "HD, orta hızlı internet için"),
                    (480, "Yavaş internet ve mobil veri için"),
                ] {
                    let name = if n == 0 { "Özgün".into() } else { format!("{n}p") };
                    ui.selectable_value(&mut self.limit, n, format!("{name}  -  {sub}"));
                }
            } else {
                muted(ui, "Seçebilmek için karşı tarafın Riva Desk'i güncellemesi gerekiyor.");
            }
            ui.separator();
            muted(ui, "Sıkıştırma");
            for (q, text) in [
                (Quality::Fast, "Hızlı  -  Yavaş internet için"),
                (Quality::Balanced, "Dengeli  -  Hareket ederken hızlı, durunca keskin"),
                (Quality::Best, "En iyi görüntü  -  Hızlı ağlar için"),
            ] {
                ui.selectable_value(&mut self.quality, q, text);
            }
            if self.greeted {
                ui.separator();
                muted(ui, "Kare hızı");
                ui.selectable_value(&mut self.fps, 0, "60  -  En akıcı");
                ui.selectable_value(&mut self.fps, 30, "30  -  Pili ve işlemciyi yormaz");
            }
        });
        if old.0 != self.quality {
            self.session.send(ToHost::Quality(self.quality));
        }
        if old.1 != self.limit {
            self.session.send(ToHost::Limit(self.limit));
        }
        if old.2 != self.fps {
            self.session.send(ToHost::Rate(self.fps));
        }
    }

    fn more_menu(&mut self, ui: &mut egui::Ui, info: &proto::HostInfo) {
        let b = icon_button(ui, icon::DOTS, "Diğer işlemler");
        egui::Popup::menu(&b).show(|ui| {
            ui.set_width(250.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            if menu_item(ui, icon::CAMERA, "Ekran görüntüsü al", false).clicked() {
                self.screenshot(&info.name);
            }
            let name = if self.recorder.is_some() { "Kaydı bitir" } else { "Oturumu videoya kaydet" };
            if menu_item(ui, icon::RECORD, name, false).clicked() {
                self.recorder = match self.recorder.take() {
                    Some(_) => None,
                    None => Some(self.record(&info.name)),
                };
            }
            let name = if self.watch { "Fare ve klavyeyi aç" } else { "Yalnızca izle" };
            if menu_item(ui, if self.watch { icon::MOUSE } else { icon::EYE }, name, false).clicked() {
                self.watch ^= true;
            }
            let (ico, name) =
                if self.original { (icon::FIT, "Pencereye sığdır") } else { (icon::MONITOR, "Gerçek boyutta göster") };
            if menu_item(ui, ico, name, false).clicked() {
                self.original ^= true;
            }
            if self.greeted && info.os == "android" {
                ui.separator();
                if menu_item(ui, icon::BELL, "Bildirimleri aç", false).clicked() {
                    self.tap(Key::Meta, Mods { shift: true, ..Default::default() });
                }
                if menu_item(ui, icon::LOCK, "Karşı telefonu kilitle", false).clicked() {
                    self.session.send(ToHost::Power(Power::Lock));
                }
            } else if self.greeted {
                ui.separator();
                for (ico, name, p) in [
                    (icon::LOCK, "Karşı bilgisayarı kilitle", Power::Lock),
                    (icon::REFRESH, "Yeniden başlat", Power::Restart),
                    (icon::POWER, "Bilgisayarı kapat", Power::ShutDown),
                ] {
                    if menu_item(ui, ico, name, p == Power::ShutDown).clicked() {
                        if p == Power::Lock {
                            self.session.send(ToHost::Power(p));
                        } else {
                            self.power = Some(p);
                        }
                    }
                }
            }
        });
    }

    fn record(&self, name: &str) -> Recorder {
        let dir = dirs::video_dir().unwrap_or_else(crate::files::download_dir).join("Riva Desk");
        let state = self.session.state.clone();
        Recorder::start(dir, format!("{name} {}", crate::config::now()), move |r| {
            let text = match r {
                Ok(files) => format!("Kayıt tamamlandı: {}", files[0].display()),
                Err(e) => format!("Kayıt yapılamadı: {e:#}"),
            };
            state.lock().unwrap().notices.push((Instant::now(), text));
        })
    }

    fn power_dialog(&mut self, ctx: &egui::Context, name: &str) {
        let Some(p) = self.power else { return };
        let (ask, note, yes) = if p == Power::Restart {
            (
                format!("{name} yeniden başlatılsın mı?"),
                "Kaydedilmemiş işler kaybolur. Orada gözetimsiz erişim ve otomatik başlatma açıksa bağlantı kendiliğinden geri gelir.",
                "Yeniden başlat",
            )
        } else {
            (format!("{name} kapatılsın mı?"), "Kaydedilmemiş işler kaybolur ve bağlantı biter.", "Kapat")
        };
        let modal = egui::Modal::new(egui::Id::unique("guc")).show(ctx, |ui| {
            egui::Frame::new().inner_margin(12).show(ui, |ui| {
                ui.set_width(380.0);
                heading(ui, &ask);
                muted(ui, note);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 8.0) / 2.0;
                    if button(ui, Kind::Plain, None, "Vazgeç", Some(w)).clicked() {
                        self.power = None;
                    }
                    if button(ui, Kind::Danger, Some(icon::POWER), yes, Some(w)).clicked() {
                        self.session.send(ToHost::Power(p));
                        self.power = None;
                    }
                });
            });
        });
        if modal.should_close() {
            self.power = None;
        }
    }

    fn monitor_menu(&mut self, ui: &mut egui::Ui, info: &proto::HostInfo) {
        let old = self.monitor;
        let b = menu_button(ui, icon::MONITOR, &format!("{}", old + 1), "Ekran seç");
        egui::Popup::menu(&b).show(|ui| {
            for (i, m) in info.monitors.iter().enumerate() {
                ui.selectable_value(&mut self.monitor, i, format!("Ekran {m}"));
            }
        });
        if old != self.monitor {
            self.session.send(ToHost::Monitor(self.monitor.min(255) as u8));
        }
    }

    fn tap(&self, key: Key, mods: Mods) {
        self.session.send(ToHost::Input(InputMsg::Tap { key, mods }));
    }

    /// Android'in alttaki üç düğmesi.
    fn phone_keys(&mut self, ui: &mut egui::Ui) {
        let none = Mods::default();
        for (ico, tip, key, mods) in [
            (icon::BACK, "Geri (sağ tık ya da Esc)", Key::Escape, none),
            (icon::CIRCLE, "Ana ekran (orta tuş)", Key::Meta, none),
            (icon::SQUARE, "Son uygulamalar", Key::Tab, Mods { alt: true, ..none }),
        ] {
            if icon_button(ui, ico, tip).clicked() {
                self.tap(key, mods);
            }
        }
    }

    fn keys_menu(&mut self, ui: &mut egui::Ui, wide: bool) {
        let b = menu_button(ui, icon::KEYBOARD, if wide { "Tuş gönder" } else { "" }, "Tuş gönder");
        egui::Popup::menu(&b).show(|ui| {
            let none = Mods::default();
            let alt = Mods { alt: true, ..none };
            for (name, key, mods) in [
                ("Windows / Super", Key::Meta, none),
                ("Alt + Tab", Key::Tab, alt),
                ("Alt + F4", Key::F(4), alt),
                ("Ctrl + Shift + Esc", Key::Escape, Mods { ctrl: true, shift: true, ..none }),
                ("F11", Key::F(11), none),
            ] {
                if ui.button(name).clicked() {
                    self.tap(key, mods);
                }
            }
        });
    }

    fn canvas(&mut self, ui: &mut egui::Ui, active: bool) {
        let Some(tex) = &self.tex else { return };
        let area = ui.available_rect_before_wrap();
        self.canvas_top = area.top();
        let img = egui::vec2(self.size.0 as f32, self.size.1 as f32);
        let native = 1.0 / ui.ctx().pixels_per_point();
        let scale = if self.original {
            native
        } else {
            let fit = (area.width() / img.x).min(area.height() / img.y);
            // Pencerede büyütüp bulandırma; tam ekranda ekranı doldur.
            // Çözünürlük düşürüldüyse görüntü yine pencereyi doldurur.
            if self.fullscreen || self.limit != 0 { fit } else { fit.min(native) }
        };
        let size = img * scale;
        // Taşan eksende konum, farenin alandaki yerine göre kayar.
        let at = ui.ctx().pointer_latest_pos().unwrap_or(area.center());
        let origin = |lo: f32, len: f32, need: f32, at: f32| {
            if need <= len {
                lo + (len - need) / 2.0
            } else {
                lo - (need - len) * ((at - lo) / len).clamp(0.0, 1.0)
            }
        };
        let min = egui::pos2(
            origin(area.left(), area.width(), size.x, at.x),
            origin(area.top(), area.height(), size.y, at.y),
        );
        let rect = egui::Rect::from_min_size(min, size);
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let tint = if active { Color32::WHITE } else { Color32::from_gray(90) };
        ui.painter().with_clip_rect(area).image(tex.id(), rect, uv, tint);
        let resp = ui.allocate_rect(area, egui::Sense::click_and_drag());
        // Klavye odağı görüntüde kalsın; Tab ve oklar araç çubuğuna kaçmasın.
        if ui.memory(|m| m.focused().is_none()) || resp.is_pointer_button_down_on() {
            resp.request_focus();
        }
        let filter = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
        if active {
            let hovered = resp.contains_pointer();
            self.forward(ui.ctx(), rect, hovered, resp.has_focus());
        } else {
            self.held.clear();
        }
    }

    /// Bu karedeki olayları karşı tarafa iletir.
    fn forward(&mut self, ctx: &egui::Context, rect: egui::Rect, hovered: bool, focused: bool) {
        let (events, dropped, window_focus) =
            ctx.input(|i| (i.events.clone(), i.raw.dropped_files.clone(), i.focused));
        for f in dropped {
            self.session.files.send(f.path().to_path_buf(), self.files.folder());
        }
        let send = |m| self.session.send(ToHost::Input(m));
        if !window_focus || self.watch {
            for button in self.held.drain(..) {
                send(InputMsg::Button { button, down: false, mods: Mods::default() });
            }
        }
        if self.watch {
            return;
        }
        let norm = |p: egui::Pos2| {
            let f = |v: f32, a: f32, len: f32| ((v - a) / len * 65535.0).clamp(0.0, 65535.0) as u16;
            (f(p.x, rect.min.x, rect.width()), f(p.y, rect.min.y, rect.height()))
        };
        for e in events {
            match e {
                egui::Event::PointerMoved(p) if hovered || !self.held.is_empty() => {
                    let n = norm(p);
                    if self.last_move != Some(n) {
                        self.last_move = Some(n);
                        send(InputMsg::Move { x: n.0, y: n.1 });
                    }
                }
                egui::Event::PointerButton { pos, button, pressed, modifiers } => {
                    let button = match button {
                        egui::PointerButton::Primary => Button::Left,
                        egui::PointerButton::Secondary => Button::Right,
                        egui::PointerButton::Middle => Button::Middle,
                        egui::PointerButton::Extra1 => Button::Back,
                        egui::PointerButton::Extra2 => Button::Forward,
                    };
                    if pressed && hovered && rect.contains(pos) {
                        let n = norm(pos);
                        self.last_move = Some(n);
                        send(InputMsg::Move { x: n.0, y: n.1 });
                        self.held.push(button);
                        send(InputMsg::Button { button, down: true, mods: mods(modifiers) });
                    } else if !pressed && self.held.contains(&button) {
                        self.held.retain(|b| *b != button);
                        send(InputMsg::Button { button, down: false, mods: Mods::default() });
                    }
                }
                egui::Event::MouseWheel { unit, delta, .. } if hovered => {
                    self.scroll += match unit {
                        egui::MouseWheelUnit::Point => delta / 40.0,
                        egui::MouseWheelUnit::Line => delta,
                        egui::MouseWheelUnit::Page => delta * 10.0,
                    };
                    let (x, y) = (self.scroll.x.trunc(), self.scroll.y.trunc());
                    self.scroll -= egui::vec2(x, y);
                    if x != 0.0 || y != 0.0 {
                        // egui'de yukarı pozitif, enigo'da aşağı pozitif.
                        send(InputMsg::Scroll { dx: -x as i16, dy: -y as i16 });
                    }
                }
                _ if !focused || self.menu => {}
                egui::Event::Paste(text) => {
                    self.session.send(ToHost::Clipboard(text));
                    // Uzak panonun yazılması için pano mesajı önce gider.
                    shortcut(&self.session, 'v');
                }
                egui::Event::Copy => shortcut(&self.session, 'c'),
                egui::Event::Cut => shortcut(&self.session, 'x'),
                other => {
                    if let Some(m) = key_event(&other) {
                        send(m);
                    }
                }
            }
        }
    }
}

fn menu_button(ui: &mut egui::Ui, ico: char, text: &str, tip: &str) -> egui::Response {
    let r = button(ui, Kind::Plain, Some(ico), &format!("{text}  "), None);
    let at = r.rect.right_center() - egui::vec2(12.0, 0.0);
    ui.painter().text(at, egui::Align2::CENTER_CENTER, icon::CARET, icons(11.0), pal(ui).muted);
    r.on_hover_text(tip)
}

/// Bağlantı koptuğunda son görüntünün üstünde durur; vazgeçilirse `true`.
fn reconnecting(ctx: &egui::Context, attempt: u32, why: &str) -> bool {
    egui::Area::new(egui::Id::unique("kopuk"))
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let p = pal(ui);
            egui::Frame::popup(ui.style()).inner_margin(24).show(ui, |ui| {
                ui.set_width(320.0);
                ui.vertical_centered(|ui| {
                    ui.add(egui::Spinner::new().size(32.0).color(p.accent));
                    ui.add_space(6.0);
                    ui.label(RichText::new("Yeniden bağlanılıyor").font(semi(17.0)).color(p.text));
                    muted(ui, format!("Deneme {attempt} · {why}"));
                    ui.add_space(8.0);
                    button(ui, Kind::Plain, None, "Vazgeç", Some(120.0)).clicked()
                })
                .inner
            })
            .inner
        })
        .inner
}

fn shortcut(s: &Session, c: char) {
    let mods = Mods { command: true, ..Default::default() };
    s.send(ToHost::Input(InputMsg::Tap { key: Key::Char(c), mods }));
}

fn mods(m: egui::Modifiers) -> Mods {
    Mods {
        command: m.command,
        // egui, macOS dışında Ctrl'yi her iki alanda da bildirir.
        ctrl: m.ctrl && !m.command,
        alt: m.alt,
        shift: m.shift,
    }
}

/// Yazılabilir karakterler `Text` olarak (klavye düzeninden bağımsız), kısayollar
/// ve özel tuşlar `Tap` olarak gider. macOS'ta Option karakter üretmek içindir.
fn key_event(e: &egui::Event) -> Option<InputMsg> {
    match e {
        egui::Event::Text(t) => Some(InputMsg::Text(t.clone())),
        egui::Event::Key { key, pressed: true, modifiers, .. } => {
            let key = map_key(*key)?;
            let chord = modifiers.ctrl
                || modifiers.command
                || (modifiers.alt && !cfg!(target_os = "macos"));
            if matches!(key, Key::Char(_)) && !chord {
                return None; // Text olayı ayrıca gelir.
            }
            if key == Key::F(11) && modifiers.shift {
                return None; // Yerel tam ekran kısayolu.
            }
            Some(InputMsg::Tap { key, mods: mods(*modifiers) })
        }
        _ => None,
    }
}

fn map_key(k: egui::Key) -> Option<Key> {
    use egui::Key as E;
    Some(match k {
        E::Enter => Key::Enter,
        E::Tab => Key::Tab,
        E::Backspace => Key::Backspace,
        E::Escape => Key::Escape,
        E::Insert => Key::Insert,
        E::Delete => Key::Delete,
        E::Home => Key::Home,
        E::End => Key::End,
        E::PageUp => Key::PageUp,
        E::PageDown => Key::PageDown,
        E::ArrowLeft => Key::Left,
        E::ArrowRight => Key::Right,
        E::ArrowUp => Key::Up,
        E::ArrowDown => Key::Down,
        E::Space => Key::Char(' '),
        k => {
            let s = k.symbol_or_name();
            let mut c = s.chars();
            match (c.next()?, c.next()) {
                (ch, None) => Key::Char(ch.to_ascii_lowercase()),
                ('F', Some(_)) => Key::F(s[1..].parse().ok()?),
                _ => return None,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(map_key(egui::Key::A), Some(Key::Char('a')));
        assert_eq!(map_key(egui::Key::F), Some(Key::Char('f')));
        assert_eq!(map_key(egui::Key::F5), Some(Key::F(5)));
        assert_eq!(map_key(egui::Key::Num7), Some(Key::Char('7')));
        assert_eq!(map_key(egui::Key::ShiftLeft), None);
        let ev = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        assert_eq!(key_event(&ev(egui::Key::A, egui::Modifiers::SHIFT)), None);
        assert!(key_event(&ev(egui::Key::A, egui::Modifiers::CTRL)).is_some());
        assert!(key_event(&ev(egui::Key::Tab, egui::Modifiers::SHIFT)).is_some());
    }
}
