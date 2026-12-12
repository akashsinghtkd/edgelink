// Windows: no console window in release builds unless EdgeLink is started from a terminal.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod client;
mod clip;
mod common;
mod discovery;
mod files;
mod files_ui;
mod keymap;
mod protocol;
mod secure;
mod theme;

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
  edgelink client --background  start with only the tray icon showing
  edgelink client --headless    no window or tray icon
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
        "client" => client::run(client::Options {
            auto_accept: args.iter().any(|a| a == "--auto-accept"),
            background: args.iter().any(|a| a == "--background"),
            headless: args.iter().any(|a| a == "--headless"),
        }),
        "autostart" => autostart(args.get(2).map(|s| s.as_str())),
        "test-host" => match args.get(2) {
            Some(ip) => test_host(ip, args.get(3).filter(|a| *a == "--send").and(args.get(4)).map(String::as_str)),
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

/// `edgelink autostart on|off`: start EdgeLink when the user signs in (Windows).
fn autostart(arg: Option<&str>) {
    let on = match arg {
        Some("on") => true,
        Some("off") => false,
        _ => {
            eprintln!("usage: edgelink autostart on|off");
            return;
        }
    };
    if cfg!(target_os = "macos") {
        eprintln!("On macOS, use the \"Start at login\" switch in the EdgeLink window.");
        return;
    }
    let ok = client::autostart::set(on);
    log(if ok { format!("autostart {}", if on { "on" } else { "off" }) } else { "could not change autostart".into() });
}

/// Plays a short scripted session against a client, to test without real input.
/// With `send`, also sends that file or folder and waits for files coming back.
fn test_host(ip: &str, send: Option<&str>) {
    let run = || -> std::io::Result<()> {
        let s = TcpStream::connect((ip, CONTROL_PORT))?;
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(Duration::from_secs(120)))?;
        let secure::Session { mut reader, mut writer, code, .. } = secure::handshake(&s, true)?;
        log(format!("encrypted channel up, pairing code {code}"));
        writer.send(&Msg::Hello { host_id: "test-host".into(), host_name: "EdgeLink test".into(), proof: None, features: protocol::features() })?;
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
        if let Some(path) = send {
            test_files(reader, writer, path)?;
        }
        log("test session finished");
        Ok(())
    };
    if let Err(e) = run() {
        log(format!("test failed: {e}"));
    }
}

/// Send `path` to the client, and save whatever it sends back, until both are done.
fn test_files(mut reader: secure::SecureReader, writer: secure::SecureWriter, path: &str) -> std::io::Result<()> {
    use files::{Incoming, Outcome, State, Transfers};
    use std::sync::{Arc, Mutex};
    let writer = Arc::new(Mutex::new(writer));
    let w = writer.clone();
    let transfers = Arc::new(Transfers::default());
    let link = files::Link { send: Box::new(move |m| w.lock().unwrap().send(&m).is_ok()), backlog: None };
    let started = std::time::Instant::now();
    files::spawn_send(vec![path.into()], false, "client".into(), transfers.clone(), link);
    let mut incoming = Incoming::new("client", transfers.clone());
    reader.set_timeout(Some(Duration::from_millis(500)));
    let expect_back = std::env::var_os("EDGELINK_TEST_EXPECT_BACK").is_some();
    while started.elapsed() < Duration::from_secs(60) {
        if let Ok(m) = reader.recv() {
            if let Outcome::Refuse(batch, reason) = incoming.handle(&m) {
                writer.lock().unwrap().send(&Msg::FilesCancel { batch, reason })?;
            }
        }
        let list = transfers.snapshot();
        let out_done = list.iter().any(|t| t.dir == files::Dir::Out && t.state != State::Active);
        let in_done = list.iter().any(|t| t.dir == files::Dir::In && t.state != State::Active);
        if out_done && (in_done || !expect_back) {
            break;
        }
    }
    for t in transfers.snapshot() {
        log(format!("transfer {:?} {} {}/{} bytes: {:?} saved={:?}", t.dir, t.label, t.done, t.total, t.state, t.saved));
    }
    Ok(())
}
