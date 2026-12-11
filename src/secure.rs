//! Encrypted, authenticated channel over TCP.
//!
//! 1. Both sides send `MAGIC` + a fresh X25519 public key.
//! 2. HKDF-SHA256 over the shared secret (salted with both public keys)
//!    gives one ChaCha20-Poly1305 key per direction plus a 6-digit pairing
//!    code. The code is shown on both screens at first approval; if a
//!    machine-in-the-middle sat between them, the codes would differ.
//! 3. Every message is `len(4, BE) || ciphertext+tag`, with a per-direction
//!    counter as nonce, so replayed, reordered or altered frames fail.
//! 4. Saved trust is proven with HMAC(secret, role || transcript); the
//!    secret itself is never sent again after pairing.

use crate::protocol::Msg;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use x25519_dalek::{EphemeralSecret, PublicKey};

const MAGIC: &[u8; 4] = b"EDL2";
/// Large enough for a copied image (base64 inside JSON).
const MAX_FRAME: usize = 48 << 20;

pub struct Session {
    pub reader: SecureReader,
    pub writer: SecureWriter,
    /// host public key || client public key
    pub transcript: [u8; 64],
    /// 6-digit code both screens show during first approval.
    pub code: String,
}

pub struct SecureWriter {
    stream: TcpStream,
    cipher: ChaCha20Poly1305,
    counter: u64,
}

pub struct SecureReader {
    stream: TcpStream,
    cipher: ChaCha20Poly1305,
    counter: u64,
}

fn nonce(counter: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[..8].copy_from_slice(&counter.to_le_bytes());
    *Nonce::from_slice(&n)
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

pub fn handshake(stream: &TcpStream, is_host: bool) -> io::Result<Session> {
    let secret = EphemeralSecret::random_from_rng(rand::rngs::OsRng);
    let mine = PublicKey::from(&secret);

    let mut out = [0u8; 36];
    out[..4].copy_from_slice(MAGIC);
    out[4..].copy_from_slice(mine.as_bytes());
    (&*stream).write_all(&out)?;

    let mut theirs = [0u8; 36];
    (&*stream).read_exact(&mut theirs)?;
    if &theirs[..4] != MAGIC {
        return Err(bad("the other computer runs an older EdgeLink; update both"));
    }
    let mut their_key = [0u8; 32];
    their_key.copy_from_slice(&theirs[4..]);
    let their_pub = PublicKey::from(their_key);

    let shared = secret.diffie_hellman(&their_pub);
    if !shared.was_contributory() {
        return Err(bad("invalid key from the other computer"));
    }

    let (host_pub, client_pub) = if is_host { (mine, their_pub) } else { (their_pub, mine) };
    let mut transcript = [0u8; 64];
    transcript[..32].copy_from_slice(host_pub.as_bytes());
    transcript[32..].copy_from_slice(client_pub.as_bytes());

    let hk = Hkdf::<Sha256>::new(Some(&transcript), shared.as_bytes());
    let (mut h2c, mut c2h, mut code) = ([0u8; 32], [0u8; 32], [0u8; 4]);
    hk.expand(b"edgelink v2 host->client", &mut h2c).map_err(|_| bad("key derivation"))?;
    hk.expand(b"edgelink v2 client->host", &mut c2h).map_err(|_| bad("key derivation"))?;
    hk.expand(b"edgelink v2 pairing code", &mut code).map_err(|_| bad("key derivation"))?;
    let code = format!("{:06}", u32::from_be_bytes(code) % 1_000_000);

    let (send_key, recv_key) = if is_host { (h2c, c2h) } else { (c2h, h2c) };
    Ok(Session {
        writer: SecureWriter {
            stream: stream.try_clone()?,
            cipher: ChaCha20Poly1305::new(Key::from_slice(&send_key)),
            counter: 0,
        },
        reader: SecureReader {
            stream: stream.try_clone()?,
            cipher: ChaCha20Poly1305::new(Key::from_slice(&recv_key)),
            counter: 0,
        },
        transcript,
        code,
    })
}

impl SecureWriter {
    pub fn send(&mut self, m: &Msg) -> io::Result<()> {
        let body = serde_json::to_vec(m)?;
        let ct = self.cipher.encrypt(&nonce(self.counter), body.as_slice()).map_err(|_| bad("encryption failed"))?;
        self.counter += 1;
        let mut buf = Vec::with_capacity(4 + ct.len());
        buf.extend_from_slice(&(ct.len() as u32).to_be_bytes());
        buf.extend_from_slice(&ct);
        self.stream.write_all(&buf)
    }

    #[allow(dead_code)] // host only
    pub fn shutdown(&self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

impl SecureReader {
    pub fn recv(&mut self) -> io::Result<Msg> {
        let mut len = [0u8; 4];
        self.stream.read_exact(&mut len)?;
        let n = u32::from_be_bytes(len) as usize;
        if n > MAX_FRAME {
            return Err(bad("message too large"));
        }
        let mut ct = vec![0u8; n];
        self.stream.read_exact(&mut ct)?;
        let body = self.cipher.decrypt(&nonce(self.counter), ct.as_slice()).map_err(|_| bad("message failed its integrity check"))?;
        self.counter += 1;
        serde_json::from_slice(&body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    #[allow(dead_code)] // host only
    pub fn set_timeout(&self, t: Option<std::time::Duration>) {
        let _ = self.stream.set_read_timeout(t);
    }
}

/// Proof that `role` ("host"/"client") knows `secret`, bound to this session.
pub fn proof(secret: &str, role: &str, transcript: &[u8]) -> String {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret.as_bytes()).expect("hmac takes any key");
    mac.update(role.as_bytes());
    mac.update(transcript);
    mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

/// Constant-time check of a proof made with `proof`.
pub fn verify(secret: &str, role: &str, transcript: &[u8], given: &str) -> bool {
    let Some(bytes) = (0..given.len())
        .step_by(2)
        .map(|i| given.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok()))
        .collect::<Option<Vec<u8>>>()
    else {
        return false;
    };
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret.as_bytes()).expect("hmac takes any key");
    mac.update(role.as_bytes());
    mac.update(transcript);
    mac.verify_slice(&bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn handshake_encrypts_and_agrees() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut sess = handshake(&s, false).unwrap();
            let m = sess.reader.recv().unwrap();
            sess.writer.send(&Msg::Pong).unwrap();
            (sess.code, sess.transcript, m)
        });
        let s = TcpStream::connect(addr).unwrap();
        let mut sess = handshake(&s, true).unwrap();
        sess.writer.send(&Msg::Key { hid: 4, down: true }).unwrap();
        assert_eq!(sess.reader.recv().unwrap(), Msg::Pong);
        let (code, transcript, m) = t.join().unwrap();
        assert_eq!(code, sess.code);
        assert_eq!(transcript, sess.transcript);
        assert_eq!(m, Msg::Key { hid: 4, down: true });
    }

    #[test]
    fn proofs_bind_secret_role_and_session() {
        let t1 = [1u8; 64];
        let t2 = [2u8; 64];
        let p = proof("s3cret", "host", &t1);
        assert!(verify("s3cret", "host", &t1, &p));
        assert!(!verify("other", "host", &t1, &p));
        assert!(!verify("s3cret", "client", &t1, &p));
        assert!(!verify("s3cret", "host", &t2, &p)); // relayed into another session
        assert!(!verify("s3cret", "host", &t1, "zz"));
    }

    #[test]
    fn tampered_frame_is_rejected() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut sess = handshake(&s, false).unwrap();
            sess.reader.recv()
        });
        let s = TcpStream::connect(addr).unwrap();
        let sess = handshake(&s, true).unwrap();
        // A frame encrypted with the wrong key must not decrypt.
        let wrong = ChaCha20Poly1305::new(Key::from_slice(&[9u8; 32]));
        let ct = wrong.encrypt(&nonce(0), b"{\"t\":\"Leave\"}".as_slice()).unwrap();
        let mut w = &s;
        w.write_all(&(ct.len() as u32).to_be_bytes()).unwrap();
        w.write_all(&ct).unwrap();
        assert!(t.join().unwrap().is_err());
        drop(sess);
    }
}
