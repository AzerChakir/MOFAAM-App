//! Time source. Sessions count elapsed time on the monotonic clock, so
//! changing the wall clock can't shorten a session.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub trait Clock: Send {
    /// Wall-clock time in Unix seconds. Only used for display and records.
    fn wall_unix(&self) -> i64;
    /// Monotonic time since an arbitrary origin. Used to count elapsed time.
    fn monotonic(&self) -> Duration;
}

/// The real clock.
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn wall_unix(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    fn monotonic(&self) -> Duration {
        self.origin.elapsed()
    }
}

/// A clock moved by hand, for tests. Clones share the same time.
#[derive(Clone, Default)]
pub struct ManualClock {
    wall: Arc<AtomicI64>,
    mono_s: Arc<AtomicU64>,
}

impl ManualClock {
    pub fn new(wall_unix: i64) -> Self {
        let c = Self::default();
        c.wall.store(wall_unix, Ordering::SeqCst);
        c
    }

    /// Real time passes: both clocks move forward.
    pub fn advance(&self, secs: u64) {
        self.mono_s.fetch_add(secs, Ordering::SeqCst);
        self.wall.fetch_add(secs as i64, Ordering::SeqCst);
    }

    /// Someone changes the system clock: only the wall clock moves.
    pub fn set_wall(&self, wall_unix: i64) {
        self.wall.store(wall_unix, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn wall_unix(&self) -> i64 {
        self.wall.load(Ordering::SeqCst)
    }

    fn monotonic(&self) -> Duration {
        Duration::from_secs(self.mono_s.load(Ordering::SeqCst))
    }
}
