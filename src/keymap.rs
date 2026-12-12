//! Key translation through USB HID usage codes (keyboard page 0x07), which
//! are OS-neutral: the host converts its native key code to HID, and the
//! client converts HID to its own native code.
//!
//! Modifier choice for a Mac host driving Windows: Command -> Ctrl (so Cmd+C
//! copies), Control -> Windows key, Option -> Alt.

pub const HID_LCTRL: u16 = 0xE0;
pub const HID_LSHIFT: u16 = 0xE1;
pub const HID_LALT: u16 = 0xE2;
pub const HID_LGUI: u16 = 0xE3;
pub const HID_RCTRL: u16 = 0xE4;
pub const HID_RSHIFT: u16 = 0xE5;
pub const HID_RALT: u16 = 0xE6;
pub const HID_RGUI: u16 = 0xE7;
pub const HID_CAPSLOCK: u16 = 0x39;

/// macOS virtual key code (kVK_*) -> HID usage.
#[allow(dead_code)]
pub fn mac_to_hid(code: u16) -> Option<u16> {
    Some(match code {
        0 => 0x04,  // A
        1 => 0x16,  // S
        2 => 0x07,  // D
        3 => 0x09,  // F
        4 => 0x0B,  // H
        5 => 0x0A,  // G
        6 => 0x1D,  // Z
        7 => 0x1B,  // X
        8 => 0x06,  // C
        9 => 0x19,  // V
        10 => 0x64, // ISO section
        11 => 0x05, // B
        12 => 0x14, // Q
        13 => 0x1A, // W
        14 => 0x08, // E
        15 => 0x15, // R
        16 => 0x1C, // Y
        17 => 0x17, // T
        18 => 0x1E, // 1
        19 => 0x1F, // 2
        20 => 0x20, // 3
        21 => 0x21, // 4
        22 => 0x23, // 6
        23 => 0x22, // 5
        24 => 0x2E, // =
        25 => 0x26, // 9
        26 => 0x24, // 7
        27 => 0x2D, // -
        28 => 0x25, // 8
        29 => 0x27, // 0
        30 => 0x30, // ]
        31 => 0x12, // O
        32 => 0x18, // U
        33 => 0x2F, // [
        34 => 0x0C, // I
        35 => 0x13, // P
        36 => 0x28, // Return
        37 => 0x0F, // L
        38 => 0x0D, // J
        39 => 0x34, // '
        40 => 0x0E, // K
        41 => 0x33, // ;
        42 => 0x31, // backslash
        43 => 0x36, // ,
        44 => 0x38, // /
        45 => 0x11, // N
        46 => 0x10, // M
        47 => 0x37, // .
        48 => 0x2B, // Tab
        49 => 0x2C, // Space
        50 => 0x35, // `
        51 => 0x2A, // Delete (Backspace)
        53 => 0x29, // Escape
        54 => HID_RCTRL,  // Right Command -> Right Ctrl
        55 => HID_LCTRL,  // Left Command  -> Left Ctrl
        56 => HID_LSHIFT,
        57 => HID_CAPSLOCK,
        58 => HID_LALT,   // Left Option
        59 => HID_LGUI,   // Left Control -> Windows key
        60 => HID_RSHIFT,
        61 => HID_RALT,   // Right Option
        62 => HID_RGUI,   // Right Control -> Windows key
        65 => 0x63, // keypad .
        67 => 0x55, // keypad *
        69 => 0x57, // keypad +
        71 => 0x53, // keypad Clear -> Num Lock
        75 => 0x54, // keypad /
        76 => 0x58, // keypad Enter
        78 => 0x56, // keypad -
        81 => 0x67, // keypad =
        82 => 0x62, // keypad 0
        83 => 0x59,
        84 => 0x5A,
        85 => 0x5B,
        86 => 0x5C,
        87 => 0x5D,
        88 => 0x5E,
        89 => 0x5F,
        91 => 0x60,
        92 => 0x61, // keypad 9
        93 => 0x89, // JIS Yen
        94 => 0x87, // JIS underscore
        96 => 0x3E,  // F5
        97 => 0x3F,  // F6
        98 => 0x40,  // F7
        99 => 0x3C,  // F3
        100 => 0x41, // F8
        101 => 0x42, // F9
        103 => 0x44, // F11
        105 => 0x68, // F13
        107 => 0x69, // F14
        109 => 0x43, // F10
        110 => 0x65, // context menu
        111 => 0x45, // F12
        113 => 0x6A, // F15
        114 => 0x49, // Help -> Insert
        115 => 0x4A, // Home
        116 => 0x4B, // Page Up
        117 => 0x4C, // Forward Delete
        118 => 0x3D, // F4
        119 => 0x4D, // End
        120 => 0x3B, // F2
        121 => 0x4E, // Page Down
        122 => 0x3A, // F1
        123 => 0x50, // Left
        124 => 0x4F, // Right
        125 => 0x51, // Down
        126 => 0x52, // Up
        _ => return None,
    })
}

/// HID usage -> Windows set-1 scan code and whether it needs the E0 (extended) prefix.
#[allow(dead_code)]
pub fn hid_to_win(hid: u16) -> Option<(u16, bool)> {
    const LETTERS: [u16; 26] = [
        0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19,
        0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
    ];
    Some(match hid {
        0x04..=0x1D => (LETTERS[(hid - 0x04) as usize], false),
        0x1E..=0x27 => (0x02 + (hid - 0x1E), false), // 1..9, 0
        0x28 => (0x1C, false), // Enter
        0x29 => (0x01, false), // Esc
        0x2A => (0x0E, false), // Backspace
        0x2B => (0x0F, false), // Tab
        0x2C => (0x39, false), // Space
        0x2D => (0x0C, false),
        0x2E => (0x0D, false),
        0x2F => (0x1A, false),
        0x30 => (0x1B, false),
        0x31 | 0x32 => (0x2B, false),
        0x33 => (0x27, false),
        0x34 => (0x28, false),
        0x35 => (0x29, false),
        0x36 => (0x33, false),
        0x37 => (0x34, false),
        0x38 => (0x35, false),
        0x39 => (0x3A, false), // Caps Lock
        0x3A..=0x43 => (0x3B + (hid - 0x3A), false), // F1..F10
        0x44 => (0x57, false), // F11
        0x45 => (0x58, false), // F12
        0x46 => (0x37, true),  // Print Screen
        0x47 => (0x46, false), // Scroll Lock
        0x49 => (0x52, true),  // Insert
        0x4A => (0x47, true),  // Home
        0x4B => (0x49, true),  // Page Up
        0x4C => (0x53, true),  // Delete
        0x4D => (0x4F, true),  // End
        0x4E => (0x51, true),  // Page Down
        0x4F => (0x4D, true),  // Right
        0x50 => (0x4B, true),  // Left
        0x51 => (0x50, true),  // Down
        0x52 => (0x48, true),  // Up
        0x53 => (0x45, false), // Num Lock
        0x54 => (0x35, true),  // keypad /
        0x55 => (0x37, false), // keypad *
        0x56 => (0x4A, false), // keypad -
        0x57 => (0x4E, false), // keypad +
        0x58 => (0x1C, true),  // keypad Enter
        0x59 => (0x4F, false), // keypad 1
        0x5A => (0x50, false),
        0x5B => (0x51, false),
        0x5C => (0x4B, false),
        0x5D => (0x4C, false),
        0x5E => (0x4D, false),
        0x5F => (0x47, false),
        0x60 => (0x48, false),
        0x61 => (0x49, false), // keypad 9
        0x62 => (0x52, false), // keypad 0
        0x63 => (0x53, false), // keypad .
        0x64 => (0x56, false), // ISO extra key
        0x65 => (0x5D, true),  // context menu
        0x67 => (0x59, false), // keypad =
        0x68 => (0x64, false), // F13
        0x69 => (0x65, false), // F14
        0x6A => (0x66, false), // F15
        0x87 => (0x73, false), // Intl1
        0x89 => (0x7D, false), // Intl3
        HID_LCTRL => (0x1D, false),
        HID_LSHIFT => (0x2A, false),
        HID_LALT => (0x38, false),
        HID_LGUI => (0x5B, true),
        HID_RCTRL => (0x1D, true),
        HID_RSHIFT => (0x36, false),
        HID_RALT => (0x38, true),
        HID_RGUI => (0x5C, true),
        _ => return None,
    })
}

/// Windows scan code (+ E0 prefix) -> HID usage: the reverse of `hid_to_win`,
/// so a PC driving a Mac gets Ctrl -> Command, Windows key -> Control, Alt -> Option.
#[allow(dead_code)]
pub fn win_to_hid(scan: u16, extended: bool) -> Option<u16> {
    static TABLE: std::sync::OnceLock<std::collections::HashMap<(u16, bool), u16>> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut m = std::collections::HashMap::new();
        for hid in 0u16..=0xFF {
            if let Some(k) = hid_to_win(hid) {
                m.entry(k).or_insert(hid);
            }
        }
        m
    });
    t.get(&(scan, extended)).copied().or_else(|| match (scan, extended) {
        // Keys Windows reports with a different prefix than it accepts.
        (0x36, true) => Some(HID_RSHIFT),
        (0x45, true) => Some(0x53), // Num Lock
        _ => None,
    })
}

/// HID usage -> macOS virtual key code: the reverse of `mac_to_hid`.
#[allow(dead_code)]
pub fn hid_to_mac(hid: u16) -> Option<u16> {
    static TABLE: std::sync::OnceLock<std::collections::HashMap<u16, u16>> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut m = std::collections::HashMap::new();
        for code in 0u16..128 {
            if let Some(h) = mac_to_hid(code) {
                m.entry(h).or_insert(code);
            }
        }
        m
    });
    t.get(&hid).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_to_mac_roundtrip_and_shortcuts() {
        // Every key a Mac can send comes back to the same Mac key from Windows.
        for code in 0u16..128 {
            if let Some(hid) = mac_to_hid(code) {
                let (scan, ext) = hid_to_win(hid).unwrap();
                let back = win_to_hid(scan, ext).and_then(hid_to_mac).unwrap();
                assert_eq!(mac_to_hid(back), mac_to_hid(code), "mac {code}");
            }
        }
        assert_eq!(win_to_hid(0x1D, false).and_then(hid_to_mac), Some(55)); // Ctrl -> Command
        assert_eq!(win_to_hid(0x5B, true).and_then(hid_to_mac), Some(59)); // Win -> Control
        assert_eq!(win_to_hid(0x38, false).and_then(hid_to_mac), Some(58)); // Alt -> Option
        assert_eq!(win_to_hid(0x2E, false).and_then(hid_to_mac), Some(8)); // C
        assert_eq!(win_to_hid(0x48, true).and_then(hid_to_mac), Some(126)); // Up
    }

    #[test]
    fn every_mac_key_reaches_windows() {
        for code in 0u16..128 {
            if let Some(hid) = mac_to_hid(code) {
                assert!(hid_to_win(hid).is_some(), "mac {code} -> hid {hid:#x} has no Windows scan code");
            }
        }
    }

    #[test]
    fn spot_checks() {
        assert_eq!(mac_to_hid(0).and_then(hid_to_win), Some((0x1E, false))); // A
        assert_eq!(mac_to_hid(55).and_then(hid_to_win), Some((0x1D, false))); // Cmd -> Ctrl
        assert_eq!(mac_to_hid(126).and_then(hid_to_win), Some((0x48, true))); // Up
        assert_eq!(mac_to_hid(29).and_then(hid_to_win), Some((0x0B, false))); // 0
    }
}
