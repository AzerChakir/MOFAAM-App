//! Local DNS filter (architecture 6.2). Listens on 127.0.0.1 and ::1; the
//! nftables redirect sends every port 53 query here during a session.
//! Blocked names get 0.0.0.0 / ::, the Firefox DoH canary gets NXDOMAIN,
//! everything else goes unchanged to the real upstream servers.

pub mod packet;
pub mod upstream;

use std::io::{Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use mofaam_core::domain::Policy;
use mofaam_core::engine::{dns_verdict, DnsVerdict, NoCategories, DOH_CANARY};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};

use crate::daemon::log;
use packet::Question;
use upstream::Upstreams;

/// Packets sent by the filter carry this mark, so the nftables redirect
/// lets them out instead of sending them back to the filter ("MO").
pub const MARK: u32 = 0x4d4f;
const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(2);
const TCP_IDLE: Duration = Duration::from_secs(10);
/// Bigger than any EDNS UDP payload in practice.
const UDP_BUF: usize = 4096;
/// Queries handled at the same time; more are dropped and the client retries.
const MAX_INFLIGHT: usize = 256;

pub struct Filter {
    pub policy: Arc<RwLock<Policy>>,
    upstreams: Upstreams,
    /// Off in development (`--no-nft`): marking needs CAP_NET_ADMIN, and
    /// without a redirect there is no loop to avoid.
    mark: bool,
    inflight: AtomicUsize,
}

impl Filter {
    pub fn new(upstreams: Upstreams, mark: bool) -> Self {
        Self {
            policy: Arc::new(RwLock::new(Policy::default())),
            upstreams,
            mark,
            inflight: AtomicUsize::new(0),
        }
    }

    /// Binds the listeners and starts serving. Returns an error only if
    /// IPv4 can't be bound: without it the redirect must not be applied.
    pub fn start(self: &Arc<Self>, port: u16) -> Result<(), String> {
        let v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, port));
        self.listen(v4)?;
        if let Err(e) = self.listen(v6) {
            // IPv6 queries then fail fast (nothing listens) and resolvers
            // retry over IPv4. Logged, not fatal.
            log(&format!("DNS filter: no IPv6 listener: {e}"));
        }
        log(&format!("DNS filter listening on port {port}"));
        Ok(())
    }

    fn listen(self: &Arc<Self>, addr: SocketAddr) -> Result<(), String> {
        let udp = UdpSocket::bind(addr).map_err(|e| format!("bind udp {addr}: {e}"))?;
        let tcp = TcpListener::bind(addr).map_err(|e| format!("bind tcp {addr}: {e}"))?;
        let f = Arc::clone(self);
        std::thread::spawn(move || f.serve_udp(udp));
        let f = Arc::clone(self);
        std::thread::spawn(move || f.serve_tcp(tcp));
        Ok(())
    }

    fn serve_udp(self: Arc<Self>, sock: UdpSocket) {
        let sock = Arc::new(sock);
        let mut buf = [0u8; UDP_BUF];
        loop {
            let (n, from) = match sock.recv_from(&mut buf) {
                Ok(r) => r,
                Err(e) => {
                    log(&format!("DNS filter: udp receive: {e}"));
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
            };
            if self.inflight.fetch_add(1, Ordering::Relaxed) >= MAX_INFLIGHT {
                self.inflight.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let msg = buf[..n].to_vec();
            let (f, sock) = (Arc::clone(&self), Arc::clone(&sock));
            std::thread::spawn(move || {
                if let Some(answer) = f.resolve(&msg, false) {
                    let _ = sock.send_to(&answer, from);
                }
                f.inflight.fetch_sub(1, Ordering::Relaxed);
            });
        }
    }

    fn serve_tcp(self: Arc<Self>, listener: TcpListener) {
        for conn in listener.incoming() {
            let Ok(stream) = conn else { continue };
            if self.inflight.fetch_add(1, Ordering::Relaxed) >= MAX_INFLIGHT {
                self.inflight.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let f = Arc::clone(&self);
            std::thread::spawn(move || {
                f.serve_tcp_conn(stream);
                f.inflight.fetch_sub(1, Ordering::Relaxed);
            });
        }
    }

    fn serve_tcp_conn(&self, mut s: TcpStream) {
        let _ = s.set_read_timeout(Some(TCP_IDLE));
        while let Some(msg) = read_framed(&mut s) {
            let Some(answer) = self.resolve(&msg, true) else {
                return;
            };
            if write_framed(&mut s, &answer).is_err() {
                return;
            }
        }
    }

    /// The answer to one query, or `None` to stay silent.
    fn resolve(&self, msg: &[u8], tcp: bool) -> Option<Vec<u8>> {
        let Some(q) = packet::parse_query(msg) else {
            return packet::formerr(msg);
        };
        let verdict = {
            let policy = self.policy.read().unwrap_or_else(|p| p.into_inner());
            dns_verdict(&policy, &q.name, &NoCategories)
        };
        match verdict {
            DnsVerdict::Block => Some(packet::blocked_answer(msg, &q)),
            DnsVerdict::Canary => Some(packet::nxdomain(msg, &q)),
            DnsVerdict::Forward => Some(self.forward(msg, &q, tcp)),
        }
    }

    fn forward(&self, msg: &[u8], q: &Question, tcp: bool) -> Vec<u8> {
        let servers = self.upstreams.get();
        for server in &servers {
            let r = if tcp {
                self.forward_tcp(msg, *server)
            } else {
                self.forward_udp(msg, *server)
            };
            match r {
                Ok(answer) => return answer,
                Err(e) => log(&format!("DNS filter: upstream {server}: {e}")),
            }
        }
        if servers.is_empty() {
            log("DNS filter: no upstream DNS server found");
        }
        packet::servfail(msg, q)
    }

    fn socket(&self, server: SocketAddr, ty: Type, proto: Protocol) -> std::io::Result<Socket> {
        let s = Socket::new(Domain::for_address(server), ty, Some(proto))?;
        if self.mark {
            s.set_mark(MARK)?;
        }
        Ok(s)
    }

    fn forward_udp(&self, msg: &[u8], server: SocketAddr) -> std::io::Result<Vec<u8>> {
        let s = self.socket(server, Type::DGRAM, Protocol::UDP)?;
        s.set_read_timeout(Some(UPSTREAM_TIMEOUT))?;
        s.connect(&SockAddr::from(server))?;
        let s: UdpSocket = s.into();
        s.send(msg)?;
        let mut buf = vec![0u8; UDP_BUF];
        loop {
            let n = s.recv(&mut buf)?;
            // Ignore stray packets; only the answer to our id counts.
            if packet::id(&buf[..n]) == packet::id(msg) {
                buf.truncate(n);
                return Ok(buf);
            }
        }
    }

    fn forward_tcp(&self, msg: &[u8], server: SocketAddr) -> std::io::Result<Vec<u8>> {
        let s = self.socket(server, Type::STREAM, Protocol::TCP)?;
        s.connect_timeout(&SockAddr::from(server), UPSTREAM_TIMEOUT)?;
        s.set_read_timeout(Some(UPSTREAM_TIMEOUT))?;
        let mut s: TcpStream = s.into();
        write_framed(&mut s, msg)?;
        read_framed(&mut s).ok_or_else(|| std::io::Error::other("no answer"))
    }
}

/// DNS over TCP: each message has a 2-byte length in front.
fn read_framed(s: &mut TcpStream) -> Option<Vec<u8>> {
    let mut len = [0u8; 2];
    s.read_exact(&mut len).ok()?;
    let mut msg = vec![0u8; u16::from_be_bytes(len) as usize];
    s.read_exact(&mut msg).ok()?;
    Some(msg)
}

fn write_framed(s: &mut TcpStream, msg: &[u8]) -> std::io::Result<()> {
    let mut out = (msg.len() as u16).to_be_bytes().to_vec();
    out.extend_from_slice(msg);
    s.write_all(&out)
}

/// Asks the filter for the canary over UDP. True if it answered NXDOMAIN in
/// time, which proves the listener and the verdict path are alive.
pub fn self_check(port: u16) -> bool {
    let Ok(s) = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
    let q = canary_query();
    if s.send_to(&q, (Ipv4Addr::LOCALHOST, port)).is_err() {
        return false;
    }
    let mut buf = [0u8; 512];
    matches!(s.recv(&mut buf), Ok(n) if n >= 4 && buf[..2] == q[..2] && buf[3] & 0x0f == 3)
}

fn canary_query() -> Vec<u8> {
    let id: u16 = rand::random();
    let mut m = id.to_be_bytes().to_vec();
    m.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in DOH_CANARY.split('.') {
        m.push(label.len() as u8);
        m.extend_from_slice(label.as_bytes());
    }
    m.extend_from_slice(&[0, 0, 1, 0, 1]);
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canary_query_parses() {
        let q = packet::parse_query(&canary_query()).unwrap();
        assert_eq!(q.name, DOH_CANARY);
        assert_eq!(q.qtype, packet::TYPE_A);
    }
}
