//! Shared clipboard: copy text or an image on one computer, paste it on the other.
//!
//! One thread per process owns the system clipboard. It notices local copies
//! (by polling the OS change counter) and applies copies that arrived from the
//! other computer. A hash of the last content seen in either direction stops
//! copies bouncing back and forth.

use crate::common::log;
use crate::protocol::Msg;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use sha2::{Digest, Sha256};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

/// Bigger copies are not shared (they would stall the mouse while sending).
pub const MAX_TEXT: usize = 4 << 20;
pub const MAX_PNG: usize = 24 << 20;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Clip {
    pub text: Option<String>,
    /// Image as PNG bytes.
    pub png: Option<Vec<u8>>,
}

impl Clip {
    pub fn is_empty(&self) -> bool {
        self.text.as_deref().map(str::is_empty).unwrap_or(true) && self.png.is_none()
    }

    pub fn hash(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(self.text.as_deref().unwrap_or("").as_bytes());
        h.update([0xff]);
        h.update(self.png.as_deref().unwrap_or(&[]));
        h.finalize().into()
    }

    pub fn to_msg(&self) -> Msg {
        Msg::Clip { text: self.text.clone(), png: self.png.as_ref().map(|p| B64.encode(p)) }
    }

    pub fn from_msg(text: Option<String>, png: Option<String>) -> Clip {
        Clip { text, png: png.and_then(|p| B64.decode(p).ok()) }
    }

    /// Drop parts that are too big to share.
    fn limited(mut self) -> Clip {
        if self.text.as_ref().map(|t| t.len() > MAX_TEXT).unwrap_or(false) {
            self.text = None;
        }
        if self.png.as_ref().map(|p| p.len() > MAX_PNG).unwrap_or(false) {
            self.png = None;
        }
        self
    }

    /// Short description for logs and the UI, e.g. "text (12 characters)".
    pub fn describe(&self) -> String {
        match (&self.text, &self.png) {
            (_, Some(p)) => match png_size(p) {
                Some((w, h)) => format!("an image ({w} × {h})"),
                None => "an image".into(),
            },
            (Some(t), None) => {
                let n = t.chars().count();
                format!("text ({n} character{})", if n == 1 { "" } else { "s" })
            }
            _ => "nothing".into(),
        }
    }
}

/// The OS clipboard.
trait Board {
    /// Changes whenever anything is copied.
    fn seq(&self) -> u64;
    /// Current content, or None when there is nothing to share (empty, files,
    /// or marked private by a password manager).
    fn read(&self) -> Option<Clip>;
    fn write(&self, c: &Clip);
}

fn system_board() -> Box<dyn Board> {
    if let Ok(path) = std::env::var("EDGELINK_TEST_CLIP_FILE") {
        return Box::new(FileBoard(path.into()));
    }
    #[cfg(target_os = "macos")]
    return Box::new(mac::MacBoard);
    #[cfg(windows)]
    return Box::new(win::WinBoard);
    #[allow(unreachable_code)]
    Box::new(NoBoard)
}

#[allow(dead_code)]
struct NoBoard;
impl Board for NoBoard {
    fn seq(&self) -> u64 {
        0
    }
    fn read(&self) -> Option<Clip> {
        None
    }
    fn write(&self, _: &Clip) {}
}

/// Testing: a text file stands in for the clipboard.
struct FileBoard(std::path::PathBuf);
impl Board for FileBoard {
    fn seq(&self) -> u64 {
        std::fs::metadata(&self.0)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
    }
    fn read(&self) -> Option<Clip> {
        let text = std::fs::read_to_string(&self.0).ok()?;
        Some(Clip { text: Some(text), png: None })
    }
    fn write(&self, c: &Clip) {
        if let Some(p) = &c.png {
            let _ = std::fs::write(self.0.with_extension("png"), p);
        }
        let _ = std::fs::write(&self.0, c.text.as_deref().unwrap_or(""));
    }
}

/// Handle to the clipboard thread.
pub struct ClipSync {
    tx: Mutex<Sender<Clip>>,
}

impl ClipSync {
    /// Start watching. `on_copy` runs (on the clipboard thread) for each local copy.
    pub fn start(on_copy: impl Fn(Clip) + Send + 'static) -> ClipSync {
        let (tx, rx) = mpsc::channel::<Clip>();
        thread::spawn(move || {
            let board = system_board();
            let mut last_seq = board.seq();
            let mut last_hash = [0u8; 32];
            loop {
                match rx.recv_timeout(Duration::from_millis(300)) {
                    Ok(c) => {
                        let h = c.hash();
                        if h != last_hash && !c.is_empty() {
                            last_hash = h;
                            board.write(&c);
                        }
                        last_seq = board.seq();
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {
                        let seq = board.seq();
                        if seq == last_seq {
                            continue;
                        }
                        last_seq = seq;
                        // Give the copying app a moment to finish writing.
                        thread::sleep(Duration::from_millis(60));
                        let Some(c) = board.read().map(Clip::limited) else { continue };
                        if c.is_empty() {
                            continue;
                        }
                        let h = c.hash();
                        if h != last_hash {
                            last_hash = h;
                            on_copy(c);
                        }
                    }
                }
            }
        });
        ClipSync { tx: Mutex::new(tx) }
    }

    /// Put content that came from the other computer on this clipboard.
    pub fn apply(&self, c: Clip) {
        let _ = self.tx.lock().unwrap().send(c);
    }
}

pub fn log_clip(dir: &str, c: &Clip) {
    log(format!("clipboard: {dir} {}", c.describe()));
}

// ---------------------------------------------------------------- images --

fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    // IHDR: width and height right after the 8-byte signature and 8-byte chunk header.
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let w = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(png[20..24].try_into().ok()?);
    Some((w, h))
}

/// Decode a PNG to 8-bit RGBA.
#[allow(dead_code)]
pub fn png_to_rgba(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut d = png::Decoder::new(std::io::Cursor::new(png));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let px = (w * h) as usize;
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..px * 4].to_vec(),
        png::ColorType::Rgb => buf[..px * 3].chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::Grayscale => buf[..px].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..px * 2].chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Indexed => return None, // EXPAND turns these into RGB(A)
    };
    Some((w, h, rgba))
}

#[allow(dead_code)]
pub fn rgba_to_png(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut e = png::Encoder::new(&mut out, w, h);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut wr = e.write_header().ok()?;
        wr.write_image_data(rgba).ok()?;
    }
    Some(out)
}

/// Windows CF_DIB (BITMAPINFOHEADER + pixels, 24 or 32 bit) to PNG.
#[allow(dead_code)]
pub fn dib_to_png(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |o: usize| dib.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let header = u32_at(0)? as usize;
    let w = u32_at(4)? as i32;
    let h = u32_at(8)? as i32;
    let bpp = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let compression = u32_at(16)?;
    let colors_used = u32_at(32)? as usize;
    if w <= 0 || h == 0 || !(bpp == 24 || bpp == 32) || !(compression == 0 || compression == 3) {
        return None;
    }
    let (w, top_down, h) = (w as usize, h < 0, h.unsigned_abs() as usize);
    let masks = if compression == 3 && header == 40 { 12 } else { 0 };
    let start = header + masks + colors_used * 4;
    let stride = (w * bpp as usize).div_ceil(32) * 4;
    if dib.len() < start + stride * h {
        return None;
    }
    let step = bpp as usize / 8;
    let mut rgba = Vec::with_capacity(w * h * 4);
    let mut any_alpha = false;
    for y in 0..h {
        let row = if top_down { y } else { h - 1 - y };
        let line = &dib[start + row * stride..];
        for x in 0..w {
            let p = &line[x * step..];
            let a = if bpp == 32 { p[3] } else { 255 };
            any_alpha |= bpp == 32 && a != 0;
            rgba.extend_from_slice(&[p[2], p[1], p[0], a]);
        }
    }
    if bpp == 32 && !any_alpha {
        // Most apps leave the alpha byte at 0: treat as opaque.
        rgba.chunks_mut(4).for_each(|c| c[3] = 255);
    }
    rgba_to_png(w as u32, h as u32, &rgba)
}

/// PNG to Windows CF_DIB (32-bit, bottom-up).
#[allow(dead_code)]
pub fn png_to_dib(png: &[u8]) -> Option<Vec<u8>> {
    let (w, h, rgba) = png_to_rgba(png)?;
    let mut dib = Vec::with_capacity(40 + rgba.len());
    for v in [40u32, w, h] {
        dib.extend_from_slice(&v.to_le_bytes());
    }
    dib.extend_from_slice(&1u16.to_le_bytes()); // planes
    dib.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&((w * h * 4) as u32).to_le_bytes());
    dib.extend_from_slice(&[0u8; 16]); // resolution, palette
    for y in (0..h as usize).rev() {
        for p in rgba[y * w as usize * 4..(y + 1) * w as usize * 4].chunks(4) {
            dib.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    }
    Some(dib)
}

// ----------------------------------------------------------------- macOS --

#[cfg(target_os = "macos")]
mod mac {
    use super::{Board, Clip};
    use std::ffi::{c_char, c_void, CStr, CString};

    type Id = *mut c_void;
    type Sel = *mut c_void;

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(p: *mut c_void);
    }
    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}

    fn sel(s: &str) -> Sel {
        let c = CString::new(s).unwrap();
        unsafe { sel_registerName(c.as_ptr()) }
    }
    fn class(s: &str) -> Id {
        let c = CString::new(s).unwrap();
        unsafe { objc_getClass(c.as_ptr()) }
    }
    macro_rules! msg {
        ($ret:ty; $obj:expr, $sel:expr $(, $t:ty = $a:expr)*) => {{
            let f: extern "C" fn(Id, Sel $(, $t)*) -> $ret =
                std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            f($obj, sel($sel) $(, $a)*)
        }};
    }

    unsafe fn ns_string(s: &str) -> Id {
        let alloc = msg!(Id; class("NSString"), "alloc");
        let st = msg!(Id; alloc, "initWithBytes:length:encoding:", *const u8 = s.as_ptr(), usize = s.len(), usize = 4);
        msg!(Id; st, "autorelease")
    }
    unsafe fn ns_data(b: &[u8]) -> Id {
        msg!(Id; class("NSData"), "dataWithBytes:length:", *const u8 = b.as_ptr(), usize = b.len())
    }
    unsafe fn bytes(data: Id) -> Option<Vec<u8>> {
        if data.is_null() {
            return None;
        }
        let len = msg!(usize; data, "length");
        let p = msg!(*const u8; data, "bytes");
        if p.is_null() || len == 0 {
            return None;
        }
        Some(std::slice::from_raw_parts(p, len).to_vec())
    }
    unsafe fn board() -> Id {
        msg!(Id; class("NSPasteboard"), "generalPasteboard")
    }
    unsafe fn has_type(pb: Id, t: &str) -> bool {
        let types = msg!(Id; pb, "types");
        !types.is_null() && msg!(u8; types, "containsObject:", Id = ns_string(t)) != 0
    }
    unsafe fn tiff_to_png(tiff: Id) -> Option<Vec<u8>> {
        let rep = msg!(Id; class("NSBitmapImageRep"), "imageRepWithData:", Id = tiff);
        if rep.is_null() {
            return None;
        }
        let props = msg!(Id; class("NSDictionary"), "dictionary");
        bytes(msg!(Id; rep, "representationUsingType:properties:", usize = 4, Id = props))
    }

    struct Pool(*mut c_void);
    impl Pool {
        fn new() -> Pool {
            Pool(unsafe { objc_autoreleasePoolPush() })
        }
    }
    impl Drop for Pool {
        fn drop(&mut self) {
            unsafe { objc_autoreleasePoolPop(self.0) }
        }
    }

    pub struct MacBoard;
    impl Board for MacBoard {
        fn seq(&self) -> u64 {
            let _p = Pool::new();
            unsafe { msg!(isize; board(), "changeCount") as u64 }
        }

        fn read(&self) -> Option<Clip> {
            let _p = Pool::new();
            unsafe {
                let pb = board();
                // Passwords from password managers, and files (not shared yet).
                for t in [
                    "org.nspasteboard.ConcealedType",
                    "org.nspasteboard.TransientType",
                    "org.nspasteboard.AutoGeneratedType",
                    "public.file-url",
                ] {
                    if has_type(pb, t) {
                        return None;
                    }
                }
                let s = msg!(Id; pb, "stringForType:", Id = ns_string("public.utf8-plain-text"));
                let text = if s.is_null() {
                    None
                } else {
                    let c = msg!(*const c_char; s, "UTF8String");
                    (!c.is_null()).then(|| CStr::from_ptr(c).to_string_lossy().into_owned())
                };
                let png = bytes(msg!(Id; pb, "dataForType:", Id = ns_string("public.png"))).or_else(|| {
                    let tiff = msg!(Id; pb, "dataForType:", Id = ns_string("public.tiff"));
                    if tiff.is_null() {
                        None
                    } else {
                        tiff_to_png(tiff)
                    }
                });
                Some(Clip { text, png })
            }
        }

        fn write(&self, c: &Clip) {
            let _p = Pool::new();
            unsafe {
                let pb = board();
                msg!(isize; pb, "clearContents");
                if let Some(t) = &c.text {
                    msg!(u8; pb, "setString:forType:", Id = ns_string(t), Id = ns_string("public.utf8-plain-text"));
                }
                if let Some(p) = &c.png {
                    let data = ns_data(p);
                    msg!(u8; pb, "setData:forType:", Id = data, Id = ns_string("public.png"));
                    // Older apps only read TIFF.
                    let rep = msg!(Id; class("NSBitmapImageRep"), "imageRepWithData:", Id = data);
                    if !rep.is_null() {
                        let tiff = msg!(Id; rep, "TIFFRepresentation");
                        if !tiff.is_null() {
                            msg!(u8; pb, "setData:forType:", Id = tiff, Id = ns_string("public.tiff"));
                        }
                    }
                }
            }
        }
    }
}

// --------------------------------------------------------------- Windows --

#[cfg(windows)]
mod win {
    use super::{dib_to_png, png_to_dib, Board, Clip};
    use std::ptr::null_mut;
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::Memory::*;

    const CF_UNICODETEXT: u32 = 13;
    const CF_DIB: u32 = 8;
    const CF_HDROP: u32 = 15;

    fn format(name: &str) -> u32 {
        let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
        unsafe { RegisterClipboardFormatW(w.as_ptr()) }
    }

    struct Open;
    impl Open {
        fn new() -> Option<Open> {
            for _ in 0..20 {
                if unsafe { OpenClipboard(null_mut()) } != 0 {
                    return Some(Open);
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            None
        }
    }
    impl Drop for Open {
        fn drop(&mut self) {
            unsafe { CloseClipboard() };
        }
    }

    unsafe fn get(fmt: u32) -> Option<Vec<u8>> {
        let h = GetClipboardData(fmt);
        if h.is_null() {
            return None;
        }
        let p = GlobalLock(h) as *const u8;
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p, GlobalSize(h)).to_vec();
        GlobalUnlock(h);
        Some(v)
    }

    unsafe fn set(fmt: u32, data: &[u8]) {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1));
        if h.is_null() {
            return;
        }
        let p = GlobalLock(h) as *mut u8;
        if p.is_null() {
            GlobalFree(h);
            return;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        GlobalUnlock(h);
        if SetClipboardData(fmt, h).is_null() {
            GlobalFree(h);
        }
    }

    pub struct WinBoard;
    impl Board for WinBoard {
        fn seq(&self) -> u64 {
            unsafe { GetClipboardSequenceNumber() as u64 }
        }

        fn read(&self) -> Option<Clip> {
            unsafe {
                // Password managers mark secrets with these; files are not shared yet.
                for f in [format("ExcludeClipboardContentFromMonitorProcessing"), format("Clipboard Viewer Ignore"), CF_HDROP] {
                    if IsClipboardFormatAvailable(f) != 0 {
                        return None;
                    }
                }
                let _open = Open::new()?;
                let text = get(CF_UNICODETEXT).map(|b| {
                    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
                    String::from_utf16_lossy(&w[..end])
                });
                let png = get(format("PNG")).or_else(|| get(CF_DIB).and_then(|d| dib_to_png(&d)));
                Some(Clip { text, png })
            }
        }

        fn write(&self, c: &Clip) {
            unsafe {
                let Some(_open) = Open::new() else { return };
                EmptyClipboard();
                if let Some(t) = &c.text {
                    // Windows apps expect CRLF line endings.
                    let t = t.replace("\r\n", "\n").replace('\n', "\r\n");
                    let w: Vec<u8> = t.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect();
                    set(CF_UNICODETEXT, &w);
                }
                if let Some(p) = &c.png {
                    set(format("PNG"), p);
                    if let Some(d) = png_to_dib(p) {
                        set(CF_DIB, &d);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_png() -> Vec<u8> {
        let (w, h) = (3u32, 2u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| [i as u8 * 40, 255 - i as u8 * 30, 7, 255]).collect();
        rgba_to_png(w, h, &rgba).unwrap()
    }

    #[test]
    fn png_dib_roundtrip_keeps_pixels() {
        let png = sample_png();
        let dib = png_to_dib(&png).unwrap();
        let back = dib_to_png(&dib).unwrap();
        assert_eq!(png_to_rgba(&png).unwrap(), png_to_rgba(&back).unwrap());
    }

    #[test]
    fn dib_24bit_bottom_up_with_padding() {
        // 1x2 image, 24 bpp: rows padded to 4 bytes, stored bottom row first.
        let mut dib = Vec::new();
        for v in [40u32, 1, 2] {
            dib.extend_from_slice(&v.to_le_bytes());
        }
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&24u16.to_le_bytes());
        dib.extend_from_slice(&[0u8; 24]);
        dib.extend_from_slice(&[0, 0, 255, 0]); // bottom: red (BGR) + pad
        dib.extend_from_slice(&[255, 0, 0, 0]); // top: blue
        let (w, h, rgba) = png_to_rgba(&dib_to_png(&dib).unwrap()).unwrap();
        assert_eq!((w, h), (1, 2));
        assert_eq!(rgba, vec![0, 0, 255, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn message_roundtrip_and_describe() {
        let c = Clip { text: Some("héllo\nworld".into()), png: Some(sample_png()) };
        let Msg::Clip { text, png } = c.to_msg() else { panic!() };
        assert_eq!(Clip::from_msg(text, png), c);
        assert_eq!(c.describe(), "an image (3 × 2)");
        assert_eq!(Clip { text: Some("ab".into()), png: None }.describe(), "text (2 characters)");
        assert_ne!(c.hash(), Clip::default().hash());
    }
}
