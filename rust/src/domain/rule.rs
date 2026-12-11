//! Rules and blocklists (R1–R5, R7, R10).

use serde::{Deserialize, Serialize};

/// What a rule points at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Target {
    /// A domain and all its subdomains (R1).
    Domain(String),
    /// A URL pattern such as `youtube.com/shorts/*` (R2). Browser only.
    UrlPattern(String),
    /// A desktop app, recognized by hash or path, never by name (R3).
    App(AppIdentity),
    /// A category from a maintained blocklist, such as `adult` (R4).
    Category(String),
}

impl Target {
    pub fn type_name(&self) -> &'static str {
        match self {
            Target::Domain(_) => "domain",
            Target::UrlPattern(_) => "url_pattern",
            Target::App(_) => "app",
            Target::Category(_) => "category",
        }
    }

    /// A short human-readable value, also stored in `rule.value`.
    pub fn display_value(&self) -> String {
        match self {
            Target::Domain(v) | Target::UrlPattern(v) | Target::Category(v) => v.clone(),
            Target::App(a) => a.display_name(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppIdentity {
    pub exe_path: Option<String>,
    /// Hex SHA-256 of the executable. When set, it is what identifies the app,
    /// so a renamed or copied binary still matches.
    pub sha256: Option<String>,
    pub flatpak_id: Option<String>,
    pub snap_name: Option<String>,
}

impl AppIdentity {
    pub fn display_name(&self) -> String {
        self.flatpak_id
            .clone()
            .or_else(|| self.snap_name.clone())
            .or_else(|| self.exe_path.clone())
            .or_else(|| self.sha256.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub id: Option<i64>,
    pub target: Target,
    /// An exception allows something the same blocklist would block (R5).
    pub exception: bool,
}

impl Rule {
    pub fn block(target: Target) -> Self {
        Self {
            id: None,
            target,
            exception: false,
        }
    }

    pub fn exception(target: Target) -> Self {
        Self {
            id: None,
            target,
            exception: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlocklistKind {
    /// Active only while a session runs.
    Session,
    /// Active all the time, outside sessions (R10).
    AlwaysOn,
}

impl BlocklistKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BlocklistKind::Session => "session",
            BlocklistKind::AlwaysOn => "always_on",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "session" => Some(BlocklistKind::Session),
            "always_on" => Some(BlocklistKind::AlwaysOn),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blocklist {
    pub id: i64,
    pub name: String,
    pub kind: BlocklistKind,
    pub rules: Vec<Rule>,
}
