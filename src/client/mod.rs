//! Client: announces itself, waits for a host, asks the user once, then
//! replays the host's mouse and keyboard on this machine.

mod inject;
mod prompt;

use crate::clip::{log_clip, Clip, ClipSync};
use crate::common::{device_name, load, log, os_name, random_hex, save};
use crate::discovery::spawn_announcer;
use crate::protocol::*;
use crate::secure;
use inject::Injector;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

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
}

struct Shared {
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
}

pub fn run(opts: Options) {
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
    });

    // Local copies go to the host, if it has the shared clipboard switched on.
    let weak = Arc::downgrade(&shared);
    let _ = shared.clip.set(ClipSync::start(move |c: Clip| {
        let Some(shared) = weak.upgrade() else { return };
        let out = shared.clip_out.lock().unwrap().clone();
        if let Some((_, w, true)) = out {
            log_clip("sending", &c);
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
    let (host_id, host_name, proof) = match reader.recv()? {
        Msg::Hello { host_id, host_name, proof } => (host_id, host_name, proof),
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
                    prompt::ask_allow(&host_name, peer, &shared.name, &code)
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
    })?;
    let writer = Arc::new(Mutex::new(writer));
    let gen = {
        let mut a = shared.active.lock().unwrap();
        *a += 1;
        *a
    };
    log(format!("connected to host \"{host_name}\" ({peer}), encrypted"));
    *shared.clip_out.lock().unwrap() = Some((gen, writer.clone(), false));

    let result = loop {
        let m = match reader.recv() {
            Ok(m) => m,
            Err(e) => break Err(e),
        };
        if *shared.active.lock().unwrap() != gen {
            break Ok(()); // a newer connection took over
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
            Msg::Ping => {
                drop(inj);
                writer.lock().unwrap().send(&Msg::Pong)?;
            }
            Msg::ClipConfig { enabled } => {
                if let Some(o) = shared.clip_out.lock().unwrap().as_mut().filter(|o| o.0 == gen) {
                    o.2 = enabled;
                }
                log(format!("clipboard sharing {}", if enabled { "on" } else { "off" }));
            }
            Msg::Clip { text, png } => {
                let on = matches!(&*shared.clip_out.lock().unwrap(), Some((g, _, true)) if *g == gen);
                if on {
                    let c = Clip::from_msg(text, png);
                    log_clip("received", &c);
                    if let Some(cs) = shared.clip.get() {
                        cs.apply(c);
                    }
                }
            }
            _ => {}
        }
    };
    shared.injector.lock().unwrap().release_all();
    {
        let mut out = shared.clip_out.lock().unwrap();
        if out.as_ref().map(|o| o.0) == Some(gen) {
            *out = None;
        }
    }
    log(format!("host \"{host_name}\" disconnected"));
    match result {
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(()),
        other => other,
    }
}
