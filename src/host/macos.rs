//! Small macOS helpers: show/hide the app's windows natively, run code on
//! the main thread, and start at login with a LaunchAgent.

use crate::common::log;
use std::ffi::{c_char, c_void};
use std::path::PathBuf;

type Id = *mut c_void;
type Sel = *mut c_void;

#[link(name = "objc")]
extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
}

unsafe fn send0(obj: Id, sel: &str) -> Id {
    let f: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
    let s = std::ffi::CString::new(sel).unwrap();
    f(obj, sel_registerName(s.as_ptr()))
}

unsafe fn send_id(obj: Id, sel: &str, arg: Id) -> Id {
    let f: extern "C" fn(Id, Sel, Id) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
    let s = std::ffi::CString::new(sel).unwrap();
    f(obj, sel_registerName(s.as_ptr()), arg)
}

unsafe fn send_usize(obj: Id, sel: &str, arg: usize) -> Id {
    let f: extern "C" fn(Id, Sel, usize) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
    let s = std::ffi::CString::new(sel).unwrap();
    f(obj, sel_registerName(s.as_ptr()), arg)
}

unsafe fn send_bool(obj: Id, sel: &str, arg: bool) {
    let f: extern "C" fn(Id, Sel, bool) = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
    let s = std::ffi::CString::new(sel).unwrap();
    f(obj, sel_registerName(s.as_ptr()), arg)
}

unsafe fn windows() -> Vec<Id> {
    let app = send0(objc_getClass(c"NSApplication".as_ptr()), "sharedApplication");
    let list = send0(app, "windows");
    let count = send0(list, "count") as usize;
    (0..count).map(|i| send_usize(list, "objectAtIndex:", i)).collect()
}

/// Hide all app windows. Main thread only.
pub fn hide_windows() {
    unsafe {
        for w in windows() {
            send_id(w, "orderOut:", std::ptr::null_mut());
        }
    }
}

/// Bring the app's windows to the front. Main thread only.
pub fn show_windows() {
    unsafe {
        let app = send0(objc_getClass(c"NSApplication".as_ptr()), "sharedApplication");
        for w in windows() {
            send_id(w, "makeKeyAndOrderFront:", std::ptr::null_mut());
        }
        send_bool(app, "activateIgnoringOtherApps:", true);
    }
}

extern "C" fn trampoline(ctx: *mut c_void) {
    let f: Box<Box<dyn FnOnce()>> = unsafe { Box::from_raw(ctx as *mut Box<dyn FnOnce()>) };
    f();
}

/// Run `f` on the main thread (asynchronously).
pub fn on_main<F: FnOnce() + Send + 'static>(f: F) {
    let boxed: Box<Box<dyn FnOnce()>> = Box::new(Box::new(f));
    unsafe { dispatch_async_f(&_dispatch_main_q as *const c_void, Box::into_raw(boxed) as *mut c_void, trampoline) };
}

// ---------- start at login ----------

const AGENT_LABEL: &str = "com.edgelink.app";

fn agent_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join("Library/LaunchAgents").join(format!("{AGENT_LABEL}.plist")))
}

pub fn login_item_enabled() -> bool {
    agent_path().map(|p| p.exists()).unwrap_or(false)
}

/// Takes effect at the next login (it does not start a second copy now).
pub fn set_login_item(on: bool) {
    let Some(path) = agent_path() else { return };
    if !on {
        let _ = std::fs::remove_file(&path);
        log("start at login: off");
        return;
    }
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    let log_path = dirs::home_dir().map(|h| h.join("Library/Logs/EdgeLink.log").display().to_string()).unwrap_or_default();
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{AGENT_LABEL}</string>
  <key>ProgramArguments</key>
  <array><string>{}</string><string>host</string><string>--background</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ProcessType</key><string>Interactive</string>
  <key>StandardOutPath</key><string>{}</string>
  <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
        esc(&exe),
        esc(&log_path),
        esc(&log_path)
    );
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match std::fs::write(&path, plist) {
        Ok(()) => log(format!("start at login: on ({})", path.display())),
        Err(e) => log(format!("start at login: could not write {}: {e}", path.display())),
    }
}
