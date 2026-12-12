//! The "Send files" panel, shared by the Mac and Windows windows.

use crate::files::{human_size, Dir, State, Transfer, Transfers};
use crate::theme::{self, medium, palette, regular, Icon};
use eframe::egui::{self, pos2, vec2, Align2, RichText, Sense, Stroke};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Files dropped on the window this frame (empty if none).
pub fn dropped(ctx: &egui::Context) -> Vec<PathBuf> {
    ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect())
}

/// Files are being dragged over the window.
pub fn hovering(ctx: &egui::Context) -> bool {
    ctx.input(|i| !i.raw.hovered_files.is_empty())
}

/// The native "choose files" dialog.
pub fn pick_files(title: &str) -> Vec<PathBuf> {
    rfd::FileDialog::new().set_title(title).pick_files().unwrap_or_default()
}

/// Big dashed area: "Drop files here to send to <name>". Returns true when clicked.
/// `target` None means there is nothing to send to (shown greyed out with `why`).
pub fn drop_zone(ui: &mut egui::Ui, target: Option<&str>, why: &str, hover: bool, height: f32) -> bool {
    let p = palette(ui);
    let enabled = target.is_some();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), if enabled { Sense::click() } else { Sense::hover() });
    let active = enabled && (hover || resp.hovered());
    let fill = if active { p.accent_soft } else { p.card };
    let line = if active { p.accent } else { p.border };
    ui.painter().rect_filled(rect, 14.0_f32, fill);
    // Dashed border.
    let r = rect.shrink(1.0);
    let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    for w in corners.windows(2) {
        let shapes = egui::Shape::dashed_line(&[w[0], w[1]], Stroke::new(1.6_f32, line), 7.0, 5.0);
        ui.painter().extend(shapes);
    }
    let color = if !enabled { p.dim } else if active { p.accent } else { p.text };
    let c = rect.center();
    theme::draw_icon(ui.painter(), Icon::Files, pos2(c.x, c.y - 24.0), 30.0, color);
    let (title, sub) = match target {
        Some(name) if hover => (format!("Release to send to {name}"), String::new()),
        Some(name) => (format!("Drop files here to send to {name}"), "or click to choose files".to_string()),
        None => ("Send files".to_string(), why.to_string()),
    };
    ui.painter().text(pos2(c.x, c.y + 14.0), Align2::CENTER_CENTER, title, medium(16.0), color);
    if !sub.is_empty() {
        ui.painter().text(pos2(c.x, c.y + 36.0), Align2::CENTER_CENTER, sub, regular(13.5), p.dim);
    }
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    enabled && resp.clicked()
}

pub enum Action {
    Cancel(u64),
    Reveal(PathBuf),
    Clear,
}

fn eta(t: &Transfer) -> String {
    let secs = t.started.elapsed().as_secs_f64();
    if t.done == 0 || secs < 1.0 {
        return String::new();
    }
    let rate = t.done as f64 / secs;
    let left = (t.total.saturating_sub(t.done)) as f64 / rate.max(1.0);
    let left = if left < 60.0 { format!("{:.0} s left", left.max(1.0)) } else { format!("{:.0} min left", left / 60.0) };
    format!("{}/s · {left}", human_size(rate as u64))
}

fn ago(t: Instant) -> String {
    match t.elapsed().as_secs() {
        0..=9 => "just now".into(),
        s @ 10..=59 => format!("{s} s ago"),
        s @ 60..=3599 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}

/// Recent transfers with progress. Returns what the user clicked.
pub fn transfer_list(ui: &mut egui::Ui, transfers: &Transfers) -> Option<Action> {
    let p = palette(ui);
    let list = transfers.snapshot();
    let mut action = None;
    if list.iter().any(|t| t.state == State::Active) {
        ui.ctx().request_repaint_after(Duration::from_millis(150));
    }
    theme::panel(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Recent").font(medium(16.0)));
            if list.iter().any(|t| t.state != State::Active) {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::quiet(ui, "Clear", p.dim).clicked() {
                        action = Some(Action::Clear);
                    }
                });
            }
        });
        if list.is_empty() {
            ui.label(RichText::new("Nothing sent or received yet.").font(regular(14.5)).color(p.dim));
            return;
        }
        for t in list.iter().take(8) {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let arrow = if t.dir == Dir::Out { "↑" } else { "↓" };
                let (badge, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                let tint = match t.state {
                    State::Failed(_) => p.red_soft,
                    State::Done => p.green_soft,
                    _ => p.accent_soft,
                };
                let tc = match t.state {
                    State::Failed(_) => p.red,
                    State::Done => p.green,
                    _ => p.accent,
                };
                ui.painter().rect_filled(badge, 8.0_f32, tint);
                ui.painter().text(badge.center(), Align2::CENTER_CENTER, arrow, medium(16.0), tc);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let w = ui.available_width() - 130.0;
                    ui.set_max_width(w.max(120.0));
                    ui.add(egui::Label::new(RichText::new(&t.label).font(medium(14.5))).truncate());
                    let dir = if t.dir == Dir::Out { format!("To {}", t.peer) } else { format!("From {}", t.peer) };
                    let line = match &t.state {
                        State::Active if t.total == 0 && t.done == 0 => format!("{dir} · preparing…"),
                        State::Active => {
                            let e = eta(t);
                            format!("{dir} · {} of {}{}", human_size(t.done), human_size(t.total), if e.is_empty() { String::new() } else { format!(" · {e}") })
                        }
                        State::Done => format!("{dir} · {} · {}", human_size(t.total), ago(t.finished.unwrap_or(t.started))),
                        State::Cancelled => format!("{dir} · cancelled"),
                        State::Failed(e) => format!("{dir} · {e}"),
                    };
                    let col = if matches!(t.state, State::Failed(_)) { p.red } else { p.dim };
                    ui.add(egui::Label::new(RichText::new(line).font(regular(13.0)).color(col)).truncate());
                    if t.state == State::Active {
                        let (bar, _) = ui.allocate_exact_size(vec2(w.max(120.0), 6.0), Sense::hover());
                        ui.painter().rect_filled(bar, 3.0_f32, p.border);
                        let mut fillr = bar;
                        fillr.set_width((bar.width() * t.fraction()).max(6.0));
                        ui.painter().rect_filled(fillr, 3.0_f32, p.accent);
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match &t.state {
                    State::Active if t.dir == Dir::Out => {
                        if theme::quiet(ui, "Cancel", p.dim).clicked() {
                            action = Some(Action::Cancel(t.batch));
                        }
                    }
                    State::Done if t.dir == Dir::In => {
                        if let Some(path) = &t.saved {
                            let label = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" };
                            if theme::quiet(ui, label, p.accent).clicked() {
                                action = Some(Action::Reveal(path.clone()));
                            }
                        }
                    }
                    _ => {}
                });
            });
        }
    });
    action
}

/// Apply a list action that needs no connection.
pub fn apply(transfers: &Transfers, a: Action) {
    match a {
        Action::Cancel(b) => transfers.cancel(b),
        Action::Reveal(p) => crate::files::reveal(&p),
        Action::Clear => transfers.clear_finished(),
    }
}
