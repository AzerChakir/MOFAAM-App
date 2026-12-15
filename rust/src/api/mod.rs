//! The IPC protocol shared by the daemon, the CLI and (later) the Flutter
//! app: newline-delimited JSON `{ "id", "method", "params" }`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::{Blocklist, BlocklistKind, LockLevel, Target};
use crate::stats::DayStats;

pub mod methods {
    pub const STATUS: &str = "status";
    pub const START_SESSION: &str = "start_session";
    pub const STOP_SESSION: &str = "stop_session";
    pub const REQUEST_EMERGENCY_EXIT: &str = "request_emergency_exit";
    pub const LIST_BLOCKLISTS: &str = "list_blocklists";
    pub const ADD_RULE: &str = "add_rule";
    pub const REMOVE_RULE: &str = "remove_rule";
    pub const STATS: &str = "stats";
}

/// Error codes a client can rely on.
pub mod codes {
    pub const INVALID_REQUEST: &str = "invalid_request";
    pub const UNKNOWN_METHOD: &str = "unknown_method";
    pub const INVALID_PARAMS: &str = "invalid_params";
    pub const ALREADY_RUNNING: &str = "already_running";
    pub const NO_SESSION: &str = "no_session";
    pub const LOCKED: &str = "locked";
    pub const NOT_LOCKED: &str = "not_locked";
    pub const WRONG_CHALLENGE: &str = "wrong_challenge";
    pub const INTERNAL: &str = "internal";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    #[serde(default)]
    pub id: Value,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub id: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
}

impl Response {
    pub fn from_result(id: Value, r: Result<Value, ApiError>) -> Self {
        match r {
            Ok(v) => Self {
                id,
                result: Some(v),
                error: None,
            },
            Err(e) => Self {
                id,
                result: None,
                error: Some(e),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartSessionParams {
    pub blocklist: String,
    pub duration_minutes: u64,
    pub lock_level: LockLevel,
    /// Domains to add to the blocklist before the session starts. Each one
    /// also blocks its subdomains (R1). Adding only makes things stricter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block_domains: Vec<String>,
    /// Categories to add to the blocklist, such as `adult` (R4). The adult
    /// category also turns on SafeSearch (R6).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block_categories: Vec<String>,
}

/// Params for `stop_session` and `request_emergency_exit`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChallengeParams {
    #[serde(default)]
    pub response: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStatus {
    pub id: i64,
    pub blocklist: String,
    pub lock_level: LockLevel,
    pub state: String,
    pub elapsed_s: u64,
    pub remaining_s: u64,
    pub ends_at: i64,
    /// Seconds left before the emergency-exit challenge, if requested.
    pub emergency_exit_wait_s: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusResult {
    pub session: Option<SessionStatus>,
}

/// Result of `stop_session` and `request_emergency_exit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ChallengeResult {
    /// The session ended.
    Ended,
    /// Type this text exactly, then call again with it as `response`.
    Challenge { text: String },
    /// Emergency exit: come back after this many seconds.
    Waiting { remaining_s: u64 },
}

/// One blocklist for `list_blocklists`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlocklistView {
    #[serde(flatten)]
    pub list: Blocklist,
    /// Lock level of the running session that uses this list, if any.
    /// At `friction` or `locked`, rules can only be added (R13).
    pub session_lock: Option<LockLevel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListBlocklistsResult {
    pub blocklists: Vec<BlocklistView>,
    /// Categories a rule can name, such as `adult`.
    pub categories: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddRuleParams {
    /// Blocklist name. Created if it doesn't exist.
    pub blocklist: String,
    /// Kind of a new blocklist (default `session`). Ignored for an existing one.
    #[serde(default)]
    pub kind: Option<BlocklistKind>,
    pub target: Target,
    #[serde(default)]
    pub exception: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveRuleParams {
    pub rule_id: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatsParams {
    /// How many days, ending today (default 7, at most 366).
    #[serde(default = "default_days")]
    pub days: u32,
}

fn default_days() -> u32 {
    7
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatsResult {
    pub days: Vec<DayStats>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_parses_without_params() {
        let r: Request = serde_json::from_str(r#"{"id":1,"method":"status"}"#).unwrap();
        assert_eq!(r.method, "status");
        assert!(r.params.is_null());
    }

    #[test]
    fn start_params_use_snake_case_lock_levels() {
        let p: StartSessionParams = serde_json::from_str(
            r#"{"blocklist":"Work","duration_minutes":30,"lock_level":"friction"}"#,
        )
        .unwrap();
        assert_eq!(p.lock_level, LockLevel::Friction);
    }

    #[test]
    fn add_rule_params_shape() {
        let p: AddRuleParams = serde_json::from_str(
            r#"{"blocklist":"Social","target":{"type":"domain","value":"reddit.com"}}"#,
        )
        .unwrap();
        assert_eq!(p.target, Target::Domain("reddit.com".into()));
        assert!(!p.exception);
        assert_eq!(p.kind, None);
        let s: StatsParams = serde_json::from_str("{}").unwrap();
        assert_eq!(s.days, 7);
    }

    #[test]
    fn blocklist_view_is_flat() {
        let v = serde_json::to_value(BlocklistView {
            list: Blocklist {
                id: 1,
                name: "S".into(),
                kind: BlocklistKind::Session,
                rules: vec![],
            },
            session_lock: Some(LockLevel::Locked),
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"id":1,"name":"S","kind":"session","rules":[],"session_lock":"locked"})
        );
    }

    #[test]
    fn challenge_result_shape() {
        let v = serde_json::to_value(ChallengeResult::Waiting { remaining_s: 5 }).unwrap();
        assert_eq!(v, serde_json::json!({"outcome":"waiting","remaining_s":5}));
    }
}
