//! macOS input capture with a Quartz event tap.
//!
//! While the pointer is on the Mac, events pass through untouched. When it is
//! pushed past a display edge where a connected device's rectangle touches
//! (see `layout.rs`), the Mac pointer is frozen and hidden, every mouse and
//! keyboard event is swallowed and forwarded, and the pointer is tracked in
//! arrangement coordinates until it moves back onto a Mac display.
//!
//! Escape hatch: Control+Option+Command+Esc always returns control to the Mac.

use super::layout::LRect;
use super::Host;
use crate::common::log;
use crate::keymap::{mac_to_hid, HID_CAPSLOCK};
use crate::protocol::Msg;
use std::collections::HashSet;
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

// ---------- Quartz / CoreFoundation FFI ----------

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CGPoint {
    x: f64,
    y: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

type CGEventRef = *mut c_void;
type TapCallback = extern "C" fn(*mut c_void, u32, CGEventRef, *mut c_void) -> CGEventRef;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, mask: u64, cb: TapCallback, info: *mut c_void) -> *mut c_void;
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
    fn CGEventGetLocation(e: CGEventRef) -> CGPoint;
    fn CGEventGetIntegerValueField(e: CGEventRef, field: u32) -> i64;
    fn CGEventGetFlags(e: CGEventRef) -> u64;
    fn CGWarpMouseCursorPosition(p: CGPoint) -> i32;
    fn CGAssociateMouseAndMouseCursorPosition(connected: u32) -> i32;
    fn CGDisplayHideCursor(display: u32) -> i32;
    fn CGDisplayShowCursor(display: u32) -> i32;
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGMainDisplayID() -> u32;
    fn AXIsProcessTrusted() -> u8;
    fn _CGSDefaultConnection() -> i32;
    fn CGSSetConnectionProperty(cid: i32, target: i32, key: *const c_void, value: *const c_void) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFMachPortCreateRunLoopSource(alloc: *const c_void, port: *mut c_void, order: isize) -> *mut c_void;
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRun();
    fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, encoding: u32) -> *const c_void;
    static kCFRunLoopCommonModes: *const c_void;
    static kCFBooleanTrue: *const c_void;
}

// Event types
const LEFT_DOWN: u32 = 1;
const LEFT_UP: u32 = 2;
const RIGHT_DOWN: u32 = 3;
const RIGHT_UP: u32 = 4;
const MOVED: u32 = 5;
const LEFT_DRAGGED: u32 = 6;
const RIGHT_DRAGGED: u32 = 7;
const KEY_DOWN: u32 = 10;
const KEY_UP: u32 = 11;
const FLAGS_CHANGED: u32 = 12;
const SCROLL: u32 = 22;
const OTHER_DOWN: u32 = 25;
const OTHER_UP: u32 = 26;
const OTHER_DRAGGED: u32 = 27;
const TAP_DISABLED_TIMEOUT: u32 = 0xFFFF_FFFE;
const TAP_DISABLED_USER: u32 = 0xFFFF_FFFF;

// Event fields
const F_BUTTON_NUMBER: u32 = 3;
const F_DELTA_X: u32 = 4;
const F_DELTA_Y: u32 = 5;
const F_KEYCODE: u32 = 9;
const F_SCROLL_FIXED_1: u32 = 93;
const F_SCROLL_FIXED_2: u32 = 94;
const F_SCROLL_POINT_1: u32 = 96;
const F_SCROLL_POINT_2: u32 = 97;
const F_SCROLL_CONTINUOUS: u32 = 88;

// Modifier flags
const FLAG_CTRL: u64 = 0x40000;
const FLAG_ALT: u64 = 0x80000;
const FLAG_CMD: u64 = 0x100000;

fn mask(types: &[u32]) -> u64 {
    types.iter().fold(0u64, |m, t| m | (1u64 << t))
}

// ---------- state ----------

/// The Mac's displays in global coordinates (points), main display first.
pub fn mac_displays() -> Vec<LRect> {
    let mut ids = [0u32; 16];
    let mut n = 0u32;
    unsafe { CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n) };
    let main = unsafe { CGMainDisplayID() };
    let mut v: Vec<(bool, LRect)> = ids[..n as usize]
        .iter()
        .map(|&id| {
            let r = unsafe { CGDisplayBounds(id) };
            (id == main, LRect { x: r.origin.x, y: r.origin.y, w: r.size.width, h: r.size.height })
        })
        .collect();
    v.sort_by_key(|(is_main, _)| !*is_main);
    let v: Vec<LRect> = v.into_iter().map(|(_, r)| r).collect();
    if v.is_empty() {
        vec![LRect { x: 0.0, y: 0.0, w: 1440.0, h: 900.0 }]
    } else {
        v
    }
}

enum Mode {
    Local,
    Remote {
        id: String,
        /// The device's rectangle in the arrangement.
        rect: LRect,
        /// Device pixels per layout unit, horizontally and vertically.
        sx: f64,
        sy: f64,
        /// Pointer position in arrangement coordinates.
        lx: f64,
        ly: f64,
        keys: HashSet<u16>,
        scroll_acc: (f64, f64),
    },
}

struct Capture {
    host: Arc<Host>,
    mode: Mutex<Mode>,
    displays: Mutex<(Vec<LRect>, Instant)>,
}

static CAPTURE: OnceLock<Capture> = OnceLock::new();
static TAP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

fn center_of(r: &LRect) -> CGPoint {
    CGPoint { x: r.x + r.w / 2.0, y: r.y + r.h / 2.0 }
}

impl Capture {
    fn displays(&self) -> Vec<LRect> {
        let mut d = self.displays.lock().unwrap();
        if d.1.elapsed() > Duration::from_secs(2) {
            *d = (mac_displays(), Instant::now());
        }
        d.0.clone()
    }

    fn send(&self, id: &str, m: Msg) -> bool {
        match self.host.conns.lock().unwrap().get(id) {
            Some(c) => c.tx.send(m).is_ok(),
            None => false,
        }
    }

    /// The pointer is being pushed out of a Mac display at `p`: is there a
    /// connected device right there? Returns (id, rect, px size, entry point).
    fn device_beyond(&self, p: CGPoint, dx: f64, dy: f64) -> Option<(String, LRect, (f64, f64), (f64, f64))> {
        let displays = self.displays();
        let disp = displays
            .iter()
            .find(|d| p.x >= d.x - 0.5 && p.x <= d.right() + 0.5 && p.y >= d.y - 0.5 && p.y <= d.bottom() + 0.5)?;
        let mut probes = Vec::new();
        if dx > 0.0 && p.x >= disp.right() - 1.0 {
            probes.push((disp.right() + 0.5, p.y));
        }
        if dx < 0.0 && p.x <= disp.x + 0.5 {
            probes.push((disp.x - 0.5, p.y));
        }
        if dy > 0.0 && p.y >= disp.bottom() - 1.0 {
            probes.push((p.x, disp.bottom() + 0.5));
        }
        if dy < 0.0 && p.y <= disp.y + 0.5 {
            probes.push((p.x, disp.y - 0.5));
        }
        let connected: Vec<(String, (f64, f64))> = self
            .host
            .conns
            .lock()
            .unwrap()
            .iter()
            .map(|(id, c)| (id.clone(), (c.width as f64, c.height as f64)))
            .collect();
        if connected.is_empty() {
            return None;
        }
        let arrangement = self.host.arrangement();
        // A device whose own mouse is in charge isn't entered from the Mac.
        let controller = self.host.controller();
        for (qx, qy) in probes {
            if displays.iter().any(|d| d.contains(qx, qy)) {
                continue; // another Mac display is there; macOS handles it
            }
            for (id, rect) in &arrangement {
                if controller.as_deref() == Some(id.as_str()) {
                    continue;
                }
                if let Some((_, px)) = connected.iter().find(|(cid, _)| cid == id) {
                    if rect.contains(qx, qy) {
                        return Some((id.clone(), *rect, *px, (qx, qy)));
                    }
                }
            }
        }
        None
    }

    fn release_keys(&self, id: &str, keys: &mut HashSet<u16>) {
        for hid in keys.drain().collect::<Vec<_>>() {
            self.send(id, Msg::Key { hid, down: false });
        }
    }

    /// Returns true if the event must be swallowed.
    fn handle(&self, etype: u32, e: CGEventRef) -> bool {
        let mut mode = self.mode.lock().unwrap();
        match &mut *mode {
            Mode::Local => {
                if !matches!(etype, MOVED | LEFT_DRAGGED | RIGHT_DRAGGED | OTHER_DRAGGED) {
                    return false;
                }
                let p = unsafe { CGEventGetLocation(e) };
                let dx = unsafe { CGEventGetIntegerValueField(e, F_DELTA_X) } as f64;
                let dy = unsafe { CGEventGetIntegerValueField(e, F_DELTA_Y) } as f64;
                let Some((id, rect, (pw, ph), (lx, ly))) = self.device_beyond(p, dx, dy) else { return false };
                let (sx, sy) = (pw / rect.w, ph / rect.h);
                let x = ((lx - rect.x) * sx).clamp(0.0, pw - 1.0);
                let y = ((ly - rect.y) * sy).clamp(0.0, ph - 1.0);
                if !self.send(&id, Msg::Enter { x: x as i32, y: y as i32 }) {
                    return false;
                }
                let name = self.host.discovered.lock().unwrap().get(&id).map(|d| d.name.clone()).unwrap_or_default();
                *self.host.controlling.lock().unwrap() = Some(name);
                *mode = Mode::Remote { id, rect, sx, sy, lx, ly, keys: HashSet::new(), scroll_acc: (0.0, 0.0) };
                unsafe {
                    CGAssociateMouseAndMouseCursorPosition(0);
                    CGDisplayHideCursor(CGMainDisplayID());
                }
                true
            }
            Mode::Remote { id, rect, sx, sy, lx, ly, keys, scroll_acc } => {
                let id = id.clone();
                if !self.host.conns.lock().unwrap().contains_key(&id) {
                    // Device vanished: give the Mac its pointer back nearby.
                    let at = self.nearest_mac_point(*lx, *ly);
                    *mode = Mode::Local;
                    drop(mode);
                    self.go_local(at);
                    return false;
                }
                match etype {
                    MOVED | LEFT_DRAGGED | RIGHT_DRAGGED | OTHER_DRAGGED => {
                        let dx = unsafe { CGEventGetIntegerValueField(e, F_DELTA_X) } as f64;
                        let dy = unsafe { CGEventGetIntegerValueField(e, F_DELTA_Y) } as f64;
                        let (nx, ny) = (*lx + dx / 1.0, *ly + dy / 1.0);
                        if !rect.contains(nx, ny) {
                            // Leaving the device: back onto a Mac display if one is there.
                            if let Some(d) = self.displays().iter().find(|d| d.contains(nx, ny)) {
                                let at = CGPoint {
                                    x: nx.clamp(d.x + 2.0, d.right() - 3.0),
                                    y: ny.clamp(d.y + 2.0, d.bottom() - 3.0),
                                };
                                self.release_keys(&id, keys);
                                self.send(&id, Msg::Leave);
                                *mode = Mode::Local;
                                drop(mode);
                                self.go_local(at);
                                return true;
                            }
                        }
                        // Otherwise stay on the device, stopping at its edges.
                        *lx = nx.clamp(rect.x, rect.right() - 0.01);
                        *ly = ny.clamp(rect.y, rect.bottom() - 0.01);
                        let x = ((*lx - rect.x) * *sx).round();
                        let y = ((*ly - rect.y) * *sy).round();
                        self.send(&id, Msg::Move { x: x as i32, y: y as i32 });
                    }
                    LEFT_DOWN | LEFT_UP | RIGHT_DOWN | RIGHT_UP | OTHER_DOWN | OTHER_UP => {
                        let (button, down) = match etype {
                            LEFT_DOWN => (0, true),
                            LEFT_UP => (0, false),
                            RIGHT_DOWN => (1, true),
                            RIGHT_UP => (1, false),
                            _ => {
                                let n = unsafe { CGEventGetIntegerValueField(e, F_BUTTON_NUMBER) };
                                (n.clamp(0, 255) as u8, etype == OTHER_DOWN)
                            }
                        };
                        if button <= 4 {
                            self.send(&id, Msg::Button { button, down });
                        }
                    }
                    SCROLL => {
                        let continuous = unsafe { CGEventGetIntegerValueField(e, F_SCROLL_CONTINUOUS) } != 0;
                        let (v, hz) = if continuous {
                            // Trackpad / smooth scrolling: pixels -> wheel units.
                            let v = unsafe { CGEventGetIntegerValueField(e, F_SCROLL_POINT_1) } as f64 * 3.0;
                            let hz = unsafe { CGEventGetIntegerValueField(e, F_SCROLL_POINT_2) } as f64 * 3.0;
                            (v, hz)
                        } else {
                            let v = unsafe { CGEventGetIntegerValueField(e, F_SCROLL_FIXED_1) } as f64 / 65536.0 * 120.0;
                            let hz = unsafe { CGEventGetIntegerValueField(e, F_SCROLL_FIXED_2) } as f64 / 65536.0 * 120.0;
                            (v, hz)
                        };
                        scroll_acc.0 += v;
                        scroll_acc.1 += -hz; // Mac positive = left; Windows positive = right
                        let (dy, dx) = (scroll_acc.0.trunc(), scroll_acc.1.trunc());
                        scroll_acc.0 -= dy;
                        scroll_acc.1 -= dx;
                        if dx != 0.0 || dy != 0.0 {
                            self.send(&id, Msg::Scroll { dx: dx as i32, dy: dy as i32 });
                        }
                    }
                    KEY_DOWN | KEY_UP => {
                        let code = unsafe { CGEventGetIntegerValueField(e, F_KEYCODE) } as u16;
                        let flags = unsafe { CGEventGetFlags(e) };
                        if etype == KEY_DOWN && code == 53 && flags & (FLAG_CTRL | FLAG_ALT | FLAG_CMD) == (FLAG_CTRL | FLAG_ALT | FLAG_CMD) {
                            log("escape hotkey: returning control to the Mac");
                            self.release_keys(&id, keys);
                            self.send(&id, Msg::Leave);
                            let main = self.displays()[0];
                            *mode = Mode::Local;
                            drop(mode);
                            self.go_local(center_of(&main));
                            return true;
                        }
                        if let Some(hid) = mac_to_hid(code) {
                            let down = etype == KEY_DOWN;
                            if down {
                                keys.insert(hid);
                            } else {
                                keys.remove(&hid);
                            }
                            self.send(&id, Msg::Key { hid, down });
                        }
                    }
                    FLAGS_CHANGED => {
                        let code = unsafe { CGEventGetIntegerValueField(e, F_KEYCODE) } as u16;
                        let flags = unsafe { CGEventGetFlags(e) };
                        // Device-dependent bits tell left and right modifiers apart.
                        let down = match code {
                            55 => flags & 0x8 != 0,     // left Command
                            54 => flags & 0x10 != 0,    // right Command
                            56 => flags & 0x2 != 0,     // left Shift
                            60 => flags & 0x4 != 0,     // right Shift
                            59 => flags & 0x1 != 0,     // left Control
                            62 => flags & 0x2000 != 0,  // right Control
                            58 => flags & 0x20 != 0,    // left Option
                            61 => flags & 0x40 != 0,    // right Option
                            57 => {
                                // Caps Lock reports toggles, not presses: send a full tap.
                                self.send(&id, Msg::Key { hid: HID_CAPSLOCK, down: true });
                                self.send(&id, Msg::Key { hid: HID_CAPSLOCK, down: false });
                                return true;
                            }
                            _ => return true, // fn and others
                        };
                        if let Some(hid) = mac_to_hid(code) {
                            if down {
                                keys.insert(hid);
                            } else {
                                keys.remove(&hid);
                            }
                            self.send(&id, Msg::Key { hid, down });
                        }
                    }
                    _ => return false,
                }
                true
            }
        }
    }

    /// The closest point on any Mac display to (x, y).
    fn nearest_mac_point(&self, x: f64, y: f64) -> CGPoint {
        self.displays()
            .iter()
            .map(|d| CGPoint { x: x.clamp(d.x + 2.0, d.right() - 3.0), y: y.clamp(d.y + 2.0, d.bottom() - 3.0) })
            .min_by(|a, b| (a.x - x).hypot(a.y - y).total_cmp(&(b.x - x).hypot(b.y - y)))
            .unwrap_or(CGPoint { x: 100.0, y: 100.0 })
    }

    fn go_local(&self, at: CGPoint) {
        *self.host.controlling.lock().unwrap() = None;
        unsafe {
            CGWarpMouseCursorPosition(at);
            CGAssociateMouseAndMouseCursorPosition(1);
            CGDisplayShowCursor(CGMainDisplayID());
        }
    }
}

extern "C" fn tap_callback(_proxy: *mut c_void, etype: u32, event: CGEventRef, _info: *mut c_void) -> CGEventRef {
    if etype == TAP_DISABLED_TIMEOUT || etype == TAP_DISABLED_USER {
        let tap = TAP.load(Ordering::SeqCst);
        if !tap.is_null() {
            unsafe { CGEventTapEnable(tap, true) };
        }
        return event;
    }
    let swallow = std::panic::catch_unwind(|| CAPTURE.get().map(|c| c.handle(etype, event)).unwrap_or(false)).unwrap_or(false);
    if swallow {
        std::ptr::null_mut()
    } else {
        event
    }
}

/// Give the pointer back to the Mac if it is on another screen (used on quit).
pub fn release() {
    let Some(c) = CAPTURE.get() else { return };
    let mut mode = c.mode.lock().unwrap();
    if let Mode::Remote { id, keys, .. } = &mut *mode {
        let id = id.clone();
        for hid in keys.drain().collect::<Vec<_>>() {
            c.send(&id, Msg::Key { hid, down: false });
        }
        c.send(&id, Msg::Leave);
        *mode = Mode::Local;
        drop(mode);
        let main = c.displays()[0];
        c.go_local(center_of(&main));
    }
}

pub fn accessibility_granted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Start the event tap on its own thread; retries until Accessibility is granted.
pub fn start(host: Arc<Host>) {
    let _ = CAPTURE.set(Capture {
        host: host.clone(),
        mode: Mutex::new(Mode::Local),
        displays: Mutex::new((mac_displays(), Instant::now())),
    });
    thread::spawn(move || {
        unsafe {
            // Lets a background app hide the cursor.
            let key = CFStringCreateWithCString(std::ptr::null(), c"SetsCursorInBackground".as_ptr(), 0x0800_0100);
            let cid = _CGSDefaultConnection();
            CGSSetConnectionProperty(cid, cid, key, kCFBooleanTrue);
        }
        let events = mask(&[
            LEFT_DOWN, LEFT_UP, RIGHT_DOWN, RIGHT_UP, MOVED, LEFT_DRAGGED, RIGHT_DRAGGED, KEY_DOWN, KEY_UP,
            FLAGS_CHANGED, SCROLL, OTHER_DOWN, OTHER_UP, OTHER_DRAGGED,
        ]);
        let mut warned = false;
        loop {
            // session tap, head insert, active (can swallow events)
            let tap = unsafe { CGEventTapCreate(1, 0, 0, events, tap_callback, std::ptr::null_mut()) };
            if tap.is_null() {
                if !warned {
                    log("waiting for Accessibility permission (System Settings > Privacy & Security > Accessibility)");
                    warned = true;
                }
                host.capture_ok.store(false, Ordering::SeqCst);
                thread::sleep(Duration::from_secs(2));
                continue;
            }
            TAP.store(tap, Ordering::SeqCst);
            host.capture_ok.store(true, Ordering::SeqCst);
            log("input capture is running");
            unsafe {
                let src = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
                CFRunLoopAddSource(CFRunLoopGetCurrent(), src, kCFRunLoopCommonModes);
                CGEventTapEnable(tap, true);
                CFRunLoopRun();
            }
            host.capture_ok.store(false, Ordering::SeqCst);
            thread::sleep(Duration::from_secs(1));
        }
    });
}
