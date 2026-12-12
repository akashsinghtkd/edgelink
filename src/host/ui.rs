//! Host window + menu-bar icon. Closing the window only hides it; EdgeLink
//! keeps running in the menu bar until "Quit EdgeLink" is chosen there.
//!
//! Layout: a home screen showing every computer, and a page per computer with
//! a sidebar (Arrangement, Clipboard, Keys, Device/Settings).

use crate::theme::{self, bold, medium, palette, regular, Icon};
use super::{arrange, capture, macos, Host, Status, ONLINE_FOR};
use crate::common::log;
use crate::files_ui;
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, Layout, Rect, RichText, Sense};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon as TrayImage, TrayIcon, TrayIconBuilder};

type Icon_ = TrayImage;

const MAC_ID: &str = "this-mac";

struct Row {
    id: String,
    name: String,
    os: String,
    ip: String,
    online: bool,
    saved: bool,
    status: Status,
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Arrangement,
    Clipboard,
    Keys,
    Files,
    Device,
}

#[derive(Clone, PartialEq)]
enum Page {
    Home,
    /// A computer's page: `MAC_ID` or a device id.
    Computer(String, Tab),
    AddDevice,
}

struct App {
    host: Arc<Host>,
    _tray: Option<TrayIcon>,
    hide_on_first_frame: bool,
    login_item: bool,
    arrange: arrange::ArrangeState,
    page: Page,
    /// Testing: save a screenshot of the window to this path, then quit.
    screenshot: Option<String>,
    frames: u32,
    started: Instant,
}

pub fn run(host: Arc<Host>, background: bool) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([880.0, 620.0])
            .with_title("EdgeLink"),
        ..Default::default()
    };
    eframe::run_native(
        "EdgeLink",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            if let Ok(t) = std::env::var("EDGELINK_THEME") {
                cc.egui_ctx.set_theme(if t == "dark" { egui::Theme::Dark } else { egui::Theme::Light });
            }
            let tray = build_tray();
            let page = initial_page(&host);
            Ok(Box::new(App {
                host,
                _tray: tray,
                hide_on_first_frame: background,
                login_item: macos::login_item_enabled(),
                arrange: Default::default(),
                page,
                screenshot: std::env::var("EDGELINK_SCREENSHOT").ok(),
                frames: 0,
                started: Instant::now(),
            }))
        }),
    )
}

/// Testing: EDGELINK_PAGE=home | add | mac:<tab> | device:<tab> (first saved device).
fn initial_page(host: &Host) -> Page {
    let Ok(v) = std::env::var("EDGELINK_PAGE") else { return Page::Home };
    let tab = |t: &str| match t {
        "clipboard" => Tab::Clipboard,
        "keys" => Tab::Keys,
        "files" => Tab::Files,
        "device" | "settings" => Tab::Device,
        _ => Tab::Arrangement,
    };
    match v.split_once(':') {
        Some(("mac", t)) => Page::Computer(MAC_ID.into(), tab(t)),
        Some(("device", t)) => {
            let mut ids: Vec<String> = host.state.lock().unwrap().devices.keys().cloned().collect();
            ids.sort();
            ids.first().map(|id| Page::Computer(id.clone(), tab(t))).unwrap_or(Page::Home)
        }
        _ if v == "add" => Page::AddDevice,
        _ => Page::Home,
    }
}

/// A small "two screens" template icon; macOS tints it for light/dark menu bars.
fn tray_image() -> Icon_ {
    const W: u32 = 36;
    const H: u32 = 22;
    let mut rgba = vec![0u8; (W * H * 4) as usize];
    let mut px = |x: u32, y: u32| {
        let i = ((y * W + x) * 4) as usize;
        rgba[i..i + 4].copy_from_slice(&[0, 0, 0, 255]);
    };
    for (x0, x1) in [(1u32, 16u32), (20, 35)] {
        for x in x0..x1 {
            for y in 3..16 {
                let border = x < x0 + 2 || x >= x1 - 2 || y < 5 || y >= 14;
                if border {
                    px(x, y);
                }
            }
        }
        // stand
        for x in (x0 + x1) / 2 - 2..(x0 + x1) / 2 + 2 {
            for y in 16..19 {
                px(x, y);
            }
        }
    }
    // link between the screens
    for x in 16..20 {
        for y in 8..11 {
            px(x, y);
        }
    }
    TrayImage::from_rgba(rgba, W, H).expect("valid icon")
}

fn build_tray() -> Option<TrayIcon> {
    let menu = Menu::new();
    let open = MenuItem::new("Open EdgeLink", true, None);
    let quit = MenuItem::new("Quit EdgeLink", true, None);
    let _ = menu.append(&open);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&quit);
    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        if e.id == open_id {
            macos::on_main(macos::show_windows);
        } else if e.id == quit_id {
            log("quit from the menu bar");
            capture::release();
            std::process::exit(0);
        }
    }));
    match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("EdgeLink")
        .with_icon(tray_image())
        .with_icon_as_template(true)
        .build()
    {
        Ok(t) => Some(t),
        Err(e) => {
            log(format!("menu-bar icon unavailable: {e}"));
            None
        }
    }
}

/// Local hour (0-23) for the greeting.
fn local_hour() -> u32 {
    #[repr(C)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        _rest: [i32; 6],
        _gmtoff: i64,
        _zone: *const std::ffi::c_char,
    }
    extern "C" {
        fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    unsafe { localtime_r(&now, &mut tm) };
    tm.hour.clamp(0, 23) as u32
}

fn greeting() -> &'static str {
    match local_hour() {
        5..=11 => "Good Morning",
        12..=16 => "Good Afternoon",
        _ => "Good Evening",
    }
}

fn ago(t: Instant) -> String {
    let s = t.elapsed().as_secs();
    match s {
        0..=9 => "just now".into(),
        10..=59 => format!("{s} seconds ago"),
        60..=3599 => format!("{} min ago", s / 60),
        _ => format!("{} h ago", s / 3600),
    }
}

impl App {
    fn rows(&self) -> Vec<Row> {
        let disc = self.host.discovered.lock().unwrap().clone();
        let state = self.host.state.lock().unwrap();
        let status = self.host.status.lock().unwrap().clone();
        let mut ids: Vec<String> = disc.keys().chain(state.devices.keys()).cloned().collect();
        ids.sort();
        ids.dedup();
        let mut rows: Vec<Row> = ids
            .into_iter()
            .map(|id| {
                let d = disc.get(&id);
                let s = state.devices.get(&id);
                Row {
                    name: s.map(|s| s.name.clone()).or(d.map(|d| d.name.clone())).unwrap_or_default(),
                    os: s.map(|s| s.os.clone()).or(d.map(|d| d.os.clone())).unwrap_or_default(),
                    ip: d.map(|d| d.ip.to_string()).unwrap_or_else(|| "-".into()),
                    online: d.map(|d| d.last_seen.elapsed() < ONLINE_FOR).unwrap_or(false),
                    saved: s.is_some(),
                    status: status.get(&id).cloned().unwrap_or(Status::Idle),
                    id,
                }
            })
            // Unpaired devices only show while they are on the network.
            .filter(|r| r.saved || r.online)
            .collect();
        rows.sort_by(|a, b| b.saved.cmp(&a.saved).then(a.name.cmp(&b.name)));
        rows
    }

    // ------------------------------------------------------------ shared --

    fn permission_banner(&self, ui: &mut egui::Ui) {
        if self.host.capture_ok.load(Ordering::SeqCst) {
            return;
        }
        let p = palette(ui);
        let granted = capture::accessibility_granted();
        egui::Frame::none().fill(p.amber_soft).rounding(10.0).inner_margin(egui::Margin::symmetric(18.0, 14.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(if granted { "Starting…" } else { "One permission needed" }).font(medium(16.0)).color(p.amber));
                    ui.label(RichText::new("Turn on EdgeLink in Privacy & Security › Accessibility so it can share your mouse and keyboard.").font(regular(14.0)));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::primary(ui, "Open Settings").clicked() {
                        let _ = std::process::Command::new("open")
                            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
                            .spawn();
                    }
                });
            });
        });
    }

    /// Top-right: add device, pointer status, settings.
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if theme::icon_button(ui, Icon::Settings, None, "Settings").clicked() {
                self.page = Page::Computer(MAC_ID.into(), Tab::Device);
            }
            ui.add_space(4.0);
            let (dot, text) = match self.host.controlling.lock().unwrap().clone() {
                Some(name) => (p.accent, format!("On {name}")),
                None => (p.green, "On this Mac".to_string()),
            };
            ui.label(RichText::new(text).font(medium(14.5)).color(p.dim)).on_hover_text("Where your pointer is right now");
            let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 4.5, dot);
            ui.add_space(8.0);
            let (sep, _) = ui.allocate_exact_size(vec2(1.0, 28.0), Sense::hover());
            ui.painter().rect_filled(sep, 0.0_f32, p.border);
            ui.add_space(8.0);
            if theme::icon_button(ui, Icon::Plus, Some("Add device"), "Pair another computer").clicked() {
                self.page = Page::AddDevice;
            }
        });
    }

    // -------------------------------------------------------------- home --

    fn home(&mut self, ui: &mut egui::Ui, rows: &[Row]) {
        let p = palette(ui);
        ui.horizontal(|ui| {
            ui.label(RichText::new(greeting()).font(bold(44.0)));
            self.toolbar(ui);
        });
        ui.label(RichText::new("Move your pointer off the edge of a screen to use the next computer.").font(regular(15.5)).color(p.dim));
        ui.add_space(6.0);
        self.permission_banner(ui);

        // Computers, centred in the remaining space.
        let n = rows.len() + 1;
        let avail = ui.available_rect_before_wrap();
        let card_w = ((avail.width() - 40.0) / n as f32).clamp(200.0, 330.0);
        let card_h = 330.0;
        let total_w = card_w * n as f32;
        let left = avail.center().x - total_w / 2.0;
        let top = (avail.center().y - card_h / 2.0 - 10.0).max(avail.top());
        let mut x = left;
        let mut clicked: Option<Page> = None;

        // This Mac.
        let r = Rect::from_min_size(pos2(x, top), vec2(card_w, card_h));
        if self.computer_card(ui, r, &self.host.name.clone(), "This Mac", true, true, Some(("Ready", p.green, None))) {
            clicked = Some(Page::Computer(MAC_ID.into(), Tab::Arrangement));
        }
        x += card_w;

        for row in rows {
            let r = Rect::from_min_size(pos2(x, top), vec2(card_w, card_h));
            x += card_w;
            let connected = row.status == Status::Connected;
            let chip: (String, Color32, Option<Icon>) = match (&row.status, row.online, row.saved) {
                (Status::Connected, _, _) => ("Connected".into(), p.green, Some(Icon::Lock)),
                (Status::Requesting(Some(_)), _, _) => ("Waiting for approval".into(), p.amber, None),
                (Status::Requesting(None), _, _) => ("Connecting…".into(), p.amber, None),
                (Status::Declined, _, _) => ("Declined".into(), p.red, None),
                (Status::NeedsApproval, _, _) => ("Approve again".into(), p.red, None),
                (_, false, _) => ("Offline".into(), p.dim, None),
                (Status::Failed(_), true, _) => ("Can't connect".into(), p.red, None),
                (Status::Idle, true, true) => ("Reconnecting…".into(), p.dim, None),
                (Status::Idle, true, false) => ("New · click to pair".into(), p.accent, None),
            };
            let laptop = row.os == "macOS";
            let lit = connected || (row.online && !row.saved);
            let sub = if row.saved { row.os.clone() } else { format!("{} · not paired yet", row.os) };
            let chip_ref = (chip.0.as_str(), chip.1, chip.2);
            if self.computer_card(ui, r, &row.name, &sub, laptop, lit, Some(chip_ref)) {
                if row.saved {
                    clicked = Some(Page::Computer(row.id.clone(), Tab::Arrangement));
                } else {
                    self.host.connect(&row.id, true);
                }
            }
            // Pairing code under the card while waiting.
            if let Status::Requesting(Some(code)) = &row.status {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(r.left(), r.bottom() + 6.0), vec2(r.width(), 90.0))));
                child.vertical_centered(|ui| {
                    theme::code_text(ui, code);
                    ui.label(RichText::new(format!("Click Yes on {} if it shows this code", row.name)).font(regular(13.0)).color(p.dim));
                });
            }
        }
        if let Some(page) = clicked {
            self.page = page;
        }
        if rows.is_empty() {
            let r = Rect::from_min_size(pos2(avail.left(), top + card_h + 10.0), vec2(avail.width(), 30.0));
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                "No other computers yet. Click ADD DEVICE to pair one.",
                regular(14.5),
                p.dim,
            );
        }
    }

    /// One computer on the home screen. Returns true when clicked.
    #[allow(clippy::too_many_arguments)]
    fn computer_card(
        &self,
        ui: &mut egui::Ui,
        r: Rect,
        name: &str,
        sub: &str,
        laptop: bool,
        lit: bool,
        chip: Option<(&str, Color32, Option<Icon>)>,
    ) -> bool {
        let p = palette(ui);
        let dark = ui.visuals().dark_mode;
        let resp = ui.interact(r.shrink(8.0), ui.id().with(("card", name)), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r.shrink(8.0), 16.0_f32, p.border.gamma_multiply(0.35));
        }
        let art = Rect::from_center_size(pos2(r.center().x, r.top() + 105.0), vec2((r.width() - 50.0).min(250.0), 170.0));
        let wall = if !lit {
            theme::OFF_WALL
        } else if laptop {
            theme::MAC_WALL
        } else {
            theme::PC_WALL
        };
        let lift = if resp.hovered() { -3.0 } else { 0.0 };
        let art = art.translate(vec2(0.0, lift));
        if laptop {
            theme::draw_laptop(ui.painter(), art, wall, &p, dark);
        } else {
            theme::draw_monitor(ui.painter(), art, wall, &p, dark);
        }
        ui.painter().text(pos2(r.center().x, r.top() + 212.0), Align2::CENTER_CENTER, name, medium(18.0), p.text);
        ui.painter().text(pos2(r.center().x, r.top() + 236.0), Align2::CENTER_CENTER, sub, regular(14.0), p.dim);
        if let Some((text, color, icon)) = chip {
            theme::chip(ui, pos2(r.center().x, r.top() + 282.0), text, color, icon);
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    // ---------------------------------------------------------- computer --

    fn computer_page(&mut self, ui: &mut egui::Ui, id: &str, tab: Tab, rows: &[Row]) {
        let p = palette(ui);
        let is_mac = id == MAC_ID;
        let row = rows.iter().find(|r| r.id == id);
        if !is_mac && row.is_none() {
            self.page = Page::Home; // forgotten
            return;
        }
        let title = if is_mac { self.host.name.clone() } else { row.map(|r| r.name.clone()).unwrap_or_default() };

        ui.horizontal(|ui| {
            if theme::icon_button(ui, Icon::Back, None, "Back to all computers").clicked() {
                self.page = Page::Home;
            }
            ui.label(RichText::new(&title).font(bold(36.0)));
            self.toolbar(ui);
        });
        ui.add_space(8.0);

        let avail = ui.available_rect_before_wrap();
        let side_w = 250.0;
        let tabs: Vec<(Tab, Icon, &str)> = if is_mac {
            vec![
                (Tab::Arrangement, Icon::Arrange, "Arrangement"),
                (Tab::Clipboard, Icon::Clipboard, "Clipboard"),
                (Tab::Keys, Icon::Keyboard, "Keys & shortcuts"),
                (Tab::Files, Icon::Files, "Files"),
                (Tab::Device, Icon::Settings, "Settings"),
            ]
        } else {
            vec![
                (Tab::Arrangement, Icon::Arrange, "Arrangement"),
                (Tab::Clipboard, Icon::Clipboard, "Clipboard"),
                (Tab::Keys, Icon::Keyboard, "Keys & shortcuts"),
                (Tab::Files, Icon::Files, "Send files"),
                (Tab::Device, Icon::Info, "Device"),
            ]
        };

        // Sidebar, vertically centred like a control panel.
        let side = Rect::from_min_size(avail.min, vec2(side_w, avail.height()));
        let mut side_ui = ui.new_child(egui::UiBuilder::new().max_rect(side));
        let nav_h = tabs.len() as f32 * 58.0;
        side_ui.add_space(((side.height() - nav_h) / 2.0 - 30.0).max(10.0));
        side_ui.spacing_mut().item_spacing.y = 10.0;
        for (t, icon, label) in &tabs {
            if theme::nav_item(&mut side_ui, *icon, label, *t == tab).clicked() {
                self.page = Page::Computer(id.to_string(), *t);
            }
        }
        // Status chip, bottom left.
        if let Some(r) = row {
            let (text, color, icon) = if r.status == Status::Connected {
                ("Connected", p.green, Some(Icon::Lock))
            } else if r.online {
                ("Not connected", p.dim, None)
            } else {
                ("Offline", p.dim, None)
            };
            theme::chip(&mut side_ui, pos2(side.left() + 80.0, side.bottom() - 30.0), text, color, icon);
        }

        // Content.
        let content = Rect::from_min_max(pos2(avail.left() + side_w + 30.0, avail.top()), avail.max);
        let mut c = ui.new_child(egui::UiBuilder::new().max_rect(content).layout(Layout::top_down(Align::Min)));
        egui::ScrollArea::vertical().id_salt("content").auto_shrink([false, false]).show(&mut c, |ui| {
            ui.set_max_width(content.width() - 10.0);
            match tab {
                Tab::Arrangement => self.tab_arrangement(ui, rows),
                Tab::Clipboard => self.tab_clipboard(ui, row),
                Tab::Keys => self.tab_keys(ui, row),
                Tab::Files => self.tab_files(ui, row, rows),
                Tab::Device if is_mac => self.tab_mac_settings(ui, rows),
                Tab::Device => self.tab_device(ui, row.unwrap()),
            }
        });
    }

    fn section_title(ui: &mut egui::Ui, title: &str, desc: &str) {
        let p = palette(ui);
        ui.label(RichText::new(title).font(bold(26.0)));
        ui.add(egui::Label::new(RichText::new(desc).font(regular(15.0)).color(p.dim)).wrap());
        ui.add_space(8.0);
    }

    fn tab_arrangement(&mut self, ui: &mut egui::Ui, rows: &[Row]) {
        let p = palette(ui);
        Self::section_title(ui, "Arrangement", "Drag a screen to match where it sits on your desk. Your pointer crosses where screens touch.");
        let names: HashMap<String, (String, Status, bool)> =
            rows.iter().map(|r| (r.id.clone(), (r.name.clone(), r.status.clone(), r.online))).collect();
        let h = (ui.available_height() - 70.0).clamp(300.0, 470.0);
        arrange::show(ui, &self.host, &mut self.arrange, &names, h);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(22.0, 12.0), Sense::hover());
            ui.painter().line_segment([rect.left_center(), rect.right_center()], egui::Stroke::new(4.0_f32, p.green));
            ui.label(RichText::new("Where the pointer crosses").font(regular(13.5)).color(p.dim));
            ui.add_space(14.0);
            ui.label(RichText::new("Mac displays are arranged in System Settings › Displays").font(regular(13.5)).color(p.dim));
        });
    }

    fn tab_clipboard(&mut self, ui: &mut egui::Ui, row: Option<&Row>) {
        let p = palette(ui);
        Self::section_title(ui, "Clipboard", "Copy on one computer, paste on the other. Works for text and images.");
        theme::panel(ui, |ui| {
            let mut on = self.host.clipboard_on();
            theme::row(ui, "Share clipboard", "Everything you copy is sent, encrypted, to your connected computers.", |ui| {
                if theme::toggle(ui, &mut on).changed() {
                    self.host.set_clipboard(on);
                }
            });
        });
        ui.add_space(6.0);
        if let Some(r) = row {
            let supports = self.host.conns.lock().unwrap().get(&r.id).map(|c| c.clip);
            if supports == Some(false) {
                egui::Frame::none().fill(p.amber_soft).rounding(10.0).inner_margin(egui::Margin::symmetric(18.0, 12.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("Update EdgeLink on {} to share its clipboard.", r.name)).font(medium(14.5)).color(p.amber));
                });
                ui.add_space(6.0);
            }
        }
        theme::panel(ui, |ui| {
            ui.label(RichText::new("Last shared").font(medium(16.0)));
            match self.host.clip_last.lock().unwrap().clone() {
                Some(ev) => {
                    ui.label(RichText::new(format!("{} {} · {}", capitalise(&ev.what), ev.direction, ago(ev.at))).font(regular(14.5)).color(p.dim));
                }
                None => {
                    ui.label(RichText::new("Nothing yet. Copy something and it will show here.").font(regular(14.5)).color(p.dim));
                }
            }
        });
        ui.add_space(6.0);
        theme::panel(ui, |ui| {
            ui.label(RichText::new("Good to know").font(medium(16.0)));
            for line in [
                "Passwords copied from password managers are never shared.",
                "Text up to 4 MB and images up to 24 MB are shared.",
                "To move files, drop them on this window or use the Files tab.",
            ] {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 2.5, p.dim);
                    ui.label(RichText::new(line).font(regular(14.5)).color(p.dim));
                });
            }
        });
    }

    /// Devices that can take files right now, as (id, name).
    fn file_targets(&self, rows: &[Row]) -> Vec<(String, String)> {
        let conns = self.host.conns.lock().unwrap();
        rows.iter().filter(|r| conns.get(&r.id).map(|c| c.files).unwrap_or(false)).map(|r| (r.id.clone(), r.name.clone())).collect()
    }

    /// Where files dropped on the window go: the device whose page is open,
    /// else the only connected one.
    fn drop_target(&self, rows: &[Row]) -> Option<(String, String)> {
        let targets = self.file_targets(rows);
        if let Page::Computer(id, _) = &self.page {
            if let Some(t) = targets.iter().find(|t| &t.0 == id) {
                return Some(t.clone());
            }
            if id != MAC_ID {
                return None;
            }
        }
        (targets.len() == 1).then(|| targets[0].clone())
    }

    fn send_files(&mut self, id: &str, paths: Vec<std::path::PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if self.host.send_files(id, paths) {
            self.page = Page::Computer(id.to_string(), Tab::Files);
        }
    }

    fn tab_files(&mut self, ui: &mut egui::Ui, row: Option<&Row>, rows: &[Row]) {
        let p = palette(ui);
        let hover = files_ui::hovering(ui.ctx());
        match row {
            Some(r) => {
                Self::section_title(ui, "Send files", &format!("Files and folders you send arrive in the Downloads folder on {}. They travel encrypted, straight over your network.", r.name));
                let can = self.host.conns.lock().unwrap().get(&r.id).map(|c| c.files);
                let why = match can {
                    Some(false) => format!("Update EdgeLink on {} to send files.", r.name),
                    None => format!("Connect to {} to send files.", r.name),
                    Some(true) => String::new(),
                };
                let target = (can == Some(true)).then_some(r.name.as_str());
                if files_ui::drop_zone(ui, target, &why, hover, 170.0) {
                    let picked = files_ui::pick_files(&format!("Send to {}", r.name));
                    self.send_files(&r.id, picked);
                }
            }
            None => {
                Self::section_title(ui, "Files", "Drop files on this window to send them to a connected computer. Files sent to this Mac arrive in Downloads.");
                let targets = self.file_targets(rows);
                match targets.as_slice() {
                    [] => {
                        files_ui::drop_zone(ui, None, "Connect a computer to send it files.", hover, 150.0);
                    }
                    [(id, name)] => {
                        let (id, name) = (id.clone(), name.clone());
                        if files_ui::drop_zone(ui, Some(&name), "", hover, 150.0) {
                            let picked = files_ui::pick_files(&format!("Send to {name}"));
                            self.send_files(&id, picked);
                        }
                    }
                    many => {
                        theme::panel(ui, |ui| {
                            ui.label(RichText::new("Open a computer's page to send it files:").font(regular(14.5)).color(p.dim));
                            for (id, name) in many {
                                if theme::quiet(ui, name, p.accent).clicked() {
                                    self.page = Page::Computer(id.clone(), Tab::Files);
                                }
                            }
                        });
                    }
                }
            }
        }
        ui.add_space(10.0);
        if let Some(a) = files_ui::transfer_list(ui, &self.host.transfers) {
            files_ui::apply(&self.host.transfers, a);
        }
    }

    fn tab_keys(&mut self, ui: &mut egui::Ui, row: Option<&Row>) {
        let p = palette(ui);
        let other = row.map(|r| r.name.clone()).unwrap_or_else(|| "Windows".into());
        Self::section_title(ui, "Keys & shortcuts", &format!("Your Mac keyboard works on {other}. Keys are swapped so shortcuts feel the same."));
        theme::panel(ui, |ui| {
            egui::Grid::new("keys").num_columns(2).spacing([40.0, 14.0]).show(ui, |ui| {
                ui.label(RichText::new("ON YOUR MAC").font(medium(13.0)).color(p.dim));
                ui.label(RichText::new("ON WINDOWS").font(medium(13.0)).color(p.dim));
                ui.end_row();
                for (mac, win) in [
                    ("⌘ Command", "Ctrl   (⌘C copies, ⌘V pastes)"),
                    ("⌥ Option", "Alt"),
                    ("⌃ Control", "Windows key"),
                    ("Delete", "Backspace"),
                    ("fn + Delete", "Delete"),
                ] {
                    keycap(ui, mac);
                    ui.label(RichText::new(win).font(regular(15.0)));
                    ui.end_row();
                }
            });
        });
        ui.add_space(6.0);
        theme::panel(ui, |ui| {
            theme::row(ui, "Bring the pointer back", "If you get stuck on the other screen, this returns the pointer to your Mac.", |ui| {
                keycap(ui, "⌃ ⌥ ⌘ Esc");
            });
        });
        ui.add_space(6.0);
        theme::panel(ui, |ui| {
            ui.label(RichText::new("Stays on the Mac for now").font(medium(16.0)));
            ui.label(
                RichText::new("Volume, brightness and media keys, and trackpad gestures such as swiping between apps.")
                    .font(regular(14.5))
                    .color(p.dim),
            );
        });
    }

    /// Whose mouse and keyboard are in charge: this Mac's, or the device's.
    fn mouse_keyboard_panel(&mut self, ui: &mut egui::Ui, r: &Row) {
        let p = palette(ui);
        let can = self.host.conns.lock().unwrap().get(&r.id).map(|c| c.control);
        let mut on = self.host.controller().as_deref() == Some(r.id.as_str());
        theme::panel(ui, |ui| {
            let desc = match can {
                Some(true) | None if on => format!(
                    "{}'s pointer moves onto this Mac where the screens touch. Ctrl works as ⌘ Command, the Windows key as Control. This Mac's own trackpad keeps working.",
                    r.name
                ),
                Some(true) => format!("Switch on to control this Mac from {} instead. Turn it off to use this Mac's mouse and keyboard on {} again.", r.name, r.name),
                Some(false) => format!("Update EdgeLink on {} to control this Mac from it.", r.name),
                None => format!("Connect to {} to use this.", r.name),
            };
            theme::row(ui, &format!("Use {}'s mouse and keyboard", r.name), &desc, |ui| {
                ui.add_enabled_ui(can == Some(true) || on, |ui| {
                    if theme::toggle(ui, &mut on).changed() {
                        self.host.set_controller(on.then(|| r.id.clone()));
                    }
                });
            });
            if on {
                ui.label(RichText::new(format!("While this is on, this Mac's pointer doesn't move onto {}.", r.name)).font(regular(13.0)).color(p.dim));
            }
        });
    }

    fn tab_device(&mut self, ui: &mut egui::Ui, r: &Row) {
        let p = palette(ui);
        Self::section_title(ui, "Device", "Connection details and options for this computer.");
        let (px, scale) = {
            let st = self.host.state.lock().unwrap();
            st.devices.get(&r.id).map(|d| (d.px, d.scale)).unwrap_or(((0, 0), 1.0))
        };
        theme::panel(ui, |ui| {
            egui::Grid::new("info").num_columns(2).spacing([60.0, 12.0]).show(ui, |ui| {
                let mut line = |k: &str, v: String| {
                    ui.label(RichText::new(k).font(regular(14.5)).color(p.dim));
                    ui.label(RichText::new(v).font(medium(15.0)));
                    ui.end_row();
                };
                line("Name", r.name.clone());
                line("System", r.os.clone());
                line("Network address", r.ip.clone());
                if px.0 > 0 {
                    line("Screen", format!("{} × {}  at {:.0}% scaling", px.0, px.1, scale * 100.0));
                }
                line("Connection", if r.status == Status::Connected { "Encrypted (ChaCha20-Poly1305)".into() } else { "Not connected".into() });
            });
        });
        ui.add_space(6.0);
        self.mouse_keyboard_panel(ui, r);
        ui.add_space(6.0);
        theme::panel(ui, |ui| {
            if r.status == Status::Connected {
                theme::row(ui, "Connected", "Disconnect to stop sharing with this computer until you connect again.", |ui| {
                    if theme::secondary(ui, "Disconnect").clicked() {
                        self.host.disconnect(&r.id);
                    }
                });
            } else if r.online {
                theme::row(ui, "Not connected", "It's on the network. Connect to share your mouse and keyboard with it.", |ui| {
                    if theme::primary(ui, "Connect").clicked() {
                        self.host.connect(&r.id, true);
                    }
                });
            } else {
                theme::row(ui, "Offline", "Make sure EdgeLink is running on it and it's on the same Wi-Fi.", |_| {});
            }
            if let Status::Failed(e) | Status::Requesting(Some(e)) = &r.status {
                ui.label(RichText::new(e).font(regular(13.5)).color(p.dim));
            }
        });
        ui.add_space(6.0);
        theme::panel(ui, |ui| {
            theme::row(ui, "Forget this device", "It will need to be approved again with a code before it can connect.", |ui| {
                if theme::quiet(ui, "Forget", p.red).clicked() {
                    self.host.forget(&r.id);
                    self.page = Page::Home;
                }
            });
        });
    }

    fn tab_mac_settings(&mut self, ui: &mut egui::Ui, rows: &[Row]) {
        let p = palette(ui);
        Self::section_title(ui, "Settings", "How EdgeLink runs on this Mac.");
        // Whose mouse and keyboard are in charge, for each paired computer.
        for r in rows.iter().filter(|r| r.saved) {
            self.mouse_keyboard_panel(ui, r);
            ui.add_space(6.0);
        }
        theme::panel(ui, |ui| {
            theme::row(ui, "Start at login", "Open EdgeLink in the menu bar when you log in, and reconnect automatically.", |ui| {
                if theme::toggle(ui, &mut self.login_item).changed() {
                    macos::set_login_item(self.login_item);
                }
            });
            ui.separator();
            let mut on = self.host.clipboard_on();
            theme::row(ui, "Share clipboard", "Copy on one computer, paste on the other.", |ui| {
                if theme::toggle(ui, &mut on).changed() {
                    self.host.set_clipboard(on);
                }
            });
            ui.separator();
            let ok = self.host.capture_ok.load(Ordering::SeqCst);
            theme::row(
                ui,
                "Accessibility permission",
                if ok { "Granted. EdgeLink can share your mouse and keyboard." } else { "Needed to share your mouse and keyboard." },
                |ui| {
                    if ok {
                        ui.label(RichText::new("ON").font(medium(14.0)).color(p.green));
                    } else if theme::primary(ui, "Open Settings").clicked() {
                        let _ = std::process::Command::new("open")
                            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
                            .spawn();
                    }
                },
            );
        });
        ui.add_space(6.0);
        theme::panel(ui, |ui| {
            theme::row(ui, "EdgeLink", &format!("Version {}  ·  closing the window keeps it running in the menu bar.", env!("CARGO_PKG_VERSION")), |ui| {
                if theme::secondary(ui, "Quit EdgeLink").clicked() {
                    capture::release();
                    std::process::exit(0);
                }
            });
        });
    }

    // -------------------------------------------------------- add device --

    fn add_device(&mut self, ui: &mut egui::Ui, rows: &[Row]) {
        let p = palette(ui);
        ui.horizontal(|ui| {
            if theme::icon_button(ui, Icon::Back, None, "Back to all computers").clicked() {
                self.page = Page::Home;
            }
            ui.label(RichText::new("Add a device").font(bold(36.0)));
            self.toolbar(ui);
        });
        ui.add_space(10.0);
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            theme::panel(ui, |ui| {
                ui.label(RichText::new("How to pair").font(bold(20.0)));
                ui.add_space(4.0);
                for (n, step) in [
                    "Open EdgeLink on the other computer (on Windows: edgelink.exe).",
                    "Make sure both computers are on the same Wi-Fi.",
                    "It appears on the right. Click Connect.",
                    "Check the code matches on both screens, then click Yes on the other computer.",
                ]
                .iter()
                .enumerate()
                {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 14.0, p.accent_soft);
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, (n + 1).to_string(), medium(14.0), p.accent);
                        ui.add(egui::Label::new(RichText::new(*step).font(regular(15.0))).wrap());
                    });
                }
                ui.add_space(4.0);
                ui.label(RichText::new("After that they reconnect by themselves, with no popups.").font(regular(14.0)).color(p.dim));
            });

            let ui = &mut cols[1];
            theme::panel(ui, |ui| {
                ui.label(RichText::new("On this network").font(bold(20.0)));
                ui.add_space(4.0);
                let new: Vec<&Row> = rows.iter().filter(|r| !r.saved && r.online).collect();
                if new.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(16.0).color(p.dim));
                        ui.label(RichText::new("Looking for computers running EdgeLink…").font(regular(15.0)).color(p.dim));
                    });
                }
                for r in new {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(&r.name).font(medium(16.0)));
                            ui.label(RichText::new(format!("{} · {}", r.os, r.ip)).font(regular(13.5)).color(p.dim));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| match &r.status {
                            Status::Requesting(_) => {
                                ui.label(RichText::new("Waiting…").font(medium(14.0)).color(p.amber));
                            }
                            _ => {
                                if theme::primary(ui, "Connect").clicked() {
                                    self.host.connect(&r.id, true);
                                }
                            }
                        });
                    });
                    if let Status::Requesting(Some(code)) = &r.status {
                        ui.horizontal(|ui| {
                            theme::code_text(ui, code);
                            ui.label(RichText::new(format!("Click Yes on {} if it shows this code", r.name)).font(regular(13.5)).color(p.dim));
                        });
                    }
                    if let Status::Declined = r.status {
                        ui.label(RichText::new("Declined on that computer.").font(regular(13.5)).color(p.red));
                    }
                    ui.separator();
                }
                let paired = rows.iter().filter(|r| r.saved).count();
                if paired > 0 {
                    ui.label(RichText::new(format!("{paired} computer{} already paired.", if paired == 1 { "" } else { "s" })).font(regular(13.5)).color(p.dim));
                }
            });
        });
    }

    // ------------------------------------------------------------ testing --

    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else { return };
        if self.started.elapsed() > Duration::from_secs(6) {
            self.frames += 1;
        }
        if self.frames == 3 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
        let shot = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            if let Err(e) = theme::write_bmp(&path, &img) {
                log(format!("screenshot failed: {e}"));
            }
            std::process::exit(0);
        }
        ctx.request_repaint();
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// A key drawn like a keycap.
fn keycap(ui: &mut egui::Ui, text: &str) {
    let p = palette(ui);
    let g = ui.painter().layout_no_wrap(text.to_string(), medium(14.5), p.text);
    let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 24.0, 32.0), Sense::hover());
    ui.painter().rect(r.translate(vec2(0.0, 2.0)), 7.0_f32, p.border, egui::Stroke::NONE);
    ui.painter().rect(r, 7.0_f32, p.card, egui::Stroke::new(1.0_f32, p.border));
    ui.painter().galley(pos2(r.left() + 12.0, r.center().y - g.size().y / 2.0), g, p.text);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.hide_on_first_frame {
            self.hide_on_first_frame = false;
            macos::hide_windows();
        }
        // Closing the window hides it; EdgeLink keeps running in the menu bar.
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            macos::hide_windows();
        }
        ctx.request_repaint_after(Duration::from_millis(500));
        self.take_screenshot(ctx);
        let rows = self.rows();

        // Files dropped anywhere on the window.
        let dropped = files_ui::dropped(ctx);
        if !dropped.is_empty() {
            match self.drop_target(&rows) {
                Some((id, _)) => self.send_files(&id, dropped),
                None => {
                    log("files dropped, but no single connected computer to send them to");
                    self.page = Page::Computer(MAC_ID.into(), Tab::Files);
                }
            }
        }

        let bg = ctx.style().visuals.panel_fill;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(bg).inner_margin(egui::Margin { left: 48.0, right: 40.0, top: 34.0, bottom: 28.0 }))
            .show(ctx, |ui| match self.page.clone() {
                Page::Home => self.home(ui, &rows),
                Page::Computer(id, tab) => self.computer_page(ui, &id, tab, &rows),
                Page::AddDevice => self.add_device(ui, &rows),
            });
    }
}
