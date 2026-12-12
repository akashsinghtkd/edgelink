//! Visual design: colours, fonts, drawn illustrations and small widgets.
#![allow(dead_code)] // shared by the Mac app and the Windows app; each uses part of it

use eframe::egui::{
    self, epaint::Shadow, pos2, vec2, Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2,
    Rect, Response, RichText, Rounding, Sense, Shape, Stroke, Ui, Widget,
};

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub struct Palette {
    pub bg: Color32,
    pub card: Color32,
    pub border: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub green: Color32,
    pub green_soft: Color32,
    pub amber: Color32,
    pub amber_soft: Color32,
    pub red: Color32,
    pub red_soft: Color32,
    pub canvas: Color32,
    pub mac_bezel: Color32,
    pub mac_screen: Color32,
    pub dev_bezel: Color32,
    pub dev_screen: Color32,
    pub dev_off: Color32,
    pub metal: Color32,
}

pub const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(250, 250, 251),
    card: Color32::from_rgb(255, 255, 255),
    border: Color32::from_rgb(232, 233, 237),
    text: Color32::from_rgb(20, 20, 24),
    dim: Color32::from_rgb(110, 113, 122),
    accent: Color32::from_rgb(37, 99, 235),
    accent_soft: Color32::from_rgb(226, 236, 254),
    green: Color32::from_rgb(22, 163, 74),
    green_soft: Color32::from_rgb(220, 252, 231),
    amber: Color32::from_rgb(202, 110, 4),
    amber_soft: Color32::from_rgb(254, 243, 199),
    red: Color32::from_rgb(220, 38, 38),
    red_soft: Color32::from_rgb(254, 226, 226),
    canvas: Color32::from_rgb(242, 243, 246),
    mac_bezel: Color32::from_rgb(31, 34, 41),
    mac_screen: Color32::from_rgb(66, 72, 86),
    dev_bezel: Color32::from_rgb(23, 60, 160),
    dev_screen: Color32::from_rgb(59, 130, 246),
    dev_off: Color32::from_rgb(160, 165, 176),
    metal: Color32::from_rgb(204, 208, 215),
};

pub const DARK: Palette = Palette {
    bg: Color32::from_rgb(20, 21, 25),
    card: Color32::from_rgb(30, 32, 38),
    border: Color32::from_rgb(46, 49, 58),
    text: Color32::from_rgb(242, 243, 245),
    dim: Color32::from_rgb(150, 155, 166),
    accent: Color32::from_rgb(76, 141, 255),
    accent_soft: Color32::from_rgb(31, 45, 78),
    green: Color32::from_rgb(52, 211, 113),
    green_soft: Color32::from_rgb(22, 50, 34),
    amber: Color32::from_rgb(245, 166, 35),
    amber_soft: Color32::from_rgb(58, 43, 16),
    red: Color32::from_rgb(244, 84, 84),
    red_soft: Color32::from_rgb(62, 26, 26),
    canvas: Color32::from_rgb(25, 27, 32),
    mac_bezel: Color32::from_rgb(8, 9, 12),
    mac_screen: Color32::from_rgb(66, 72, 86),
    dev_bezel: Color32::from_rgb(20, 46, 115),
    dev_screen: Color32::from_rgb(59, 130, 246),
    dev_off: Color32::from_rgb(80, 86, 98),
    metal: Color32::from_rgb(112, 117, 128),
};

pub fn palette(ui: &Ui) -> Palette {
    if ui.visuals().dark_mode {
        DARK
    } else {
        LIGHT
    }
}

// ------------------------------------------------------------------ type --

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}
pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

/// The three weights the design uses, from the system's own fonts:
/// Avenir Next (SF fallback) on macOS, Segoe UI on Windows.
#[allow(unused_assignments, unused_mut)]
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let defaults = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut fallback: Vec<String> = Vec::new();
    let mut have = false;

    #[cfg(target_os = "macos")]
    {
        if let Ok(sf) = std::fs::read("/System/Library/Fonts/SFNS.ttf") {
            fonts.font_data.insert("sf".into(), FontData::from_owned(sf));
            fallback.push("sf".into());
        }
        if let Ok(bytes) = std::fs::read("/System/Library/Fonts/Avenir Next.ttc") {
            let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
            for (name, index) in [("ui-bold", 2u32), ("ui-medium", 5), ("ui", 7)] {
                let mut fd = FontData::from_static(bytes);
                fd.index = index;
                fonts.font_data.insert(name.into(), fd);
            }
            have = true;
        }
    }
    #[cfg(windows)]
    {
        let dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()) + r"\Fonts\";
        let files = [("ui", "segoeui.ttf"), ("ui-medium", "seguisb.ttf"), ("ui-bold", "segoeuib.ttf")];
        have = true;
        for (name, file) in files {
            match std::fs::read(format!("{dir}{file}")) {
                Ok(b) => {
                    fonts.font_data.insert(name.into(), FontData::from_owned(b));
                }
                Err(_) => have = false,
            }
        }
        // Symbols and emoji that Segoe UI lacks.
        if let Ok(b) = std::fs::read(format!("{dir}seguisym.ttf")) {
            fonts.font_data.insert("symbols".into(), FontData::from_owned(b));
            fallback.push("symbols".into());
        }
    }

    let family = |first: &str| -> Vec<String> {
        let mut v = Vec::new();
        if have {
            v.push(first.to_string());
        }
        v.extend(fallback.iter().cloned());
        v.extend(defaults.iter().cloned());
        v
    };
    fonts.families.insert(FontFamily::Proportional, family("ui"));
    fonts.families.insert(FontFamily::Name("bold".into()), family("ui-bold"));
    fonts.families.insert(FontFamily::Name("medium".into()), family("ui-medium"));
    ctx.set_fonts(fonts);
}

fn visuals(p: &Palette, dark: bool) -> egui::Visuals {
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.extreme_bg_color = p.canvas;
    v.faint_bg_color = p.bg;
    v.override_text_color = Some(p.text);
    v.selection.bg_fill = p.accent;
    v.hyperlink_color = p.accent;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive, &mut v.widgets.open] {
        w.rounding = Rounding::same(8.0);
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    v.widgets.inactive.weak_bg_fill = p.bg;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    v.widgets.hovered.weak_bg_fill = p.border;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border);
    v.window_rounding = Rounding::same(12.0);
    v
}

pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.set_visuals_of(egui::Theme::Light, visuals(&LIGHT, false));
    ctx.set_visuals_of(egui::Theme::Dark, visuals(&DARK, true));
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(10.0, 10.0);
        s.spacing.button_padding = vec2(18.0, 9.0);
        s.text_styles.insert(egui::TextStyle::Heading, bold(26.0));
        s.text_styles.insert(egui::TextStyle::Body, regular(15.0));
        s.text_styles.insert(egui::TextStyle::Button, medium(14.0));
        s.text_styles.insert(egui::TextStyle::Small, regular(12.5));
    });
}

// --------------------------------------------------------------- widgets --

fn soft_shadow(dark: bool) -> Shadow {
    Shadow { offset: vec2(0.0, 6.0), blur: 22.0, spread: 0.0, color: Color32::from_black_alpha(if dark { 90 } else { 22 }) }
}

/// White rounded panel with a soft shadow.
pub fn panel(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let p = palette(ui);
    egui::Frame::none()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(14.0)
        .shadow(soft_shadow(ui.visuals().dark_mode))
        .inner_margin(egui::Margin::symmetric(22.0, 18.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
}

/// Small white chip under a device, like a status badge.
pub fn chip(ui: &mut Ui, center: Pos2, text: &str, color: Color32, icon: Option<Icon>) -> Rect {
    let p = palette(ui);
    let g = ui.painter().layout_no_wrap(text.to_string(), medium(14.5), color);
    let icon_w = if icon.is_some() { 20.0 } else { 0.0 };
    let size = vec2(g.size().x + 30.0 + icon_w, 38.0);
    let rect = Rect::from_center_size(center, size);
    let painter = ui.painter();
    painter.add(soft_shadow(ui.visuals().dark_mode).as_shape(rect, Rounding::same(8.0)));
    painter.rect(rect, 8.0_f32, p.card, Stroke::new(1.0_f32, p.border));
    let text_pos = pos2(rect.left() + 15.0, rect.center().y - g.size().y / 2.0);
    let text_w = g.size().x;
    painter.galley(text_pos, g, color);
    if let Some(i) = icon {
        draw_icon(painter, i, pos2(text_pos.x + text_w + 13.0, rect.center().y), 13.0, color);
    }
    rect
}

/// Filled primary button.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    egui::Button::new(RichText::new(text.to_uppercase()).font(medium(14.0)).color(Color32::WHITE))
        .fill(p.accent)
        .stroke(Stroke::NONE)
        .rounding(6.0)
        .min_size(vec2(120.0, 40.0))
        .ui(ui)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Outlined secondary button.
pub fn secondary(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    egui::Button::new(RichText::new(text.to_uppercase()).font(medium(14.0)).color(p.text))
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(6.0)
        .min_size(vec2(120.0, 40.0))
        .ui(ui)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Text-only button.
pub fn quiet(ui: &mut Ui, text: &str, color: Color32) -> Response {
    egui::Button::new(RichText::new(text).font(medium(14.5)).color(color))
        .frame(false)
        .ui(ui)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Switch.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let p = palette(ui);
    let (rect, mut resp) = ui.allocate_exact_size(vec2(46.0, 26.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let painter = ui.painter();
    painter.rect_filled(rect, 13.0_f32, if *on { p.accent } else { p.border });
    let x = egui::lerp((rect.left() + 13.0)..=(rect.right() - 13.0), t);
    painter.circle_filled(pos2(x, rect.center().y + 0.5), 10.5, Color32::from_black_alpha(25));
    painter.circle_filled(pos2(x, rect.center().y), 10.5, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A settings row: title + description on the left, a control on the right.
pub fn row(ui: &mut Ui, title: &str, desc: &str, control: impl FnOnce(&mut Ui)) {
    let p = palette(ui);
    ui.horizontal(|ui| {
        let text_w = (ui.available_width() - 200.0).max(ui.available_width() * 0.72);
        ui.vertical(|ui| {
            ui.set_max_width(text_w);
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(RichText::new(title).font(medium(16.0)));
            if !desc.is_empty() {
                ui.add(egui::Label::new(RichText::new(desc).font(regular(13.5)).color(p.dim)).wrap());
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control);
    });
}

/// Big pairing-code digits.
pub fn code_text(ui: &mut Ui, code: &str) {
    let p = palette(ui);
    let text = format!("{}  {}", &code[..3], &code[3..]);
    let (rect, _) = ui.allocate_exact_size(vec2(170.0, 46.0), Sense::hover());
    ui.painter().rect_filled(rect, 8.0_f32, p.accent_soft);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::monospace(26.0), p.accent);
}

// ----------------------------------------------------------------- icons --

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Arrange,
    Clipboard,
    Keyboard,
    Settings,
    Info,
    Lock,
    Plus,
    Back,
    /// A tray with an arrow: send files.
    Files,
}

/// Simple line icons, drawn so they always match the text colour.
pub fn draw_icon(painter: &Painter, icon: Icon, c: Pos2, size: f32, color: Color32) {
    let s = size / 2.0;
    let st = Stroke::new((size / 10.0).max(1.6), color);
    let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(c.x + x0 * s, c.y + y0 * s), pos2(c.x + x1 * s, c.y + y1 * s));
    match icon {
        Icon::Arrange => {
            painter.rect_stroke(r(-1.0, -0.75, 0.15, 0.35), 2.0_f32, st);
            painter.rect_stroke(r(0.15, -0.35, 1.0, 0.75), 2.0_f32, st);
        }
        Icon::Clipboard => {
            painter.rect_stroke(r(-0.75, -0.8, 0.75, 1.0), 2.5_f32, st);
            painter.rect_filled(r(-0.35, -1.0, 0.35, -0.6), 1.5_f32, color);
            for y in [-0.15f32, 0.3] {
                painter.line_segment([pos2(c.x - 0.4 * s, c.y + y * s), pos2(c.x + 0.4 * s, c.y + y * s)], st);
            }
        }
        Icon::Keyboard => {
            painter.rect_stroke(r(-1.0, -0.6, 1.0, 0.6), 2.5_f32, st);
            for (i, y) in [-0.2f32, 0.12].iter().enumerate() {
                for k in 0..(4 - i) {
                    let x = -0.6 + k as f32 * 0.4 + i as f32 * 0.2;
                    painter.circle_filled(pos2(c.x + x * s, c.y + y * s), st.width * 0.6, color);
                }
            }
            painter.line_segment([pos2(c.x - 0.4 * s, c.y + 0.38 * s), pos2(c.x + 0.4 * s, c.y + 0.38 * s)], st);
        }
        Icon::Settings => {
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                painter.line_segment([c + d * 0.6 * s, c + d * 0.98 * s], Stroke::new(st.width * 1.7, color));
            }
            painter.circle_stroke(c, 0.66 * s, st);
            painter.circle_stroke(c, 0.28 * s, st);
        }
        Icon::Info => {
            painter.circle_stroke(c, 0.9 * s, st);
            painter.line_segment([pos2(c.x, c.y - 0.1 * s), pos2(c.x, c.y + 0.5 * s)], st);
            painter.circle_filled(pos2(c.x, c.y - 0.45 * s), st.width * 0.7, color);
        }
        Icon::Lock => {
            painter.rect_filled(r(-0.7, -0.1, 0.7, 0.95), 2.0_f32, color);
            let pts: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
                    pos2(c.x + a.cos() * 0.42 * s, c.y - 0.15 * s + a.sin() * 0.55 * s)
                })
                .collect();
            painter.add(Shape::line(pts, st));
            painter.line_segment([pos2(c.x - 0.42 * s, c.y - 0.15 * s), pos2(c.x - 0.42 * s, c.y - 0.05 * s)], st);
            painter.line_segment([pos2(c.x + 0.42 * s, c.y - 0.15 * s), pos2(c.x + 0.42 * s, c.y - 0.05 * s)], st);
        }
        Icon::Plus => {
            painter.line_segment([pos2(c.x - 0.8 * s, c.y), pos2(c.x + 0.8 * s, c.y)], st);
            painter.line_segment([pos2(c.x, c.y - 0.8 * s), pos2(c.x, c.y + 0.8 * s)], st);
        }
        Icon::Files => {
            // Arrow up out of an open tray.
            painter.line_segment([pos2(c.x, c.y - 0.95 * s), pos2(c.x, c.y + 0.25 * s)], st);
            painter.line_segment([pos2(c.x, c.y - 0.95 * s), pos2(c.x - 0.45 * s, c.y - 0.5 * s)], st);
            painter.line_segment([pos2(c.x, c.y - 0.95 * s), pos2(c.x + 0.45 * s, c.y - 0.5 * s)], st);
            let tray = vec![
                pos2(c.x - 0.95 * s, c.y + 0.05 * s),
                pos2(c.x - 0.95 * s, c.y + 0.9 * s),
                pos2(c.x + 0.95 * s, c.y + 0.9 * s),
                pos2(c.x + 0.95 * s, c.y + 0.05 * s),
            ];
            painter.add(Shape::line(tray, st));
        }
        Icon::Back => {
            painter.line_segment([pos2(c.x - 0.85 * s, c.y), pos2(c.x + 0.85 * s, c.y)], st);
            painter.line_segment([pos2(c.x - 0.85 * s, c.y), pos2(c.x - 0.25 * s, c.y - 0.6 * s)], st);
            painter.line_segment([pos2(c.x - 0.85 * s, c.y), pos2(c.x - 0.25 * s, c.y + 0.6 * s)], st);
        }
    }
}

/// Icon (+ optional label) button for the top bar.
pub fn icon_button(ui: &mut Ui, icon: Icon, label: Option<&str>, tip: &str) -> Response {
    let p = palette(ui);
    let g = label.map(|l| ui.painter().layout_no_wrap(l.to_uppercase(), medium(15.0), p.text));
    let w = 40.0 + g.as_ref().map(|g| g.size().x + 8.0).unwrap_or(0.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 42.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 8.0_f32, p.border.gamma_multiply(0.6));
    }
    draw_icon(ui.painter(), icon, pos2(rect.left() + 20.0, rect.center().y), 20.0, p.text);
    if let Some(g) = g {
        ui.painter().galley(pos2(rect.left() + 40.0, rect.center().y - g.size().y / 2.0), g, p.text);
    }
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Sidebar entry; the selected one is a filled accent pill.
pub fn nav_item(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> Response {
    let p = palette(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(220.0, 48.0), Sense::click());
    let color = if selected { Color32::WHITE } else { p.text };
    if selected {
        ui.painter().rect_filled(rect, 6.0_f32, p.accent);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0_f32, p.border.gamma_multiply(0.6));
    }
    draw_icon(ui.painter(), icon, pos2(rect.left() + 26.0, rect.center().y), 22.0, color);
    ui.painter().text(pos2(rect.left() + 54.0, rect.center().y + 1.0), Align2::LEFT_CENTER, label.to_uppercase(), medium(15.5), color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// ---------------------------------------------------------- illustrations --

#[derive(Clone, Copy)]
pub struct Wallpaper {
    pub base: Color32,
    pub band: Color32,
    pub glow: Color32,
}

pub const MAC_WALL: Wallpaper = Wallpaper {
    base: Color32::from_rgb(76, 81, 214),
    band: Color32::from_rgb(232, 76, 120),
    glow: Color32::from_rgb(255, 170, 110),
};
pub const PC_WALL: Wallpaper = Wallpaper {
    base: Color32::from_rgb(20, 70, 200),
    band: Color32::from_rgb(40, 140, 245),
    glow: Color32::from_rgb(120, 210, 255),
};
pub const OFF_WALL: Wallpaper = Wallpaper {
    base: Color32::from_rgb(150, 156, 168),
    band: Color32::from_rgb(178, 183, 193),
    glow: Color32::from_rgb(200, 204, 212),
};

fn screen_art(painter: &Painter, screen: Rect, w: Wallpaper) {
    painter.rect_filled(screen, 3.0_f32, w.base);
    let clip = painter.with_clip_rect(screen.intersect(painter.clip_rect()));
    let (sw, sh) = (screen.width(), screen.height());
    clip.circle_filled(pos2(screen.right() - sw * 0.05, screen.bottom() + sh * 0.25), sw * 0.62, w.band);
    clip.circle_filled(pos2(screen.right() + sw * 0.08, screen.bottom() + sh * 0.35), sw * 0.38, w.glow);
    // A few desktop icons.
    for i in 0..3 {
        let r = Rect::from_min_size(
            pos2(screen.left() + sw * 0.07, screen.top() + sh * (0.1 + i as f32 * 0.16)),
            vec2(sw * 0.065, sh * 0.1),
        );
        clip.rect_filled(r, 1.5_f32, Color32::from_white_alpha(if i == 0 { 230 } else { 170 }));
    }
}

/// A laptop, drawn to fit `rect`.
pub fn draw_laptop(painter: &Painter, rect: Rect, wall: Wallpaper, p: &Palette, dark: bool) {
    let lid_w = rect.width() * 0.84;
    let lid_h = lid_w * 0.64;
    let base_h = (rect.width() * 0.035).max(5.0);
    let total = lid_h + base_h;
    let top = rect.center().y - total / 2.0;
    let lid = Rect::from_min_size(pos2(rect.center().x - lid_w / 2.0, top), vec2(lid_w, lid_h));
    painter.add(soft_shadow(dark).as_shape(lid, Rounding::same(10.0)));
    painter.rect_filled(lid, Rounding { nw: 10.0, ne: 10.0, sw: 2.0, se: 2.0 }, p.mac_bezel);
    let inset = lid_w * 0.035;
    let screen = Rect::from_min_max(lid.min + vec2(inset, inset), lid.max - vec2(inset, inset * 1.1));
    screen_art(painter, screen, wall);
    // Camera notch.
    painter.rect_filled(
        Rect::from_center_size(pos2(lid.center().x, lid.top() + inset * 0.6), vec2(lid_w * 0.1, inset * 0.9)),
        2.0_f32,
        p.mac_bezel,
    );
    let base = Rect::from_min_size(pos2(rect.center().x - rect.width() / 2.0, lid.bottom()), vec2(rect.width(), base_h));
    painter.rect_filled(base, Rounding { nw: 2.0, ne: 2.0, sw: base_h, se: base_h }, p.metal);
    painter.rect_filled(
        Rect::from_min_size(pos2(base.center().x - rect.width() * 0.08, base.top()), vec2(rect.width() * 0.16, base_h * 0.45)),
        Rounding { nw: 0.0, ne: 0.0, sw: 4.0, se: 4.0 },
        p.metal.gamma_multiply(0.82),
    );
}

/// A desktop monitor on a stand, drawn to fit `rect`.
pub fn draw_monitor(painter: &Painter, rect: Rect, wall: Wallpaper, p: &Palette, dark: bool) {
    let w = rect.width() * 0.92;
    let h = w * 0.58;
    let stand_h = h * 0.26;
    let top = rect.center().y - (h + stand_h) / 2.0;
    let frame = Rect::from_min_size(pos2(rect.center().x - w / 2.0, top), vec2(w, h));
    painter.add(soft_shadow(dark).as_shape(frame, Rounding::same(8.0)));
    let neck = Rect::from_min_size(pos2(frame.center().x - w * 0.05, frame.bottom() - 2.0), vec2(w * 0.1, stand_h * 0.8));
    painter.rect_filled(neck, 0.0_f32, p.metal.gamma_multiply(0.85));
    let foot = Rect::from_center_size(pos2(frame.center().x, neck.bottom() + 2.0), vec2(w * 0.34, stand_h * 0.22));
    painter.rect_filled(foot, 4.0_f32, p.metal);
    painter.rect_filled(frame, 8.0_f32, p.mac_bezel);
    let inset = w * 0.022;
    let screen = Rect::from_min_max(frame.min + vec2(inset, inset), frame.max - vec2(inset, inset * 2.4));
    screen_art(painter, screen, wall);
    painter.circle_filled(pos2(frame.center().x, frame.bottom() - inset * 1.2), inset * 0.32, p.metal.gamma_multiply(0.7));
}

/// Minimal 24-bit BMP writer (testing only).
pub fn write_bmp(path: &str, img: &egui::ColorImage) -> std::io::Result<()> {
    let (w, h) = (img.size[0] as u32, img.size[1] as u32);
    let row = (w * 3 + 3) & !3;
    let size = 54 + row * h;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&size.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(h as i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(&[0u8; 24]);
    for y in (0..h).rev() {
        for x in 0..w {
            let c = img.pixels[(y * w + x) as usize];
            b.extend_from_slice(&[c.b(), c.g(), c.r()]);
        }
        b.extend(std::iter::repeat(0u8).take((row - w * 3) as usize));
    }
    std::fs::write(path, b)
}
