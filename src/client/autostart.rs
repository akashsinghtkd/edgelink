//! Start EdgeLink when the user signs in to Windows.
//!
//! Installed with the installer: the HKCU Run key (no admin needed).
//! Installed from the Microsoft Store: the package's startup task, which the
//! user switches on and off in Settings › Apps › Startup (registry writes from
//! Store apps don't reach the real Run key).

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const NO_WINDOW: u32 = 0x0800_0000;

    fn reg(args: &[&str]) -> Option<String> {
        let out = Command::new("reg").args(args).creation_flags(NO_WINDOW).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).to_string())
    }

    fn exe() -> String {
        std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
    }

    /// On, and pointing at this copy of EdgeLink.
    pub fn enabled() -> bool {
        reg(&["query", KEY, "/v", "EdgeLink"])
            .map(|s| s.to_lowercase().contains(&exe().to_lowercase()))
            .unwrap_or(false)
    }

    /// Installed from the Microsoft Store (running with a package identity).
    pub fn packaged() -> bool {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentPackageFullName(len: *mut u32, name: *mut u16) -> i32;
        }
        const APPMODEL_ERROR_NO_PACKAGE: i32 = 15700;
        let mut len = 0u32;
        unsafe { GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) != APPMODEL_ERROR_NO_PACKAGE }
    }

    /// Store copy: open the Settings page where startup apps are switched on and off.
    pub fn open_settings() {
        let _ = Command::new("explorer").arg("ms-settings:startupapps").creation_flags(NO_WINDOW).spawn();
    }

    pub fn set(on: bool) -> bool {
        if on {
            let value = format!("\"{}\" client --background", exe());
            reg(&["add", KEY, "/v", "EdgeLink", "/t", "REG_SZ", "/d", &value, "/f"]).is_some()
        } else {
            reg(&["delete", KEY, "/v", "EdgeLink", "/f"]).is_some() || !enabled()
        }
    }
}

#[cfg(not(windows))]
mod imp {
    // The Mac app manages its own login item; the client is Windows-only in practice.
    use std::sync::atomic::{AtomicBool, Ordering};
    static ON: AtomicBool = AtomicBool::new(false);
    pub fn enabled() -> bool {
        ON.load(Ordering::Relaxed)
    }
    pub fn set(on: bool) -> bool {
        ON.store(on, Ordering::Relaxed);
        true
    }
    pub fn packaged() -> bool {
        std::env::var_os("EDGELINK_TEST_PACKAGED").is_some()
    }
    pub fn open_settings() {}
}

pub use imp::{enabled, open_settings, packaged, set};
