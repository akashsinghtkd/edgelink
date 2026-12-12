//! Replays input on this machine. Windows does it for real with SendInput;
//! other platforms get a logging stand-in so the protocol can be tested.

#[cfg(windows)]
pub use win::Injector;

#[cfg(not(windows))]
pub use dry::Injector;

#[cfg(windows)]
mod win {
    use crate::keymap::hid_to_win;
    use std::collections::HashSet;
    use std::mem::size_of;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::UI::Accessibility::MOUSEKEYS;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorInfo, GetSystemMetrics, SystemParametersInfoW, CURSORINFO, CURSOR_SHOWING, MKF_AVAILABLE,
        MKF_MOUSEKEYSON, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_MOUSEPRESENT, SPI_GETMOUSEKEYS,
        SPI_SETMOUSEKEYS, XBUTTON1, XBUTTON2,
    };

    pub struct Injector {
        held_keys: HashSet<u16>,
        held_buttons: HashSet<u8>,
        /// Mouse Keys as they were before we switched it on to keep the pointer visible.
        mouse_keys_before: Option<MOUSEKEYS>,
        last_visibility_check: Option<Instant>,
        blocked_logged: bool,
    }

    fn cursor_flags() -> u32 {
        let mut ci: CURSORINFO = unsafe { std::mem::zeroed() };
        ci.cbSize = size_of::<CURSORINFO>() as u32;
        if unsafe { GetCursorInfo(&mut ci) } == 0 {
            return CURSOR_SHOWING; // can't tell; assume it's fine
        }
        ci.flags
    }

    fn get_mouse_keys() -> Option<MOUSEKEYS> {
        let mut mk: MOUSEKEYS = unsafe { std::mem::zeroed() };
        mk.cbSize = size_of::<MOUSEKEYS>() as u32;
        let ok = unsafe { SystemParametersInfoW(SPI_GETMOUSEKEYS, mk.cbSize, &mut mk as *mut _ as *mut _, 0) };
        (ok != 0).then_some(mk)
    }

    /// Changes only this sign-in session (not saved to the user's settings).
    fn set_mouse_keys(mut mk: MOUSEKEYS) -> bool {
        mk.cbSize = size_of::<MOUSEKEYS>() as u32;
        unsafe { SystemParametersInfoW(SPI_SETMOUSEKEYS, mk.cbSize, &mut mk as *mut _ as *mut _, 0) != 0 }
    }

    impl Injector {
        pub fn new() -> Self {
            // Real pixels, not scaled ones, so positions line up on high-DPI screens.
            unsafe {
                SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            }
            Injector {
                held_keys: HashSet::new(),
                held_buttons: HashSet::new(),
                mouse_keys_before: None,
                last_visibility_check: None,
                blocked_logged: false,
            }
        }

        /// Size of the whole desktop (all monitors), in pixels.
        pub fn screen_size(&self) -> (i32, i32) {
            unsafe { (GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1), GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1)) }
        }

        /// Display scaling of the main monitor (1.0 = 100%, 1.5 = 150%).
        pub fn scale(&self) -> f64 {
            let dpi = unsafe { GetDpiForSystem() };
            if dpi == 0 {
                1.0
            } else {
                dpi as f64 / 96.0
            }
        }

        pub fn entered(&mut self) {}

        fn send_mouse(&mut self, flags: u32, dx: i32, dy: i32, data: i32) {
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 },
                },
            };
            let sent = unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
            self.note_sent(sent);
        }

        /// Windows drops our input while an app running as administrator is in front.
        fn note_sent(&mut self, sent: u32) {
            if sent == 0 && !self.blocked_logged {
                crate::common::log("Windows blocked the Mac's input (an app running as administrator is probably in front)");
            }
            self.blocked_logged = sent == 0;
        }

        /// Windows stops drawing the pointer when it thinks no mouse is in use (for example
        /// no mouse plugged in), even while we move it. Switching on Mouse Keys makes
        /// Windows draw it again, as other mouse-sharing apps do. Undone in `restore_pointer`.
        fn keep_pointer_visible(&mut self) {
            let now = Instant::now();
            if self.mouse_keys_before.is_some()
                || self.last_visibility_check.is_some_and(|t| now - t < Duration::from_millis(250))
            {
                return;
            }
            self.last_visibility_check = Some(now);
            let flags = cursor_flags();
            if flags & CURSOR_SHOWING != 0 {
                return;
            }
            let Some(before) = get_mouse_keys() else { return };
            if before.dwFlags & MKF_MOUSEKEYSON != 0 {
                return; // already on, and the user's own choice
            }
            let mut on = before;
            on.dwFlags |= MKF_MOUSEKEYSON | MKF_AVAILABLE;
            if set_mouse_keys(on) {
                self.mouse_keys_before = Some(before);
                let mouse = unsafe { GetSystemMetrics(SM_MOUSEPRESENT) } != 0;
                crate::common::log(format!(
                    "Windows was hiding the pointer (cursor flags {flags}, mouse present: {mouse}); showing it while the Mac is in control"
                ));
            }
        }

        fn restore_pointer(&mut self) {
            if let Some(before) = self.mouse_keys_before.take() {
                set_mouse_keys(before);
            }
            self.last_visibility_check = None;
        }

        pub fn move_to(&mut self, x: i32, y: i32) {
            let (w, h) = self.screen_size();
            let nx = ((x.clamp(0, w - 1) as f64) * 65535.0 / ((w - 1).max(1) as f64)).round() as i32;
            let ny = ((y.clamp(0, h - 1) as f64) * 65535.0 / ((h - 1).max(1) as f64)).round() as i32;
            self.send_mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, nx, ny, 0);
            self.keep_pointer_visible();
        }

        pub fn button(&mut self, button: u8, down: bool) {
            let (flags, data) = match (button, down) {
                (0, true) => (MOUSEEVENTF_LEFTDOWN, 0),
                (0, false) => (MOUSEEVENTF_LEFTUP, 0),
                (1, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
                (1, false) => (MOUSEEVENTF_RIGHTUP, 0),
                (2, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
                (2, false) => (MOUSEEVENTF_MIDDLEUP, 0),
                (3, true) => (MOUSEEVENTF_XDOWN, XBUTTON1 as i32),
                (3, false) => (MOUSEEVENTF_XUP, XBUTTON1 as i32),
                (4, true) => (MOUSEEVENTF_XDOWN, XBUTTON2 as i32),
                (4, false) => (MOUSEEVENTF_XUP, XBUTTON2 as i32),
                _ => return,
            };
            if down {
                self.held_buttons.insert(button);
            } else {
                self.held_buttons.remove(&button);
            }
            self.send_mouse(flags, 0, 0, data);
        }

        pub fn scroll(&mut self, dx: i32, dy: i32) {
            if dy != 0 {
                self.send_mouse(MOUSEEVENTF_WHEEL, 0, 0, dy);
            }
            if dx != 0 {
                self.send_mouse(MOUSEEVENTF_HWHEEL, 0, 0, dx);
            }
        }

        pub fn key(&mut self, hid: u16, down: bool) {
            let Some((scan, extended)) = hid_to_win(hid) else { return };
            let mut flags = KEYEVENTF_SCANCODE;
            if extended {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            if !down {
                flags |= KEYEVENTF_KEYUP;
            }
            if down {
                self.held_keys.insert(hid);
            } else {
                self.held_keys.remove(&hid);
            }
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
            };
            let sent = unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
            self.note_sent(sent);
        }

        /// Let go of everything, so nothing stays "stuck" when the pointer leaves.
        pub fn release_all(&mut self) {
            for hid in self.held_keys.clone() {
                self.key(hid, false);
            }
            for b in self.held_buttons.clone() {
                self.button(b, false);
            }
            self.restore_pointer();
        }
    }
}

#[cfg(not(windows))]
mod dry {
    use crate::common::log;

    pub struct Injector {
        moves: u64,
        last: (i32, i32),
    }

    impl Injector {
        pub fn new() -> Self {
            Injector { moves: 0, last: (0, 0) }
        }

        pub fn screen_size(&self) -> (i32, i32) {
            let parse = |k: &str, d: i32| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
            (parse("EDGELINK_TEST_WIDTH", 1920), parse("EDGELINK_TEST_HEIGHT", 1080))
        }

        pub fn scale(&self) -> f64 {
            std::env::var("EDGELINK_TEST_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0)
        }

        pub fn entered(&mut self) {
            log(format!("[test client] pointer entered at {:?}", self.last));
        }

        pub fn move_to(&mut self, x: i32, y: i32) {
            self.moves += 1;
            self.last = (x, y);
            if self.moves % 25 == 0 {
                log(format!("[test client] {} moves, pointer at ({x}, {y})", self.moves));
            }
        }

        pub fn button(&mut self, button: u8, down: bool) {
            log(format!("[test client] button {button} {}", if down { "down" } else { "up" }));
        }

        pub fn scroll(&mut self, dx: i32, dy: i32) {
            log(format!("[test client] scroll dx={dx} dy={dy}"));
        }

        pub fn key(&mut self, hid: u16, down: bool) {
            log(format!("[test client] key hid={hid:#04x} {}", if down { "down" } else { "up" }));
        }

        pub fn release_all(&mut self) {
            log(format!("[test client] left the screen at {:?} after {} moves", self.last, self.moves));
        }
    }
}
