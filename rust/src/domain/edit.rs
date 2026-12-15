//! Which rule changes are allowed while a session runs (R13).
//!
//! A change that only makes blocking stricter is always allowed. A change
//! that weakens a blocklist (removing a block rule, adding an exception) is
//! refused while that blocklist's session is at Friction or Locked: the
//! friction text and the lock must not be skippable by editing rules.

use super::rule::Rule;
use super::session::LockLevel;

/// `lock` is the lock level of the running session that uses this
/// blocklist, or `None` if no session uses it.
pub fn may_add(rule: &Rule, lock: Option<LockLevel>) -> bool {
    !rule.exception || !guarded(lock)
}

pub fn may_remove(rule: &Rule, lock: Option<LockLevel>) -> bool {
    rule.exception || !guarded(lock)
}

fn guarded(lock: Option<LockLevel>) -> bool {
    matches!(lock, Some(LockLevel::Friction | LockLevel::Locked))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Target;

    #[test]
    fn stricter_changes_always_allowed() {
        let block = Rule::block(Target::Domain("a.com".into()));
        let exc = Rule::exception(Target::Domain("b.a.com".into()));
        for lock in [
            None,
            Some(LockLevel::Off),
            Some(LockLevel::Friction),
            Some(LockLevel::Locked),
        ] {
            assert!(may_add(&block, lock));
            assert!(may_remove(&exc, lock));
        }
    }

    #[test]
    fn weakening_refused_under_friction_and_lock() {
        let block = Rule::block(Target::Domain("a.com".into()));
        let exc = Rule::exception(Target::Domain("b.a.com".into()));
        for lock in [None, Some(LockLevel::Off)] {
            assert!(may_remove(&block, lock));
            assert!(may_add(&exc, lock));
        }
        for lock in [Some(LockLevel::Friction), Some(LockLevel::Locked)] {
            assert!(!may_remove(&block, lock));
            assert!(!may_add(&exc, lock));
        }
    }
}
