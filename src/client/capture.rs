//! When this PC's mouse and keyboard are in charge: notice the pointer leaving
//! the screen where it touches the Mac, then send everything to the Mac until
//! the Mac hands the pointer back.
//!
//! Windows: low-level mouse and keyboard hooks. While the pointer is on the
//! Mac, input is swallowed here and the cursor stays parked at the edge.

use crate::common::log;
use crate::protocol::{Edge, Msg};
use std::sync::mpsc::Sender;
use std::sync::Mutex;

struct State {
    /// Where to send input; None when this PC is not in charge.
    tx: Option<Sender<Msg>>,
    edges: Vec<Edge>,
    /// The pointer is on the Mac.
    remote: bool,
    /// Cursor position (virtual-desktop pixels) while the pointer is on the Mac.
    #[cfg_attr(not(windows), allow(dead_code))]
    park: (i32, i32),
    /// Keys held down on this PC while the pointer is on the Mac (HID codes).
    #[allow(dead_code)]
    held: Vec<u16>,
}

static STATE: Mutex<State> = Mutex::new(State { tx: None, edges: Vec::new(), remote: false, park: (0, 0), held: Vec::new() });

/// Start or stop watching. `tx` None (or no edges) means this PC is not in charge.
pub fn configure(tx: Option<Sender<Msg>>, edges: Vec<Edge>) {
    let mut s = STATE.lock().unwrap();
    let on = tx.is_some() && !edges.is_empty();
    if !on && s.remote {
        log("pointer brought back from the Mac");
    }
    if !on {
        s.remote = false;
        s.held.clear();
    }
    s.tx = if on { tx } else { None };
    s.edges = edges;
    drop(s);
    #[cfg(windows)]
    win::ensure_started();
    #[cfg(not(windows))]
    if on {
        test::maybe_run();
    }
}

/// The Mac handed the pointer back at (x, y) on this screen.
pub fn returned(x: i32, y: i32) {
    let mut s = STATE.lock().unwrap();
    if !s.remote {
        return;
    }
    s.remote = false;
    s.held.clear();
    drop(s);
    #[cfg(windows)]
    win::place(x, y);
    log(format!("pointer is back on this PC at ({x}, {y})"));
}

pub fn is_remote() -> bool {
    STATE.lock().unwrap().remote
}

/// Which edge (if any) a point at the screen border is on. `w`, `h`: screen size.
fn edge_at(edges: &[Edge], x: i32, y: i32, w: i32, h: i32) -> Option<u8> {
    edges.iter().find_map(|e| {
        let hit = match e.side {
            0 => x <= 0 && (e.from..e.to).contains(&y),
            1 => x >= w - 1 && (e.from..e.to).contains(&y),
            2 => y <= 0 && (e.from..e.to).contains(&x),
            _ => y >= h - 1 && (e.from..e.to).contains(&x),
        };
        hit.then_some(e.side)
    })
}

#[cfg(windows)]
mod win {
    use super::{edge_at, STATE};
    use crate::keymap::{win_to_hid, HID_LALT, HID_LCTRL, HID_RALT, HID_RCTRL};
    use crate::protocol::Msg;
    use std::sync::Once;
    use windows_sys::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    static START: Once = Once::new();

    fn origin_and_size() -> (i32, i32, i32, i32) {
        unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        }
    }

    pub fn place(x: i32, y: i32) {
        let (ox, oy, _, _) = origin_and_size();
        unsafe {
            SetCursorPos(ox + x, oy + y);
        }
    }

    /// The hooks run on their own thread for the life of the app.
    pub fn ensure_started() {
        START.call_once(|| {
            std::thread::spawn(|| unsafe {
                let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
                let m = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0);
                let k = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_proc), module, 0);
                if m.is_null() || k.is_null() {
                    crate::common::log("could not watch this PC's mouse and keyboard");
                }
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            });
        });
    }

    const INJECTED: u32 = 0x1; // LLMHF_INJECTED
    const KEY_INJECTED: u32 = 0x10; // LLKHF_INJECTED
    const KEY_EXTENDED: u32 = 0x1; // LLKHF_EXTENDED

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let info = &*(lparam as *const MSLLHOOKSTRUCT);
            if info.flags & INJECTED == 0 && handle_mouse(wparam as u32, info) {
                return 1; // swallowed: it went to the Mac
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
    }

    unsafe extern "system" fn key_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let info = &*(lparam as *const KBDLLHOOKSTRUCT);
            if info.flags & KEY_INJECTED == 0 && handle_key(wparam as u32, info) {
                return 1;
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
    }

    fn handle_mouse(msg: u32, info: &MSLLHOOKSTRUCT) -> bool {
        let Ok(mut s) = STATE.try_lock() else { return false };
        let Some(tx) = s.tx.clone() else { return false };
        let send = |m: Msg| {
            let _ = tx.send(m);
        };
        if !s.remote {
            if msg != WM_MOUSEMOVE {
                return false;
            }
            let (ox, oy, w, h) = origin_and_size();
            let (x, y) = (info.pt.x - ox, info.pt.y - oy);
            let Some(side) = edge_at(&s.edges, x, y, w, h) else { return false };
            let mut cur = POINT { x: 0, y: 0 };
            unsafe { GetCursorPos(&mut cur) };
            s.remote = true;
            s.park = (cur.x, cur.y);
            send(Msg::Cross { side, x: x.clamp(0, w - 1), y: y.clamp(0, h - 1) });
            crate::common::log("pointer moved onto the Mac");
            return true;
        }
        let hi = (info.mouseData >> 16) as i16;
        match msg {
            WM_MOUSEMOVE => {
                let (dx, dy) = (info.pt.x - s.park.0, info.pt.y - s.park.1);
                if dx != 0 || dy != 0 {
                    send(Msg::RMove { dx, dy });
                }
            }
            WM_LBUTTONDOWN => send(Msg::Button { button: 0, down: true }),
            WM_LBUTTONUP => send(Msg::Button { button: 0, down: false }),
            WM_RBUTTONDOWN => send(Msg::Button { button: 1, down: true }),
            WM_RBUTTONUP => send(Msg::Button { button: 1, down: false }),
            WM_MBUTTONDOWN => send(Msg::Button { button: 2, down: true }),
            WM_MBUTTONUP => send(Msg::Button { button: 2, down: false }),
            WM_XBUTTONDOWN | WM_XBUTTONUP => {
                let b = if hi == 1 { 3 } else { 4 };
                send(Msg::Button { button: b, down: msg == WM_XBUTTONDOWN });
            }
            WM_MOUSEWHEEL => send(Msg::Scroll { dx: 0, dy: hi as i32 }),
            WM_MOUSEHWHEEL => send(Msg::Scroll { dx: hi as i32, dy: 0 }),
            _ => {}
        }
        true
    }

    fn handle_key(msg: u32, info: &KBDLLHOOKSTRUCT) -> bool {
        let Ok(mut s) = STATE.try_lock() else { return false };
        if !s.remote {
            return false;
        }
        let Some(tx) = s.tx.clone() else { return false };
        let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
        let Some(hid) = win_to_hid(info.scanCode as u16, info.flags & KEY_EXTENDED != 0) else { return true };
        let held = |s: &super::State, a: u16, b: u16| s.held.contains(&a) || s.held.contains(&b);
        // Ctrl+Alt+Esc: take the pointer back to this PC, whatever the Mac is doing.
        if down && hid == 0x29 && held(&s, HID_LCTRL, HID_RCTRL) && held(&s, HID_LALT, HID_RALT) {
            for k in s.held.drain(..) {
                let _ = tx.send(Msg::Key { hid: k, down: false });
            }
            s.remote = false;
            crate::common::log("Ctrl+Alt+Esc: pointer taken back to this PC");
            return true;
        }
        if down {
            if !s.held.contains(&hid) {
                s.held.push(hid);
            }
        } else {
            s.held.retain(|k| *k != hid);
        }
        let _ = tx.send(Msg::Key { hid, down });
        true
    }
}

/// Testing on a Mac (EDGELINK_TEST_CONTROL): play a short scripted visit to the Mac.
#[cfg(not(windows))]
mod test {
    use super::STATE;
    use crate::protocol::Msg;
    use std::time::Duration;

    pub fn maybe_run() {
        if std::env::var_os("EDGELINK_TEST_CONTROL").is_none() {
            return;
        }
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            let (tx, edge) = {
                let mut s = STATE.lock().unwrap();
                let (Some(tx), Some(e)) = (s.tx.clone(), s.edges.first().copied()) else { return };
                s.remote = true;
                (tx, e)
            };
            crate::common::log(format!("[test] edges from the Mac: {:?}", STATE.lock().unwrap().edges));
            let mid = (edge.from + edge.to) / 2;
            let (x, y) = match edge.side {
                0 => (0, mid),
                1 => (1919, mid),
                2 => (mid, 0),
                _ => (mid, 1079),
            };
            let away = match edge.side {
                0 => (-10, 0),
                1 => (10, 0),
                2 => (0, -10),
                _ => (0, 10),
            };
            let _ = tx.send(Msg::Cross { side: edge.side, x, y });
            for _ in 0..20 {
                let _ = tx.send(Msg::RMove { dx: away.0, dy: away.1 });
                std::thread::sleep(Duration::from_millis(10));
            }
            for m in [
                Msg::Button { button: 0, down: true },
                Msg::Button { button: 0, down: false },
                Msg::Button { button: 0, down: true },
                Msg::Button { button: 0, down: false },
                Msg::Scroll { dx: 0, dy: 120 },
                Msg::Key { hid: crate::keymap::HID_LCTRL, down: true },
                Msg::Key { hid: 0x06, down: true },
                Msg::Key { hid: 0x06, down: false },
                Msg::Key { hid: crate::keymap::HID_LCTRL, down: false },
            ] {
                let _ = tx.send(m);
            }
            // Head back home until the Mac returns the pointer.
            for _ in 0..400 {
                if !STATE.lock().unwrap().remote {
                    break;
                }
                let _ = tx.send(Msg::RMove { dx: -away.0, dy: -away.1 });
                std::thread::sleep(Duration::from_millis(5));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_only_trigger_where_the_screens_touch() {
        let e = [Edge { side: 0, from: 100, to: 900 }];
        assert_eq!(edge_at(&e, 0, 500, 1920, 1080), Some(0));
        assert_eq!(edge_at(&e, -4, 500, 1920, 1080), Some(0));
        assert_eq!(edge_at(&e, 0, 50, 1920, 1080), None); // beside the Mac's screen
        assert_eq!(edge_at(&e, 1919, 500, 1920, 1080), None); // other side
        assert_eq!(edge_at(&e, 5, 500, 1920, 1080), None);
    }
}
