//! Renkler, yazı tipleri ve uygulamaya özgü bileşenler.
use eframe::egui::{self, Align2, Color32, CornerRadius, FontFamily, FontId, Response, Sense, Stroke, Ui, Vec2};

/// Phosphor simgeleri.
pub mod icon {
    pub const HOME: char = '\u{e560}';
    pub const HISTORY: char = '\u{e1a0}';
    pub const SETTINGS: char = '\u{e272}';
    pub const COPY: char = '\u{e1ca}';
    pub const REFRESH: char = '\u{e094}';
    pub const CLOSE: char = '\u{e4f6}';
    pub const CHECK: char = '\u{e182}';
    pub const ARROW: char = '\u{e06c}';
    pub const SHIELD: char = '\u{e40c}';
    pub const KEYBOARD: char = '\u{e2d8}';
    pub const CLIPBOARD: char = '\u{e198}';
    pub const FILE_UP: char = '\u{e61e}';
    pub const EXPAND: char = '\u{e1d0}';
    pub const SHRINK: char = '\u{e1ce}';
    pub const SUN: char = '\u{e472}';
    pub const MOON: char = '\u{e330}';
    pub const TRASH: char = '\u{e4a6}';
    pub const PIN: char = '\u{e3e2}';
    pub const WARNING: char = '\u{e4e0}';
    pub const LOCK: char = '\u{e2fe}';
    pub const GLOBE: char = '\u{e288}';
    pub const MOUSE: char = '\u{e33a}';
    pub const GAUGE: char = '\u{e628}';
    pub const MONITOR: char = '\u{e32e}';
    pub const FIT: char = '\u{e626}';
    pub const UNPLUG: char = '\u{e2e4}';
    pub const WINDOWS: char = '\u{e692}';
    pub const LINUX: char = '\u{eb02}';
    pub const APPLE: char = '\u{e516}';
    pub const CARET: char = '\u{e136}';
    pub const USER: char = '\u{e4c2}';
    pub const POWER: char = '\u{e3da}';
    pub const EYE: char = '\u{e220}';
    pub const DOTS: char = '\u{e1fe}';
    pub const SEND: char = '\u{e398}';
    pub const CAMERA: char = '\u{e10e}';
    pub const PENCIL: char = '\u{e3b4}';
    pub const PALETTE: char = '\u{e6c8}';
    pub const TEXT: char = '\u{e6ee}';
    pub const IMAGE: char = '\u{e2ca}';
    pub const EYE_OFF: char = '\u{e224}';
    pub const CHAT: char = '\u{e168}';
    pub const SOUND: char = '\u{e44a}';
    pub const MUTE: char = '\u{e45a}';
    pub const FOLDER: char = '\u{e24a}';
    pub const FILE: char = '\u{e230}';
    pub const DOWNLOAD: char = '\u{e20c}';
    pub const UP: char = '\u{e08e}';
    pub const RECORD: char = '\u{e3ee}';
    pub const STOP: char = '\u{e46e}';
    pub const BELL: char = '\u{e0ce}';
    pub const HOUSE: char = '\u{e2c2}';
    pub const PHONE: char = '\u{e1e0}';
    pub const BACK: char = '\u{e138}';
    pub const CIRCLE: char = '\u{e18a}';
    pub const SQUARE: char = '\u{e45e}';
    pub const WAKE: char = '\u{e2de}';
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub side: Color32,
    pub card: Color32,
    pub field: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    /// Dolgu rengi: üstüne beyaz yazılır.
    pub accent: Color32,
    /// Zemin üstünde yazı ve simge olarak okunan vurgu.
    pub accent_text: Color32,
    pub accent_soft: Color32,
    pub green: Color32,
    pub amber: Color32,
    pub red: Color32,
}

const DARK: Palette = Palette {
    bg: Color32::from_rgb(0x10, 0x13, 0x1a),
    side: Color32::from_rgb(0x0b, 0x0d, 0x12),
    card: Color32::from_rgb(0x19, 0x1d, 0x26),
    field: Color32::from_rgb(0x0f, 0x12, 0x18),
    hover: Color32::from_rgb(0x25, 0x2b, 0x37),
    line: Color32::from_rgb(0x2a, 0x30, 0x3d),
    text: Color32::from_rgb(0xe9, 0xec, 0xf2),
    muted: Color32::from_rgb(0x98, 0xa1, 0xb3),
    accent: Color32::PLACEHOLDER,
    accent_text: Color32::PLACEHOLDER,
    accent_soft: Color32::PLACEHOLDER,
    green: Color32::from_rgb(0x3f, 0xc3, 0x80),
    amber: Color32::from_rgb(0xf0, 0xb4, 0x4c),
    red: Color32::from_rgb(0xe5, 0x4b, 0x4f),
};

const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(0xf3, 0xf5, 0xf9),
    side: Color32::from_rgb(0xff, 0xff, 0xff),
    card: Color32::from_rgb(0xff, 0xff, 0xff),
    field: Color32::from_rgb(0xf7, 0xf8, 0xfb),
    hover: Color32::from_rgb(0xe9, 0xed, 0xf5),
    line: Color32::from_rgb(0xdd, 0xe2, 0xeb),
    text: Color32::from_rgb(0x17, 0x1c, 0x28),
    muted: Color32::from_rgb(0x5d, 0x68, 0x7c),
    accent: Color32::PLACEHOLDER,
    accent_text: Color32::PLACEHOLDER,
    accent_soft: Color32::PLACEHOLDER,
    green: Color32::from_rgb(0x1c, 0x92, 0x57),
    amber: Color32::from_rgb(0xb4, 0x74, 0x0b),
    red: Color32::from_rgb(0xcf, 0x32, 0x38),
};

/// Vurgu renkleri: ad, dolgu, koyu zeminde yazı.
pub const ACCENTS: [(&str, Color32, Color32); 6] = [
    ("Mavi", Color32::from_rgb(0x2f, 0x5b, 0xe7), Color32::from_rgb(0x7d, 0x9c, 0xff)),
    ("Mor", Color32::from_rgb(0x74, 0x3f, 0xdc), Color32::from_rgb(0xb3, 0x92, 0xff)),
    ("Turkuaz", Color32::from_rgb(0x0a, 0x78, 0x78), Color32::from_rgb(0x43, 0xc9, 0xc4)),
    ("Yeşil", Color32::from_rgb(0x1f, 0x7a, 0x43), Color32::from_rgb(0x5f, 0xcf, 0x8b)),
    ("Turuncu", Color32::from_rgb(0xb4, 0x52, 0x09), Color32::from_rgb(0xff, 0xa3, 0x5c)),
    ("Pembe", Color32::from_rgb(0xc4, 0x27, 0x66), Color32::from_rgb(0xff, 0x86, 0xb3)),
];

fn palette(dark: bool, accent: usize) -> Palette {
    let mut p = if dark { DARK } else { LIGHT };
    let (_, fill, light) = ACCENTS[accent.min(ACCENTS.len() - 1)];
    p.accent = fill;
    p.accent_text = if dark { light } else { fill };
    p.accent_soft = p.card.lerp_to_gamma(fill, if dark { 0.28 } else { 0.11 });
    p
}

fn accent_id() -> egui::Id {
    egui::Id::unique("vurgu")
}

pub fn pal(ui: &Ui) -> Palette {
    let accent = ui.data(|d| d.get_temp::<usize>(accent_id())).unwrap_or(0);
    palette(ui.visuals().dark_mode, accent)
}

pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}
pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}
pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn install(ctx: &egui::Context, light: bool, accent: usize, scale: f32) {
    let mut f = egui::FontDefinitions::default();
    for (name, data) in [
        ("inter", include_bytes!("../../../assets/Inter-Regular.ttf").as_slice()),
        ("inter-semi", include_bytes!("../../../assets/Inter-SemiBold.ttf")),
        ("phosphor", include_bytes!("../../../assets/Phosphor.ttf")),
    ] {
        f.font_data.insert(name.into(), egui::FontData::from_static(data).into());
    }
    let fallback = f.families[&FontFamily::Proportional].clone();
    let with = |first: &str| {
        let mut v = vec![first.to_string()];
        v.extend(fallback.iter().cloned());
        v
    };
    f.families.insert(FontFamily::Proportional, with("inter"));
    f.families.insert(FontFamily::Name("semi".into()), with("inter-semi"));
    f.families.insert(FontFamily::Name("icons".into()), with("phosphor"));
    ctx.set_fonts(f);
    // Ctrl + / - uzak bilgisayara gitmeli; büyütme Ayarlar'dan yapılır.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    apply(ctx, light, accent, scale);
}

/// Görünüm ayarlarını uygular; her değişiklikte yeniden çağrılır.
pub fn apply(ctx: &egui::Context, light: bool, accent: usize, scale: f32) {
    ctx.data_mut(|d| d.insert_temp(accent_id(), accent));
    if (ctx.zoom_factor() - scale).abs() > 0.001 {
        ctx.set_zoom_factor(scale.clamp(0.8, 2.0));
    }
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let p = palette(theme == egui::Theme::Dark, accent);
        ctx.style_mut_of(theme, |s| {
            for (t, size) in [
                (egui::TextStyle::Body, 14.0),
                (egui::TextStyle::Button, 14.0),
                (egui::TextStyle::Small, 12.0),
            ] {
                s.text_styles.insert(t, body(size));
            }
            s.spacing.item_spacing = Vec2::splat(8.0);
            s.spacing.interact_size.y = 32.0;
            s.spacing.button_padding = Vec2::new(12.0, 7.0);
            s.spacing.menu_margin = 6.into();
            s.interaction.selectable_labels = false;
            let v = &mut s.visuals;
            v.panel_fill = p.bg;
            v.window_fill = p.card;
            v.window_stroke = Stroke::new(1.0, p.line);
            v.window_corner_radius = CornerRadius::same(14);
            v.menu_corner_radius = CornerRadius::same(10);
            v.extreme_bg_color = p.field;
            v.text_edit_bg_color = Some(p.field);
            v.selection.bg_fill = p.accent.gamma_multiply(0.45);
            v.selection.stroke = Stroke::new(1.5, p.accent_text);
            v.weak_text_color = Some(p.muted);
            v.hyperlink_color = p.accent_text;
            let round = CornerRadius::same(8);
            for (w, fill, line) in [
                (&mut v.widgets.noninteractive, p.card, p.line),
                (&mut v.widgets.inactive, p.card, p.line),
                (&mut v.widgets.hovered, p.hover, p.line),
                (&mut v.widgets.active, p.hover, p.accent),
                (&mut v.widgets.open, p.hover, p.line),
            ] {
                w.bg_fill = fill;
                w.weak_bg_fill = fill;
                w.bg_stroke = Stroke::new(1.0, line);
                w.fg_stroke = Stroke::new(1.0, p.text);
                w.corner_radius = round;
                w.expansion = 0.0;
            }
        });
    }
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
    // Pencerenin başlık çubuğu da temaya uysun.
    let bar = if light { egui::SystemTheme::Light } else { egui::SystemTheme::Dark };
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(bar));
}

pub fn title(ui: &mut Ui, text: &str, sub: &str) {
    let p = pal(ui);
    ui.label(egui::RichText::new(text).font(semi(24.0)).color(p.text));
    ui.label(egui::RichText::new(sub).color(p.muted));
    ui.add_space(12.0);
}

pub fn heading(ui: &mut Ui, text: &str) {
    let p = pal(ui);
    ui.label(egui::RichText::new(text).font(semi(15.5)).color(p.text));
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) {
    let p = pal(ui);
    ui.add(egui::Label::new(egui::RichText::new(text).size(13.0).color(p.muted)).wrap());
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_min(ui, 0.0, false, add).0
}

/// En az `min` yüksekliğinde kart; içeriğin kendi yüksekliğini de döndürür.
/// `hero`: vurgu renginde geçişli zemin.
pub fn card_min<R>(ui: &mut Ui, min: f32, hero: bool, add: impl FnOnce(&mut Ui) -> R) -> (R, f32) {
    let p = pal(ui);
    let back = ui.painter().add(egui::Shape::Noop);
    let frame = egui::Frame::new().corner_radius(14).inner_margin(20);
    let frame = if hero { frame.stroke(Stroke::new(1.0, Color32::TRANSPARENT)) } else { frame.fill(p.card).stroke(Stroke::new(1.0, p.line)) };
    let r = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        // Sütunların iki yana yaslaması yazılara bulaşmasın.
        let out = ui.with_layout(egui::Layout::top_down(egui::Align::Min), add).inner;
        let h = ui.min_rect().height();
        ui.expand_to_include_y(ui.min_rect().top() + min);
        (out, h)
    });
    if hero {
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let shape = egui::epaint::RectShape::filled(r.response.rect, 14, Color32::WHITE);
        ui.painter().set(back, shape.with_texture(gradient(ui, p.accent), uv));
    }
    r.inner
}

/// Sol üstten sağ alta koyulaşan zemin dokusu.
pub fn gradient(ui: &Ui, base: Color32) -> egui::TextureId {
    let id = egui::Id::unique("gecis");
    if let Some((c, t)) = ui.data(|d| d.get_temp::<(Color32, egui::TextureHandle)>(id)) {
        if c == base {
            return t.id();
        }
    }
    const N: usize = 48;
    let end = base.lerp_to_gamma(Color32::from_rgb(8, 10, 30), 0.45);
    let px = (0..N * N)
        .map(|i| base.lerp_to_gamma(end, ((i % N) as f32 * 0.7 + (i / N) as f32) / (1.7 * N as f32)))
        .collect();
    let img = egui::ColorImage::new([N, N], px);
    let t = ui.ctx().load_texture("gecis", img, egui::TextureOptions::LINEAR);
    let tid = t.id();
    ui.data_mut(|d| d.insert_temp(id, (base, t)));
    tid
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Plain,
    Danger,
    /// Geçişli zemin üstünde yarı saydam.
    Glass,
}

/// Simge ve yazıdan oluşan düğme. `width` verilirse içerik ortalanır.
pub fn button(ui: &mut Ui, kind: Kind, icon: Option<char>, text: &str, width: Option<f32>) -> Response {
    let p = pal(ui);
    let label = ui.painter().layout_no_wrap(text.into(), semi(14.0), Color32::PLACEHOLDER);
    let ico = icon.map(|i| ui.painter().layout_no_wrap(i.into(), icons(17.0), Color32::PLACEHOLDER));
    let gap = if ico.is_some() && !text.is_empty() { 8.0 } else { 0.0 };
    let content = label.size().x + gap + ico.as_ref().map_or(0.0, |g| g.size().x);
    let size = Vec2::new(width.unwrap_or(content + 28.0).max(content + 16.0), 38.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    let (mut fill, fg, line) = match kind {
        Kind::Primary => (p.accent, Color32::WHITE, p.accent),
        Kind::Danger => (p.red, Color32::WHITE, p.red),
        Kind::Plain => (p.card, p.text, p.line),
        Kind::Glass => (Color32::from_white_alpha(38), Color32::WHITE, Color32::from_white_alpha(70)),
    };
    let hot = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let to = match kind {
        Kind::Plain => p.hover,
        Kind::Glass => Color32::from_white_alpha(75),
        _ => fill.lerp_to_gamma(Color32::BLACK, 0.18),
    };
    fill = fill.lerp_to_gamma(to, hot);
    let line = if resp.has_focus() { Stroke::new(2.0, p.text) } else { Stroke::new(1.0, line) };
    let painter = ui.painter();
    painter.rect(rect, 9, fill, line, egui::StrokeKind::Inside);
    let mut x = rect.center().x - content / 2.0;
    if let Some(g) = ico {
        let w = g.size().x;
        painter.galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
        x += w + gap;
    }
    painter.galley(egui::pos2(x, rect.center().y - label.size().y / 2.0), label, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Yalnızca simgeden oluşan düğme; ne yaptığı ipucunda yazar.
pub fn icon_button(ui: &mut Ui, icon: char, tip: &str) -> Response {
    let p = pal(ui);
    icon_button_tint(ui, icon, tip, p.muted, p.text, p.hover)
}

/// Geçişli zemin üstündeki simge düğmesi.
pub fn glass_icon(ui: &mut Ui, icon: char, tip: &str) -> Response {
    let w = Color32::WHITE;
    icon_button_tint(ui, icon, tip, Color32::from_white_alpha(210), w, Color32::from_white_alpha(50))
}

fn icon_button_tint(ui: &mut Ui, icon: char, tip: &str, idle: Color32, hot: Color32, back: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tip));
    let on = resp.hovered() || resp.has_focus();
    let t = ui.ctx().animate_bool_with_time(resp.id, on, 0.12);
    ui.painter().rect_filled(rect, 8, back.gamma_multiply(t));
    let color = idle.lerp_to_gamma(hot, t);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, icons(18.0), color);
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Yan yana seçeneklerden biri. Değişirse `true`.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let p = pal(ui);
    let mut changed = false;
    egui::Frame::new().fill(p.field).stroke(Stroke::new(1.0, p.line)).corner_radius(9).inner_margin(3).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // Sağa yaslı yerleşimlerde bile soldan sağa oku.
            let ltr = ui.layout().prefer_right_to_left();
            let order: Vec<_> = if ltr { options.iter().rev().collect() } else { options.iter().collect() };
            for (v, name) in order {
                let on = value == v;
                let g = ui.painter().layout_no_wrap((*name).into(), if on { semi(13.0) } else { body(13.0) }, Color32::PLACEHOLDER);
                let (r, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 22.0, 28.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *name));
                if on {
                    ui.painter().rect_filled(r, 7, p.accent);
                } else if resp.hovered() || resp.has_focus() {
                    ui.painter().rect_filled(r, 7, p.hover);
                }
                let at = r.center() - g.size() / 2.0;
                ui.painter().galley(at, g, if on { Color32::WHITE } else { p.text });
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
                    *value = *v;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Menülerde simgeli satır.
pub fn menu_item(ui: &mut Ui, ico: char, text: &str, danger: bool) -> Response {
    let p = pal(ui);
    let color = if danger { p.red } else { p.text };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(170.0), 34.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::MenuItem, true, text));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 7, p.hover);
    }
    let y = r.center().y;
    ui.painter().text(egui::pos2(r.left() + 18.0, y), Align2::CENTER_CENTER, ico, icons(16.0), color);
    ui.painter().text(egui::pos2(r.left() + 36.0, y), Align2::LEFT_CENTER, text, body(14.0), color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Dışa yayılan halkalarla bekleme göstergesi.
pub fn pulse(ui: &mut Ui, ico: char) {
    let p = pal(ui);
    let (r, _) = ui.allocate_exact_size(Vec2::splat(150.0), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    for k in 0..3 {
        let f = (t * 0.45 + k as f32 / 3.0).fract();
        let c = p.accent_text.gamma_multiply((1.0 - f) * 0.35);
        ui.painter().circle_filled(r.center(), 34.0 + f * 40.0, c.gamma_multiply(0.5));
        ui.painter().circle_stroke(r.center(), 34.0 + f * 40.0, Stroke::new(1.0, c));
    }
    ui.painter().circle_filled(r.center(), 34.0, p.accent);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, ico, icons(30.0), Color32::WHITE);
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

pub fn toggle(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let p = pal(ui);
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(42.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *on, name));
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let line = if resp.has_focus() { Stroke::new(2.0, p.text) } else { Stroke::NONE };
    let off = p.muted.lerp_to_gamma(p.card, 0.5);
    ui.painter().rect(rect, 12, off.lerp_to_gamma(p.accent, t), line, egui::StrokeKind::Outside);
    let x = egui::lerp(rect.left() + 12.0..=rect.right() - 12.0, t);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 9.0, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Solda simge, ad ve açıklama; sağda denetim.
pub fn row<R>(ui: &mut Ui, icon: char, name: &str, sub: &str, right: impl FnOnce(&mut Ui) -> R) -> R {
    let p = pal(ui);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
        ui.painter().rect_filled(r, 9, p.accent_soft);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, icon, icons(18.0), p.accent_text);
        ui.add_space(4.0);
        // Önce sağdaki denetim yerleşir, yazı kalan genişliğe sarılır.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let out = right(ui);
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                if sub.is_empty() {
                    ui.add_space(8.0);
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(egui::RichText::new(name).color(p.text));
                if !sub.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(sub).size(12.5).color(p.muted)).wrap());
                }
            });
            out
        })
        .inner
    })
    .inner
}

pub fn field(ui: &mut Ui, text: &mut String, hint: &str, password: bool, width: f32) -> Response {
    let p = pal(ui);
    ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(egui::RichText::new(hint).color(p.muted.gamma_multiply(0.75)))
            .password(password)
            .font(body(15.0))
            .margin(egui::vec2(12.0, 10.0))
            .desired_width(width),
    )
}

pub fn dot(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 6.0, color.gamma_multiply(0.25));
    ui.painter().circle_filled(r.center(), 3.5, color);
}

pub fn os_icon(os: &str) -> char {
    match os {
        "windows" => icon::WINDOWS,
        "linux" => icon::LINUX,
        "macos" => icon::APPLE,
        "android" => icon::PHONE,
        _ => icon::MONITOR,
    }
}

/// "3 dk önce" biçiminde geçen süre.
pub fn ago(secs: u64) -> String {
    match secs {
        0..=59 => "az önce".into(),
        60..=3599 => format!("{} dk önce", secs / 60),
        3600..=86399 => format!("{} saat önce", secs / 3600),
        _ => format!("{} gün önce", secs / 86400),
    }
}

pub fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn times() {
        assert_eq!(super::ago(59), "az önce");
        assert_eq!(super::ago(7200), "2 saat önce");
        assert_eq!(super::clock(3725), "1:02:05");
        assert_eq!(super::clock(65), "01:05");
    }
}
