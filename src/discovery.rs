//! LAN discovery over UDP broadcast.

use crate::common::log;
use crate::protocol::{discovery_port, Announce, APP};
use std::net::{IpAddr, UdpSocket};
use std::thread;
use std::time::Duration;

/// Broadcast `a` every 2 seconds, forever, on a background thread.
pub fn spawn_announcer(a: Announce) {
    thread::spawn(move || loop {
        match UdpSocket::bind("0.0.0.0:0") {
            Ok(sock) => {
                let _ = sock.set_broadcast(true);
                let body = serde_json::to_vec(&a).expect("announce encodes");
                loop {
                    if let Err(e) = sock.send_to(&body, ("255.255.255.255", discovery_port())) {
                        log(format!("discovery: broadcast failed: {e}"));
                        break; // network changed; rebind
                    }
                    thread::sleep(Duration::from_secs(2));
                }
            }
            Err(e) => log(format!("discovery: cannot open socket: {e}")),
        }
        thread::sleep(Duration::from_secs(3));
    });
}

/// Call `on_found` for every valid announcement heard, on a background thread.
#[allow(dead_code)] // used by the macOS host only
pub fn spawn_listener<F>(on_found: F)
where
    F: Fn(Announce, IpAddr) + Send + 'static,
{
    thread::spawn(move || loop {
        match bind_shared(discovery_port()) {
            Ok(sock) => {
                let mut buf = [0u8; 2048];
                loop {
                    match sock.recv_from(&mut buf) {
                        Ok((n, from)) => {
                            if let Ok(a) = serde_json::from_slice::<Announce>(&buf[..n]) {
                                if a.app == APP {
                                    on_found(a, from.ip());
                                }
                            }
                        }
                        Err(e) => {
                            log(format!("discovery: receive failed: {e}"));
                            break;
                        }
                    }
                }
            }
            Err(e) => log(format!("discovery: cannot listen on UDP {}: {e}", discovery_port())),
        }
        thread::sleep(Duration::from_secs(3));
    });
}

/// Bind a UDP port that several listeners may share (announcements are broadcasts).
fn bind_shared(port: u16) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    #[cfg(unix)]
    s.set_reuse_port(true)?;
    s.bind(&std::net::SocketAddr::from(([0, 0, 0, 0], port)).into())?;
    Ok(s.into())
}
