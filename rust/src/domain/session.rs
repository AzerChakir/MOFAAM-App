//! Sessions and lock levels (R8, R11, R12).
//!
//! Elapsed time is counted on the monotonic clock, never derived from the
//! wall clock, so changing the system time can't end a session early.

use std::time::Duration;

use rand::distr::Alphanumeric;
use rand::{Rng, RngExt};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::clock::Clock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockLevel {
    /// Can stop at any time.
    Off,
    /// Must type random text to stop.
    Friction,
    /// Can't stop until the end, except through the emergency exit.
    Locked,
}

impl LockLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            LockLevel::Off => "off",
            LockLevel::Friction => "friction",
            LockLevel::Locked => "locked",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "off" => Some(LockLevel::Off),
            "friction" => Some(LockLevel::Friction),
            "locked" => Some(LockLevel::Locked),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// Running, lock level Off or Friction.
    Active,
    /// Running, lock level Locked.
    Locked,
    /// Locked, and the emergency-exit delay has started.
    EmergencyExitPending,
    /// Reached its end time.
    Completed,
    /// Stopped by the user (Off or Friction).
    Stopped,
    /// Ended through the emergency exit.
    EmergencyExited,
    /// Ended by the root recovery command.
    Recovered,
}

impl SessionState {
    pub const RUNNING: [SessionState; 3] = [
        SessionState::Active,
        SessionState::Locked,
        SessionState::EmergencyExitPending,
    ];

    pub fn is_running(self) -> bool {
        Self::RUNNING.contains(&self)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SessionState::Active => "active",
            SessionState::Locked => "locked",
            SessionState::EmergencyExitPending => "emergency_exit_pending",
            SessionState::Completed => "completed",
            SessionState::Stopped => "stopped",
            SessionState::EmergencyExited => "emergency_exited",
            SessionState::Recovered => "recovered",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [
            SessionState::Active,
            SessionState::Locked,
            SessionState::EmergencyExitPending,
            SessionState::Completed,
            SessionState::Stopped,
            SessionState::EmergencyExited,
            SessionState::Recovered,
        ]
        .into_iter()
        .find(|st| st.as_str() == s)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: Option<i64>,
    pub blocklist_id: i64,
    /// Wall-clock start, for display only.
    pub started_at: i64,
    pub duration_s: u64,
    /// Time counted on the monotonic clock. This decides when the session ends.
    pub elapsed_s: u64,
    pub lock_level: LockLevel,
    pub state: SessionState,
    /// Value of `elapsed_s` when the emergency exit was requested.
    pub exit_requested_at_s: Option<u64>,
}

impl Session {
    pub fn remaining_s(&self) -> u64 {
        self.duration_s.saturating_sub(self.elapsed_s)
    }

    /// Expected wall-clock end, for display. The real end is decided by
    /// `elapsed_s`.
    pub fn ends_at(&self) -> i64 {
        self.started_at + self.duration_s as i64
    }

    /// R17: the package may not be removed while this session runs. True
    /// for a Locked session (also while its emergency exit is pending) that
    /// has time left. Time doesn't count while the daemon is stopped, so
    /// stopping it first doesn't unlock removal.
    pub fn blocks_uninstall(&self) -> bool {
        matches!(
            self.state,
            SessionState::Locked | SessionState::EmergencyExitPending
        ) && self.remaining_s() > 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionConfig {
    pub min_duration_s: u64,
    pub max_duration_s: u64,
    pub friction_len: usize,
    pub emergency_delay_s: u64,
    pub emergency_len: usize,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            min_duration_s: 15 * 60,
            max_duration_s: 24 * 3600,
            friction_len: 100,
            emergency_delay_s: 30 * 60,
            emergency_len: 300,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SessionError {
    #[error("a session is already running")]
    AlreadyRunning,
    #[error("no session is running")]
    NoSession,
    #[error("session length must be between {min_s} and {max_s} seconds")]
    InvalidDuration { min_s: u64, max_s: u64 },
    #[error("the session is locked")]
    Locked { remaining_s: u64 },
    #[error("the emergency exit is only for locked sessions")]
    NotLocked,
    #[error("the typed text doesn't match")]
    WrongChallenge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopOutcome {
    /// Type this text, then call stop again with it.
    ChallengeRequired(String),
    Stopped(Session),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmergencyOutcome {
    /// The delay is still running; come back later.
    Waiting {
        remaining_s: u64,
    },
    /// The delay is over. Type this text, then call again with it.
    ChallengeRequired(String),
    Exited(Session),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChallengeKind {
    Stop,
    EmergencyExit,
}

#[derive(Debug, Clone)]
struct Challenge {
    kind: ChallengeKind,
    text: String,
}

/// Owns the running session and decides every state change.
pub struct SessionManager<C: Clock> {
    clock: C,
    cfg: SessionConfig,
    current: Option<Session>,
    last_mono: Duration,
    challenge: Option<Challenge>,
}

impl<C: Clock> SessionManager<C> {
    pub fn new(clock: C, cfg: SessionConfig) -> Self {
        let last_mono = clock.monotonic();
        Self {
            clock,
            cfg,
            current: None,
            last_mono,
            challenge: None,
        }
    }

    pub fn config(&self) -> &SessionConfig {
        &self.cfg
    }

    pub fn current(&self) -> Option<&Session> {
        self.current.as_ref()
    }

    /// Restores a session saved before a restart or reboot.
    pub fn restore(&mut self, session: Session) {
        if session.state.is_running() {
            self.current = Some(session);
            self.challenge = None;
            self.last_mono = self.clock.monotonic();
        }
    }

    pub fn set_id(&mut self, id: i64) {
        if let Some(s) = self.current.as_mut() {
            s.id = Some(id);
        }
    }

    /// Drops the session without a state change, for when it was ended
    /// outside the manager (the root recovery command).
    pub fn forget(&mut self) {
        self.current = None;
        self.challenge = None;
    }

    pub fn start(
        &mut self,
        blocklist_id: i64,
        duration_s: u64,
        lock_level: LockLevel,
    ) -> Result<Session, SessionError> {
        if self.current.is_some() {
            return Err(SessionError::AlreadyRunning);
        }
        if duration_s < self.cfg.min_duration_s || duration_s > self.cfg.max_duration_s {
            return Err(SessionError::InvalidDuration {
                min_s: self.cfg.min_duration_s,
                max_s: self.cfg.max_duration_s,
            });
        }
        let state = if lock_level == LockLevel::Locked {
            SessionState::Locked
        } else {
            SessionState::Active
        };
        let session = Session {
            id: None,
            blocklist_id,
            started_at: self.clock.wall_unix(),
            duration_s,
            elapsed_s: 0,
            lock_level,
            state,
            exit_requested_at_s: None,
        };
        self.current = Some(session.clone());
        self.challenge = None;
        self.last_mono = self.clock.monotonic();
        Ok(session)
    }

    /// Counts monotonic time. Returns the session if it just completed.
    pub fn tick(&mut self) -> Option<Session> {
        let now = self.clock.monotonic();
        let secs = now.saturating_sub(self.last_mono).as_secs();
        self.last_mono += Duration::from_secs(secs);
        let s = self.current.as_mut()?;
        s.elapsed_s = (s.elapsed_s + secs).min(s.duration_s);
        if s.elapsed_s >= s.duration_s {
            return Some(self.finish(SessionState::Completed));
        }
        None
    }

    /// Asks to stop. Off stops at once, Friction needs the challenge text,
    /// Locked is refused.
    pub fn stop<R: Rng>(
        &mut self,
        response: Option<&str>,
        rng: &mut R,
    ) -> Result<StopOutcome, SessionError> {
        let s = self.current.as_ref().ok_or(SessionError::NoSession)?;
        match s.lock_level {
            LockLevel::Off => Ok(StopOutcome::Stopped(self.finish(SessionState::Stopped))),
            LockLevel::Friction => {
                let len = self.cfg.friction_len;
                match self.check_challenge(ChallengeKind::Stop, len, response, rng)? {
                    Some(text) => Ok(StopOutcome::ChallengeRequired(text)),
                    None => Ok(StopOutcome::Stopped(self.finish(SessionState::Stopped))),
                }
            }
            LockLevel::Locked => Err(SessionError::Locked {
                remaining_s: s.remaining_s(),
            }),
        }
    }

    /// Emergency exit from a Locked session: the first call starts the
    /// delay, calls after the delay get a challenge, and the right text ends
    /// the session. The delay is counted on the same monotonic clock.
    pub fn emergency_exit<R: Rng>(
        &mut self,
        response: Option<&str>,
        rng: &mut R,
    ) -> Result<EmergencyOutcome, SessionError> {
        let delay = self.cfg.emergency_delay_s;
        let len = self.cfg.emergency_len;
        let s = self.current.as_mut().ok_or(SessionError::NoSession)?;
        if s.lock_level != LockLevel::Locked {
            return Err(SessionError::NotLocked);
        }
        let Some(requested_at) = s.exit_requested_at_s else {
            s.exit_requested_at_s = Some(s.elapsed_s);
            s.state = SessionState::EmergencyExitPending;
            return Ok(EmergencyOutcome::Waiting { remaining_s: delay });
        };
        let waited = s.elapsed_s.saturating_sub(requested_at);
        if waited < delay {
            return Ok(EmergencyOutcome::Waiting {
                remaining_s: delay - waited,
            });
        }
        match self.check_challenge(ChallengeKind::EmergencyExit, len, response, rng)? {
            Some(text) => Ok(EmergencyOutcome::ChallengeRequired(text)),
            None => Ok(EmergencyOutcome::Exited(
                self.finish(SessionState::EmergencyExited),
            )),
        }
    }

    /// Seconds left before the emergency exit challenge is offered.
    pub fn emergency_wait_s(&self) -> Option<u64> {
        let s = self.current.as_ref()?;
        let at = s.exit_requested_at_s?;
        Some(
            self.cfg
                .emergency_delay_s
                .saturating_sub(s.elapsed_s.saturating_sub(at)),
        )
    }

    /// Returns `Some(text)` when the user must type a challenge, `None` when
    /// the response is correct.
    fn check_challenge<R: Rng>(
        &mut self,
        kind: ChallengeKind,
        len: usize,
        response: Option<&str>,
        rng: &mut R,
    ) -> Result<Option<String>, SessionError> {
        match (&self.challenge, response) {
            (Some(c), Some(r)) if c.kind == kind => {
                if r.trim_end_matches(['\r', '\n']) == c.text {
                    Ok(None)
                } else {
                    Err(SessionError::WrongChallenge)
                }
            }
            (Some(c), None) if c.kind == kind => Ok(Some(c.text.clone())),
            _ => {
                let text = random_text(len, rng);
                self.challenge = Some(Challenge {
                    kind,
                    text: text.clone(),
                });
                Ok(Some(text))
            }
        }
    }

    fn finish(&mut self, state: SessionState) -> Session {
        let mut s = self
            .current
            .take()
            .expect("finish called without a session");
        s.state = state;
        self.challenge = None;
        s
    }
}

/// Random letters and digits for friction challenges.
pub fn random_text<R: Rng>(len: usize, rng: &mut R) -> String {
    rng.sample_iter(&Alphanumeric)
        .take(len)
        .map(char::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    const MIN: u64 = 15 * 60;

    fn setup() -> (ManualClock, SessionManager<ManualClock>, StdRng) {
        let clock = ManualClock::new(1_000_000);
        let mgr = SessionManager::new(clock.clone(), SessionConfig::default());
        (clock, mgr, StdRng::seed_from_u64(7))
    }

    #[test]
    fn only_running_locked_sessions_block_uninstall() {
        let mut s = Session {
            id: Some(1),
            blocklist_id: 1,
            started_at: 0,
            duration_s: 3600,
            elapsed_s: 10,
            lock_level: LockLevel::Locked,
            state: SessionState::Locked,
            exit_requested_at_s: None,
        };
        assert!(s.blocks_uninstall());
        s.state = SessionState::EmergencyExitPending;
        assert!(s.blocks_uninstall());
        s.elapsed_s = 3600;
        assert!(!s.blocks_uninstall());
        s.elapsed_s = 10;
        for state in [
            SessionState::Active,
            SessionState::Completed,
            SessionState::EmergencyExited,
        ] {
            s.state = state;
            assert!(!s.blocks_uninstall());
        }
    }

    #[test]
    fn rejects_out_of_range_durations() {
        let (_, mut m, _) = setup();
        assert!(matches!(
            m.start(1, MIN - 1, LockLevel::Off),
            Err(SessionError::InvalidDuration { .. })
        ));
        assert!(matches!(
            m.start(1, 24 * 3600 + 1, LockLevel::Off),
            Err(SessionError::InvalidDuration { .. })
        ));
        assert!(m.start(1, MIN, LockLevel::Off).is_ok());
    }

    #[test]
    fn only_one_session_at_a_time() {
        let (_, mut m, _) = setup();
        m.start(1, MIN, LockLevel::Off).unwrap();
        assert_eq!(
            m.start(2, MIN, LockLevel::Off),
            Err(SessionError::AlreadyRunning)
        );
    }

    #[test]
    fn off_stops_immediately() {
        let (_, mut m, mut rng) = setup();
        m.start(1, MIN, LockLevel::Off).unwrap();
        let out = m.stop(None, &mut rng).unwrap();
        assert!(matches!(out, StopOutcome::Stopped(s) if s.state == SessionState::Stopped));
        assert!(m.current().is_none());
    }

    #[test]
    fn friction_needs_exact_text() {
        let (_, mut m, mut rng) = setup();
        m.start(1, MIN, LockLevel::Friction).unwrap();
        let StopOutcome::ChallengeRequired(text) = m.stop(None, &mut rng).unwrap() else {
            panic!("expected a challenge");
        };
        assert_eq!(text.len(), 100);
        // Asking again shows the same text.
        assert_eq!(
            m.stop(None, &mut rng).unwrap(),
            StopOutcome::ChallengeRequired(text.clone())
        );
        assert_eq!(
            m.stop(Some("wrong"), &mut rng),
            Err(SessionError::WrongChallenge)
        );
        assert!(m.current().is_some());
        let typed = format!("{text}\n");
        assert!(matches!(
            m.stop(Some(&typed), &mut rng).unwrap(),
            StopOutcome::Stopped(_)
        ));
    }

    #[test]
    fn friction_response_without_challenge_gets_a_challenge() {
        let (_, mut m, mut rng) = setup();
        m.start(1, MIN, LockLevel::Friction).unwrap();
        assert!(matches!(
            m.stop(Some("guess"), &mut rng).unwrap(),
            StopOutcome::ChallengeRequired(_)
        ));
        assert!(m.current().is_some());
    }

    #[test]
    fn locked_refuses_stop() {
        let (clock, mut m, mut rng) = setup();
        m.start(1, MIN, LockLevel::Locked).unwrap();
        clock.advance(60);
        m.tick();
        assert_eq!(
            m.stop(None, &mut rng),
            Err(SessionError::Locked {
                remaining_s: MIN - 60
            })
        );
        assert_eq!(m.current().unwrap().state, SessionState::Locked);
    }

    #[test]
    fn completes_after_duration() {
        let (clock, mut m, _) = setup();
        m.start(1, MIN, LockLevel::Locked).unwrap();
        clock.advance(MIN - 1);
        assert!(m.tick().is_none());
        clock.advance(1);
        let done = m.tick().unwrap();
        assert_eq!(done.state, SessionState::Completed);
        assert!(m.current().is_none());
    }

    #[test]
    fn wall_clock_change_does_not_end_session() {
        let (clock, mut m, _) = setup();
        m.start(1, MIN, LockLevel::Locked).unwrap();
        clock.set_wall(1_000_000 + 10 * 24 * 3600);
        assert!(m.tick().is_none());
        assert_eq!(m.current().unwrap().remaining_s(), MIN);
    }

    #[test]
    fn restore_keeps_elapsed_time() {
        let (clock, mut m, _) = setup();
        m.start(1, MIN, LockLevel::Locked).unwrap();
        clock.advance(300);
        m.tick();
        let saved = m.current().unwrap().clone();

        // "Reboot": a new manager with a fresh clock origin.
        let clock2 = ManualClock::new(0);
        let mut m2 = SessionManager::new(clock2.clone(), SessionConfig::default());
        m2.restore(saved);
        clock2.advance(MIN - 301);
        assert!(m2.tick().is_none());
        clock2.advance(1);
        assert!(m2.tick().is_some());
    }

    #[test]
    fn restore_ignores_finished_sessions() {
        let (_, mut m, _) = setup();
        let s = Session {
            id: Some(1),
            blocklist_id: 1,
            started_at: 0,
            duration_s: MIN,
            elapsed_s: 0,
            lock_level: LockLevel::Locked,
            state: SessionState::Completed,
            exit_requested_at_s: None,
        };
        m.restore(s);
        assert!(m.current().is_none());
    }

    #[test]
    fn emergency_exit_needs_delay_then_challenge() {
        let (clock, mut m, mut rng) = setup();
        m.start(1, 2 * 3600, LockLevel::Locked).unwrap();

        assert_eq!(
            m.emergency_exit(None, &mut rng).unwrap(),
            EmergencyOutcome::Waiting {
                remaining_s: 30 * 60
            }
        );
        assert_eq!(
            m.current().unwrap().state,
            SessionState::EmergencyExitPending
        );
        // Stop is still refused while pending.
        assert!(matches!(
            m.stop(None, &mut rng),
            Err(SessionError::Locked { .. })
        ));

        clock.advance(29 * 60);
        m.tick();
        assert_eq!(
            m.emergency_exit(None, &mut rng).unwrap(),
            EmergencyOutcome::Waiting { remaining_s: 60 }
        );
        // Moving the wall clock doesn't shorten the delay.
        clock.set_wall(i64::MAX / 2);
        m.tick();
        assert_eq!(m.emergency_wait_s(), Some(60));

        clock.advance(60);
        m.tick();
        let EmergencyOutcome::ChallengeRequired(text) = m.emergency_exit(None, &mut rng).unwrap()
        else {
            panic!("expected a challenge");
        };
        assert_eq!(text.len(), 300);
        assert_eq!(
            m.emergency_exit(Some("nope"), &mut rng),
            Err(SessionError::WrongChallenge)
        );
        let out = m.emergency_exit(Some(&text), &mut rng).unwrap();
        assert!(
            matches!(out, EmergencyOutcome::Exited(s) if s.state == SessionState::EmergencyExited)
        );
        assert!(m.current().is_none());
    }

    #[test]
    fn emergency_exit_survives_restart() {
        let (clock, mut m, mut rng) = setup();
        m.start(1, 2 * 3600, LockLevel::Locked).unwrap();
        m.emergency_exit(None, &mut rng).unwrap();
        clock.advance(10 * 60);
        m.tick();
        let saved = m.current().unwrap().clone();

        let mut m2 = SessionManager::new(ManualClock::new(0), SessionConfig::default());
        m2.restore(saved);
        assert_eq!(m2.emergency_wait_s(), Some(20 * 60));
        assert_eq!(
            m2.emergency_exit(None, &mut rng).unwrap(),
            EmergencyOutcome::Waiting {
                remaining_s: 20 * 60
            }
        );
    }

    #[test]
    fn emergency_exit_only_for_locked() {
        let (_, mut m, mut rng) = setup();
        assert_eq!(
            m.emergency_exit(None, &mut rng),
            Err(SessionError::NoSession)
        );
        m.start(1, MIN, LockLevel::Friction).unwrap();
        assert_eq!(
            m.emergency_exit(None, &mut rng),
            Err(SessionError::NotLocked)
        );
    }

    #[test]
    fn stop_challenge_cannot_be_used_for_emergency_exit() {
        // A Friction challenge never ends a Locked session.
        let (_, mut m, mut rng) = setup();
        m.start(1, MIN, LockLevel::Locked).unwrap();
        assert!(m.stop(Some("x"), &mut rng).is_err());
        assert!(m.current().is_some());
    }

    #[test]
    fn state_names_round_trip() {
        for st in [
            SessionState::Active,
            SessionState::Locked,
            SessionState::EmergencyExitPending,
            SessionState::Completed,
            SessionState::Stopped,
            SessionState::EmergencyExited,
            SessionState::Recovered,
        ] {
            assert_eq!(SessionState::parse(st.as_str()), Some(st));
        }
        for l in [LockLevel::Off, LockLevel::Friction, LockLevel::Locked] {
            assert_eq!(LockLevel::parse(l.as_str()), Some(l));
        }
    }
}
