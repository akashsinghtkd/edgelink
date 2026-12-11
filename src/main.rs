// Windows: no console window in release builds unless EdgeLink is started from a terminal.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod client;
mod clip;
mod common;
mod discovery;
mod keymap;
mod protocol;
mod secure;

#[cfg(target_os = "macos")]
mod host;

use common::log;
use protocol::*;
use std::net::TcpStream;
use std::time::Duration;

const USAGE: &str = "EdgeLink - share one mouse and keyboard across computers

usage:
  edgelink host                 share this computer's mouse and keyboard (macOS)
  edgelink client               let a host control this computer
  edgelink client --auto-accept accept hosts without asking (testing only)
  edgelink autostart on|off     start the client at sign-in (Windows)
  edgelink test-host <ip>       send a short scripted session to a client (testing)

With no arguments: host on macOS, client elsewhere.";

fn main() {
    #[cfg(windows)]
    attach_parent_console();

    let args: Vec<String> = std::env::args().collect();
    let default_mode = if cfg!(target_os = "macos") { "host" } else { "client" };
    let mode = args.get(1).map(|s| s.as_str()).filter(|s| !s.starts_with("--")).unwrap_or(default_mode);
    match mode {
        "host" => run_host(),
        "client" => client::run(client::Options { auto_accept: args.iter().any(|a| a == "--auto-accept") }),
        "autostart" => autostart(args.get(2).map(|s| s.as_str())),
        "test-host" => match args.get(2) {
            Some(ip) => test_host(ip),
            None => eprintln!("{USAGE}"),
        },
        _ => eprintln!("{USAGE}"),
    }
}

#[cfg(target_os = "macos")]
fn run_host() {
    host::run();
}

#[cfg(not(target_os = "macos"))]
fn run_host() {
    eprintln!("Host mode is macOS-only in this version.");
}

/// When built as a GUI app on Windows, still print logs if launched from a terminal.
#[cfg(windows)]
fn attach_parent_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(pid: u32) -> i32;
    }
    unsafe {
        AttachConsole(u32::MAX);
    }
}

/// Start (or stop starting) the client when the user signs in to Windows.
#[cfg(windows)]
fn autostart(arg: Option<&str>) {
    use std::os::windows::process::CommandExt;
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    let mut cmd = std::process::Command::new("reg");
    match arg {
        Some("on") => {
            cmd.args(["add", KEY, "/v", "EdgeLink", "/t", "REG_SZ", "/d", &format!("\"{exe}\" client"), "/f"]);
        }
        Some("off") => {
            cmd.args(["delete", KEY, "/v", "EdgeLink", "/f"]);
        }
        _ => {
            eprintln!("usage: edgelink autostart on|off");
            return;
        }
    }
    let ok = cmd.creation_flags(0x0800_0000).status().map(|s| s.success()).unwrap_or(false);
    log(if ok { format!("autostart {}: {exe}", arg.unwrap_or_default()) } else { "could not change autostart".into() });
}

#[cfg(not(windows))]
fn autostart(_arg: Option<&str>) {
    eprintln!("On macOS, use the \"Start at login\" switch in the EdgeLink window.");
}

/// Plays a short scripted session against a client, to test without real input.
fn test_host(ip: &str) {
    let run = || -> std::io::Result<()> {
        let s = TcpStream::connect((ip, CONTROL_PORT))?;
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(Duration::from_secs(120)))?;
        let secure::Session { mut reader, mut writer, code, .. } = secure::handshake(&s, true)?;
        log(format!("encrypted channel up, pairing code {code}"));
        writer.send(&Msg::Hello { host_id: "test-host".into(), host_name: "EdgeLink test".into(), proof: None })?;
        let (w, h) = match reader.recv()? {
            Msg::Welcome { name, os, width, height, new_secret, .. } => {
                log(format!("accepted by \"{name}\" ({os}), screen {width}x{height}, new pairing: {}", new_secret.is_some()));
                (width, height)
            }
            other => {
                log(format!("not accepted: {other:?}"));
                return Ok(());
            }
        };
        writer.send(&Msg::Enter { x: 0, y: h / 2 })?;
        for i in 0..100 {
            writer.send(&Msg::Move { x: i * (w / 200), y: h / 2 })?;
            std::thread::sleep(Duration::from_millis(5));
        }
        for m in [
            Msg::Button { button: 0, down: true },
            Msg::Button { button: 0, down: false },
            Msg::Scroll { dx: 0, dy: -120 },
            Msg::Key { hid: 0x04, down: true },
            Msg::Key { hid: 0x04, down: false },
            Msg::Ping,
        ] {
            writer.send(&m)?;
        }
        match reader.recv()? {
            Msg::Pong => log("got Pong"),
            other => log(format!("unexpected {other:?}")),
        }
        writer.send(&Msg::Leave)?;
        log("test session finished");
        Ok(())
    };
    if let Err(e) = run() {
        log(format!("test failed: {e}"));
    }
}
