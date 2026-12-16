//! Host: finds clients, connects (asking them once), keeps approved ones
//! connected, and forwards this machine's mouse and keyboard to them.

mod arrange;
pub mod capture;
pub mod layout;
mod macos;
mod remote;

mod ui;

use crate::clip::{log_clip, Clip, ClipSync};
use crate::common::{device_name, load, log, random_hex, save};
use crate::discovery::spawn_listener;
use crate::files::{self, Incoming, Outcome, Transfers};
use crate::protocol::*;
use crate::secure;
use layout::LRect;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const STATE_FILE: &str = "host.json";
/// A device is "online" if it announced itself within this long.
const ONLINE_FOR: Duration = Duration::from_secs(7);

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Right,
    Left,
    Above,
    Below,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct SavedDevice {
    pub name: String,
    pub os: String,
    pub secret: String,
    /// Older versions placed devices by side; used only until arranged.
    #[serde(default = "default_side")]
    pub side: Side,
    /// Top-left corner in the arrangement (macOS points), once arranged.
    #[serde(default)]
    pub pos: Option<(f64, f64)>,
    /// Screen size in real pixels, as last reported by the device.
    #[serde(default)]
    pub px: (i32, i32),
    /// Display scaling (1.0 = 100%, 1.5 = 150%).
    #[serde(default = "one")]
    pub scale: f64,
}

fn default_side() -> Side {
    Side::Right
}

fn one() -> f64 {
    1.0
}

impl SavedDevice {
    /// Size in layout units (logical pixels).
    pub fn logical_size(&self) -> (f64, f64) {
        let s = if self.scale > 0.1 { self.scale } else { 1.0 };
        let (w, h) = if self.px.0 > 0 { self.px } else { (1920, 1080) };
        (w as f64 / s, h as f64 / s)
    }
}

#[derive(Serialize, Deserialize, Default)]
pub struct HostState {
    pub id: String,
    pub devices: HashMap<String, SavedDevice>,
    /// Shared clipboard is on unless switched off.
    #[serde(default)]
    pub clipboard_off: bool,
    /// A device whose mouse and keyboard are in charge instead of this Mac's.
    #[serde(default)]
    pub controller: Option<String>,
}

#[derive(Clone)]
pub struct Discovered {
    pub name: String,
    pub os: String,
    pub ip: IpAddr,
    pub port: u16,
    pub last_seen: Instant,
}

#[derive(Clone, PartialEq)]
pub enum Status {
    Idle,
    /// Connecting; carries the pairing code while waiting for first approval.
    Requesting(Option<String>),
    Connected,
    Declined,
    /// A saved device answered without proving it is the same device
    /// (it was reset, or something is impersonating it). Needs a manual Connect.
    NeedsApproval,
    Failed(String),
}

pub struct Conn {
    pub tx: Sender<Msg>,
    pub width: i32,
    pub height: i32,
    pub generation: u64,
    /// The device supports the shared clipboard.
    pub clip: bool,
    /// The device can send and receive files.
    pub files: bool,
    /// The device's mouse and keyboard can drive this Mac.
    pub control: bool,
    /// File data: written only when no input is waiting, so the pointer never lags.
    pub bulk: Sender<Msg>,
    /// Messages queued on `bulk` and not yet written.
    pub bulk_n: Arc<AtomicUsize>,
}

/// Last thing shared through the clipboard, for the UI.
#[derive(Clone)]
pub struct ClipEvent {
    pub what: String,
    /// "to Office-PC" / "from Office-PC"
    pub direction: String,
    pub at: Instant,
}

pub struct Host {
    pub name: String,
    pub state: Mutex<HostState>,
    pub discovered: Mutex<HashMap<String, Discovered>>,
    pub status: Mutex<HashMap<String, Status>>,
    pub conns: Mutex<HashMap<String, Conn>>,
    last_attempt: Mutex<HashMap<String, Instant>>,
    /// Devices the user disconnected by hand; not auto-reconnected until Connect is clicked.
    paused: Mutex<std::collections::HashSet<String>>,
    next_generation: AtomicU64,
    /// Set by the capture thread once the event tap is running.
    pub capture_ok: AtomicBool,
    /// Name of the device currently being controlled, for the UI.
    pub controlling: Mutex<Option<String>>,
    clip: OnceLock<ClipSync>,
    pub clip_last: Mutex<Option<ClipEvent>>,
    /// Files sent and received, for the window.
    pub transfers: Arc<Transfers>,
}

impl Host {
    /// Every saved device's rectangle in the arrangement. Devices never
    /// arranged get a default spot (from their old "side", else right).
    pub fn arrangement(&self) -> Vec<(String, LRect)> {
        let macs = capture::mac_displays();
        let st = self.state.lock().unwrap();
        let mut ids: Vec<&String> = st.devices.keys().collect();
        ids.sort();
        let mut placed: Vec<(String, LRect)> = Vec::new();
        // Arranged devices first, so defaults avoid them.
        for pass in [true, false] {
            for id in &ids {
                let d = &st.devices[*id];
                if d.pos.is_some() != pass {
                    continue;
                }
                let (w, h) = d.logical_size();
                let others: Vec<LRect> = placed.iter().map(|(_, r)| *r).collect();
                let r = match d.pos {
                    Some((x, y)) => {
                        let r = LRect { x, y, w, h };
                        // Displays may have been rearranged in macOS since: keep it valid.
                        let touches = macs.iter().any(|m| layout::shared_edge(m, &r).is_some());
                        let clashes = macs.iter().chain(others.iter()).any(|o| r.overlaps(o));
                        if touches && !clashes {
                            r
                        } else {
                            layout::snap(r, &macs, &others)
                        }
                    }
                    None => legacy_position(d.side, (w, h), &macs, &others),
                };
                placed.push(((*id).clone(), r));
            }
        }
        placed
    }

    pub fn clipboard_on(&self) -> bool {
        !self.state.lock().unwrap().clipboard_off
    }

    pub fn set_clipboard(&self, on: bool) {
        {
            let mut st = self.state.lock().unwrap();
            st.clipboard_off = !on;
            save(STATE_FILE, &*st);
        }
        for c in self.conns.lock().unwrap().values().filter(|c| c.clip) {
            let _ = c.tx.send(Msg::ClipConfig { enabled: on });
        }
        log(format!("clipboard sharing {}", if on { "on" } else { "off" }));
    }

    fn device_name(&self, id: &str) -> String {
        self.state.lock().unwrap().devices.get(id).map(|d| d.name.clone()).unwrap_or_else(|| id.to_string())
    }

    /// Send a copy to every connected device that supports it, except `skip`.
    fn share_clip(&self, c: &Clip, skip: Option<&str>) {
        if !self.clipboard_on() {
            return;
        }
        let msg = c.to_msg();
        let mut names = Vec::new();
        for (id, conn) in self.conns.lock().unwrap().iter() {
            if conn.clip && Some(id.as_str()) != skip && conn.tx.send(msg.clone()).is_ok() {
                names.push(id.clone());
            }
        }
        if !names.is_empty() {
            let to: Vec<String> = names.iter().map(|id| self.device_name(id)).collect();
            log_clip(&format!("sent to {}:", to.join(", ")), c);
            *self.clip_last.lock().unwrap() =
                Some(ClipEvent { what: c.describe(), direction: format!("to {}", to.join(", ")), at: Instant::now() });
        }
    }

    /// Send files and folders to a connected device. False if it can't take them.
    pub fn send_files(&self, id: &str, paths: Vec<std::path::PathBuf>) -> bool {
        let (tx, bulk, n) = match self.conns.lock().unwrap().get(id) {
            Some(c) if c.files => (c.tx.clone(), c.bulk.clone(), c.bulk_n.clone()),
            _ => return false,
        };
        let link = files::Link {
            send: Box::new(move |m| {
                // Keep only a few chunks queued, so Cancel is quick and memory stays small.
                let waited = Instant::now();
                while n.load(Ordering::Relaxed) > 4 {
                    if waited.elapsed() > Duration::from_secs(20) {
                        return false; // the writer is gone or stuck
                    }
                    thread::sleep(Duration::from_millis(2));
                }
                if n.fetch_add(1, Ordering::Relaxed) == 0 {
                    let _ = tx.send(Msg::Ping); // wake the writer
                }
                if bulk.send(m).is_err() {
                    n.fetch_sub(1, Ordering::Relaxed);
                    return false;
                }
                true
            }),
            backlog: None,
        };
        files::spawn_send(paths, false, self.device_name(id), self.transfers.clone(), link);
        true
    }

    /// The device whose mouse and keyboard are in charge, if not this Mac's.
    pub fn controller(&self) -> Option<String> {
        self.state.lock().unwrap().controller.clone()
    }

    /// Choose whose mouse and keyboard are used: a device id, or None for this Mac.
    pub fn set_controller(&self, id: Option<String>) {
        let old = {
            let mut st = self.state.lock().unwrap();
            if st.controller == id {
                return;
            }
            let old = std::mem::replace(&mut st.controller, id.clone());
            save(STATE_FILE, &*st);
            old
        };
        if let Some(o) = &old {
            remote::release(o);
            self.send_role(o);
        }
        if let Some(n) = &id {
            // The Mac's own pointer may be on that device right now: bring it home.
            if self.controlling.lock().unwrap().is_some() {
                capture::release();
            }
            self.send_role(n);
        }
        log(match &id {
            Some(n) => format!("mouse and keyboard: {} is in charge", self.device_name(n)),
            None => "mouse and keyboard: this Mac is in charge".into(),
        });
    }

    /// The device's screen in the arrangement and its size in pixels.
    fn device_geometry(&self, id: &str) -> Option<(LRect, (f64, f64))> {
        let px = self.conns.lock().unwrap().get(id).map(|c| (c.width as f64, c.height as f64))?;
        let rect = self.arrangement().into_iter().find(|(d, _)| d == id)?.1;
        Some((rect, px))
    }

    /// Tell a device whether it is in charge, and where its screen meets the Mac's.
    fn send_role(&self, id: &str) {
        let controller = self.controller().as_deref() == Some(id);
        let edges = if controller { self.device_geometry(id).map(|(r, px)| remote::edges(&r, px)).unwrap_or_default() } else { vec![] };
        if let Some(c) = self.conns.lock().unwrap().get(id).filter(|c| c.control) {
            let _ = c.tx.send(Msg::Role { controller, edges });
        }
    }

    pub fn set_position(&self, id: &str, x: f64, y: f64) {
        let mut st = self.state.lock().unwrap();
        if let Some(d) = st.devices.get_mut(id) {
            d.pos = Some((x, y));
        }
        save(STATE_FILE, &*st);
        drop(st);
        if self.controller().as_deref() == Some(id) {
            self.send_role(id); // the shared edge moved
        }
    }

    pub fn disconnect(&self, id: &str) {
        self.paused.lock().unwrap().insert(id.to_string());
        // Dropping the sender stops the writer, which closes the socket.
        self.conns.lock().unwrap().remove(id);
        self.status.lock().unwrap().insert(id.to_string(), Status::Idle);
    }

    /// Disconnect and stop trusting this device; it will ask again next time.
    pub fn forget(&self, id: &str) {
        self.disconnect(id);
        self.paused.lock().unwrap().remove(id);
        let mut st = self.state.lock().unwrap();
        st.devices.remove(id);
        save(STATE_FILE, &*st);
    }

    pub fn is_saved(&self, id: &str) -> bool {
        self.state.lock().unwrap().devices.contains_key(id)
    }

    /// Start connecting to a discovered device (no-op if busy or connected).
    /// `manual` means the user clicked Connect, which may pair afresh.
    pub fn connect(self: &Arc<Self>, id: &str, manual: bool) {
        if manual {
            self.paused.lock().unwrap().remove(id);
        }
        {
            let mut status = self.status.lock().unwrap();
            if matches!(status.get(id), Some(Status::Requesting(_)) | Some(Status::Connected)) {
                return;
            }
            status.insert(id.to_string(), Status::Requesting(None));
        }
        self.last_attempt.lock().unwrap().insert(id.to_string(), Instant::now());
        let host = self.clone();
        let id = id.to_string();
        thread::spawn(move || {
            let result = host.run_connection(&id, manual);
            let mut status = host.status.lock().unwrap();
            match result {
                Ok(()) => {
                    if status.get(&id) == Some(&Status::Connected) {
                        status.insert(id.clone(), Status::Idle);
                    }
                }
                Err(e) => {
                    log(format!("device {id}: {e}"));
                    if !matches!(status.get(&id), Some(Status::Declined) | Some(Status::NeedsApproval)) {
                        status.insert(id.clone(), Status::Failed(e));
                    }
                }
            }
        });
    }

    fn run_connection(self: &Arc<Self>, id: &str, manual: bool) -> Result<(), String> {
        let d = self.discovered.lock().unwrap().get(id).cloned().ok_or("device is not on the network")?;
        let saved_secret = self.state.lock().unwrap().devices.get(id).map(|s| s.secret.clone());
        let host_id = self.state.lock().unwrap().id.clone();
        let addr = SocketAddr::new(d.ip, d.port);
        log(format!("connecting to \"{}\" at {addr}", d.name));

        let s = TcpStream::connect_timeout(&addr, Duration::from_secs(4)).map_err(|e| format!("cannot reach it: {e}"))?;
        s.set_nodelay(true).ok();
        s.set_read_timeout(Some(Duration::from_secs(10))).ok();
        let secure::Session { mut reader, mut writer, transcript, code } =
            secure::handshake(&s, true).map_err(|e| format!("secure handshake failed: {e}"))?;
        // Long timeout: the user may be reading the popup on the other screen.
        reader.set_timeout(Some(Duration::from_secs(120)));
        let proof = saved_secret.as_deref().map(|sec| secure::proof(sec, "host", &transcript));
        // `manual` too: a saved device that was reset asks for approval again.
        if saved_secret.is_none() || manual {
            self.status.lock().unwrap().insert(id.to_string(), Status::Requesting(Some(code.clone())));
            log(format!("asking \"{}\" for approval, code {code}", d.name));
        }
        writer.send(&Msg::Hello { host_id, host_name: self.name.clone(), proof, features: features() }).map_err(|e| e.to_string())?;

        let (width, height, clip, can_files, can_control) = match reader.recv().map_err(|e| format!("no answer: {e}"))? {
            Msg::Welcome { name, os, width, height, scale, new_secret, proof, clipboard, features, .. } => {
                let secret = match (new_secret, proof, &saved_secret) {
                    // Already trusted: the device must prove it is the same one.
                    (None, Some(p), Some(sec)) if secure::verify(sec, "client", &transcript, &p) => sec.clone(),
                    // Freshly approved on the device (the user saw the code there).
                    (Some(new), _, None) => new,
                    (Some(new), _, Some(_)) if manual => new,
                    (Some(_), _, Some(_)) => {
                        self.status.lock().unwrap().insert(id.to_string(), Status::NeedsApproval);
                        return Err("device no longer recognises this Mac; click Connect to approve it again".into());
                    }
                    _ => {
                        self.status.lock().unwrap().insert(id.to_string(), Status::NeedsApproval);
                        return Err("device could not prove it is the same device".into());
                    }
                };
                let mut st = self.state.lock().unwrap();
                let prev = st.devices.get(id);
                let side = prev.map(|x| x.side).unwrap_or(Side::Right);
                let pos = prev.and_then(|x| x.pos);
                let scale = if scale > 0.1 { scale } else { 1.0 };
                st.devices.insert(id.to_string(), SavedDevice { name, os, secret, side, pos, px: (width, height), scale });
                save(STATE_FILE, &*st);
                let has = |f: &str| features.iter().any(|x| x == f);
                (width, height, clipboard, has(FEATURE_FILES), has(FEATURE_CONTROL))
            }
            Msg::Rejected { reason } => {
                self.status.lock().unwrap().insert(id.to_string(), Status::Declined);
                return Err(format!("declined: {reason}"));
            }
            other => return Err(format!("unexpected reply {other:?}")),
        };

        reader.set_timeout(Some(Duration::from_secs(10)));
        let (tx, rx) = mpsc::channel::<Msg>();
        let (bulk, bulk_rx) = mpsc::channel::<Msg>();
        let bulk_n = Arc::new(AtomicUsize::new(0));
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        self.conns.lock().unwrap().insert(
            id.to_string(),
            Conn { tx: tx.clone(), width, height, generation, clip, files: can_files, control: can_control, bulk, bulk_n: bulk_n.clone() },
        );
        let reply = tx.clone();
        if clip {
            let _ = tx.send(Msg::ClipConfig { enabled: self.clipboard_on() });
        }
        drop(tx);
        self.send_role(id);
        self.status.lock().unwrap().insert(id.to_string(), Status::Connected);
        log(format!("connected to \"{}\" ({width}x{height}), encrypted", d.name));
        if let Some(path) = std::env::var_os("EDGELINK_TEST_SEND") {
            // Testing: send a file as soon as the device connects.
            let (host, id) = (self.clone(), id.to_string());
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(1));
                host.send_files(&id, vec![path.into()]);
            });
        }

        // Writer: input first, file data when no input is waiting; a ping when idle
        // so dead links are noticed.
        let writer_thread = thread::spawn(move || {
            let mut quiet_since = Instant::now();
            loop {
                let m = match rx.try_recv() {
                    Ok(m) => m,
                    Err(mpsc::TryRecvError::Disconnected) => break,
                    Err(mpsc::TryRecvError::Empty) => match bulk_rx.try_recv() {
                        Ok(m) => {
                            bulk_n.fetch_sub(1, Ordering::Relaxed);
                            m
                        }
                        Err(_) => {
                            // Nothing queued. Senders of file data wake us with a Ping.
                            let wait = Duration::from_secs(2).saturating_sub(quiet_since.elapsed());
                            match rx.recv_timeout(wait.max(Duration::from_millis(1))) {
                                Ok(m) => m,
                                Err(RecvTimeoutError::Timeout) => Msg::Ping,
                                Err(RecvTimeoutError::Disconnected) => break,
                            }
                        }
                    },
                };
                if matches!(m, Msg::Ping) {
                    if quiet_since.elapsed() < Duration::from_millis(500) {
                        continue; // a wake-up, and the link was busy anyway
                    }
                }
                quiet_since = Instant::now();
                if writer.send(&m).is_err() {
                    break;
                }
            }
            writer.shutdown();
        });

        // Reader: pongs and clipboard copies come back; an error means the link is gone.
        reader.set_timeout(Some(Duration::from_secs(15)));
        let mut incoming = Incoming::new(&d.name, self.transfers.clone());
        while let Ok(m) = reader.recv() {
            match incoming.handle(&m) {
                Outcome::NotMine => {}
                Outcome::Handled | Outcome::ClipReady(_) => continue,
                Outcome::Refuse(batch, reason) => {
                    let _ = reply.send(Msg::FilesCancel { batch, reason });
                    continue;
                }
            }
            // The device's own mouse and keyboard, when it is in charge.
            let in_charge = || self.controller().as_deref() == Some(id);
            match m {
                Msg::SetRole { controller } => {
                    if controller {
                        self.set_controller(Some(id.to_string()));
                    } else if in_charge() {
                        self.set_controller(None);
                    }
                    continue;
                }
                Msg::Cross { side, x, y } if in_charge() => {
                    if let Some((rect, px)) = self.device_geometry(id) {
                        remote::cross(id, rect, px, side, x, y);
                    }
                    continue;
                }
                Msg::RMove { dx, dy } => {
                    if let Some(back) = remote::rmove(id, dx, dy) {
                        let _ = reply.send(back);
                    }
                    continue;
                }
                Msg::Button { button, down } => {
                    remote::button(id, button, down);
                    continue;
                }
                Msg::Scroll { dx, dy } => {
                    remote::scroll(id, dx, dy);
                    continue;
                }
                Msg::Key { hid, down } => {
                    remote::key(id, hid, down);
                    continue;
                }
                _ => {}
            }
            if let Msg::Clip { text, png } = m {
                if clip && self.clipboard_on() {
                    let c = Clip::from_msg(text, png);
                    log_clip(&format!("received from \"{}\":", d.name), &c);
                    *self.clip_last.lock().unwrap() =
                        Some(ClipEvent { what: c.describe(), direction: format!("from {}", d.name), at: Instant::now() });
                    if let Some(cs) = self.clip.get() {
                        cs.apply(c.clone());
                    }
                    self.share_clip(&c, Some(id));
                }
            }
        }
        let _ = s.shutdown(std::net::Shutdown::Both);
        drop(reply);
        drop(incoming);
        remote::release(id);

        {
            let mut conns = self.conns.lock().unwrap();
            if conns.get(id).map(|c| c.generation) == Some(generation) {
                conns.remove(id);
            }
        }
        let _ = writer_thread.join();
        log(format!("disconnected from \"{}\"", d.name));
        Ok(())
    }

    /// Reconnect to approved devices whenever they are on the network.
    fn spawn_auto_connect(self: &Arc<Self>) {
        let host = self.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(2));
            let online: Vec<String> = host
                .discovered
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, d)| d.last_seen.elapsed() < ONLINE_FOR)
                .map(|(id, _)| id.clone())
                .collect();
            for id in online {
                if host.paused.lock().unwrap().contains(&id) {
                    continue;
                }
                if matches!(host.status.lock().unwrap().get(&id), Some(Status::NeedsApproval) | Some(Status::Declined)) {
                    continue;
                }
                if !host.is_saved(&id) || host.conns.lock().unwrap().contains_key(&id) {
                    continue;
                }
                let recently = host
                    .last_attempt
                    .lock()
                    .unwrap()
                    .get(&id)
                    .map(|t| t.elapsed() < Duration::from_secs(5))
                    .unwrap_or(false);
                if !recently {
                    host.connect(&id, false);
                }
            }
        });
    }
}

/// Local port used only to make sure one copy runs; a second copy asks the
/// first to show its window and exits.
const INSTANCE_PORT: u16 = 47802;

fn claim_single_instance() -> bool {
    use std::io::{Read, Write};
    match std::net::TcpListener::bind(("127.0.0.1", INSTANCE_PORT)) {
        Ok(l) => {
            thread::spawn(move || {
                for c in l.incoming().flatten() {
                    let mut c = c;
                    let mut buf = [0u8; 4];
                    if c.read(&mut buf).map(|n| &buf[..n] == b"show").unwrap_or(false) {
                        macos::on_main(macos::show_windows);
                    }
                }
            });
            true
        }
        Err(_) => {
            if let Ok(mut c) = TcpStream::connect(("127.0.0.1", INSTANCE_PORT)) {
                let _ = c.write_all(b"show");
            }
            false
        }
    }
}

pub fn run() {
    let background = std::env::args().any(|a| a == "--background");
    let screenshot_test = std::env::var_os("EDGELINK_SCREENSHOT").is_some() || std::env::var_os("EDGELINK_TEST_INSTANCE").is_some();
    if !screenshot_test && !claim_single_instance() {
        log("EdgeLink is already running; showing its window");
        return;
    }
    let mut state: HostState = load(STATE_FILE);
    if state.id.is_empty() {
        state.id = random_hex(8);
        save(STATE_FILE, &state);
    }
    let name = device_name();
    log(format!("EdgeLink host \"{name}\", id {}", state.id));

    let host = Arc::new(Host {
        name,
        state: Mutex::new(state),
        discovered: Mutex::new(HashMap::new()),
        status: Mutex::new(HashMap::new()),
        conns: Mutex::new(HashMap::new()),
        last_attempt: Mutex::new(HashMap::new()),
        paused: Mutex::new(Default::default()),
        next_generation: AtomicU64::new(1),
        capture_ok: AtomicBool::new(false),
        controlling: Mutex::new(None),
        clip: OnceLock::new(),
        clip_last: Mutex::new(None),
        transfers: Arc::new(Transfers::default()),
    });
    let weak = Arc::downgrade(&host);
    let _ = host.clip.set(ClipSync::start(move |c| {
        if let Some(h) = weak.upgrade() {
            h.share_clip(&c, None);
        }
    }));

    let h = host.clone();
    spawn_listener(move |a, ip| {
        if a.role != "client" {
            return;
        }
        let mut disc = h.discovered.lock().unwrap();
        if !disc.contains_key(&a.id) {
            log(format!("found \"{}\" ({}) at {ip}", a.name, a.os));
        }
        disc.insert(a.id, Discovered { name: a.name, os: a.os, ip, port: a.port, last_seen: Instant::now() });
    });
    host.spawn_auto_connect();
    if std::env::var_os("EDGELINK_NO_CAPTURE").is_none() {
        capture::start(host.clone());
    } else {
        host.capture_ok.store(true, Ordering::SeqCst); // testing: pretend capture runs
    }

    if std::env::args().any(|a| a == "--no-ui") {
        loop {
            thread::sleep(Duration::from_secs(3600));
        }
    }
    if let Err(e) = ui::run(host, background) {
        log(format!("window error: {e}"));
    }
}

/// Where a device that was set up by "side" (before arranging) appears.
fn legacy_position(side: Side, size: (f64, f64), macs: &[LRect], others: &[LRect]) -> LRect {
    let (min_x, min_y) = macs.iter().fold((f64::MAX, f64::MAX), |a, m| (a.0.min(m.x), a.1.min(m.y)));
    let (max_x, max_y) = macs.iter().fold((f64::MIN, f64::MIN), |a, m| (a.0.max(m.right()), a.1.max(m.bottom())));
    let r = match side {
        Side::Right => LRect { x: max_x, y: min_y, w: size.0, h: size.1 },
        Side::Left => LRect { x: min_x - size.0, y: min_y, w: size.0, h: size.1 },
        Side::Above => LRect { x: min_x, y: min_y - size.1, w: size.0, h: size.1 },
        Side::Below => LRect { x: min_x, y: max_y, w: size.0, h: size.1 },
    };
    if macs.is_empty() {
        return r;
    }
    layout::snap(r, macs, others)
}
