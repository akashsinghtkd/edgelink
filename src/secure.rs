//! Encrypted, authenticated channel over TCP.
//!
//! 1. Each side makes a fresh X25519 key pair. The host first sends only a
//!    commitment (a hash) to its public key, the client answers with its
//!    public key, and the host then reveals its own, which the client checks
//!    against the commitment. Nobody can pick a key after seeing the other
//!    side's, so a machine-in-the-middle can't try keys until the pairing
//!    codes match: it gets one blind 1-in-a-million guess per attempt.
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
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use x25519_dalek::{EphemeralSecret, PublicKey};

const MAGIC: &[u8; 4] = b"EDL3";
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

fn commitment(public_key: &[u8; 32]) -> [u8; 32] {
    Sha256::new().chain_update(b"edgelink v3 commitment").chain_update(public_key).finalize().into()
}

/// The first thing each side sends: `MAGIC` + 32 bytes.
fn send_opening(mut stream: &TcpStream, body: &[u8; 32]) -> io::Result<()> {
    let mut out = [0u8; 36];
    out[..4].copy_from_slice(MAGIC);
    out[4..].copy_from_slice(body);
    stream.write_all(&out)
}

fn read_opening(mut stream: &TcpStream) -> io::Result<[u8; 32]> {
    let mut buf = [0u8; 36];
    stream.read_exact(&mut buf)?;
    if &buf[..4] != MAGIC {
        return Err(bad("the two computers run different versions of EdgeLink; update both"));
    }
    let mut body = [0u8; 32];
    body.copy_from_slice(&buf[4..]);
    Ok(body)
}

pub fn handshake(stream: &TcpStream, is_host: bool) -> io::Result<Session> {
    let secret = EphemeralSecret::random_from_rng(rand::rngs::OsRng);
    let mine = PublicKey::from(&secret);

    // The order matters: see step 1 at the top of this file.
    let their_key = if is_host {
        send_opening(stream, &commitment(mine.as_bytes()))?;
        let key = read_opening(stream)?;
        (&*stream).write_all(mine.as_bytes())?;
        key
    } else {
        let committed = match read_opening(stream) {
            Ok(c) => c,
            Err(e) => {
                // Let an older host see a version mismatch, not just a closed connection.
                if e.kind() == io::ErrorKind::InvalidData {
                    let _ = send_opening(stream, &[0u8; 32]);
                }
                return Err(e);
            }
        };
        send_opening(stream, mine.as_bytes())?;
        let mut key = [0u8; 32];
        (&*stream).read_exact(&mut key)?;
        if commitment(&key) != committed {
            return Err(bad("the other computer changed its key during the handshake"));
        }
        key
    };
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
    hk.expand(b"edgelink v3 host->client", &mut h2c).map_err(|_| bad("key derivation"))?;
    hk.expand(b"edgelink v3 client->host", &mut c2h).map_err(|_| bad("key derivation"))?;
    hk.expand(b"edgelink v3 pairing code", &mut code).map_err(|_| bad("key derivation"))?;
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

    /// A connected pair: (the side under test, the side the test plays by hand).
    fn pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (b, _) = l.accept().unwrap();
        for s in [&a, &b] {
            s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        }
        (a, b)
    }

    fn new_key() -> [u8; 32] {
        *PublicKey::from(&EphemeralSecret::random_from_rng(rand::rngs::OsRng)).as_bytes()
    }

    fn nothing_sent_yet(s: &TcpStream) -> bool {
        s.set_read_timeout(Some(std::time::Duration::from_millis(200))).unwrap();
        let waiting = s.peek(&mut [0u8; 1]).is_err();
        s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        waiting
    }

    /// The attack the commitment stops: see the client's key, then swap in a
    /// key chosen so that both screens show the same code.
    #[test]
    fn host_key_cannot_change_after_seeing_the_clients() {
        let (victim, attacker) = pair();
        let t = std::thread::spawn(move || handshake(&victim, false).map(|s| s.code));
        assert!(nothing_sent_yet(&attacker), "client showed its key before the host committed");
        send_opening(&attacker, &commitment(&new_key())).unwrap();
        read_opening(&attacker).unwrap(); // the client's key
        (&attacker).write_all(&new_key()).unwrap();
        assert!(t.join().unwrap().unwrap_err().to_string().contains("changed its key"));
    }

    /// The other direction: the host shows its key only once it has the client's.
    #[test]
    fn host_hides_its_key_until_it_has_the_clients() {
        let (victim, attacker) = pair();
        let t = std::thread::spawn(move || handshake(&victim, true).map(|s| s.transcript));
        let committed = read_opening(&attacker).unwrap();
        assert!(nothing_sent_yet(&attacker), "host revealed its key too early");
        let theirs = new_key();
        send_opening(&attacker, &theirs).unwrap();
        let mut key = [0u8; 32];
        (&attacker).read_exact(&mut key).unwrap();
        assert_ne!(committed, key);
        assert_eq!(committed, commitment(&key));
        let transcript = t.join().unwrap().unwrap();
        assert_eq!((&transcript[..32], &transcript[32..]), (&key[..], &theirs[..]));
    }

    /// No falling back to the old handshake, and both sides can say why.
    #[test]
    fn older_versions_are_refused() {
        for is_host in [true, false] {
            let (new, old) = pair();
            let t = std::thread::spawn(move || handshake(&new, is_host).map(|s| s.code));
            let mut hello = b"EDL2".to_vec();
            hello.extend_from_slice(&new_key());
            (&old).write_all(&hello).unwrap();
            assert!(t.join().unwrap().unwrap_err().to_string().contains("update both"));
            let mut reply = [0u8; 36];
            (&old).read_exact(&mut reply).unwrap();
            assert_eq!(&reply[..4], MAGIC);
        }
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
