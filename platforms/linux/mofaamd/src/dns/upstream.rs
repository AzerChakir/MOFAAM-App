//! Where forwarded queries go: the machine's real DNS servers.

use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// systemd-resolved writes the real upstream servers here. /etc/resolv.conf
/// usually only names its local stub (127.0.0.53).
const RESOLVED_UPSTREAM: &str = "/run/systemd/resolve/resolv.conf";
const RESOLV_CONF: &str = "/etc/resolv.conf";
/// Networks change (Wi-Fi to Ethernet), so the files are read again this often.
const REFRESH: Duration = Duration::from_secs(10);

pub struct Upstreams {
    fixed: Option<Vec<SocketAddr>>,
    cache: Mutex<(Option<Instant>, Vec<SocketAddr>)>,
}

impl Upstreams {
    /// `fixed` (from `--upstream`) replaces the system files.
    pub fn new(fixed: Option<Vec<SocketAddr>>) -> Self {
        Self {
            fixed,
            cache: Mutex::new((None, Vec::new())),
        }
    }

    pub fn get(&self) -> Vec<SocketAddr> {
        if let Some(f) = &self.fixed {
            return f.clone();
        }
        let mut c = self.cache.lock().unwrap_or_else(|p| p.into_inner());
        if c.0.is_none_or(|t| t.elapsed() > REFRESH) {
            *c = (Some(Instant::now()), from_system());
        }
        c.1.clone()
    }
}

fn from_system() -> Vec<SocketAddr> {
    for file in [RESOLVED_UPSTREAM, RESOLV_CONF] {
        let found = read(Path::new(file));
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

fn read(path: &Path) -> Vec<SocketAddr> {
    std::fs::read_to_string(path)
        .map(|s| parse_resolv_conf(&s))
        .unwrap_or_default()
}

/// `nameserver` lines, without loopback addresses. A local resolver (the
/// systemd-resolved stub, dnsmasq) sends its own queries to port 53, which
/// the redirect sends back to us: forwarding to it would loop forever.
pub fn parse_resolv_conf(text: &str) -> Vec<SocketAddr> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            (it.next() == Some("nameserver"))
                .then(|| it.next())
                .flatten()
        })
        // IPv6 link-local addresses may carry a zone: fe80::1%wlan0.
        .filter_map(|a| a.split('%').next()?.parse::<IpAddr>().ok())
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        .map(|ip| SocketAddr::new(ip, 53))
        .collect()
}

/// Parses `--upstream`: `1.1.1.1`, `1.1.1.1:5300` or `[2606:4700::1111]:53`.
pub fn parse_addr(s: &str) -> Option<SocketAddr> {
    s.parse::<SocketAddr>()
        .ok()
        .or_else(|| s.parse::<IpAddr>().ok().map(|ip| SocketAddr::new(ip, 53)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_loopback_and_comments() {
        let text = "# generated\nnameserver 127.0.0.53\nnameserver 192.168.1.1\n\
                    options edns0\nnameserver ::1\nnameserver 2001:db8::1\nnameserver fe80::1%wlan0\n";
        let got: Vec<String> = parse_resolv_conf(text)
            .iter()
            .map(|a| a.to_string())
            .collect();
        assert_eq!(got, ["192.168.1.1:53", "[2001:db8::1]:53", "[fe80::1]:53"]);
    }

    #[test]
    fn parses_upstream_flag() {
        assert_eq!(parse_addr("1.1.1.1").unwrap().to_string(), "1.1.1.1:53");
        assert_eq!(
            parse_addr("127.0.0.1:5300").unwrap().to_string(),
            "127.0.0.1:5300"
        );
        assert!(parse_addr("nope").is_none());
    }
}
