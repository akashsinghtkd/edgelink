//! The drag-to-arrange canvas: Mac displays are fixed, devices can be dragged
//! anywhere along their edges, like System Settings > Displays.

use super::layout::{self, LRect};
use crate::theme::{palette, Palette};
use super::{capture, Host, Status};
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use std::collections::HashMap;

/// View transform from arrangement units to screen pixels.
#[derive(Clone, Copy)]
struct View {
    center: (f64, f64),
    scale: f32,
    canvas: Rect,
}

impl View {
    fn fit(rects: &[LRect], canvas: Rect) -> View {
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for r in rects {
            x0 = x0.min(r.x);
            y0 = y0.min(r.y);
            x1 = x1.max(r.right());
            y1 = y1.max(r.bottom());
        }
        // Leave room to drag a device to any side.
        let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
        let pad = w.max(h) * 0.10;
        let scale = ((canvas.width() as f64) / (w + 2.0 * pad)).min((canvas.height() as f64) / (h + 2.0 * pad)) as f32;
        View { center: ((x0 + x1) / 2.0, (y0 + y1) / 2.0), scale, canvas }
    }

    fn to_screen(&self, x: f64, y: f64) -> Pos2 {
        self.canvas.center() + Vec2::new(((x - self.center.0) as f32) * self.scale, ((y - self.center.1) as f32) * self.scale)
    }

    fn rect(&self, r: &LRect) -> Rect {
        Rect::from_min_max(self.to_screen(r.x, r.y), self.to_screen(r.right(), r.bottom()))
    }
}

#[derive(Default)]
pub struct ArrangeState {
    /// Device being dragged, its current (unsnapped) rectangle, and the frozen view.
    drag: Option<(String, LRect, View)>,
}

/// Draw one screen: rounded bezel, solid inner screen, name and size.
fn draw_screen(painter: &Painter, r: Rect, bezel: Color32, screen: Color32, title: &str, sub: &str, badge: Option<&str>, lift: bool) {
    if lift {
        for (i, a) in [(3.0_f32, 10u8), (6.0, 8), (10.0, 6)] {
            painter.rect_filled(r.translate(Vec2::new(0.0, i * 0.6)).expand(i), 10.0 + i, Color32::from_black_alpha(a));
        }
    }
    painter.rect_filled(r, 10.0_f32, bezel);
    let inset = (r.width().min(r.height()) * 0.045).clamp(3.0, 7.0);
    let inner = r.shrink(inset);
    painter.rect_filled(inner, 6.0_f32, screen);
    let big = (inner.height() * 0.16).clamp(11.0, 17.0);
    painter.text(inner.center() - Vec2::new(0.0, big * 0.55), Align2::CENTER_CENTER, title, FontId::proportional(big), Color32::WHITE);
    painter.text(inner.center() + Vec2::new(0.0, big * 0.75), Align2::CENTER_CENTER, sub, FontId::proportional((big * 0.72).max(10.0)), Color32::from_white_alpha(190));
    if let Some(b) = badge.filter(|_| inner.height() > 90.0) {
        let font = FontId::proportional(10.5);
        let g = painter.layout_no_wrap(b.to_string(), font, Color32::WHITE);
        let pill = Rect::from_min_size(inner.left_top() + Vec2::new(7.0, 7.0), g.size() + Vec2::new(14.0, 6.0));
        painter.rect_filled(pill, 9.0_f32, Color32::from_black_alpha(70));
        painter.galley(pill.min + Vec2::new(7.0, 3.0), g, Color32::WHITE);
    }
}

fn dashed_outline(painter: &Painter, r: Rect, color: Color32) {
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    painter.extend(Shape::dashed_line(&pts, Stroke::new(2.0_f32, color), 7.0, 5.0));
}

pub fn show(ui: &mut egui::Ui, host: &Host, st: &mut ArrangeState, names: &HashMap<String, (String, Status, bool)>, height: f32) {
    let p: Palette = palette(ui);
    let macs = capture::mac_displays();
    let arrangement = host.arrangement();

    let (resp, painter) = ui.allocate_painter(Vec2::new(ui.available_width(), height), Sense::hover());
    let canvas = resp.rect;
    painter.rect_filled(canvas, 12.0_f32, p.canvas);

    if arrangement.is_empty() && macs.is_empty() {
        return;
    }

    let all: Vec<LRect> = macs.iter().copied().chain(arrangement.iter().map(|(_, r)| *r)).collect();
    let view = match &st.drag {
        Some((_, _, v)) => *v,
        None => View::fit(&all, canvas.shrink(16.0)),
    };

    // Connection lines first, so screens sit on top of their edges.
    if st.drag.is_none() {
        for (id, r) in &arrangement {
            let connected = names.get(id).map(|n| n.1 == Status::Connected).unwrap_or(false);
            for m in &macs {
                if let Some(((x0, y0), (x1, y1))) = layout::shared_edge(m, r) {
                    let color = if connected { p.green } else { p.dim.gamma_multiply(0.6) };
                    painter.line_segment([view.to_screen(x0, y0), view.to_screen(x1, y1)], Stroke::new(10.0_f32, color.gamma_multiply(0.25)));
                }
            }
        }
    }

    // Mac displays (fixed; arranged by macOS).
    for (i, m) in macs.iter().enumerate() {
        let title = if i == 0 { "This Mac".to_string() } else { format!("Display {}", i + 1) };
        draw_screen(&painter, view.rect(m), p.mac_bezel, p.mac_screen, &title, &format!("{:.0} × {:.0}", m.w, m.h), None, false);
    }

    // Devices (draggable); the one being dragged is drawn last, on top.
    let mut order: Vec<&(String, LRect)> = arrangement.iter().collect();
    order.sort_by_key(|(id, _)| matches!(&st.drag, Some((did, _, _)) if did == id));
    let mut finished: Option<(String, LRect)> = None;
    for (id, placed) in order {
        let others: Vec<LRect> = arrangement.iter().filter(|(o, _)| o != id).map(|(_, r)| *r).collect();
        let current = match &st.drag {
            Some((did, r, _)) if did == id => *r,
            _ => *placed,
        };
        let screen = view.rect(&current);
        let response = ui
            .interact(screen, ui.id().with(("arrange", id)), Sense::drag())
            .on_hover_cursor(if st.drag.is_some() { CursorIcon::Grabbing } else { CursorIcon::Grab });

        if response.drag_started() {
            st.drag = Some((id.clone(), *placed, view));
        }
        if response.dragged() {
            if let Some((did, r, v)) = &mut st.drag {
                if did == id {
                    let d = response.drag_delta() / v.scale;
                    r.x += d.x as f64;
                    r.y += d.y as f64;
                }
            }
        }

        let (name, status, online) = names.get(id).cloned().unwrap_or((id.clone(), Status::Idle, false));
        let connected = status == Status::Connected;
        let dragging = matches!(&st.drag, Some((did, _, _)) if did == id);

        if dragging {
            dashed_outline(&painter, view.rect(&layout::snap(current, &macs, &others)), p.accent);
        }
        let (bezel, fill) = if connected || dragging { (p.dev_bezel, p.dev_screen) } else { (p.mac_bezel.gamma_multiply(0.9), p.dev_off) };
        let state = if connected { "" } else if online { " · Not connected" } else { " · Offline" };
        let sub = format!("{:.0} × {:.0}{state}", current.w, current.h);
        let badge: Option<&str> = None;
        draw_screen(&painter, screen, bezel, fill, &name, &sub, badge, dragging);

        if response.drag_stopped() {
            finished = Some((id.clone(), layout::snap(current, &macs, &others)));
        }
    }

    // Bright connection line on top of the screens' edges.
    if st.drag.is_none() {
        for (id, r) in &arrangement {
            let connected = names.get(id).map(|n| n.1 == Status::Connected).unwrap_or(false);
            for m in &macs {
                if let Some(((x0, y0), (x1, y1))) = layout::shared_edge(m, r) {
                    let color = if connected { p.green } else { p.dim };
                    painter.line_segment([view.to_screen(x0, y0), view.to_screen(x1, y1)], Stroke::new(4.0_f32, color));
                }
            }
        }
    }

    if arrangement.is_empty() {
        painter.text(
            canvas.center_bottom() - Vec2::new(0.0, 18.0),
            Align2::CENTER_CENTER,
            "Connect a device to place its screen here",
            FontId::proportional(13.0),
            p.dim,
        );
    }

    if let Some((id, r)) = finished {
        host.set_position(&id, r.x, r.y);
        st.drag = None;
    }
}
