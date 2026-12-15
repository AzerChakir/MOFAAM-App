//! Local DNS filter (architecture 6.2). Listens on 127.0.0.1 and ::1; the
//! nftables redirect sends every port 53 query here during a session.
//! Blocked names get 0.0.0.0 / ::, the Firefox DoH canary gets NXDOMAIN,
//! search engines get a CNAME to their SafeSearch server while the adult
//! category is on (R6), everything else goes unchanged to the real
//! upstream servers.
//!
//! While the nftables table is on, the filter also learns the real
//! addresses of blocked sites for the blocked-site IP set (see
//! `mofaam_core::engine::iplearn`). It only collects the changes; the
//! enforcement loop sends them to nftables.

pub mod packet;
pub mod upstream;

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use mofaam_core::domain::Policy;
use mofaam_core::engine::doh::is_doh_domain;
use std::collections::HashMap;

use mofaam_core::engine::{
    dns_verdict, evaluate, CategoryLists, Decision, DnsVerdict, IpLearner, Request, DOH_CANARY,
};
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

/// A change to the blocked-site IP set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpChange {
    Add(IpAddr),
    Remove(IpAddr),
}

pub struct Filter {
    pub policy: Arc<RwLock<Policy>>,
    pub categories: Arc<RwLock<CategoryLists>>,
    upstreams: Upstreams,
    /// On while the nftables table (and so the IP sets) exists.
    learning: AtomicBool,
    learner: Mutex<IpLearner>,
    ip_changes: Mutex<Vec<IpChange>>,
    /// Blocked attempts per blocklist name, not yet saved.
    block_counts: Mutex<HashMap<String, u64>>,
    /// Host → when it was last counted. A page load asks for the same
    /// name many times (A, AAAA, retries); it counts once a minute.
    last_counted: Mutex<HashMap<String, u64>>,
    started: Instant,
    /// Off in development (`--no-nft`): marking needs CAP_NET_ADMIN, and
    /// without a redirect there is no loop to avoid.
    mark: bool,
    inflight: AtomicUsize,
}

impl Filter {
    pub fn new(upstreams: Upstreams, mark: bool) -> Self {
        Self {
            policy: Arc::new(RwLock::new(Policy::default())),
            categories: Arc::new(RwLock::new(CategoryLists::default())),
            upstreams,
            learning: AtomicBool::new(false),
            learner: Mutex::new(IpLearner::default()),
            ip_changes: Mutex::new(Vec::new()),
            block_counts: Mutex::new(HashMap::new()),
            last_counted: Mutex::new(HashMap::new()),
            started: Instant::now(),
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

    /// Turns IP learning on or off. Either way the learned addresses are
    /// forgotten: the sets are new (empty) or gone.
    pub fn set_learning(&self, on: bool) {
        self.learning.store(on, Ordering::Relaxed);
        lock(&self.learner).reset_blocked();
        lock(&self.ip_changes).clear();
    }

    /// The blocklists changed: unblock the addresses learned for the old
    /// ones. The new ones are learned again as they are looked up.
    pub fn forget_learned(&self) {
        let removed = lock(&self.learner).drain_blocked(self.now());
        lock(&self.ip_changes).extend(removed.into_iter().map(IpChange::Remove));
    }

    /// Blocked attempts per blocklist name since the last call.
    pub fn take_block_counts(&self) -> Vec<(String, u64)> {
        lock(&self.block_counts).drain().collect()
    }

    /// Counts one blocked attempt (at most once a minute per host). Only
    /// the blocklist name and a count are kept, never the host (N1).
    fn count_block(&self, host: &str, list: Option<String>) {
        let Some(list) = list else { return };
        let now = self.now();
        {
            let mut seen = lock(&self.last_counted);
            if seen.get(host).is_some_and(|t| now < t + 60) {
                return;
            }
            if seen.len() >= 10_000 {
                seen.retain(|_, t| now < *t + 60);
            }
            seen.insert(host.to_string(), now);
        }
        *lock(&self.block_counts).entry(list).or_insert(0) += 1;
    }

    /// The IP set changes collected since the last call.
    pub fn take_ip_changes(&self) -> Vec<IpChange> {
        std::mem::take(&mut *lock(&self.ip_changes))
    }

    /// Looks up blocked names ahead of time, so a browser that remembered
    /// their address from before the session is cut off too.
    pub fn learn_hosts(self: &Arc<Self>, hosts: Vec<String>) {
        if !self.learning.load(Ordering::Relaxed) || hosts.is_empty() {
            return;
        }
        let f = Arc::clone(self);
        std::thread::spawn(move || {
            for h in hosts {
                if lock(&f.learner).needs_lookup(&h, f.now()) {
                    f.learn(&h);
                }
            }
        });
    }

    fn now(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    /// Looks up a blocked name's real addresses and queues them for the set.
    fn learn(&self, host: &str) {
        let mut ips = Vec::new();
        for t in [packet::TYPE_A, packet::TYPE_AAAA] {
            if let Some(a) = self.lookup(host, t) {
                ips.extend(packet::answer_ips(&a));
            }
        }
        if !self.learning.load(Ordering::Relaxed) {
            return;
        }
        let add = lock(&self.learner).on_blocked_answer(&ips, self.now());
        lock(&self.ip_changes).extend(add.into_iter().map(IpChange::Add));
    }

    /// Queues the learning of a blocked name in the background.
    fn learn_later(self: &Arc<Self>, host: &str) {
        if !self.learning.load(Ordering::Relaxed) || is_doh_domain(host) {
            return;
        }
        if !lock(&self.learner).needs_lookup(host, self.now()) {
            return;
        }
        if self.inflight.fetch_add(1, Ordering::Relaxed) >= MAX_INFLIGHT {
            self.inflight.fetch_sub(1, Ordering::Relaxed);
            return;
        }
        let (f, host) = (Arc::clone(self), host.to_string());
        std::thread::spawn(move || {
            f.learn(&host);
            f.inflight.fetch_sub(1, Ordering::Relaxed);
        });
    }

    /// An allowed answer: its addresses must stay reachable.
    fn note_allowed(&self, answer: &[u8]) {
        if !self.learning.load(Ordering::Relaxed) {
            return;
        }
        let ips = packet::answer_ips(answer);
        if ips.is_empty() {
            return;
        }
        let remove = lock(&self.learner).on_allowed_answer(&ips, self.now());
        if !remove.is_empty() {
            lock(&self.ip_changes).extend(remove.into_iter().map(IpChange::Remove));
        }
    }

    /// Sends our own query upstream. Returns the answer, if any server gave one.
    fn lookup(&self, name: &str, qtype: u16) -> Option<Vec<u8>> {
        let msg = packet::build_query(name, qtype);
        self.upstreams
            .get()
            .into_iter()
            .find_map(|server| self.forward_udp(&msg, server).ok())
    }

    /// The CNAME answer that sends a search engine to its SafeSearch server.
    fn safe_search(&self, msg: &[u8], q: &Question, target: &str) -> Vec<u8> {
        if q.qtype != packet::TYPE_A && q.qtype != packet::TYPE_AAAA {
            // HTTPS and other records could carry the real addresses.
            return packet::nodata(msg, q);
        }
        let Some(answer) = self.lookup(target, q.qtype) else {
            return packet::servfail(msg, q);
        };
        let records: Vec<(u32, Vec<u8>)> = packet::answer_records(&answer)
            .into_iter()
            .filter(|r| r.rtype == q.qtype)
            .map(|r| (r.ttl, r.rdata))
            .collect();
        packet::cname_answer(msg, q, target, &records)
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

    fn serve_tcp_conn(self: &Arc<Self>, mut s: TcpStream) {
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
    fn resolve(self: &Arc<Self>, msg: &[u8], tcp: bool) -> Option<Vec<u8>> {
        let Some(q) = packet::parse_query(msg) else {
            return packet::formerr(msg);
        };
        let (verdict, blocked_by) = {
            let policy = self.policy.read().unwrap_or_else(|p| p.into_inner());
            let cats = self.categories.read().unwrap_or_else(|p| p.into_inner());
            let v = dns_verdict(&policy, &q.name, &*cats);
            // Which blocklist blocked it, for the statistics. DoH servers
            // and search engines without SafeSearch aren't counted.
            let by = match v {
                DnsVerdict::Block => match evaluate(&policy, Request::Domain(&q.name), &*cats) {
                    Decision::Block(r) => Some(r.blocklist_name),
                    _ => None,
                },
                _ => None,
            };
            (v, by)
        };
        match verdict {
            DnsVerdict::Block => {
                self.count_block(&q.name, blocked_by);
                self.learn_later(&q.name);
                Some(packet::blocked_answer(msg, &q))
            }
            DnsVerdict::Canary => Some(packet::nxdomain(msg, &q)),
            DnsVerdict::SafeSearch(target) => Some(self.safe_search(msg, &q, target)),
            DnsVerdict::Forward => {
                let answer = self.forward(msg, &q, tcp);
                self.note_allowed(&answer);
                Some(answer)
            }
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

/// A poisoned lock only means another thread panicked; the data is fine.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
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
    packet::build_query(DOH_CANARY, packet::TYPE_A)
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
