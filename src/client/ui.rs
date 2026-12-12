//! The EdgeLink window and tray icon on the receiving computer (Windows).
//!
//! The window shows whether a Mac is connected, asks to approve new Macs with
//! their pairing code, and holds the few settings. Closing it hides it to the
//! tray; EdgeLink keeps running.

use super::{autostart, Shared};
use crate::common::log;
use crate::files_ui;
use crate::theme::{self, bold, medium, palette, regular, Palette};
use eframe::egui::{self, pos2, vec2, Align, Color32, Layout, Rect, RichText, Sense, Stroke};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

const INSTANCE_PORT: u16 = 47803;

/// Brings the window to the front. Set once the window exists.
static SHOW: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

fn show_window() {
    if let Some(f) = SHOW.get() {
        f();
    }
}

/// True if this is the only running copy. Otherwise asks the running copy to show its window.
pub fn claim_single_instance() -> bool {
    if std::env::var_os("EDGELINK_TEST_INSTANCE").is_some() {
        return true;
    }
    match TcpListener::bind(("127.0.0.1", INSTANCE_PORT)) {
        Ok(l) => {
            std::thread::spawn(move || {
                for s in l.incoming().flatten() {
                    drop(s);
                    show_window();
                }
            });
            true
        }
        Err(_) => {
            let _ = TcpStream::connect_timeout(&(std::net::Ipv4Addr::LOCALHOST, INSTANCE_PORT).into(), Duration::from_secs(2));
            false
        }
    }
}

// ------------------------------------------------------- native window glue --

#[cfg(windows)]
mod native {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, SetForegroundWindow, ShowWindowAsync,
        SW_HIDE, SW_SHOWNORMAL,
    };

    unsafe extern "system" fn find_cb(hwnd: HWND, out: LPARAM) -> BOOL {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != GetCurrentProcessId() {
            return 1;
        }
        let mut title = [0u16; 64];
        let n = GetWindowTextW(hwnd, title.as_mut_ptr(), 64) as usize;
        let mut class = [0u16; 64];
        let c = GetClassNameW(hwnd, class.as_mut_ptr(), 64) as usize;
        let is_dialog = String::from_utf16_lossy(&class[..c]) == "#32770";
        if String::from_utf16_lossy(&title[..n]) == "EdgeLink" && !is_dialog {
            *(out as *mut HWND) = hwnd;
            return 0;
        }
        1
    }

    fn find() -> Option<HWND> {
        let mut hwnd: HWND = std::ptr::null_mut();
        unsafe { EnumWindows(Some(find_cb), &mut hwnd as *mut HWND as LPARAM) };
        (!hwnd.is_null()).then_some(hwnd)
    }

    pub fn show() {
        if let Some(h) = find() {
            unsafe {
                ShowWindowAsync(h, SW_SHOWNORMAL);
                SetForegroundWindow(h);
            }
        }
    }

    pub fn hide() {
        if let Some(h) = find() {
            unsafe { ShowWindowAsync(h, SW_HIDE) };
        }
    }
}

// ------------------------------------------------------------------- tray --

/// The tray icon: the EdgeLink logo (two linked screens on blue).
fn tray_image() -> tray_icon::Icon {
    const S: u32 = 32;
    let mut rgba = vec![0u8; (S * S * 4) as usize];
    let blue = [47u8, 107, 255, 255];
    let white = [255u8, 255, 255, 255];
    let mut put = |x: u32, y: u32, c: [u8; 4]| {
        let i = ((y * S + x) * 4) as usize;
        rgba[i..i + 4].copy_from_slice(&c);
    };
    // rounded square
    for y in 0..S {
        for x in 0..S {
            let (dx, dy) = ((x as f32 - 15.5).abs() - 10.5, (y as f32 - 15.5).abs() - 10.5);
            let d = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
            if d <= 5.0 {
                put(x, y, blue);
            }
        }
    }
    // back screen (outline) and front screen (filled)
    for y in 8..19 {
        for x in 5..19 {
            if x < 7 || x > 16 || y < 10 || y > 16 {
                put(x, y, white);
            }
        }
    }
    for y in 14..25 {
        for x in 13..27 {
            put(x, y, white);
        }
    }
    tray_icon::Icon::from_rgba(rgba, S, S).expect("valid icon")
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
            show_window();
        } else if e.id == quit_id {
            log("quit from the tray");
            std::process::exit(0);
        }
    }));
    TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            show_window();
        }
    }));
    match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("EdgeLink")
        .with_icon(tray_image())
        .build()
    {
        Ok(t) => Some(t),
        Err(e) => {
            log(format!("tray icon unavailable: {e}"));
            None
        }
    }
}

// ----------------------------------------------------------------- window --

struct App {
    shared: Arc<Shared>,
    _tray: Option<TrayIcon>,
    autostart: bool,
    ip: String,
    asking: bool,
    started: Instant,
    /// Testing: save a screenshot of the window to this path, then quit.
    screenshot: Option<String>,
    frames: u32,
}

pub fn run(shared: Arc<Shared>, background: bool) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([480.0, 760.0])
            .with_min_inner_size([440.0, 560.0])
            .with_title("EdgeLink")
            .with_icon(Arc::new(window_icon()))
            .with_visible(!background),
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
            let ctx = cc.egui_ctx.clone();
            let ctx2 = cc.egui_ctx.clone();
            let _ = SHOW.set(Box::new(move || {
                #[cfg(windows)]
                native::show();
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.request_repaint();
            }));
            shared.set_ui(show_window, move || ctx2.request_repaint());
            test_fixtures(&shared);
            Ok(Box::new(App {
                shared,
                _tray: build_tray(),
                autostart: autostart::enabled(),
                ip: local_ip(),
                asking: false,
                started: Instant::now(),
                screenshot: std::env::var("EDGELINK_SCREENSHOT").ok(),
                frames: 0,
            }))
        }),
    )
}

fn window_icon() -> egui::IconData {
    // Same logo as the tray icon (tray_icon::Icon doesn't expose its pixels).
    let s = 32usize;
    let mut rgba = vec![0u8; s * s * 4];
    for y in 0..s {
        for x in 0..s {
            let (dx, dy) = ((x as f32 - 15.5).abs() - 10.5, (y as f32 - 15.5).abs() - 10.5);
            let d = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
            let i = (y * s + x) * 4;
            if d <= 5.0 {
                let back = (5..19).contains(&x) && (8..19).contains(&y) && (x < 7 || x > 16 || y < 10 || y > 16);
                let front = (13..27).contains(&x) && (14..25).contains(&y);
                let c = if back || front { [255, 255, 255, 255] } else { [47, 107, 255, 255] };
                rgba[i..i + 4].copy_from_slice(&c);
            }
        }
    }
    egui::IconData { rgba, width: 32, height: 32 }
}

/// This computer's address on the local network (nothing is sent).
fn local_ip() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("192.0.2.1:9").map(|_| s))
        .and_then(|s| s.local_addr())
        .map(|a| a.ip().to_string())
        .unwrap_or_default()
}

/// Testing only: EDGELINK_TEST_PAIR / EDGELINK_TEST_CONNECTED fake a pairing request or a connection.
fn test_fixtures(shared: &Arc<Shared>) {
    if std::env::var_os("EDGELINK_TEST_PAIR").is_some() {
        let s = shared.clone();
        std::thread::spawn(move || {
            let ok = s.ask("My MacBook Air", "192.168.1.20", "482913");
            log(format!("test pairing answered: {ok}"));
        });
    }
    if let Ok(name) = std::env::var("EDGELINK_TEST_CONNECTED") {
        let id = shared.trusted().into_iter().find(|t| t.1 == name).map(|t| t.0).unwrap_or_default();
        *shared.conn.lock().unwrap() = Some(super::ConnInfo {
            host_id: id,
            host_name: name.clone(),
            ip: "192.168.1.20".into(),
            since: Instant::now() - Duration::from_secs(3 * 3600),
            clipboard: true,
            files: true,
            control: true,
            in_charge: std::env::var_os("EDGELINK_TEST_IN_CHARGE").is_some(),
        });
        *shared.last_clip.lock().unwrap() =
            Some(("an image (1280 × 720)".into(), "from", Instant::now() - Duration::from_secs(120)));
    }
}

fn ago(t: Instant) -> String {
    let s = t.elapsed().as_secs();
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86399 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

enum Mode {
    Connected,
    Waiting,
    Unpaired,
}

impl App {
    fn header(&self, ui: &mut egui::Ui, mode: &Mode) {
        let p = palette(ui);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
            draw_logo(ui.painter(), r);
            ui.label(RichText::new("EdgeLink").font(bold(21.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (text, color) = match mode {
                    Mode::Connected => ("Connected", p.green),
                    Mode::Waiting => ("Not connected", p.amber),
                    Mode::Unpaired => ("Not paired", p.dim),
                };
                status_pill(ui, text, color, &p);
            });
        });
    }

    fn hero(&self, ui: &mut egui::Ui, mode: &Mode) {
        let p = palette(ui);
        let dark = ui.visuals().dark_mode;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 180.0), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, 16.0_f32, p.canvas);
        let mac_wall = if matches!(mode, Mode::Connected) { theme::MAC_WALL } else { theme::OFF_WALL };
        let mac = Rect::from_center_size(pos2(rect.left() + rect.width() * 0.27, rect.center().y + 6.0), vec2(150.0, 120.0));
        let pc = Rect::from_center_size(pos2(rect.left() + rect.width() * 0.73, rect.center().y), vec2(150.0, 130.0));
        theme::draw_laptop(painter, mac, mac_wall, &p, dark);
        theme::draw_monitor(painter, pc, theme::PC_WALL, &p, dark);
        // The link between them.
        let a = pos2(mac.right() - 2.0, rect.center().y - 4.0);
        let b = pos2(pc.left() + 4.0, rect.center().y - 4.0);
        let color = match mode {
            Mode::Connected => p.green,
            Mode::Waiting => p.amber,
            Mode::Unpaired => p.border,
        };
        let n = 7;
        for i in 0..n {
            let t = i as f32 / (n - 1) as f32;
            painter.circle_filled(a.lerp(b, t), 2.2, color.gamma_multiply(0.55));
        }
        if matches!(mode, Mode::Connected) {
            let t = (self.started.elapsed().as_secs_f32() * 0.6).fract();
            let e = t * t * (3.0 - 2.0 * t);
            painter.circle_filled(a.lerp(b, e), 5.0, color.gamma_multiply(0.35));
            painter.circle_filled(a.lerp(b, e), 3.2, color);
        }
    }

    fn pairing(&self, ui: &mut egui::Ui) -> Option<bool> {
        let pending = self.shared.pending.lock().unwrap();
        let req = pending.as_ref()?;
        let (host, ip, code) = (req.host_name.clone(), req.ip.clone(), req.code.clone());
        drop(pending);
        let p = palette(ui);
        let mut answer = None;
        egui::Frame::none()
            .fill(p.card)
            .stroke(Stroke::new(2.0_f32, p.accent))
            .rounding(14.0)
            .inner_margin(egui::Margin::symmetric(22.0, 20.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("New connection").font(medium(13.0)).color(p.accent));
                ui.add(egui::Label::new(RichText::new(format!("{host} wants to share its mouse and keyboard with this PC")).font(bold(19.0))).wrap());
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("Check that {host} ({ip}) shows the same code, then click Allow. It will reconnect by itself after this."))
                            .font(regular(14.0))
                            .color(p.dim),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                ui.vertical_centered(|ui| theme::code_text(ui, &code));
                ui.add_space(6.0);
                ui.columns(2, |cols| {
                    cols[0].scope(|ui| {
                        ui.spacing_mut().button_padding.x = 0.0;
                        let w = ui.available_width();
                        if ui.add_sized([w, 42.0], egui::Button::new(RichText::new("DON'T ALLOW").font(medium(14.0)))
                            .fill(p.card).stroke(Stroke::new(1.0_f32, p.border)).rounding(6.0)).clicked()
                        {
                            answer = Some(false);
                        }
                    });
                    cols[1].scope(|ui| {
                        let w = ui.available_width();
                        if ui.add_sized([w, 42.0], egui::Button::new(RichText::new("ALLOW").font(medium(14.0)).color(Color32::WHITE))
                            .fill(p.accent).stroke(Stroke::NONE).rounding(6.0)).clicked()
                        {
                            answer = Some(true);
                        }
                    });
                });
            });
        answer
    }

    fn settings(&mut self, ui: &mut egui::Ui, conn: &Option<super::ConnInfo>) {
        let p = palette(ui);
        theme::panel(ui, |ui| {
            ui.label(RichText::new("Settings").font(bold(17.0)));
            ui.add_space(2.0);
            if autostart::packaged() {
                // Store copy: Windows owns the switch (Settings › Apps › Startup).
                theme::row(ui, "Start with Windows", "Runs quietly in the tray after you sign in. Switch it on or off in Windows Settings › Apps › Startup.", |ui| {
                    if theme::secondary(ui, "Open").clicked() {
                        autostart::open_settings();
                    }
                });
            } else {
                theme::row(ui, "Start with Windows", "Runs quietly in the tray after you sign in.", |ui| {
                    if theme::toggle(ui, &mut self.autostart).changed() && !autostart::set(self.autostart) {
                        self.autostart = autostart::enabled();
                    }
                });
            }
            ui.separator();
            let (title, desc, enabled, mut on) = match conn {
                Some(c) if c.control => (
                    "Use this PC's mouse and keyboard",
                    format!("Move the pointer off this screen onto {}. Ctrl works as ⌘ Command, the Windows key as Control.", c.host_name),
                    true,
                    c.in_charge,
                ),
                Some(c) => ("Use this PC's mouse and keyboard", format!("Update EdgeLink on {} to use this.", c.host_name), false, false),
                None => ("Use this PC's mouse and keyboard", "Control your Mac from this PC. Available when your Mac is connected.".to_string(), false, false),
            };
            theme::row(ui, title, &desc, |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    if theme::toggle(ui, &mut on).changed() {
                        self.shared.set_in_charge(on);
                    }
                });
            });
            ui.separator();
            let (clip_desc, on) = match conn {
                Some(c) if c.clipboard => ("Copy on one computer, paste on the other. Switched on from your Mac.".to_string(), true),
                Some(_) => ("Switched off on your Mac (Clipboard tab).".to_string(), false),
                None => ("Turns on when your Mac connects, if it's switched on there.".to_string(), false),
            };
            theme::row(ui, "Shared clipboard", &clip_desc, |ui| {
                let (t, c) = if on { ("ON", p.green) } else { ("OFF", p.dim) };
                ui.label(RichText::new(t).font(medium(14.0)).color(c));
            });
            if let Some((what, dir, at)) = self.shared.last_clip.lock().unwrap().clone() {
                let host = conn.as_ref().map(|c| c.host_name.clone()).unwrap_or_else(|| "your Mac".into());
                ui.label(RichText::new(format!("Last shared: {what} {dir} {host} · {}", ago(at))).font(regular(13.0)).color(p.dim));
            }
        });
    }

    fn files(&mut self, ui: &mut egui::Ui, conn: &Option<super::ConnInfo>) {
        let hover = files_ui::hovering(ui.ctx());
        let (target, why) = match conn {
            Some(c) if c.files => (Some(c.host_name.clone()), String::new()),
            Some(c) => (None, format!("Update EdgeLink on {} to send files.", c.host_name)),
            None => (None, "Connect to your Mac to send it files.".to_string()),
        };
        if files_ui::drop_zone(ui, target.as_deref(), &why, hover, 120.0) {
            let picked = files_ui::pick_files(&format!("Send to {}", target.clone().unwrap_or_default()));
            if !picked.is_empty() {
                self.shared.send_files(picked);
            }
        }
        if !self.shared.transfers.snapshot().is_empty() {
            ui.add_space(6.0);
            if let Some(a) = files_ui::transfer_list(ui, &self.shared.transfers) {
                files_ui::apply(&self.shared.transfers, a);
            }
        }
    }

    fn paired(&self, ui: &mut egui::Ui, conn: &Option<super::ConnInfo>) {
        let p = palette(ui);
        let trusted = self.shared.trusted();
        theme::panel(ui, |ui| {
            ui.label(RichText::new("Paired computers").font(bold(17.0)));
            if trusted.is_empty() {
                ui.label(RichText::new("None yet. When your Mac connects, you'll approve it here.").font(regular(14.0)).color(p.dim));
            }
            for (id, name) in trusted {
                let live_ip = conn.as_ref().filter(|c| c.host_id == id).map(|c| c.ip.clone());
                let live = live_ip.is_some();
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, if live { p.green } else { p.border });
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(RichText::new(&name).font(medium(15.5)));
                        ui.label(RichText::new(live_ip.map(|ip| format!("Connected · {ip}")).unwrap_or_else(|| "Not connected".into())).font(regular(13.0)).color(p.dim));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::quiet(ui, "Forget", p.red)
                            .on_hover_text("Unpair. It will need to be approved again to connect.")
                            .clicked()
                        {
                            self.shared.forget(&id);
                        }
                    });
                });
            }
        });
    }

    fn footer(&self, ui: &mut egui::Ui) {
        let p = palette(ui);
        ui.horizontal(|ui| {
            let ip = if self.ip.is_empty() { String::new() } else { format!(" · {}", self.ip) };
            ui.label(
                RichText::new(format!("EdgeLink {} · {}{ip}", env!("CARGO_PKG_VERSION"), self.shared.name()))
                    .font(regular(12.5))
                    .color(p.dim),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::quiet(ui, "Quit EdgeLink", p.dim).clicked() {
                    log("quit from the window");
                    std::process::exit(0);
                }
            });
        });
    }

    fn take_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot.clone() else { return };
        if self.started.elapsed() > Duration::from_millis(800) {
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

fn draw_logo(painter: &egui::Painter, r: Rect) {
    let blue = Color32::from_rgb(47, 107, 255);
    painter.rect_filled(r, 8.0_f32, blue);
    let u = r.width() / 32.0;
    let back = Rect::from_min_max(r.min + vec2(5.5 * u, 8.5 * u), r.min + vec2(18.5 * u, 18.5 * u));
    painter.rect_stroke(back, 2.0_f32, Stroke::new(2.2 * u, Color32::WHITE));
    let front = Rect::from_min_max(r.min + vec2(13.0 * u, 14.0 * u), r.min + vec2(27.0 * u, 25.0 * u));
    painter.rect_filled(front, 2.0_f32, Color32::WHITE);
}

fn status_pill(ui: &mut egui::Ui, text: &str, color: Color32, p: &Palette) {
    let g = ui.painter().layout_no_wrap(text.to_string(), medium(13.5), color);
    let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 36.0, 30.0), Sense::hover());
    ui.painter().rect(r, 15.0_f32, p.card, Stroke::new(1.0_f32, p.border));
    ui.painter().circle_filled(pos2(r.left() + 15.0, r.center().y), 4.5, color);
    ui.painter().galley(pos2(r.left() + 26.0, r.center().y - g.size().y / 2.0), g, color);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Closing the window hides it; EdgeLink keeps running in the tray.
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            #[cfg(windows)]
            native::hide();
            #[cfg(not(windows))]
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        // Keep a pairing request on top until it's answered.
        let asking = self.shared.pending.lock().unwrap().is_some();
        if asking != self.asking {
            self.asking = asking;
            let level = if asking { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal };
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
            if asking {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
        self.take_screenshot(ctx);

        let conn = self.shared.conn.lock().unwrap().clone();
        let dropped = files_ui::dropped(ctx);
        if !dropped.is_empty() && !self.shared.send_files(dropped) {
            log("files dropped, but no Mac is connected that can take them");
        }
        let paired = !self.shared.trusted().is_empty();
        let mode = match (&conn, paired) {
            (Some(_), _) => Mode::Connected,
            (None, true) => Mode::Waiting,
            (None, false) => Mode::Unpaired,
        };
        ctx.request_repaint_after(if matches!(mode, Mode::Connected) { Duration::from_millis(40) } else { Duration::from_secs(1) });

        let bg = ctx.style().visuals.panel_fill;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(bg).inner_margin(egui::Margin::symmetric(26.0, 22.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let p = palette(ui);
                    self.header(ui, &mode);
                    ui.add_space(8.0);
                    self.hero(ui, &mode);
                    ui.add_space(6.0);
                    let (title, desc) = match (&mode, &conn) {
                        (Mode::Connected, Some(c)) if c.in_charge => (
                            format!("Connected to {}", c.host_name),
                            if self.shared.pointer_on_mac() {
                                format!("Your pointer is on {} now. Move it back across the edge to return.", c.host_name)
                            } else {
                                format!("Move this PC's pointer off the edge of its screen to use {}. Connected {}.", c.host_name, ago(c.since))
                            },
                        ),
                        (Mode::Connected, Some(c)) => (
                            format!("Connected to {}", c.host_name),
                            format!("Move the pointer off the edge of your Mac's screen to use this PC. Connected {}.", ago(c.since)),
                        ),
                        (Mode::Waiting, _) => (
                            "Waiting for your Mac".to_string(),
                            "Open EdgeLink on your Mac. Both computers need to be on the same Wi‑Fi or network.".to_string(),
                        ),
                        _ => (
                            "Ready to pair".to_string(),
                            format!("On your Mac, open EdgeLink, click + Add device and choose {}. Then approve it here.", self.shared.name()),
                        ),
                    };
                    ui.add(egui::Label::new(RichText::new(title).font(bold(24.0))).wrap());
                    ui.add(egui::Label::new(RichText::new(desc).font(regular(14.5)).color(p.dim)).wrap());
                    ui.add_space(8.0);
                    if let Some(allow) = self.pairing(ui) {
                        if let Some(req) = self.shared.pending.lock().unwrap().as_ref() {
                            req.answer(allow);
                        }
                    }
                    ui.add_space(4.0);
                    if !matches!(mode, Mode::Unpaired) {
                        self.files(ui, &conn);
                        ui.add_space(6.0);
                    }
                    self.settings(ui, &conn);
                    ui.add_space(6.0);
                    self.paired(ui, &conn);
                    ui.add_space(10.0);
                    self.footer(ui);
                });
            });
    }
}
