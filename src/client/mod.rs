//! Client: announces itself, waits for a host, asks the user once, then
//! replays the host's mouse and keyboard on this machine.

pub mod autostart;
mod capture;
mod inject;
mod prompt;
mod ui;

use crate::clip::{log_clip, Clip, ClipSync};
use crate::common::{device_name, load, log, os_name, random_hex, save};
use crate::discovery::spawn_announcer;
use crate::files::{self, Incoming, Outcome, Transfers};
use crate::protocol::*;
use crate::secure;
use inject::Injector;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const STATE_FILE: &str = "client.json";

#[derive(Serialize, Deserialize, Default)]
struct ClientState {
    id: String,
    /// host_id -> trust record
    trusted: HashMap<String, Trusted>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Trusted {
    name: String,
    secret: String,
}

pub struct Options {
    /// Accept every request without a popup (testing only).
    pub auto_accept: bool,
    /// Start with the window hidden (at sign-in); only the tray icon shows.
    pub background: bool,
    /// No window or tray: plain popups and logs (the old behaviour).
    pub headless: bool,
}

/// The host this client is talking to right now.
#[derive(Clone)]
pub struct ConnInfo {
    pub host_id: String,
    pub host_name: String,
    pub ip: String,
    pub since: Instant,
    pub clipboard: bool,
    /// The host can send and receive files.
    pub files: bool,
    /// The host can be driven by this PC's mouse and keyboard.
    pub control: bool,
    /// This PC's mouse and keyboard are in charge (set by the host).
    pub in_charge: bool,
}

/// A host asking to pair, waiting for the user's answer in the window.
pub struct PairRequest {
    pub host_name: String,
    pub ip: String,
    pub code: String,
    reply: mpsc::Sender<bool>,
}

impl PairRequest {
    pub fn answer(&self, allow: bool) {
        let _ = self.reply.send(allow);
    }
}

pub struct Shared {
    state: Mutex<ClientState>,
    injector: Mutex<Injector>,
    /// Only one popup at a time.
    prompt_lock: Mutex<()>,
    /// Incremented per accepted connection; only the newest one drives input.
    active: Mutex<u64>,
    opts: Options,
    name: String,
    /// The connection that may exchange clipboard content: (generation, writer, enabled by host).
    clip_out: Mutex<Option<(u64, Arc<Mutex<secure::SecureWriter>>, bool)>>,
    clip: OnceLock<ClipSync>,
    /// What the window shows.
    pub conn: Mutex<Option<ConnInfo>>,
    pub pending: Mutex<Option<PairRequest>>,
    pub last_clip: Mutex<Option<(String, &'static str, Instant)>>,
    /// Files sent and received, for the window.
    pub transfers: Arc<Transfers>,
    /// Set by the window: bring it to the front (pairing request) / redraw it.
    ui_show: OnceLock<Box<dyn Fn() + Send + Sync>>,
    ui_wake: OnceLock<Box<dyn Fn() + Send + Sync>>,
    self_ref: OnceLock<std::sync::Weak<Shared>>,
    /// Messages to the connected host that aren't replies: (generation, queue).
    ctl_out: Mutex<Option<(u64, mpsc::Sender<Msg>)>>,
}

impl Shared {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Paired hosts as (id, name), sorted by name.
    pub fn trusted(&self) -> Vec<(String, String)> {
        let st = self.state.lock().unwrap();
        let mut v: Vec<_> = st.trusted.iter().map(|(id, t)| (id.clone(), t.name.clone())).collect();
        v.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        v
    }

    /// Unpair a host. If it is connected, the connection stops; it must be approved again.
    pub fn forget(&self, host_id: &str) {
        {
            let mut st = self.state.lock().unwrap();
            if let Some(t) = st.trusted.remove(host_id) {
                log(format!("forgot \"{}\"", t.name));
            }
            save(STATE_FILE, &*st);
        }
        let connected = self.conn.lock().unwrap().as_ref().map(|c| c.host_id == host_id).unwrap_or(false);
        if connected {
            *self.active.lock().unwrap() += 1; // the reader loop sees a newer generation and stops
            self.injector.lock().unwrap().release_all();
            *self.conn.lock().unwrap() = None;
        }
        self.wake();
    }

    fn wake(&self) {
        if let Some(f) = self.ui_wake.get() {
            f();
        }
    }

    pub fn set_ui(&self, show: impl Fn() + Send + Sync + 'static, wake: impl Fn() + Send + Sync + 'static) {
        let _ = self.ui_show.set(Box::new(show));
        let _ = self.ui_wake.set(Box::new(wake));
    }

    /// Send files and folders to the connected Mac. False if there is none that can take them.
    pub fn send_files(&self, paths: Vec<std::path::PathBuf>) -> bool {
        let Some(conn) = self.conn.lock().unwrap().clone().filter(|c| c.files) else { return false };
        let Some((gen, writer, _)) = self.clip_out.lock().unwrap().clone() else { return false };
        let me = self.self_ref.get().and_then(|w| w.upgrade());
        let link = files::Link {
            send: Box::new(move |m| {
                // Stop if this connection was replaced.
                if me.as_ref().map(|s| *s.active.lock().unwrap() != gen).unwrap_or(false) {
                    return false;
                }
                writer.lock().unwrap().send(&m).is_ok()
            }),
            backlog: None,
        };
        files::spawn_send(paths, false, conn.host_name, self.transfers.clone(), link);
        true
    }

    /// Ask the Mac to use this PC's mouse and keyboard (or stop).
    pub fn set_in_charge(&self, on: bool) {
        if let Some((_, tx)) = self.ctl_out.lock().unwrap().as_ref() {
            let _ = tx.send(Msg::SetRole { controller: on });
        }
    }

    /// The pointer is on the Mac right now.
    pub fn pointer_on_mac(&self) -> bool {
        capture::is_remote()
    }

    fn note_clip(&self, c: &Clip, dir: &'static str) {
        *self.last_clip.lock().unwrap() = Some((c.describe(), dir, Instant::now()));
        self.wake();
    }

    /// Ask the user whether to pair with this host: in the window if there is one, else a popup.
    fn ask(&self, host_name: &str, ip: &str, code: &str) -> bool {
        let Some(show) = self.ui_show.get() else {
            return prompt::ask_allow(host_name, ip, &self.name, code);
        };
        let (tx, rx) = mpsc::channel();
        *self.pending.lock().unwrap() =
            Some(PairRequest { host_name: host_name.into(), ip: ip.into(), code: code.into(), reply: tx });
        show();
        self.wake();
        // The host gives up after a while too; no answer means no.
        let answer = rx.recv_timeout(Duration::from_secs(120)).unwrap_or(false);
        *self.pending.lock().unwrap() = None;
        self.wake();
        answer
    }
}

pub fn run(opts: Options) {
    let headless = opts.headless;
    let background = opts.background;
    if !headless {
        // A second copy (e.g. a double-click while it's already running) just opens the window.
        if !ui::claim_single_instance() {
            log("EdgeLink is already running; opened its window");
            return;
        }
    }
    let shared = start(opts);
    if headless {
        loop {
            thread::park();
        }
    }
    if let Err(e) = ui::run(shared, background) {
        log(format!("window failed: {e}; carrying on without it"));
        loop {
            thread::park();
        }
    }
}

/// Starts discovery and the connection listener in the background.
pub fn start(opts: Options) -> Arc<Shared> {
    let mut state: ClientState = load(STATE_FILE);
    if state.id.is_empty() {
        state.id = random_hex(8);
        save(STATE_FILE, &state);
    }
    let injector = Injector::new();
    let (w, h) = injector.screen_size();
    let name = device_name();
    log(format!("EdgeLink client \"{name}\" ({}) screen {w}x{h}, id {}", os_name(), state.id));


    let shared = Arc::new(Shared {
        state: Mutex::new(state),
        injector: Mutex::new(injector),
        prompt_lock: Mutex::new(()),
        active: Mutex::new(0),
        opts,
        name,
        clip_out: Mutex::new(None),
        clip: OnceLock::new(),
        conn: Mutex::new(None),
        pending: Mutex::new(None),
        last_clip: Mutex::new(None),
        ui_show: OnceLock::new(),
        ui_wake: OnceLock::new(),
        transfers: Arc::new(Transfers::default()),
        self_ref: OnceLock::new(),
        ctl_out: Mutex::new(None),
    });
    let _ = shared.self_ref.set(Arc::downgrade(&shared));
    {
        let w = Arc::downgrade(&shared);
        shared.transfers.set_wake(move || {
            if let Some(s) = w.upgrade() {
                s.wake();
            }
        });
    }
    files::clean_clip_dir();

    // Local copies go to the host, if it has the shared clipboard switched on.
    let weak = Arc::downgrade(&shared);
    let _ = shared.clip.set(ClipSync::start(move |c: Clip| {
        let Some(shared) = weak.upgrade() else { return };
        let out = shared.clip_out.lock().unwrap().clone();
        if let Some((_, w, true)) = out {
            log_clip("sending", &c);
            shared.note_clip(&c, "to");
            if let Err(e) = w.lock().unwrap().send(&c.to_msg()) {
                log(format!("clipboard: send failed: {e}"));
            }
        }
    }));

    let listener = {
        let mut tries = 0;
        loop {
            match TcpListener::bind(("0.0.0.0", CONTROL_PORT)) {
                Ok(l) => break l,
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                    // Usually another copy is already running (e.g. started at sign-in).
                    tries += 1;
                    if tries >= 3 {
                        log("EdgeLink client is already running; exiting this copy");
                        std::process::exit(0);
                    }
                    thread::sleep(Duration::from_secs(2));
                }
                Err(e) => {
                    log(format!("cannot listen on TCP {CONTROL_PORT}: {e}; retrying"));
                    thread::sleep(Duration::from_secs(3));
                }
            }
        }
    };
    spawn_announcer(Announce {
        app: APP.into(),
        v: PROTOCOL_VERSION,
        id: shared.state.lock().unwrap().id.clone(),
        name: shared.name.clone(),
        os: os_name().into(),
        role: "client".into(),
        port: CONTROL_PORT,
        width: w,
        height: h,
    });
    log(format!("waiting for a host on TCP {CONTROL_PORT}"));
    let accept = shared.clone();
    thread::spawn(move || accept_loop(accept, listener));
    shared
}

fn accept_loop(shared: Arc<Shared>, listener: TcpListener) {
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let shared = shared.clone();
                thread::spawn(move || {
                    let peer = s.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();
                    if let Err(e) = handle(shared, s, &peer) {
                        log(format!("host {peer}: connection ended: {e}"));
                    }
                });
            }
            Err(e) => log(format!("accept failed: {e}")),
        }
    }
}

fn handle(shared: Arc<Shared>, s: TcpStream, peer: &str) -> std::io::Result<()> {
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(15)))?;
    let secure::Session { mut reader, mut writer, transcript, code } = secure::handshake(&s, false)?;
    let (host_id, host_name, proof, host_files, host_control) = match reader.recv()? {
        Msg::Hello { host_id, host_name, proof, features } => {
            let has = |f: &str| features.iter().any(|x| x == f);
            (host_id, host_name, proof, has(FEATURE_FILES), has(FEATURE_CONTROL))
        }
        other => {
            log(format!("{peer}: unexpected first message {other:?}"));
            return Ok(());
        }
    };

    // Already trusted? The host must prove it holds the secret for this session.
    let known_secret = {
        let st = shared.state.lock().unwrap();
        st.trusted
            .get(&host_id)
            .filter(|t| proof.as_deref().map(|p| secure::verify(&t.secret, "host", &transcript, p)).unwrap_or(false))
            .map(|t| t.secret.clone())
    };

    let (new_secret, my_proof) = match known_secret {
        Some(secret) => (None, Some(secure::proof(&secret, "client", &transcript))),
        None => {
            let allowed = {
                let _one_at_a_time = shared.prompt_lock.lock().unwrap();
                if shared.opts.auto_accept {
                    log(format!("auto-accepting \"{host_name}\" ({peer}), code {code}"));
                    true
                } else {
                    log(format!("asking the user about \"{host_name}\" ({peer}), code {code}"));
                    shared.ask(&host_name, peer, &code)
                }
            };
            if !allowed {
                log(format!("user declined \"{host_name}\""));
                writer.send(&Msg::Rejected { reason: "declined on this device".into() })?;
                return Ok(());
            }
            let secret = random_hex(16);
            let mut st = shared.state.lock().unwrap();
            st.trusted.insert(host_id.clone(), Trusted { name: host_name.clone(), secret: secret.clone() });
            save(STATE_FILE, &*st);
            (Some(secret), None)
        }
    };

    let client_id = shared.state.lock().unwrap().id.clone();
    let (w, h) = shared.injector.lock().unwrap().screen_size();
    let scale = shared.injector.lock().unwrap().scale();
    writer.send(&Msg::Welcome {
        client_id,
        name: shared.name.clone(),
        os: os_name().into(),
        width: w,
        height: h,
        scale,
        new_secret,
        proof: my_proof,
        clipboard: true,
        features: features(),
    })?;
    let writer = Arc::new(Mutex::new(writer));
    let gen = {
        let mut a = shared.active.lock().unwrap();
        *a += 1;
        *a
    };
    log(format!("connected to host \"{host_name}\" ({peer}), encrypted"));
    *shared.clip_out.lock().unwrap() = Some((gen, writer.clone(), false));
    *shared.conn.lock().unwrap() = Some(ConnInfo {
        host_id: host_id.clone(),
        host_name: host_name.clone(),
        ip: peer.to_string(),
        since: Instant::now(),
        clipboard: false,
        files: host_files,
        control: host_control,
        in_charge: false,
    });
    // Queue for this PC's own input (when it is in charge) and role requests.
    let (ctl_tx, ctl_rx) = mpsc::channel::<Msg>();
    {
        let w = writer.clone();
        thread::spawn(move || {
            for m in ctl_rx {
                if w.lock().unwrap().send(&m).is_err() {
                    break;
                }
            }
        });
    }
    *shared.ctl_out.lock().unwrap() = Some((gen, ctl_tx.clone()));
    shared.wake();
    if let Some(path) = std::env::var_os("EDGELINK_TEST_SEND") {
        // Testing: send a file to the host as soon as it connects.
        let s2 = shared.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(3));
            s2.send_files(vec![path.into()]);
        });
    }

    let mut incoming = Incoming::new(&host_name, shared.transfers.clone());
    let result = loop {
        let m = match reader.recv() {
            Ok(m) => m,
            Err(e) => break Err(e),
        };
        if *shared.active.lock().unwrap() != gen {
            break Ok(()); // a newer connection took over
        }
        match incoming.handle(&m) {
            Outcome::NotMine => {}
            Outcome::Handled | Outcome::ClipReady(_) => continue,
            Outcome::Refuse(batch, reason) => {
                writer.lock().unwrap().send(&Msg::FilesCancel { batch, reason })?;
                continue;
            }
        }
        let mut inj = shared.injector.lock().unwrap();
        match m {
            Msg::Enter { x, y } => {
                inj.move_to(x, y);
                inj.entered();
            }
            Msg::Move { x, y } => inj.move_to(x, y),
            Msg::Button { button, down } => inj.button(button, down),
            Msg::Scroll { dx, dy } => inj.scroll(dx, dy),
            Msg::Key { hid, down } => inj.key(hid, down),
            Msg::Leave => inj.release_all(),
            Msg::Role { controller, edges } => {
                drop(inj);
                log(format!("this PC's mouse and keyboard {} ({} shared edge(s))", if controller { "are in charge" } else { "are not in charge" }, edges.len()));
                capture::configure(controller.then(|| ctl_tx.clone()), edges);
                if let Some(c) = shared.conn.lock().unwrap().as_mut().filter(|c| c.host_id == host_id) {
                    c.in_charge = controller;
                }
                shared.wake();
            }
            Msg::ReturnTo { x, y } => {
                drop(inj);
                capture::returned(x, y);
            }
            Msg::Ping => {
                drop(inj);
                writer.lock().unwrap().send(&Msg::Pong)?;
            }
            Msg::ClipConfig { enabled } => {
                if let Some(o) = shared.clip_out.lock().unwrap().as_mut().filter(|o| o.0 == gen) {
                    o.2 = enabled;
                }
                if let Some(c) = shared.conn.lock().unwrap().as_mut().filter(|c| c.host_id == host_id) {
                    c.clipboard = enabled;
                }
                shared.wake();
                log(format!("clipboard sharing {}", if enabled { "on" } else { "off" }));
            }
            Msg::Clip { text, png } => {
                let on = matches!(&*shared.clip_out.lock().unwrap(), Some((g, _, true)) if *g == gen);
                if on {
                    let c = Clip::from_msg(text, png);
                    log_clip("received", &c);
                    shared.note_clip(&c, "from");
                    if let Some(cs) = shared.clip.get() {
                        cs.apply(c);
                    }
                }
            }
            _ => {}
        }
    };
    drop(incoming);
    if *shared.active.lock().unwrap() == gen {
        capture::configure(None, vec![]);
        *shared.ctl_out.lock().unwrap() = None;
    }
    drop(ctl_tx);
    shared.injector.lock().unwrap().release_all();
    {
        let mut out = shared.clip_out.lock().unwrap();
        if out.as_ref().map(|o| o.0) == Some(gen) {
            *out = None;
        }
    }
    if *shared.active.lock().unwrap() == gen {
        *shared.conn.lock().unwrap() = None;
        shared.wake();
    }
    log(format!("host \"{host_name}\" disconnected"));
    match result {
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(()),
        other => other,
    }
}
