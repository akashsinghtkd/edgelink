//! The other direction: a connected PC's mouse and keyboard drive this Mac.
//!
//! The PC tells us when its pointer leaves its screen (`Cross`), then sends
//! relative moves, buttons, wheel and keys. We play them on the Mac with
//! CGEventPost, and when the pointer is pushed back across the shared edge we
//! hand it back (`ReturnTo`).

use super::capture::mac_displays;
use super::layout::LRect;
use crate::common::log;
use crate::keymap::*;
use crate::protocol::{Edge, Msg};
use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct CGPoint {
    x: f64,
    y: f64,
}

type CGEventRef = *mut c_void;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventCreate(source: *const c_void) -> CGEventRef;
    fn CGEventGetLocation(e: CGEventRef) -> CGPoint;
    fn CGEventCreateMouseEvent(source: *const c_void, t: u32, p: CGPoint, button: u32) -> CGEventRef;
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> CGEventRef;
    fn CGEventCreateScrollWheelEvent2(source: *const c_void, units: u32, count: u32, w1: i32, w2: i32, w3: i32) -> CGEventRef;
    fn CGEventSetIntegerValueField(e: CGEventRef, field: u32, value: i64);
    fn CGEventSetFlags(e: CGEventRef, flags: u64);
    fn CGEventSetType(e: CGEventRef, t: u32);
    fn CGEventPost(tap: u32, e: CGEventRef);
    fn CFRelease(p: *const c_void);
}

const MOVED: u32 = 5;
const LEFT_DOWN: u32 = 1;
const LEFT_UP: u32 = 2;
const RIGHT_DOWN: u32 = 3;
const RIGHT_UP: u32 = 4;
const LEFT_DRAGGED: u32 = 6;
const RIGHT_DRAGGED: u32 = 7;
const OTHER_DOWN: u32 = 25;
const OTHER_UP: u32 = 26;
const OTHER_DRAGGED: u32 = 27;
const FLAGS_CHANGED: u32 = 12;
const F_CLICK_STATE: u32 = 1;
const F_BUTTON_NUMBER: u32 = 3;
const F_DELTA_X: u32 = 4;
const F_DELTA_Y: u32 = 5;
const HID_TAP: u32 = 0;
const UNIT_LINE: u32 = 1;

const FLAG_SHIFT: u64 = 0x20000;
const FLAG_CTRL: u64 = 0x40000;
const FLAG_ALT: u64 = 0x80000;
const FLAG_CMD: u64 = 0x100000;

/// The PC whose pointer is on the Mac right now.
struct Active {
    id: String,
    /// The PC's screen in the arrangement (Mac points) and its size in pixels.
    rect: LRect,
    px: (f64, f64),
    /// Sub-point movement not yet applied.
    frac: (f64, f64),
    buttons: u8,
    keys: HashSet<u16>,
    scroll_frac: (f64, f64),
    last_click: Option<(Instant, u8, CGPoint, i64)>,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

/// Testing: log instead of moving the real pointer.
fn dry() -> bool {
    std::env::var_os("EDGELINK_DRY_INJECT").is_some()
}

fn post(e: CGEventRef, what: &str) {
    if e.is_null() {
        return;
    }
    unsafe {
        if dry() {
            log(format!("[dry] {what}"));
        } else {
            CGEventPost(HID_TAP, e);
        }
        CFRelease(e);
    }
}

fn cursor() -> CGPoint {
    unsafe {
        let e = CGEventCreate(std::ptr::null());
        if e.is_null() {
            return CGPoint { x: 0.0, y: 0.0 };
        }
        let p = CGEventGetLocation(e);
        CFRelease(e);
        p
    }
}

fn on_mac(x: f64, y: f64) -> bool {
    mac_displays().iter().any(|d| d.contains(x, y))
}

fn nearest_mac_point(x: f64, y: f64) -> CGPoint {
    mac_displays()
        .iter()
        .map(|d| CGPoint { x: x.clamp(d.x, d.right() - 1.0), y: y.clamp(d.y, d.bottom() - 1.0) })
        .min_by(|a, b| {
            let da = (a.x - x).powi(2) + (a.y - y).powi(2);
            let db = (b.x - x).powi(2) + (b.y - y).powi(2);
            da.total_cmp(&db)
        })
        .unwrap_or(CGPoint { x, y })
}

fn flags(keys: &HashSet<u16>) -> u64 {
    let mut f = 0;
    for k in keys {
        f |= match hid_to_mac(*k) {
            Some(55) | Some(54) => FLAG_CMD,
            Some(56) | Some(60) => FLAG_SHIFT,
            Some(59) | Some(62) => FLAG_CTRL,
            Some(58) | Some(61) => FLAG_ALT,
            _ => 0,
        };
    }
    f
}

/// Where the PC's screen touches the Mac's, in the PC's pixels.
pub fn edges(rect: &LRect, px: (f64, f64)) -> Vec<Edge> {
    let (sx, sy) = (px.0 / rect.w, px.1 / rect.h);
    let mut out = Vec::new();
    for d in mac_displays() {
        if let Some(((x0, y0), (x1, y1))) = super::layout::shared_edge(rect, &d) {
            let e = if (x0 - x1).abs() < 0.5 {
                let side = if (x0 - rect.x).abs() < 1.0 { 0 } else { 1 };
                Edge { side, from: ((y0 - rect.y) * sy).round() as i32, to: ((y1 - rect.y) * sy).round() as i32 }
            } else {
                let side = if (y0 - rect.y).abs() < 1.0 { 2 } else { 3 };
                Edge { side, from: ((x0 - rect.x) * sx).round() as i32, to: ((x1 - rect.x) * sx).round() as i32 }
            };
            out.push(e);
        }
    }
    out
}

/// The PC's pointer left its screen at (x, y) on `side`: bring it onto the Mac.
pub fn cross(id: &str, rect: LRect, px: (f64, f64), side: u8, x: i32, y: i32) {
    let (sx, sy) = (px.0 / rect.w, px.1 / rect.h);
    let (mut mx, mut my) = (rect.x + x as f64 / sx, rect.y + y as f64 / sy);
    match side {
        0 => mx = rect.x - 1.0,
        1 => mx = rect.right() + 1.0,
        2 => my = rect.y - 1.0,
        _ => my = rect.bottom() + 1.0,
    }
    let p = nearest_mac_point(mx, my);
    *ACTIVE.lock().unwrap() = Some(Active {
        id: id.to_string(),
        rect,
        px,
        frac: (0.0, 0.0),
        buttons: 0,
        keys: HashSet::new(),
        scroll_frac: (0.0, 0.0),
        last_click: None,
    });
    if dry() {
        DRY_POS.set(p);
    }
    post(unsafe { CGEventCreateMouseEvent(std::ptr::null(), MOVED, p, 0) }, &format!("enter at {:.0},{:.0}", p.x, p.y));
    log(format!("pointer from the PC is now on the Mac at ({:.0}, {:.0})", p.x, p.y));
}

/// Relative movement in the PC's pixels. Returns `ReturnTo` when the pointer goes back.
pub fn rmove(id: &str, dx: i32, dy: i32) -> Option<Msg> {
    let mut g = ACTIVE.lock().unwrap();
    let a = g.as_mut().filter(|a| a.id == id)?;
    let (sx, sy) = (a.px.0 / a.rect.w, a.px.1 / a.rect.h);
    a.frac.0 += dx as f64 / sx;
    a.frac.1 += dy as f64 / sy;
    let (mx, my) = (a.frac.0.trunc(), a.frac.1.trunc());
    if mx == 0.0 && my == 0.0 {
        return None;
    }
    a.frac.0 -= mx;
    a.frac.1 -= my;
    let cur = if dry() { DRY_POS.with_pos() } else { cursor() };
    let (nx, ny) = (cur.x + mx, cur.y + my);
    if !on_mac(nx, ny) {
        let r = a.rect;
        // Pushed across the shared edge, back onto the PC?
        if nx >= r.x - 2.0 && nx <= r.right() + 2.0 && ny >= r.y - 2.0 && ny <= r.bottom() + 2.0 {
            let x = ((nx - r.x) * sx).clamp(2.0, a.px.0 - 3.0);
            let y = ((ny - r.y) * sy).clamp(2.0, a.px.1 - 3.0);
            let a = g.take().unwrap();
            drop(g);
            release_held(&a);
            log("pointer went back to the PC");
            return Some(Msg::ReturnTo { x: x as i32, y: y as i32 });
        }
    }
    let p = if on_mac(nx, ny) { CGPoint { x: nx, y: ny } } else { nearest_mac_point(nx, ny) };
    let t = if a.buttons & 1 != 0 {
        LEFT_DRAGGED
    } else if a.buttons & 2 != 0 {
        RIGHT_DRAGGED
    } else if a.buttons != 0 {
        OTHER_DRAGGED
    } else {
        MOVED
    };
    let f = flags(&a.keys);
    drop(g);
    if dry() {
        DRY_POS.set(p);
    }
    unsafe {
        let e = CGEventCreateMouseEvent(std::ptr::null(), t, p, 0);
        if !e.is_null() {
            CGEventSetIntegerValueField(e, F_DELTA_X, mx as i64);
            CGEventSetIntegerValueField(e, F_DELTA_Y, my as i64);
            CGEventSetFlags(e, f);
        }
        post(e, &format!("move to {:.0},{:.0}", p.x, p.y));
    }
    None
}

pub fn button(id: &str, button: u8, down: bool) {
    let mut g = ACTIVE.lock().unwrap();
    let Some(a) = g.as_mut().filter(|a| a.id == id) else { return };
    if button > 4 {
        return;
    }
    let bit = 1u8 << button;
    if down {
        a.buttons |= bit;
    } else {
        a.buttons &= !bit;
    }
    let p = if dry() { DRY_POS.with_pos() } else { cursor() };
    // Double and triple clicks: macOS counts them from the click state field.
    let count = if down {
        let n = match a.last_click {
            Some((t, b, q, n))
                if b == button && t.elapsed() < Duration::from_millis(500) && (q.x - p.x).abs() < 5.0 && (q.y - p.y).abs() < 5.0 =>
            {
                n + 1
            }
            _ => 1,
        };
        a.last_click = Some((Instant::now(), button, p, n));
        n
    } else {
        a.last_click.map(|c| c.3).unwrap_or(1)
    };
    let t = match (button, down) {
        (0, true) => LEFT_DOWN,
        (0, false) => LEFT_UP,
        (1, true) => RIGHT_DOWN,
        (1, false) => RIGHT_UP,
        (_, true) => OTHER_DOWN,
        (_, false) => OTHER_UP,
    };
    let f = flags(&a.keys);
    drop(g);
    unsafe {
        let e = CGEventCreateMouseEvent(std::ptr::null(), t, p, button as u32);
        if !e.is_null() {
            CGEventSetIntegerValueField(e, F_CLICK_STATE, count);
            CGEventSetIntegerValueField(e, F_BUTTON_NUMBER, button as i64);
            CGEventSetFlags(e, f);
        }
        post(e, &format!("button {button} {} (click {count})", if down { "down" } else { "up" }));
    }
}

/// Wheel in Windows units (120 per notch; dy > 0 is up, dx > 0 is right).
pub fn scroll(id: &str, dx: i32, dy: i32) {
    let mut g = ACTIVE.lock().unwrap();
    let Some(a) = g.as_mut().filter(|a| a.id == id) else { return };
    // One notch scrolls three lines, like Windows.
    a.scroll_frac.0 += dy as f64 / 40.0;
    a.scroll_frac.1 += -dx as f64 / 40.0;
    let (v, h) = (a.scroll_frac.0.trunc(), a.scroll_frac.1.trunc());
    a.scroll_frac.0 -= v;
    a.scroll_frac.1 -= h;
    let f = flags(&a.keys);
    drop(g);
    if v == 0.0 && h == 0.0 {
        return;
    }
    unsafe {
        let e = CGEventCreateScrollWheelEvent2(std::ptr::null(), UNIT_LINE, 2, v as i32, h as i32, 0);
        if !e.is_null() {
            CGEventSetFlags(e, f);
        }
        post(e, &format!("scroll {v} {h}"));
    }
}

pub fn key(id: &str, hid: u16, down: bool) {
    let mut g = ACTIVE.lock().unwrap();
    let Some(a) = g.as_mut().filter(|a| a.id == id) else { return };
    let Some(code) = hid_to_mac(hid) else { return };
    if hid == HID_CAPSLOCK {
        return; // Caps Lock can't be toggled by a synthetic key on macOS
    }
    if down {
        a.keys.insert(hid);
    } else {
        a.keys.remove(&hid);
    }
    let f = flags(&a.keys);
    let modifier = (HID_LCTRL..=HID_RGUI).contains(&hid);
    drop(g);
    unsafe {
        let e = CGEventCreateKeyboardEvent(std::ptr::null(), code, down);
        if !e.is_null() {
            if modifier {
                CGEventSetType(e, FLAGS_CHANGED);
            }
            CGEventSetFlags(e, f);
        }
        post(e, &format!("key {code} {}", if down { "down" } else { "up" }));
    }
}

fn release_held(a: &Active) {
    let p = cursor();
    for b in 0..5u8 {
        if a.buttons & (1 << b) != 0 {
            let t = match b {
                0 => LEFT_UP,
                1 => RIGHT_UP,
                _ => OTHER_UP,
            };
            post(unsafe { CGEventCreateMouseEvent(std::ptr::null(), t, p, b as u32) }, "release button");
        }
    }
    for k in &a.keys {
        if let Some(code) = hid_to_mac(*k) {
            unsafe {
                let e = CGEventCreateKeyboardEvent(std::ptr::null(), code, false);
                if !e.is_null() && (HID_LCTRL..=HID_RGUI).contains(k) {
                    CGEventSetType(e, FLAGS_CHANGED);
                    CGEventSetFlags(e, 0);
                }
                post(e, "release key");
            }
        }
    }
}

/// The PC disconnected or stopped being in charge: let go of anything held.
pub fn release(id: &str) {
    let mut g = ACTIVE.lock().unwrap();
    if g.as_ref().map(|a| a.id == id).unwrap_or(false) {
        let a = g.take().unwrap();
        drop(g);
        release_held(&a);
        log("pointer from the PC released");
    }
}

/// Testing (EDGELINK_DRY_INJECT): a pretend pointer position.
struct DryPos(Mutex<Option<CGPoint>>);
impl DryPos {
    fn with_pos(&self) -> CGPoint {
        self.0.lock().unwrap().unwrap_or_else(cursor)
    }
    fn set(&self, p: CGPoint) {
        *self.0.lock().unwrap() = Some(p);
    }
}
static DRY_POS: DryPos = DryPos(Mutex::new(None));
