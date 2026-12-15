//! Ties the DNS filter and the nftables redirect together, and keeps the
//! rule that matters most for N3: the redirect is only on while the filter
//! answers. Otherwise every DNS lookup on the machine would fail.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mofaam_core::domain::{Policy, Target};

use crate::daemon::log;
use crate::dns::{self, Filter};
use crate::nft::Nft;

/// How often the filter's health is checked while the redirect is on.
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// Wait before trying again after the redirect could not be applied.
const RETRY_AFTER: Duration = Duration::from_secs(5);

pub struct Enforcement {
    filter: Arc<Filter>,
    port: u16,
    /// `None` with `--no-nft` (development): only the filter runs.
    nft: Option<Nft>,
    wants_redirect: bool,
    /// Blocked domains to look up once the IP sets exist.
    pending_hosts: Vec<String>,
    /// All blocked domains named in rules of the current policy.
    rule_hosts: Vec<String>,
    next_check: Instant,
    next_retry: Instant,
}

impl Enforcement {
    pub fn new(filter: Arc<Filter>, port: u16, nft: Option<Nft>) -> Self {
        Self {
            filter,
            port,
            nft,
            wants_redirect: false,
            pending_hosts: Vec::new(),
            rule_hosts: Vec::new(),
            next_check: Instant::now(),
            next_retry: Instant::now(),
        }
    }

    /// Gives the filter a new policy. The redirect is wanted whenever some
    /// blocklist applies (the session's, or an always-on one).
    pub fn set_policy(&mut self, p: Policy) {
        self.wants_redirect = !p.blocklists.is_empty();
        // Blocked domains named in a rule are looked up now, so tabs and
        // browsers that remember their address are cut off at once.
        // Categories are too big for this; they are learned when looked up.
        let mut hosts = Vec::new();
        for r in p.blocklists.iter().flat_map(|l| &l.rules) {
            if let (false, Target::Domain(d)) = (r.exception, &r.target) {
                hosts.push(d.clone());
                hosts.push(format!("www.{d}"));
            }
        }
        self.filter.forget_learned();
        self.pending_hosts = hosts.clone();
        self.rule_hosts = hosts;
        *self
            .filter
            .policy
            .write()
            .unwrap_or_else(|e| e.into_inner()) = p;
    }

    /// Blocked attempts per blocklist name since the last call.
    pub fn take_block_counts(&self) -> Vec<(String, u64)> {
        self.filter.take_block_counts()
    }

    pub fn sync(&mut self) {
        let Some(nft) = &mut self.nft else { return };
        let now = Instant::now();
        if !self.wants_redirect {
            if nft.is_active() {
                nft.remove();
                self.filter.set_learning(false);
            }
            return;
        }
        if nft.is_active() {
            nft.update(&self.filter.take_ip_changes());
            if !self.pending_hosts.is_empty() {
                self.filter
                    .learn_hosts(std::mem::take(&mut self.pending_hosts));
            }
            if now >= self.next_check {
                self.next_check = now + CHECK_EVERY;
                if !dns::self_check(self.port) {
                    // Second chance: one lost UDP packet is not a failure.
                    if !dns::self_check(self.port) {
                        log("DNS filter is not answering: removing the redirect so the network keeps working");
                        nft.remove();
                        self.filter.set_learning(false);
                        self.next_retry = now + RETRY_AFTER;
                    }
                }
            }
            return;
        }
        // Not active: first run, after an error, or the nft child was killed.
        if now < self.next_retry {
            return;
        }
        self.next_retry = now + RETRY_AFTER;
        if !dns::self_check(self.port) {
            log("DNS filter is not answering: the redirect stays off");
            return;
        }
        // The sets of a new table are empty: start learning from scratch,
        // and look up the rule domains again.
        self.filter.set_learning(false);
        match nft.apply() {
            Ok(()) => {
                self.next_check = now + CHECK_EVERY;
                self.filter.set_learning(true);
                self.pending_hosts = self.rule_hosts.clone();
                if !self.pending_hosts.is_empty() {
                    self.filter
                        .learn_hosts(std::mem::take(&mut self.pending_hosts));
                }
            }
            Err(e) => log(&format!("nftables: {e}")),
        }
    }
}
