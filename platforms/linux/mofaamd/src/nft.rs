//! nftables manager: one `inet mofaam` table (IPv4 and IPv6).
//!
//! Crash safety (N3): the table has the `owner` flag. The kernel ties an
//! owned table to the netlink socket that created it and deletes it when
//! that socket closes. The socket belongs to a long-lived `nft -i` child
//! whose stdin is a pipe from mofaamd. If mofaamd exits or crashes, even
//! with SIGKILL, the pipe closes, `nft` exits and the redirect disappears,
//! so DNS goes back to normal. As a bonus, other processes can't edit or
//! delete an owned table, and `nft flush ruleset` skips it.
//!
//! Besides the DNS redirect, the table rejects HTTPS to known DNS-over-HTTPS
//! servers (`doh4`/`doh6`) and all traffic to the learned addresses of
//! blocked sites (`blocked4`/`blocked6`, entries expire after 5 minutes).
//! The daemon adds and removes those entries through the same `nft -i`
//! child, since only the owner may change an owned table.

use std::io::Write;
use std::net::IpAddr;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use mofaam_core::engine::doh::doh_ips;
use mofaam_core::engine::iplearn::BLOCK_FOR_S;

use crate::daemon::log;
use crate::dns::{IpChange, MARK};

pub const TABLE: &str = "mofaam";

pub struct Nft {
    child: Option<Child>,
    dns_port: u16,
}

impl Nft {
    pub fn new(dns_port: u16) -> Self {
        Self {
            child: None,
            dns_port,
        }
    }

    /// The whole table as one `nft` command, applied atomically.
    /// Rejecting (not dropping) makes browsers give up at once instead of
    /// waiting for a timeout.
    pub fn ruleset(&self) -> String {
        let p = self.dns_port;
        let (v4, v6) = doh_ips();
        let list = |ips: Vec<IpAddr>| {
            ips.iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (doh4, doh6) = (list(v4), list(v6));
        format!(
            "add table inet {TABLE} {{ flags owner; \
             set doh4 {{ type ipv4_addr; elements = {{ {doh4} }}; }}; \
             set doh6 {{ type ipv6_addr; elements = {{ {doh6} }}; }}; \
             set blocked4 {{ type ipv4_addr; flags timeout; timeout {BLOCK_FOR_S}s; }}; \
             set blocked6 {{ type ipv6_addr; flags timeout; timeout {BLOCK_FOR_S}s; }}; \
             chain dns_redirect {{ type nat hook output priority -100; policy accept; \
             meta mark {MARK:#x} return; \
             udp dport 53 redirect to :{p}; tcp dport 53 redirect to :{p}; }}; \
             chain block_out {{ type filter hook output priority 0; policy accept; \
             meta mark {MARK:#x} return; \
             udp dport 853 drop; tcp dport 853 drop; \
             ip daddr @doh4 tcp dport 443 reject with tcp reset; \
             ip daddr @doh4 udp dport 443 reject; \
             ip6 daddr @doh6 tcp dport 443 reject with tcp reset; \
             ip6 daddr @doh6 udp dport 443 reject; \
             ip daddr @blocked4 meta l4proto tcp reject with tcp reset; \
             ip daddr @blocked4 reject; \
             ip6 daddr @blocked6 meta l4proto tcp reject with tcp reset; \
             ip6 daddr @blocked6 reject; }}; }}"
        )
    }

    /// Adds or removes learned addresses of blocked sites. Errors (for
    /// example removing an entry that already expired) are printed by nft
    /// and don't stop it.
    pub fn update(&mut self, changes: &[IpChange]) {
        if changes.is_empty() || !self.is_active() {
            return;
        }
        let script: String = changes.iter().map(|c| element_command(*c) + "\n").collect();
        let ok = self
            .child
            .as_mut()
            .and_then(|c| c.stdin.as_mut())
            .map(|s| s.write_all(script.as_bytes()).and_then(|_| s.flush()));
        if !matches!(ok, Some(Ok(()))) {
            log("nftables: could not update the blocked-site addresses");
        }
    }

    /// Removes a `mofaam` table left by something other than a running
    /// mofaamd (an owned table can't outlive its owner, but an older build
    /// or a manual test could leave a plain one). Run once at startup.
    pub fn remove_stale() {
        if table_present() {
            log("removing a leftover nftables table");
            let _ = Command::new("nft")
                .args(["delete", "table", "inet", TABLE])
                .stderr(Stdio::null())
                .status();
        }
    }

    pub fn is_active(&mut self) -> bool {
        match &mut self.child {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        }
    }

    /// Adds the table. Does nothing if this manager already holds it.
    pub fn apply(&mut self) -> Result<(), String> {
        if self.is_active() && table_present() {
            return Ok(());
        }
        self.remove();
        let mut child = Command::new("nft")
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("start nft: {e}"))?;
        let script = self.ruleset() + "\n";
        let written = child
            .stdin
            .as_mut()
            .map(|s| s.write_all(script.as_bytes()).and_then(|_| s.flush()));
        self.child = Some(child);
        if !matches!(written, Some(Ok(()))) {
            self.remove();
            return Err("could not send rules to nft".into());
        }
        if wait_for(true) {
            log("nftables: DNS redirect on");
            Ok(())
        } else {
            self.remove();
            Err("nft did not create the table".into())
        }
    }

    /// Removes the table by ending the `nft` child that owns it.
    pub fn remove(&mut self) {
        if let Some(mut c) = self.child.take() {
            drop(c.stdin.take()); // EOF: nft exits by itself
            let deadline = Instant::now() + Duration::from_secs(1);
            while matches!(c.try_wait(), Ok(None)) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = c.kill();
            let _ = c.wait();
            wait_for(false);
            log("nftables: DNS redirect off");
        }
    }
}

impl Drop for Nft {
    fn drop(&mut self) {
        self.remove();
    }
}

fn element_command(c: IpChange) -> String {
    let (verb, ip) = match c {
        IpChange::Add(ip) => ("add", ip),
        IpChange::Remove(ip) => ("delete", ip),
    };
    let set = if ip.is_ipv4() { "blocked4" } else { "blocked6" };
    format!("{verb} element inet {TABLE} {set} {{ {ip} }}")
}

pub fn table_present() -> bool {
    Command::new("nft")
        .args(["list", "table", "inet", TABLE])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn wait_for(present: bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if table_present() == present {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruleset_has_owner_redirect_and_dot_drop() {
        let r = Nft::new(5390).ruleset();
        assert!(r.contains("flags owner"));
        assert!(r.contains("meta mark 0x4d4f return"));
        assert!(r.contains("udp dport 53 redirect to :5390"));
        assert!(r.contains("tcp dport 53 redirect to :5390"));
        assert!(r.contains("tcp dport 853 drop"));
        assert!(r.contains("ip daddr @doh4 tcp dport 443 reject"));
        assert!(r.contains("1.1.1.1, "));
        assert!(r.contains("2606:4700:4700::1111"));
        assert!(r.contains("set blocked6 { type ipv6_addr; flags timeout; timeout 300s; }"));
        assert!(r.contains("ip6 daddr @blocked6 reject"));
        assert!(!r.contains('\n'), "nft -i reads one command per line");
    }

    #[test]
    fn element_commands() {
        assert_eq!(
            element_command(IpChange::Add("203.0.114.1".parse().unwrap())),
            "add element inet mofaam blocked4 { 203.0.114.1 }"
        );
        assert_eq!(
            element_command(IpChange::Remove("2a00::1".parse().unwrap())),
            "delete element inet mofaam blocked6 { 2a00::1 }"
        );
    }
}
