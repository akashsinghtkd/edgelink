#![allow(dead_code)] // copying files with Copy & Paste (the `clip` batches) is not wired up yet
//! Sending files and folders between computers, over the same encrypted
//! connection as the mouse and keyboard.
//!
//! A *batch* is one drop on the window or one copy in Finder/Explorer:
//! `FilesBegin`, then for each entry `FileStart` + `FileData`… + `FileEnd`,
//! then `FilesEnd`. Dropped files land in Downloads; copied files go to a
//! staging folder and onto the receiver's clipboard, ready to paste.

use crate::common::{log, random_hex};
use crate::protocol::Msg;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

/// Bytes per FileData message.
const CHUNK: usize = 64 * 1024;
/// The sender pauses while this much is queued but not yet on the wire.
const MAX_BACKLOG: usize = 6 << 20;
/// Copy & paste moves files automatically only up to this size; bigger ones are dropped on the window.
pub const CLIP_MAX: u64 = 256 << 20;

// ---------------------------------------------------------- progress list --

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dir {
    In,
    Out,
}

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Active,
    Done,
    Failed(String),
    Cancelled,
}

#[derive(Clone)]
pub struct Transfer {
    pub batch: u64,
    pub dir: Dir,
    /// The other computer's name.
    pub peer: String,
    /// "report.pdf" or "3 items".
    pub label: String,
    pub total: u64,
    pub done: u64,
    pub state: State,
    /// Copied (clipboard) rather than sent to Downloads.
    pub clip: bool,
    /// Received: where it was saved (the first top-level item).
    pub saved: Option<PathBuf>,
    pub started: Instant,
    pub finished: Option<Instant>,
    cancel: Arc<AtomicBool>,
}

impl Transfer {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            1.0
        } else {
            (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32
        }
    }
}

/// Recent transfers, shown in the window.
#[derive(Default)]
pub struct Transfers {
    list: Mutex<Vec<Transfer>>,
    wake: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Transfers {
    pub fn set_wake(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.wake.set(Box::new(f));
    }

    fn wake(&self) {
        if let Some(f) = self.wake.get() {
            f();
        }
    }

    /// Newest first.
    pub fn snapshot(&self) -> Vec<Transfer> {
        let mut v = self.list.lock().unwrap().clone();
        v.reverse();
        v
    }

    pub fn active(&self) -> bool {
        self.list.lock().unwrap().iter().any(|t| t.state == State::Active)
    }

    fn push(&self, t: Transfer) {
        let mut l = self.list.lock().unwrap();
        l.push(t);
        let n = l.len();
        if n > 30 {
            l.drain(..n - 30);
        }
        drop(l);
        self.wake();
    }

    fn update(&self, batch: u64, dir: Dir, f: impl FnOnce(&mut Transfer)) {
        if let Some(t) = self.list.lock().unwrap().iter_mut().find(|t| t.batch == batch && t.dir == dir) {
            f(t);
        }
        self.wake();
    }

    fn finish(&self, batch: u64, dir: Dir, state: State) {
        self.update(batch, dir, |t| {
            if t.state == State::Active {
                t.state = state;
                t.finished = Some(Instant::now());
            }
        });
    }

    /// Ask an outgoing batch to stop (the user clicked Cancel, or the receiver refused it).
    pub fn cancel(&self, batch: u64) {
        if let Some(t) = self.list.lock().unwrap().iter().find(|t| t.batch == batch) {
            t.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Remove finished entries from the list.
    pub fn clear_finished(&self) {
        self.list.lock().unwrap().retain(|t| t.state == State::Active);
        self.wake();
    }
}

pub fn new_batch_id() -> u64 {
    u64::from_str_radix(&random_hex(6), 16).unwrap_or(1)
}

// ----------------------------------------------------------------- sending --

/// What a batch contains: (path on disk, relative name to send, size; dirs end in '/').
fn collect(paths: &[PathBuf]) -> Vec<(PathBuf, String, u64)> {
    fn walk(p: &Path, rel: String, out: &mut Vec<(PathBuf, String, u64)>) {
        let Ok(meta) = fs::symlink_metadata(p) else { return };
        if meta.file_type().is_symlink() {
            // Follow links to files; skip links to folders (could loop).
            if let Ok(m) = fs::metadata(p) {
                if m.is_file() {
                    out.push((p.to_path_buf(), rel, m.len()));
                }
            }
            return;
        }
        if meta.is_dir() {
            out.push((p.to_path_buf(), format!("{rel}/"), 0));
            let Ok(rd) = fs::read_dir(p) else { return };
            let mut kids: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            kids.sort();
            for k in kids {
                let name = k.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                if name == ".DS_Store" || name.eq_ignore_ascii_case("Thumbs.db") || name.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                walk(&k, format!("{rel}/{name}"), out);
            }
        } else if meta.is_file() {
            out.push((p.to_path_buf(), rel, meta.len()));
        }
    }
    let mut out = Vec::new();
    for p in paths {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
        walk(p, name, &mut out);
    }
    out
}

/// Total size of what `paths` would send.
pub fn total_size(paths: &[PathBuf]) -> u64 {
    collect(paths).iter().map(|e| e.2).sum()
}

pub fn label_for(paths: &[PathBuf]) -> String {
    match paths {
        [one] => one.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "1 item".into()),
        many => format!("{} items", many.len()),
    }
}

/// How a batch reaches the other computer.
pub struct Link {
    /// Sends one message; false if the connection is gone.
    pub send: Box<dyn Fn(Msg) -> bool + Send>,
    /// Bytes queued but not yet written (the writer subtracts as it goes), if queued at all.
    pub backlog: Option<Arc<AtomicUsize>>,
}

/// Send files/folders in the background. Returns the batch id.
pub fn spawn_send(paths: Vec<PathBuf>, clip: bool, peer: String, transfers: Arc<Transfers>, link: Link) -> u64 {
    let batch = new_batch_id();
    let cancel = Arc::new(AtomicBool::new(false));
    let label = label_for(&paths);
    transfers.push(Transfer {
        batch,
        dir: Dir::Out,
        peer: peer.clone(),
        label: label.clone(),
        total: 0,
        done: 0,
        state: State::Active,
        clip,
        saved: None,
        started: Instant::now(),
        finished: None,
        cancel: cancel.clone(),
    });
    thread::spawn(move || {
        let entries = collect(&paths);
        let total: u64 = entries.iter().map(|e| e.2).sum();
        transfers.update(batch, Dir::Out, |t| t.total = total);
        log(format!("files: sending {label} ({} entries, {}) to {peer}", entries.len(), human_size(total)));
        let result = send_entries(batch, clip, &label, &entries, total, &link, &cancel, &transfers);
        match result {
            Ok(()) => {
                transfers.finish(batch, Dir::Out, State::Done);
                log(format!("files: sent {label} to {peer}"));
            }
            Err(e) => {
                let cancelled = cancel.load(Ordering::Relaxed);
                (link.send)(Msg::FilesCancel { batch, reason: e.clone() });
                transfers.finish(batch, Dir::Out, if cancelled { State::Cancelled } else { State::Failed(e.clone()) });
                log(format!("files: sending {label} stopped: {e}"));
            }
        }
    });
    batch
}

#[allow(clippy::too_many_arguments)]
fn send_entries(
    batch: u64,
    clip: bool,
    label: &str,
    entries: &[(PathBuf, String, u64)],
    total: u64,
    link: &Link,
    cancel: &AtomicBool,
    transfers: &Transfers,
) -> Result<(), String> {
    let gone = || "connection lost".to_string();
    let count = entries.iter().filter(|e| !e.1.ends_with('/')).count() as u32;
    if !(link.send)(Msg::FilesBegin { batch, clip, label: label.into(), count, total }) {
        return Err(gone());
    }
    let mut done = 0u64;
    let mut last_ui = Instant::now();
    let mut buf = vec![0u8; CHUNK];
    for (path, rel, size) in entries {
        if !(link.send)(Msg::FileStart { batch, path: rel.clone(), size: *size }) {
            return Err(gone());
        }
        if rel.ends_with('/') {
            continue;
        }
        let mut f = File::open(path).map_err(|e| format!("can't read {rel}: {e}"))?;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            if let Some(b) = &link.backlog {
                while b.load(Ordering::Relaxed) > MAX_BACKLOG {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("cancelled".into());
                    }
                    thread::sleep(Duration::from_millis(4));
                }
            }
            let n = f.read(&mut buf).map_err(|e| format!("can't read {rel}: {e}"))?;
            if n == 0 {
                break;
            }
            let data = B64.encode(&buf[..n]);
            if let Some(b) = &link.backlog {
                b.fetch_add(data.len(), Ordering::Relaxed);
            }
            if !(link.send)(Msg::FileData { batch, data }) {
                return Err(gone());
            }
            done += n as u64;
            if last_ui.elapsed() > Duration::from_millis(100) {
                last_ui = Instant::now();
                transfers.update(batch, Dir::Out, |t| t.done = done);
            }
        }
        if !(link.send)(Msg::FileEnd { batch }) {
            return Err(gone());
        }
    }
    transfers.update(batch, Dir::Out, |t| t.done = done);
    if !(link.send)(Msg::FilesEnd { batch }) {
        return Err(gone());
    }
    Ok(())
}

// --------------------------------------------------------------- receiving --

/// Where dropped files are saved. `EDGELINK_DOWNLOAD_DIR` overrides it (testing).
pub fn downloads_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("EDGELINK_DOWNLOAD_DIR") {
        return PathBuf::from(d);
    }
    dirs::download_dir().or_else(dirs::home_dir).unwrap_or_else(|| PathBuf::from("."))
}

/// Where copied files wait until they are pasted.
fn clip_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("EDGELINK_DOWNLOAD_DIR") {
        return PathBuf::from(d).join(".edgelink-clip");
    }
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("EdgeLink").join("clip")
}

/// Remove copied files from earlier sessions (they were only needed for pasting).
pub fn clean_clip_dir() {
    let _ = fs::remove_dir_all(clip_dir());
}

/// Make one path component safe on both macOS and Windows; None if it must be refused.
fn safe_component(c: &str) -> Option<String> {
    if c.is_empty() || c == "." || c == ".." {
        return None;
    }
    let mut s: String = c
        .chars()
        .map(|ch| if matches!(ch, '<' | '>' | ':' | '"' | '\\' | '|' | '?' | '*') || ch.is_control() { '_' } else { ch })
        .collect();
    // Windows dislikes trailing dots and spaces.
    while s.ends_with('.') || s.ends_with(' ') {
        s.pop();
    }
    let upper = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&upper.as_str())
        || ((upper.starts_with("COM") || upper.starts_with("LPT")) && upper.len() == 4);
    if reserved {
        s.insert(0, '_');
    }
    (!s.is_empty()).then_some(s)
}

/// A name in `dir` that isn't taken: "report.pdf", then "report (2).pdf", …
fn unique_name(dir: &Path, name: &str) -> String {
    if !dir.join(name).exists() {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..10_000)
        .map(|n| format!("{stem} ({n}){ext}"))
        .find(|c| !dir.join(c).exists())
        .unwrap_or_else(|| format!("{stem} ({}){ext}", random_hex(3)))
}

struct InBatch {
    root: PathBuf,
    clip: bool,
    /// Top-level name sent -> name used here (after avoiding clashes).
    renamed: HashMap<String, String>,
    /// Top-level items created, in order.
    tops: Vec<PathBuf>,
    current: Option<(File, PathBuf, PathBuf)>, // file, temporary path, final path
    done: u64,
    last_ui: Instant,
}

/// What the connection should do after a message.
pub enum Outcome {
    /// Not a file message.
    NotMine,
    Handled,
    /// A copied batch is complete: put these on the clipboard.
    ClipReady(Vec<PathBuf>),
    /// Receiving failed; tell the sender to stop.
    Refuse(u64, String),
}

/// Receives batches from one connection. Dropping it cleans up unfinished ones.
pub struct Incoming {
    peer: String,
    transfers: Arc<Transfers>,
    batches: HashMap<u64, InBatch>,
}

impl Incoming {
    pub fn new(peer: &str, transfers: Arc<Transfers>) -> Incoming {
        Incoming { peer: peer.to_string(), transfers, batches: HashMap::new() }
    }

    pub fn handle(&mut self, m: &Msg) -> Outcome {
        let batch = match m {
            Msg::FilesBegin { batch, .. }
            | Msg::FileStart { batch, .. }
            | Msg::FileData { batch, .. }
            | Msg::FileEnd { batch }
            | Msg::FilesEnd { batch } => *batch,
            Msg::FilesCancel { batch, reason } => {
                // Either the sender gave up on its batch, or the receiver refused ours.
                if self.batches.contains_key(batch) {
                    self.abort(*batch, State::Failed(format!("stopped on {}", self.peer)));
                    log(format!("files: {} stopped sending: {reason}", self.peer));
                } else {
                    self.transfers.cancel(*batch);
                }
                return Outcome::Handled;
            }
            _ => return Outcome::NotMine,
        };
        match self.step(batch, m) {
            Ok(Some(paths)) => Outcome::ClipReady(paths),
            Ok(None) => Outcome::Handled,
            Err(e) => {
                log(format!("files: receiving from {} failed: {e}", self.peer));
                self.abort(batch, State::Failed(e.clone()));
                Outcome::Refuse(batch, e)
            }
        }
    }

    fn step(&mut self, batch: u64, m: &Msg) -> Result<Option<Vec<PathBuf>>, String> {
        match m {
            Msg::FilesBegin { clip, label, total, count, .. } => {
                let root = if *clip { clip_dir().join(batch.to_string()) } else { downloads_dir() };
                fs::create_dir_all(&root).map_err(|e| format!("can't create {}: {e}", root.display()))?;
                log(format!("files: receiving {label} ({count} files, {}) from {}", human_size(*total), self.peer));
                self.transfers.push(Transfer {
                    batch,
                    dir: Dir::In,
                    peer: self.peer.clone(),
                    label: label.clone(),
                    total: *total,
                    done: 0,
                    state: State::Active,
                    clip: *clip,
                    saved: None,
                    started: Instant::now(),
                    finished: None,
                    cancel: Arc::new(AtomicBool::new(false)),
                });
                self.batches.insert(
                    batch,
                    InBatch {
                        root,
                        clip: *clip,
                        renamed: HashMap::new(),
                        tops: Vec::new(),
                        current: None,
                        done: 0,
                        last_ui: Instant::now(),
                    },
                );
                Ok(None)
            }
            Msg::FileStart { path, .. } => {
                let b = self.batches.get_mut(&batch).ok_or("unexpected file")?;
                let is_dir = path.ends_with('/');
                let parts: Vec<&str> = path.trim_end_matches('/').split('/').collect();
                let mut safe = Vec::new();
                for p in &parts {
                    safe.push(safe_component(p).ok_or_else(|| format!("refused unsafe name {path:?}"))?);
                }
                // The top-level item gets a free name in the destination, once.
                let top = safe[0].clone();
                let top_here = match b.renamed.get(&top) {
                    Some(t) => t.clone(),
                    None => {
                        let t = if b.clip { top.clone() } else { unique_name(&b.root, &top) };
                        b.renamed.insert(top.clone(), t.clone());
                        b.tops.push(b.root.join(&t));
                        t
                    }
                };
                safe[0] = top_here;
                let target = safe.iter().fold(b.root.clone(), |acc, c| acc.join(c));
                if is_dir {
                    fs::create_dir_all(&target).map_err(|e| format!("can't create folder: {e}"))?;
                } else {
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent).map_err(|e| format!("can't create folder: {e}"))?;
                    }
                    let tmp = target.with_file_name(format!(
                        "{}.edgelink-part",
                        target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
                    ));
                    let f = File::create(&tmp).map_err(|e| format!("can't save {}: {e}", target.display()))?;
                    b.current = Some((f, tmp, target));
                }
                Ok(None)
            }
            Msg::FileData { data, .. } => {
                let b = self.batches.get_mut(&batch).ok_or("unexpected data")?;
                let bytes = B64.decode(data).map_err(|_| "damaged data".to_string())?;
                let (f, _, _) = b.current.as_mut().ok_or("data outside a file")?;
                f.write_all(&bytes).map_err(|e| format!("can't write: {e}"))?;
                b.done += bytes.len() as u64;
                if b.last_ui.elapsed() > Duration::from_millis(100) {
                    b.last_ui = Instant::now();
                    let done = b.done;
                    self.transfers.update(batch, Dir::In, |t| t.done = done);
                }
                Ok(None)
            }
            Msg::FileEnd { .. } => {
                let b = self.batches.get_mut(&batch).ok_or("unexpected end")?;
                if let Some((f, tmp, target)) = b.current.take() {
                    f.sync_all().ok();
                    drop(f);
                    fs::rename(&tmp, &target).map_err(|e| format!("can't save {}: {e}", target.display()))?;
                }
                Ok(None)
            }
            Msg::FilesEnd { .. } => {
                let b = self.batches.remove(&batch).ok_or("unexpected finish")?;
                let first = b.tops.first().cloned();
                let done = b.done;
                self.transfers.update(batch, Dir::In, |t| {
                    t.done = done;
                    t.saved = first.clone();
                });
                self.transfers.finish(batch, Dir::In, State::Done);
                log(format!("files: received from {} into {}", self.peer, b.root.display()));
                Ok(b.clip.then_some(b.tops))
            }
            _ => Ok(None),
        }
    }

    /// Stop a batch and delete what it left half-done.
    fn abort(&mut self, batch: u64, state: State) {
        if let Some(mut b) = self.batches.remove(&batch) {
            if let Some((f, tmp, _)) = b.current.take() {
                drop(f);
                let _ = fs::remove_file(tmp);
            }
            if b.clip {
                let _ = fs::remove_dir_all(&b.root);
            }
        }
        self.transfers.finish(batch, Dir::In, state);
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        let ids: Vec<u64> = self.batches.keys().copied().collect();
        for id in ids {
            self.abort(id, State::Failed("connection lost".into()));
        }
    }
}

pub fn human_size(n: u64) -> String {
    let n = n as f64;
    if n < 1024.0 {
        format!("{n} B")
    } else if n < 1024.0 * 1024.0 {
        format!("{:.0} KB", n / 1024.0)
    } else if n < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB", n / 1024.0 / 1024.0)
    } else {
        format!("{:.2} GB", n / 1024.0 / 1024.0 / 1024.0)
    }
}

/// Open the folder containing `p` with `p` selected.
pub fn reveal(p: &Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("-R").arg(p).spawn();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("edgelink-test-{name}-{}", random_hex(4)));
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Send a folder and a file through the real sender and receiver.
    fn roundtrip(clip: bool) -> (PathBuf, Vec<PathBuf>, Arc<Transfers>) {
        let src = tmp("src");
        fs::create_dir_all(src.join("Album/inner")).unwrap();
        fs::create_dir_all(src.join("Album/empty")).unwrap();
        fs::write(src.join("Album/a.txt"), b"hello").unwrap();
        let big: Vec<u8> = (0..(CHUNK * 2 + 77)).map(|i| (i % 251) as u8).collect();
        fs::write(src.join("Album/inner/big.bin"), &big).unwrap();
        fs::write(src.join("note.md"), b"# hi").unwrap();

        let dest = tmp("dest");
        std::env::set_var("EDGELINK_DOWNLOAD_DIR", &dest);
        fs::write(dest.join("note.md"), b"already here").unwrap();

        let (tx, rx) = mpsc::channel::<Msg>();
        let out = Arc::new(Transfers::default());
        let link = Link { send: Box::new(move |m| tx.send(m).is_ok()), backlog: None };
        spawn_send(vec![src.join("Album"), src.join("note.md")], clip, "PC".into(), out.clone(), link);

        let inc_list = Arc::new(Transfers::default());
        let mut inc = Incoming::new("Mac", inc_list.clone());
        let mut ready = Vec::new();
        while let Ok(m) = rx.recv_timeout(Duration::from_secs(5)) {
            match inc.handle(&m) {
                Outcome::ClipReady(p) => ready = p,
                Outcome::Refuse(_, e) => panic!("refused: {e}"),
                _ => {}
            }
            if matches!(m, Msg::FilesEnd { .. }) {
                break;
            }
        }
        assert_eq!(fs::read(src.join("Album/inner/big.bin")).unwrap(), big);
        let t = &inc_list.snapshot()[0];
        assert_eq!(t.state, State::Done);
        assert_eq!(t.done, t.total);
        (dest, ready, out)
    }

    #[test]
    fn dropped_files_land_in_downloads_without_overwriting() {
        let (dest, ready, _) = roundtrip(false);
        assert!(ready.is_empty());
        assert_eq!(fs::read(dest.join("Album/a.txt")).unwrap(), b"hello");
        assert_eq!(fs::read(dest.join("Album/inner/big.bin")).unwrap().len(), CHUNK * 2 + 77);
        assert!(dest.join("Album/empty").is_dir());
        assert_eq!(fs::read(dest.join("note.md")).unwrap(), b"already here");
        assert_eq!(fs::read(dest.join("note (2).md")).unwrap(), b"# hi");
        assert!(!fs::read_dir(dest.join("Album")).unwrap().flatten().any(|e| e.path().to_string_lossy().ends_with(".edgelink-part")));
    }

    #[test]
    fn unsafe_names_are_refused_or_cleaned() {
        assert_eq!(safe_component(".."), None);
        assert_eq!(safe_component(""), None);
        assert_eq!(safe_component("a:b?.txt").as_deref(), Some("a_b_.txt"));
        assert_eq!(safe_component("CON.txt").as_deref(), Some("_CON.txt"));
        assert_eq!(safe_component("name. ").as_deref(), Some("name"));
        let mut inc = Incoming::new("x", Arc::new(Transfers::default()));
        let d = tmp("evil");
        std::env::set_var("EDGELINK_DOWNLOAD_DIR", &d);
        inc.handle(&Msg::FilesBegin { batch: 1, clip: false, label: "x".into(), count: 1, total: 1 });
        assert!(matches!(inc.handle(&Msg::FileStart { batch: 1, path: "../escape.txt".into(), size: 1 }), Outcome::Refuse(..)));
        assert!(!d.parent().unwrap().join("escape.txt").exists());
    }
}
