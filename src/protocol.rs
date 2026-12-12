//! Wire protocol shared by host and client.
//!
//! Discovery: clients broadcast an `Announce` (JSON) on UDP `DISCOVERY_PORT`.
//! Control: the host opens TCP to the client's `CONTROL_PORT` and both sides
//! run the encrypted handshake in `secure.rs`; every `Msg` after that is encrypted.

use serde::{Deserialize, Serialize};

pub const APP: &str = "edgelink";
pub const PROTOCOL_VERSION: u32 = 2;
pub const DISCOVERY_PORT: u16 = 47800;
pub const CONTROL_PORT: u16 = 47801;

/// Discovery port; `EDGELINK_DISCOVERY_PORT` overrides it for testing.
pub fn discovery_port() -> u16 {
    std::env::var("EDGELINK_DISCOVERY_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(DISCOVERY_PORT)
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Announce {
    pub app: String,
    pub v: u32,
    pub id: String,
    pub name: String,
    pub os: String,
    pub role: String,
    pub port: u16,
    pub width: i32,
    pub height: i32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "t")]
pub enum Msg {
    /// Host -> client: connection request. `proof` (see `secure::proof`) is
    /// present when this host was approved before.
    Hello {
        host_id: String,
        host_name: String,
        proof: Option<String>,
        /// What this host supports ("files", "control"). Missing from older hosts.
        #[serde(default)]
        features: Vec<String>,
    },
    /// Client -> host: accepted. Either `new_secret` (the user just approved;
    /// sent once, inside the encrypted channel) or `proof` (already trusted).
    Welcome {
        client_id: String,
        name: String,
        os: String,
        width: i32,
        height: i32,
        /// Display scaling (1.0 = 100%). Missing from older clients.
        #[serde(default)]
        scale: f64,
        new_secret: Option<String>,
        proof: Option<String>,
        /// Supports the shared clipboard (`Clip`, `ClipConfig`). Older clients don't.
        #[serde(default)]
        clipboard: bool,
        /// What this client supports ("files", "control"). Missing from older clients.
        #[serde(default)]
        features: Vec<String>,
    },
    /// Client -> host: the user said No.
    Rejected { reason: String },
    /// Host -> client: pointer entered this screen at (x, y) in client pixels.
    Enter { x: i32, y: i32 },
    /// Host -> client: pointer left; release anything held.
    Leave,
    /// Absolute pointer position in client pixels (0..width, 0..height).
    Move { x: i32, y: i32 },
    /// 0 left, 1 right, 2 middle, 3 back, 4 forward.
    Button { button: u8, down: bool },
    /// Wheel deltas in Windows units (120 = one notch). +dy = away from user, +dx = right.
    Scroll { dx: i32, dy: i32 },
    /// Key as a USB HID usage code (keyboard page), so it is OS-neutral.
    Key { hid: u16, down: bool },
    Ping,
    Pong,
    /// Host -> client: whether the shared clipboard is switched on.
    ClipConfig { enabled: bool },
    /// Either way: something was copied. `png` is base64.
    Clip { text: Option<String>, png: Option<String> },

    // ----- Files (either way). A batch is one drop / one copy of files.
    /// `clip`: copied with Copy, so the receiver puts it on its clipboard
    /// (otherwise it is saved to Downloads). `label` is for display.
    FilesBegin { batch: u64, clip: bool, label: String, count: u32, total: u64 },
    /// Next entry: a relative path with '/' separators. A trailing '/' is a folder.
    FileStart { batch: u64, path: String, size: u64 },
    /// Part of the current file, base64.
    FileData { batch: u64, data: String },
    FileEnd { batch: u64 },
    FilesEnd { batch: u64 },
    /// Either side stops a batch (the sender gave up, or the receiver failed or cancelled).
    FilesCancel { batch: u64, reason: String },

    // ----- Which computer's mouse and keyboard are shared.
    /// Host -> client: whether this client is the one whose mouse and keyboard
    /// are used, and where its screen touches the Mac's (in client pixels).
    Role { controller: bool, edges: Vec<Edge> },
    /// Client -> host: the user switched it on this client.
    SetRole { controller: bool },
    /// Client -> host: the pointer left the client's screen here, onto the Mac.
    /// After this the client sends RMove / Button / Scroll / Key for the Mac.
    Cross { side: u8, x: i32, y: i32 },
    /// Client -> host: relative pointer movement in client pixels.
    RMove { dx: i32, dy: i32 },
    /// Host -> client: the pointer came back to the client's screen at (x, y).
    ReturnTo { x: i32, y: i32 },
}

pub const FEATURE_FILES: &str = "files";
pub const FEATURE_CONTROL: &str = "control";

pub fn features() -> Vec<String> {
    vec![FEATURE_FILES.into(), FEATURE_CONTROL.into()]
}

/// Part of a client screen's border that leads onto a Mac display.
/// `side`: 0 left, 1 right, 2 top, 3 bottom. `from..to` runs along that side, in client pixels.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    pub side: u8,
    pub from: i32,
    pub to: i32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrip() {
        for m in [
            Msg::Hello { host_id: "h".into(), host_name: "Mac".into(), proof: None, features: features() },
            Msg::Role { controller: true, edges: vec![Edge { side: 0, from: 0, to: 1080 }] },
            Msg::FileStart { batch: 7, path: "Photos/a.jpg".into(), size: 12 },
            Msg::Move { x: 10, y: -3 },
            Msg::Key { hid: 0x04, down: true },
            Msg::Leave,
        ] {
            let b = serde_json::to_vec(&m).unwrap();
            assert_eq!(serde_json::from_slice::<Msg>(&b).unwrap(), m);
        }
    }
}

#[cfg(test)]
mod compat {
    use super::*;

    /// A 0.6 client's Welcome (no `features`) still parses.
    #[test]
    fn old_welcome_parses() {
        let j = r#"{"t":"Welcome","client_id":"c","name":"PC","os":"Windows","width":1920,"height":1080,"scale":1.0,"new_secret":null,"proof":"p","clipboard":true}"#;
        match serde_json::from_str::<Msg>(j).unwrap() {
            Msg::Welcome { features, .. } => assert!(features.is_empty()),
            _ => panic!(),
        }
    }
}
