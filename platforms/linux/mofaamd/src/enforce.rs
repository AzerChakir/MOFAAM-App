//! Ties the DNS filter and the nftables redirect together, and keeps the
//! rule that matters most for N3: the redirect is only on while the filter
//! answers. Otherwise every DNS lookup on the machine would fail.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mofaam_core::domain::Policy;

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
            next_check: Instant::now(),
            next_retry: Instant::now(),
        }
    }

    /// Gives the filter a new policy. The redirect is wanted whenever some
    /// blocklist applies (the session's, or an always-on one).
    pub fn set_policy(&mut self, p: Policy) {
        self.wants_redirect = !p.blocklists.is_empty();
        *self
            .filter
            .policy
            .write()
            .unwrap_or_else(|e| e.into_inner()) = p;
    }

    pub fn sync(&mut self) {
        let Some(nft) = &mut self.nft else { return };
        let now = Instant::now();
        if !self.wants_redirect {
            if nft.is_active() {
                nft.remove();
            }
            return;
        }
        if nft.is_active() {
            if now >= self.next_check {
                self.next_check = now + CHECK_EVERY;
                if !dns::self_check(self.port) {
                    // Second chance: one lost UDP packet is not a failure.
                    if !dns::self_check(self.port) {
                        log("DNS filter is not answering: removing the redirect so the network keeps working");
                        nft.remove();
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
        match nft.apply() {
            Ok(()) => self.next_check = now + CHECK_EVERY,
            Err(e) => log(&format!("nftables: {e}")),
        }
    }
}
