//! The one-time "Allow this host?" popup.

#[cfg(windows)]
pub fn ask_allow(host_name: &str, ip: &str, this_name: &str, code: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDYES, MB_ICONQUESTION, MB_SETFOREGROUND, MB_SYSTEMMODAL, MB_TOPMOST, MB_YESNO,
    };
    let text = format!(
        "\"{host_name}\" ({ip}) wants to share its mouse and keyboard with this computer ({this_name}).\n\n\
         Check that \"{host_name}\" shows the same code:   {}  {}\n\n\
         Allow it? If you click Yes, it will reconnect automatically in the future.",
        &code[..3],
        &code[3..]
    );
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (t, c) = (wide(&text), wide("EdgeLink"));
    let r = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            t.as_ptr(),
            c.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND | MB_SYSTEMMODAL,
        )
    };
    r == IDYES
}

#[cfg(target_os = "macos")]
pub fn ask_allow(host_name: &str, ip: &str, this_name: &str, code: &str) -> bool {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        "display dialog \"\\\"{}\\\" ({}) wants to share its mouse and keyboard with this computer ({}).\\n\\nCheck that it shows the same code:   {}  {}\\n\\nAllow it? If you click Yes, it will reconnect automatically in the future.\" \
         buttons {{\"No\", \"Yes\"}} default button \"Yes\" with title \"EdgeLink\" with icon caution",
        esc(host_name),
        esc(ip),
        esc(this_name),
        &code[..3],
        &code[3..]
    );
    std::process::Command::new("osascript")
        .args(["-e", &script])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("Yes"))
        .unwrap_or(false)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn ask_allow(host_name: &str, ip: &str, _this_name: &str, code: &str) -> bool {
    use std::io::BufRead;
    println!("Allow \"{host_name}\" ({ip}) to control this computer? Code {code}. [y/N]");
    let mut line = String::new();
    let _ = std::io::stdin().lock().read_line(&mut line);
    line.trim().eq_ignore_ascii_case("y")
}
