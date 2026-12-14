//! The blocked-site IP set (platform-limitations: "DNS caches").
//!
//! Blocking by DNS doesn't stop a browser that remembered a site's address
//! from before the session, or a tab that keeps its connection open. So when
//! a site is blocked, the daemon looks up its real addresses and nftables
//! rejects them for a short time.
//!
//! Big sites often share addresses with other sites (CDNs). To avoid
//! breaking those, an address seen in the answer for an allowed name is
//! never blocked, and is let through again if it was.
//!
//! Pure bookkeeping: the caller passes the time (seconds on a monotonic
//! clock) and applies the returned changes to nftables.

use std::collections::HashMap;
use std::net::IpAddr;

/// How long a learned address stays blocked. Matches the nftables set
/// timeout. Refreshed while the site is still being looked up.
pub const BLOCK_FOR_S: u64 = 300;
/// How long an address seen in an allowed answer is protected.
pub const ALLOWED_FOR_S: u64 = 600;
/// A blocked name is looked up again at most this often.
pub const LOOKUP_EVERY_S: u64 = 60;
/// Bounds memory if something floods the filter with names.
const MAX_ENTRIES: usize = 50_000;

#[derive(Default)]
pub struct IpLearner {
    /// Address → time its block ends.
    blocked: HashMap<IpAddr, u64>,
    /// Address → time its protection ends.
    allowed: HashMap<IpAddr, u64>,
    /// Blocked name → time of the last lookup.
    looked_up: HashMap<String, u64>,
}

impl IpLearner {
    /// True if this blocked name should be looked up now.
    pub fn needs_lookup(&mut self, host: &str, now: u64) -> bool {
        if let Some(t) = self.looked_up.get(host) {
            if now < t + LOOKUP_EVERY_S {
                return false;
            }
        }
        if self.looked_up.len() >= MAX_ENTRIES {
            self.looked_up.retain(|_, t| now < *t + LOOKUP_EVERY_S);
            if self.looked_up.len() >= MAX_ENTRIES {
                return false;
            }
        }
        self.looked_up.insert(host.to_string(), now);
        true
    }

    /// The addresses of a blocked name. Returns those to add to the set.
    pub fn on_blocked_answer(&mut self, ips: &[IpAddr], now: u64) -> Vec<IpAddr> {
        let mut add = Vec::new();
        for ip in ips {
            if !blockable(ip) || self.allowed.get(ip).is_some_and(|t| now < *t) {
                continue;
            }
            // Re-add once the kernel's timeout has passed.
            if self.blocked.get(ip).is_some_and(|t| now < *t) {
                continue;
            }
            if self.blocked.len() >= MAX_ENTRIES {
                self.blocked.retain(|_, t| now < *t);
                if self.blocked.len() >= MAX_ENTRIES {
                    break;
                }
            }
            self.blocked.insert(*ip, now + BLOCK_FOR_S);
            add.push(*ip);
        }
        add
    }

    /// The addresses of an allowed name. Returns those to remove from the
    /// set, because blocking them would also block this allowed site.
    pub fn on_allowed_answer(&mut self, ips: &[IpAddr], now: u64) -> Vec<IpAddr> {
        let mut remove = Vec::new();
        for ip in ips {
            if self.allowed.len() >= MAX_ENTRIES && !self.allowed.contains_key(ip) {
                self.allowed.retain(|_, t| now < *t);
            }
            if self.allowed.len() < MAX_ENTRIES || self.allowed.contains_key(ip) {
                self.allowed.insert(*ip, now + ALLOWED_FOR_S);
            }
            if let Some(t) = self.blocked.remove(ip) {
                if now < t {
                    remove.push(*ip);
                }
            }
        }
        remove
    }

    /// Unblocks everything learned so far, for example when the blocklists
    /// changed. Returns the addresses to remove from the set.
    pub fn drain_blocked(&mut self, now: u64) -> Vec<IpAddr> {
        let out = self
            .blocked
            .drain()
            .filter(|(_, t)| now < *t)
            .map(|(ip, _)| ip)
            .collect();
        self.looked_up.clear();
        out
    }

    /// Forgets the blocked addresses, for example when the nftables table
    /// was rebuilt (empty sets) or no blocklist applies any more. Allowed
    /// addresses are kept: they stay true.
    pub fn reset_blocked(&mut self) {
        self.blocked.clear();
        self.looked_up.clear();
    }
}

/// Only public unicast addresses are ever blocked. Local, private and
/// special addresses (including the `0.0.0.0` the filter itself answers)
/// are skipped, so the set can never cut the machine off its own network.
pub fn blockable(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !(v4.is_unspecified()
                || v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64 // CGNAT
                || v4.octets()[0] >= 240)
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            !(v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // unique local
                || (s[0] & 0xffc0) == 0xfe80 // link local
                || v6.to_ipv4_mapped().is_some())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn learns_public_addresses_once_per_timeout() {
        let mut l = IpLearner::default();
        let ips = [ip("203.0.114.1"), ip("2a00:1450::1")];
        assert_eq!(l.on_blocked_answer(&ips, 0), ips.to_vec());
        assert!(l.on_blocked_answer(&ips, 10).is_empty());
        assert_eq!(l.on_blocked_answer(&ips, BLOCK_FOR_S), ips.to_vec());
    }

    #[test]
    fn never_blocks_local_or_special_addresses() {
        let mut l = IpLearner::default();
        let ips: Vec<IpAddr> = [
            "0.0.0.0",
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "172.16.0.1",
            "169.254.1.1",
            "100.64.0.1",
            "192.0.2.1",
            "255.255.255.255",
            "::",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:1.2.3.4",
        ]
        .iter()
        .map(|s| ip(s))
        .collect();
        assert!(l.on_blocked_answer(&ips, 0).is_empty());
    }

    #[test]
    fn allowed_sites_win_over_shared_addresses() {
        let mut l = IpLearner::default();
        let shared = ip("151.101.1.140");
        assert_eq!(l.on_blocked_answer(&[shared], 0), vec![shared]);
        // An allowed site answers with the same CDN address: unblock it.
        assert_eq!(l.on_allowed_answer(&[shared], 5), vec![shared]);
        // And don't block it again while the allowed site may use it.
        assert!(l.on_blocked_answer(&[shared], 6).is_empty());
        assert_eq!(
            l.on_blocked_answer(&[shared], 5 + ALLOWED_FOR_S),
            vec![shared]
        );
        // Nothing to remove when it wasn't blocked.
        assert!(l.on_allowed_answer(&[ip("203.0.114.9")], 0).is_empty());
    }

    #[test]
    fn drain_returns_live_entries() {
        let mut l = IpLearner::default();
        l.on_blocked_answer(&[ip("203.0.114.1")], 0);
        l.on_blocked_answer(&[ip("203.0.114.2")], 200);
        assert_eq!(l.drain_blocked(BLOCK_FOR_S + 1), vec![ip("203.0.114.2")]);
        assert!(l.drain_blocked(0).is_empty());
        assert!(l.needs_lookup("x.example", 0));
    }

    #[test]
    fn lookups_are_rate_limited() {
        let mut l = IpLearner::default();
        assert!(l.needs_lookup("bad.example", 0));
        assert!(!l.needs_lookup("bad.example", 30));
        assert!(l.needs_lookup("other.example", 30));
        assert!(l.needs_lookup("bad.example", LOOKUP_EVERY_S));
        l.reset_blocked();
        assert!(l.needs_lookup("bad.example", LOOKUP_EVERY_S + 1));
    }
}
