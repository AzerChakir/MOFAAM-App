//! Request handling. The core decides; this file only translates between
//! IPC messages, the session manager and storage.

use mofaam_core::api::{
    codes, methods, AddRuleParams, ApiError, BlocklistView, ChallengeParams, ChallengeResult,
    ListBlocklistsResult, RemoveRuleParams, Request, Response, SessionStatus, StartSessionParams,
    StatsParams, StatsResult, StatusResult,
};
use mofaam_core::clock::{Clock, SystemClock};
use mofaam_core::domain::edit::{may_add, may_remove};
use mofaam_core::domain::session::{
    EmergencyOutcome, SessionConfig, SessionError, SessionManager, StopOutcome,
};
use mofaam_core::domain::{Blocklist, BlocklistKind, LockLevel, Policy, Rule, Session, Target};
use mofaam_core::engine::matcher::valid_domain;
use mofaam_core::engine::{known_category, KNOWN_CATEGORIES};
use mofaam_core::storage::{EventKind, Storage, StorageError};
use mofaam_core::text::format_duration;
use rand::rngs::StdRng;
use rand::SeedableRng;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::enforce::Enforcement;
use crate::peer::Peer;

pub struct Daemon {
    storage: Storage,
    sessions: SessionManager<SystemClock>,
    wall: SystemClock,
    rng: StdRng,
    enforce: Enforcement,
    /// (session id, blocklist id) the current policy was built for.
    applied: Option<(i64, i64)>,
    /// True until the first policy is built (always-on lists apply even
    /// without a session).
    policy_built: bool,
}

impl Daemon {
    pub fn new(
        storage: Storage,
        cfg: SessionConfig,
        enforce: Enforcement,
    ) -> Result<Self, StorageError> {
        let mut sessions = SessionManager::new(SystemClock::new(), cfg);
        if let Some(s) = storage.running_session()? {
            log(&format!(
                "restored session {} ({}, {} left)",
                s.id.unwrap_or_default(),
                s.lock_level.as_str(),
                format_duration(s.remaining_s())
            ));
            sessions.restore(s);
        }
        Ok(Self {
            storage,
            sessions,
            wall: SystemClock::new(),
            rng: StdRng::from_rng(&mut rand::rng()),
            enforce,
            applied: None,
            policy_built: false,
        })
    }

    /// Makes enforcement match the running session: rebuilds the policy
    /// the DNS filter reads when the session changes, then turns the
    /// nftables redirect on or off. Called after every request and tick.
    pub fn sync_enforcement(&mut self) {
        let want = self
            .sessions
            .current()
            .map(|s| (s.id.unwrap_or_default(), s.blocklist_id));
        if !self.policy_built || want != self.applied {
            match self.build_policy(want.map(|(_, b)| b)) {
                Ok(p) => {
                    self.enforce.set_policy(p);
                    self.applied = want;
                    self.policy_built = true;
                }
                // Keep the old policy and retry on the next tick.
                Err(e) => log(&format!("could not load the blocklists: {e}")),
            }
        }
        self.enforce.sync();
    }

    fn build_policy(&self, session_list: Option<i64>) -> Result<Policy, StorageError> {
        let session = session_list
            .map(|id| self.storage.load_blocklist(id))
            .transpose()?;
        Ok(Policy::build(self.storage.always_on_blocklists()?, session))
    }

    /// Adds block rules that the blocklist doesn't have yet.
    fn add_targets(&mut self, blocklist_id: i64, targets: Vec<Target>) -> Result<(), StorageError> {
        let existing = self.storage.load_blocklist(blocklist_id)?;
        for target in targets {
            if !existing
                .rules
                .iter()
                .any(|r| !r.exception && r.target == target)
            {
                self.storage.add_rule(blocklist_id, &Rule::block(target))?;
            }
        }
        Ok(())
    }

    /// Counts time and saves a session that just completed.
    pub fn tick(&mut self) {
        if let Some(done) = self.sessions.tick() {
            log(&format!(
                "session {} completed",
                done.id.unwrap_or_default()
            ));
            self.save(&done);
        }
        self.sync_enforcement();
    }

    /// Saves the running session's progress. If the database says it was
    /// ended elsewhere (root recovery command), the daemon lets it go.
    pub fn persist(&mut self) {
        // Blocked attempts are counted in memory by the DNS filter.
        let now = self.wall.wall_unix();
        for (list, n) in self.enforce.take_block_counts() {
            if let Err(e) = self
                .storage
                .record_events(now, EventKind::BlockedSite, Some(&list), n)
            {
                log(&format!("could not save blocked attempts: {e}"));
            }
        }
        let Some(s) = self.sessions.current().cloned() else {
            return;
        };
        if !self.save(&s) {
            log("session was ended outside the daemon (recovery command); dropping it");
            self.sessions.forget();
            self.sync_enforcement();
        }
    }

    fn save(&self, s: &Session) -> bool {
        match self.storage.save_session(s) {
            Ok(still_running) => still_running,
            Err(e) => {
                // Keep the session in memory; the next save retries.
                log(&format!("could not save session: {e}"));
                true
            }
        }
    }

    pub fn handle(&mut self, req: Request, peer: Peer) -> Response {
        self.tick();
        let result = match req.method.as_str() {
            methods::STATUS => self.status(),
            methods::START_SESSION => params(&req).and_then(|p| self.start(p, peer)),
            methods::STOP_SESSION => params(&req).and_then(|p| self.stop(p, peer)),
            methods::REQUEST_EMERGENCY_EXIT => {
                params(&req).and_then(|p| self.emergency_exit(p, peer))
            }
            methods::LIST_BLOCKLISTS => self.list_blocklists(),
            methods::ADD_RULE => params(&req).and_then(|p| self.add_rule(p, peer)),
            methods::REMOVE_RULE => params(&req).and_then(|p| self.remove_rule(p, peer)),
            methods::STATS => params(&req).and_then(|p| self.stats(p)),
            other => Err(ApiError::new(
                codes::UNKNOWN_METHOD,
                format!("Unknown method \"{other}\"."),
            )),
        };
        self.sync_enforcement();
        Response::from_result(req.id, result)
    }

    fn status(&self) -> Result<Value, ApiError> {
        let session = match self.sessions.current() {
            None => None,
            Some(s) => Some(SessionStatus {
                id: s.id.unwrap_or_default(),
                blocklist: self
                    .storage
                    .blocklist_name(s.blocklist_id)
                    .map_err(internal)?,
                lock_level: s.lock_level,
                state: s.state.as_str().to_string(),
                elapsed_s: s.elapsed_s,
                remaining_s: s.remaining_s(),
                ends_at: s.ends_at(),
                emergency_exit_wait_s: self.sessions.emergency_wait_s(),
            }),
        };
        to_value(StatusResult { session })
    }

    fn start(&mut self, p: StartSessionParams, peer: Peer) -> Result<Value, ApiError> {
        let name = p.blocklist.trim();
        if name.is_empty() {
            return Err(ApiError::new(
                codes::INVALID_PARAMS,
                "Choose a blocklist name.",
            ));
        }
        let mut domains = Vec::new();
        for d in &p.block_domains {
            match valid_domain(d) {
                Some(v) => domains.push(v),
                None => {
                    return Err(ApiError::new(
                        codes::INVALID_PARAMS,
                        format!(
                            "\"{d}\" doesn't look like a website address, such as example.com."
                        ),
                    ))
                }
            }
        }
        let mut targets: Vec<Target> = domains.into_iter().map(Target::Domain).collect();
        for c in &p.block_categories {
            match known_category(c) {
                Some(k) => targets.push(Target::Category(k.to_string())),
                None => {
                    return Err(ApiError::new(
                        codes::INVALID_PARAMS,
                        format!(
                            "\"{c}\" isn't a category. Choose from: {}.",
                            KNOWN_CATEGORIES.join(", ")
                        ),
                    ))
                }
            }
        }
        let duration_s = p.duration_minutes.saturating_mul(60);
        let blocklist_id = self
            .storage
            .ensure_blocklist(name, BlocklistKind::Session)
            .map_err(internal)?;
        let session = self
            .sessions
            .start(blocklist_id, duration_s, p.lock_level)
            .map_err(session_error)?;
        if let Err(e) = self.add_targets(blocklist_id, targets) {
            self.sessions.forget();
            return Err(internal(e));
        }
        match self.storage.insert_session(&session) {
            Ok(id) => self.sessions.set_id(id),
            Err(e) => {
                self.sessions.forget();
                return Err(internal(e));
            }
        }
        log(&format!(
            "uid {} (pid {}) started a {} session on \"{name}\" for {}",
            peer.uid,
            peer.pid,
            p.lock_level.as_str(),
            format_duration(duration_s)
        ));
        self.status()
    }

    /// Lock level of the running session if it uses this blocklist.
    fn lock_of(&self, blocklist_id: i64) -> Option<LockLevel> {
        self.sessions
            .current()
            .filter(|s| s.blocklist_id == blocklist_id)
            .map(|s| s.lock_level)
    }

    fn view(&self, list: Blocklist) -> BlocklistView {
        let session_lock = self.lock_of(list.id);
        BlocklistView { list, session_lock }
    }

    fn list_blocklists(&self) -> Result<Value, ApiError> {
        let lists = self.storage.all_blocklists().map_err(internal)?;
        to_value(ListBlocklistsResult {
            blocklists: lists.into_iter().map(|l| self.view(l)).collect(),
            categories: KNOWN_CATEGORIES.iter().map(|c| c.to_string()).collect(),
        })
    }

    fn add_rule(&mut self, p: AddRuleParams, peer: Peer) -> Result<Value, ApiError> {
        let name = p.blocklist.trim();
        if name.is_empty() {
            return Err(ApiError::new(
                codes::INVALID_PARAMS,
                "Choose a blocklist name.",
            ));
        }
        let target = valid_target(p.target)?;
        let rule = Rule {
            id: None,
            target,
            exception: p.exception,
        };
        let id = self
            .storage
            .ensure_blocklist(name, p.kind.unwrap_or(BlocklistKind::Session))
            .map_err(internal)?;
        let existing = self.storage.load_blocklist(id).map_err(internal)?;
        let duplicate = existing
            .rules
            .iter()
            .any(|r| r.target == rule.target && r.exception == rule.exception);
        if !duplicate {
            if !may_add(&rule, self.lock_of(id)) {
                return Err(protected_list());
            }
            self.storage.add_rule(id, &rule).map_err(internal)?;
            log(&format!(
                "uid {} added a {} {} rule to \"{name}\"",
                peer.uid,
                if rule.exception { "exception" } else { "block" },
                rule.target.type_name()
            ));
            self.policy_built = false;
        }
        let list = self.storage.load_blocklist(id).map_err(internal)?;
        to_value(self.view(list))
    }

    fn remove_rule(&mut self, p: RemoveRuleParams, peer: Peer) -> Result<Value, ApiError> {
        let not_found =
            || ApiError::new(codes::INVALID_PARAMS, "That rule doesn't exist any more.");
        let id = self
            .storage
            .rule_blocklist(p.rule_id)
            .map_err(|_| not_found())?;
        let list = self.storage.load_blocklist(id).map_err(internal)?;
        let rule = list
            .rules
            .iter()
            .find(|r| r.id == Some(p.rule_id))
            .ok_or_else(not_found)?;
        if !may_remove(rule, self.lock_of(id)) {
            return Err(protected_list());
        }
        self.storage.remove_rule(p.rule_id).map_err(internal)?;
        log(&format!(
            "uid {} removed a {} rule from \"{}\"",
            peer.uid,
            rule.target.type_name(),
            list.name
        ));
        self.policy_built = false;
        let list = self.storage.load_blocklist(id).map_err(internal)?;
        to_value(self.view(list))
    }

    fn stats(&self, p: StatsParams) -> Result<Value, ApiError> {
        let days = p.days.clamp(1, 366);
        let now = self.wall.wall_unix();
        let offset = local_utc_offset(now);
        // One extra day covers any time zone.
        let since = now - (i64::from(days) + 1) * 86_400;
        let sessions = self.storage.session_times_since(since).map_err(internal)?;
        let blocked = self
            .storage
            .events_since(EventKind::BlockedSite, since)
            .map_err(internal)?;
        to_value(StatsResult {
            days: mofaam_core::stats::build(days, now, offset, &sessions, &blocked),
        })
    }

    fn stop(&mut self, p: ChallengeParams, peer: Peer) -> Result<Value, ApiError> {
        match self
            .sessions
            .stop(p.response.as_deref(), &mut self.rng)
            .map_err(session_error)?
        {
            StopOutcome::ChallengeRequired(text) => to_value(ChallengeResult::Challenge { text }),
            StopOutcome::Stopped(s) => {
                self.save(&s);
                log(&format!(
                    "uid {} stopped session {}",
                    peer.uid,
                    s.id.unwrap_or_default()
                ));
                to_value(ChallengeResult::Ended)
            }
        }
    }

    fn emergency_exit(&mut self, p: ChallengeParams, peer: Peer) -> Result<Value, ApiError> {
        let out = self
            .sessions
            .emergency_exit(p.response.as_deref(), &mut self.rng)
            .map_err(session_error)?;
        // The pending state and its start time must survive a restart.
        self.persist();
        match out {
            EmergencyOutcome::Waiting { remaining_s } => {
                to_value(ChallengeResult::Waiting { remaining_s })
            }
            EmergencyOutcome::ChallengeRequired(text) => {
                to_value(ChallengeResult::Challenge { text })
            }
            EmergencyOutcome::Exited(s) => {
                self.save(&s);
                if let Err(e) =
                    self.storage
                        .record_event(self.wall.wall_unix(), EventKind::EmergencyExit, None)
                {
                    log(&format!("could not record emergency exit: {e}"));
                }
                log(&format!(
                    "uid {} used the emergency exit on session {}",
                    peer.uid,
                    s.id.unwrap_or_default()
                ));
                to_value(ChallengeResult::Ended)
            }
        }
    }
}

/// Checks and normalizes the target of a new rule.
fn valid_target(t: Target) -> Result<Target, ApiError> {
    let bad = |m: String| Err(ApiError::new(codes::INVALID_PARAMS, m));
    match t {
        Target::Domain(d) => match valid_domain(&d) {
            Some(v) => Ok(Target::Domain(v)),
            None => bad(format!(
                "\"{d}\" doesn't look like a website address, such as example.com."
            )),
        },
        Target::Category(c) => match known_category(&c) {
            Some(k) => Ok(Target::Category(k.to_string())),
            None => bad(format!(
                "\"{c}\" isn't a category. Choose from: {}.",
                KNOWN_CATEGORIES.join(", ")
            )),
        },
        Target::UrlPattern(u) => {
            let u = u.trim().to_string();
            if u.is_empty() || u.len() > 2048 || u.contains(char::is_whitespace) {
                bad("Type a web address pattern such as youtube.com/shorts/*.".into())
            } else {
                Ok(Target::UrlPattern(u))
            }
        }
        Target::App(a) => {
            if a.exe_path.is_none()
                && a.sha256.is_none()
                && a.flatpak_id.is_none()
                && a.snap_name.is_none()
            {
                bad("Choose an app.".into())
            } else {
                Ok(Target::App(a))
            }
        }
    }
}

fn protected_list() -> ApiError {
    ApiError::new(
        codes::LOCKED,
        "You chose to protect this time. You can add rules to this list now, and loosen it after the session.",
    )
}

/// The local time zone's offset from UTC in seconds, at `ts`.
fn local_utc_offset(ts: i64) -> i64 {
    let t = ts as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r only writes into `tm`, which we own.
    if unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return 0;
    }
    tm.tm_gmtoff
}

fn params<T: DeserializeOwned>(req: &Request) -> Result<T, ApiError> {
    let p = if req.params.is_null() {
        Value::Object(Default::default())
    } else {
        req.params.clone()
    };
    serde_json::from_value(p)
        .map_err(|e| ApiError::new(codes::INVALID_PARAMS, format!("Invalid params: {e}")))
}

fn to_value<T: serde::Serialize>(v: T) -> Result<Value, ApiError> {
    serde_json::to_value(v).map_err(|e| internal(e.to_string()))
}

fn internal(e: impl std::fmt::Display) -> ApiError {
    log(&format!("internal error: {e}"));
    ApiError::new(
        codes::INTERNAL,
        "Something went wrong inside MOFAAM. Blocking continues.",
    )
}

/// Supportive wording for every refusal.
fn session_error(e: SessionError) -> ApiError {
    match e {
        SessionError::AlreadyRunning => ApiError::new(
            codes::ALREADY_RUNNING,
            "A session is already running. Let it finish first.",
        ),
        SessionError::NoSession => ApiError::new(codes::NO_SESSION, "No session is running."),
        SessionError::InvalidDuration { min_s, max_s } => ApiError::new(
            codes::INVALID_PARAMS,
            format!(
                "A session lasts between {} and {}.",
                format_duration(min_s),
                format_duration(max_s)
            ),
        ),
        SessionError::Locked { remaining_s } => ApiError::new(
            codes::LOCKED,
            format!(
                "You chose to protect this time. The session ends in {}.",
                format_duration(remaining_s)
            ),
        ),
        SessionError::NotLocked => ApiError::new(
            codes::NOT_LOCKED,
            "The emergency exit is only for locked sessions. This one can be stopped normally.",
        ),
        SessionError::WrongChallenge => ApiError::new(
            codes::WRONG_CHALLENGE,
            "The text didn't match. The session keeps running.",
        ),
    }
}

pub fn log(msg: &str) {
    eprintln!("mofaamd: {msg}");
}
