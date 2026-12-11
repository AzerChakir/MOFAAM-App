//! nftables manager: one `inet mofaam` table (IPv4 and IPv6).
//!
//! Crash safety (N3): the table has the `owner` flag. The kernel ties an
//! owned table to the netlink socket that created it and deletes it when
//! that socket closes. The socket belongs to a long-lived `nft -i` child
//! whose stdin is a pipe from mofaamd. If mofaamd exits or crashes, even
//! with SIGKILL, the pipe closes, `nft` exits and the redirect disappears,
//! so DNS goes back to normal. As a bonus, other processes can't edit or
//! delete an owned table, and `nft flush ruleset` skips it.

use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::daemon::log;
use crate::dns::MARK;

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
    pub fn ruleset(&self) -> String {
        let p = self.dns_port;
        format!(
            "add table inet {TABLE} {{ flags owner; \
             chain dns_redirect {{ type nat hook output priority -100; policy accept; \
             meta mark {MARK:#x} return; \
             udp dport 53 redirect to :{p}; tcp dport 53 redirect to :{p}; }}; \
             chain block_out {{ type filter hook output priority 0; policy accept; \
             meta mark {MARK:#x} return; \
             udp dport 853 drop; tcp dport 853 drop; }}; }}"
        )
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
        assert!(!r.contains('\n'), "nft -i reads one command per line");
    }
}
