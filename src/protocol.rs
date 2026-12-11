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
    Hello { host_id: String, host_name: String, proof: Option<String> },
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrip() {
        for m in [
            Msg::Hello { host_id: "h".into(), host_name: "Mac".into(), proof: None },
            Msg::Move { x: 10, y: -3 },
            Msg::Key { hid: 0x04, down: true },
            Msg::Leave,
        ] {
            let b = serde_json::to_vec(&m).unwrap();
            assert_eq!(serde_json::from_slice::<Msg>(&b).unwrap(), m);
        }
    }
}
