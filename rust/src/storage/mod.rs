//! SQLite storage (repository pattern). The caller passes timestamps in, so
//! this module never reads the clock.

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, Row};
use thiserror::Error;

use crate::domain::{
    AppIdentity, Blocklist, BlocklistKind, LockLevel, Rule, Session, SessionState, Target,
};

const MIGRATIONS: &[&str] = &[include_str!("schema.sql")];

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("corrupt data in the database: {0}")]
    Corrupt(String),
    #[error("not found: {0}")]
    NotFound(String),
}

pub type Result<T> = std::result::Result<T, StorageError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    BlockedSite,
    BlockedApp,
    TamperDetected,
    EmergencyExit,
    /// The root recovery command ended sessions.
    Recovery,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EventKind::BlockedSite => "blocked_site",
            EventKind::BlockedApp => "blocked_app",
            EventKind::TamperDetected => "tamper_detected",
            EventKind::EmergencyExit => "emergency_exit",
            EventKind::Recovery => "recovery",
        }
    }
}

pub struct Storage {
    conn: Connection,
}

impl Storage {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;",
        )?;
        let mut s = Self { conn };
        s.migrate()?;
        Ok(s)
    }

    fn migrate(&mut self) -> Result<()> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(())
    }

    // ----- blocklists and rules -----

    /// Returns the id of the blocklist with this name, creating it if needed.
    pub fn ensure_blocklist(&self, name: &str, kind: BlocklistKind) -> Result<i64> {
        if let Some(id) = self
            .conn
            .query_row("SELECT id FROM blocklist WHERE name = ?1", [name], |r| {
                r.get(0)
            })
            .optional()?
        {
            return Ok(id);
        }
        self.conn.execute(
            "INSERT INTO blocklist (name, kind) VALUES (?1, ?2)",
            params![name, kind.as_str()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn add_rule(&mut self, blocklist_id: i64, rule: &Rule) -> Result<i64> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO rule (blocklist_id, target_type, value, exception) VALUES (?1, ?2, ?3, ?4)",
            params![
                blocklist_id,
                rule.target.type_name(),
                rule.target.display_value(),
                rule.exception
            ],
        )?;
        let id = tx.last_insert_rowid();
        if let Target::App(a) = &rule.target {
            tx.execute(
                "INSERT INTO app_identity (rule_id, exe_path, sha256, flatpak_id, snap_name)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, a.exe_path, a.sha256, a.flatpak_id, a.snap_name],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn load_blocklist(&self, id: i64) -> Result<Blocklist> {
        let (name, kind): (String, String) = self
            .conn
            .query_row(
                "SELECT name, kind FROM blocklist WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| StorageError::NotFound(format!("blocklist {id}")))?;
        let kind = BlocklistKind::parse(&kind)
            .ok_or_else(|| StorageError::Corrupt(format!("blocklist kind {kind}")))?;

        let mut stmt = self.conn.prepare(
            "SELECT r.id, r.target_type, r.value, r.exception,
                    a.exe_path, a.sha256, a.flatpak_id, a.snap_name
             FROM rule r LEFT JOIN app_identity a ON a.rule_id = r.id
             WHERE r.blocklist_id = ?1 ORDER BY r.id",
        )?;
        let rules = stmt
            .query_map([id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, bool>(3)?,
                    AppIdentity {
                        exe_path: r.get(4)?,
                        sha256: r.get(5)?,
                        flatpak_id: r.get(6)?,
                        snap_name: r.get(7)?,
                    },
                ))
            })?
            .map(|row| {
                let (rid, ty, value, exception, app) = row?;
                let target = match ty.as_str() {
                    "domain" => Target::Domain(value),
                    "url_pattern" => Target::UrlPattern(value),
                    "category" => Target::Category(value),
                    "app" => Target::App(app),
                    other => return Err(StorageError::Corrupt(format!("rule type {other}"))),
                };
                Ok(Rule {
                    id: Some(rid),
                    target,
                    exception,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Blocklist {
            id,
            name,
            kind,
            rules,
        })
    }

    /// Every blocklist with its rules, by name.
    pub fn all_blocklists(&self) -> Result<Vec<Blocklist>> {
        let ids: Vec<i64> = self
            .conn
            .prepare("SELECT id FROM blocklist ORDER BY name COLLATE NOCASE")?
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        ids.into_iter().map(|id| self.load_blocklist(id)).collect()
    }

    /// The blocklist id a rule belongs to.
    pub fn rule_blocklist(&self, rule_id: i64) -> Result<i64> {
        self.conn
            .query_row(
                "SELECT blocklist_id FROM rule WHERE id = ?1",
                [rule_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StorageError::NotFound(format!("rule {rule_id}")))
    }

    pub fn remove_rule(&self, rule_id: i64) -> Result<()> {
        // app_identity goes with it (ON DELETE CASCADE).
        self.conn
            .execute("DELETE FROM app_identity WHERE rule_id = ?1", [rule_id])?;
        self.conn
            .execute("DELETE FROM rule WHERE id = ?1", [rule_id])?;
        Ok(())
    }

    pub fn always_on_blocklists(&self) -> Result<Vec<Blocklist>> {
        let ids: Vec<i64> = self
            .conn
            .prepare("SELECT id FROM blocklist WHERE kind = 'always_on' ORDER BY id")?
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        ids.into_iter().map(|id| self.load_blocklist(id)).collect()
    }

    pub fn blocklist_name(&self, id: i64) -> Result<String> {
        self.conn
            .query_row("SELECT name FROM blocklist WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or_else(|| StorageError::NotFound(format!("blocklist {id}")))
    }

    // ----- sessions -----

    pub fn insert_session(&self, s: &Session) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO session (blocklist_id, started_at, ends_at, duration_s, lock_level,
                                  state, elapsed_monotonic_s, exit_requested_at_s)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                s.blocklist_id,
                s.started_at,
                s.ends_at(),
                s.duration_s as i64,
                s.lock_level.as_str(),
                s.state.as_str(),
                s.elapsed_s as i64,
                s.exit_requested_at_s.map(|v| v as i64),
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Saves a session's progress. Only a session that is still running in
    /// the database is updated. Returns `false` if the row was already ended
    /// elsewhere (the root recovery command), so the caller can drop it.
    pub fn save_session(&self, s: &Session) -> Result<bool> {
        let id =
            s.id.ok_or_else(|| StorageError::NotFound("session without id".into()))?;
        let n = self.conn.execute(
            "UPDATE session SET state = ?1, elapsed_monotonic_s = ?2, exit_requested_at_s = ?3
             WHERE id = ?4 AND state IN ('active', 'locked', 'emergency_exit_pending')",
            params![
                s.state.as_str(),
                s.elapsed_s as i64,
                s.exit_requested_at_s.map(|v| v as i64),
                id
            ],
        )?;
        Ok(n == 1)
    }

    /// The running session, if any (restored at daemon start).
    pub fn running_session(&self) -> Result<Option<Session>> {
        self.conn
            .query_row(
                "SELECT id, blocklist_id, started_at, duration_s, lock_level, state,
                        elapsed_monotonic_s, exit_requested_at_s
                 FROM session
                 WHERE state IN ('active', 'locked', 'emergency_exit_pending')
                 ORDER BY id DESC LIMIT 1",
                [],
                |r| Ok(row_to_session(r)),
            )
            .optional()?
            .transpose()
    }

    /// Ends every running session with the given final state. Used by the
    /// root recovery command. Returns how many sessions were ended.
    pub fn end_running_sessions(&self, state: SessionState) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE session SET state = ?1
             WHERE state IN ('active', 'locked', 'emergency_exit_pending')",
            [state.as_str()],
        )?)
    }

    // ----- events -----

    /// Records an event. `target` must already be a hash or bare domain:
    /// full URLs are never stored (N1).
    pub fn record_event(&self, ts: i64, kind: EventKind, target: Option<&str>) -> Result<()> {
        self.conn.execute(
            "INSERT INTO event (ts, kind, target_hash, count) VALUES (?1, ?2, ?3, 1)",
            params![ts, kind.as_str(), target],
        )?;
        Ok(())
    }

    /// Records `count` events at once (blocked attempts are counted in
    /// memory and saved every few seconds).
    pub fn record_events(
        &self,
        ts: i64,
        kind: EventKind,
        target: Option<&str>,
        count: u64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO event (ts, kind, target_hash, count) VALUES (?1, ?2, ?3, ?4)",
            params![ts, kind.as_str(), target, count as i64],
        )?;
        Ok(())
    }

    /// (ts, target, count) of the events of one kind since `ts`.
    pub fn events_since(
        &self,
        kind: EventKind,
        since: i64,
    ) -> Result<Vec<(i64, Option<String>, u64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT ts, target_hash, count FROM event WHERE kind = ?1 AND ts >= ?2 ORDER BY ts",
        )?;
        let rows = stmt
            .query_map(params![kind.as_str(), since], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)?.max(0) as u64))
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(rows)
    }

    /// (started_at, elapsed seconds) of the sessions started since `ts`.
    pub fn session_times_since(&self, since: i64) -> Result<Vec<(i64, u64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT started_at, elapsed_monotonic_s FROM session WHERE started_at >= ?1",
        )?;
        let rows = stmt
            .query_map([since], |r| {
                Ok((r.get(0)?, r.get::<_, i64>(1)?.max(0) as u64))
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(rows)
    }

    pub fn count_events(&self, kind: EventKind) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(SUM(count), 0) FROM event WHERE kind = ?1",
            [kind.as_str()],
            |r| r.get(0),
        )?)
    }
}

fn row_to_session(r: &Row<'_>) -> Result<Session> {
    let lock: String = r.get(4)?;
    let state: String = r.get(5)?;
    Ok(Session {
        id: Some(r.get(0)?),
        blocklist_id: r.get(1)?,
        started_at: r.get(2)?,
        duration_s: r.get::<_, i64>(3)? as u64,
        lock_level: LockLevel::parse(&lock)
            .ok_or_else(|| StorageError::Corrupt(format!("lock level {lock}")))?,
        state: SessionState::parse(&state)
            .ok_or_else(|| StorageError::Corrupt(format!("session state {state}")))?,
        elapsed_s: r.get::<_, i64>(6)? as u64,
        exit_requested_at_s: r.get::<_, Option<i64>>(7)?.map(|v| v as u64),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(blocklist_id: i64, lock: LockLevel) -> Session {
        Session {
            id: None,
            blocklist_id,
            started_at: 100,
            duration_s: 3600,
            elapsed_s: 0,
            lock_level: lock,
            state: if lock == LockLevel::Locked {
                SessionState::Locked
            } else {
                SessionState::Active
            },
            exit_requested_at_s: None,
        }
    }

    #[test]
    fn migrations_are_idempotent() {
        let dir = std::env::temp_dir().join(format!("mofaam-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.db");
        let _ = std::fs::remove_file(&path);
        {
            let s = Storage::open(&path).unwrap();
            s.ensure_blocklist("A", BlocklistKind::Session).unwrap();
        }
        let s = Storage::open(&path).unwrap();
        assert_eq!(s.ensure_blocklist("A", BlocklistKind::Session).unwrap(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn blocklist_round_trip_with_all_rule_types() {
        let mut s = Storage::open_in_memory().unwrap();
        let id = s
            .ensure_blocklist("Social", BlocklistKind::Session)
            .unwrap();
        assert_eq!(
            s.ensure_blocklist("Social", BlocklistKind::Session)
                .unwrap(),
            id
        );
        let rules = vec![
            Rule::block(Target::Domain("reddit.com".into())),
            Rule::block(Target::UrlPattern("youtube.com/shorts/*".into())),
            Rule::exception(Target::UrlPattern("youtube.com/watch?v=x".into())),
            Rule::block(Target::Category("gambling".into())),
            Rule::block(Target::App(AppIdentity {
                exe_path: Some("/usr/bin/steam".into()),
                sha256: Some("ab".into()),
                ..Default::default()
            })),
        ];
        for r in &rules {
            s.add_rule(id, r).unwrap();
        }
        let loaded = s.load_blocklist(id).unwrap();
        assert_eq!(loaded.name, "Social");
        assert_eq!(loaded.kind, BlocklistKind::Session);
        let targets: Vec<_> = loaded
            .rules
            .iter()
            .map(|r| (&r.target, r.exception))
            .collect();
        let expected: Vec<_> = rules.iter().map(|r| (&r.target, r.exception)).collect();
        assert_eq!(targets, expected);
    }

    #[test]
    fn always_on_lists_only() {
        let s = Storage::open_in_memory().unwrap();
        s.ensure_blocklist("Work", BlocklistKind::Session).unwrap();
        s.ensure_blocklist("Adult", BlocklistKind::AlwaysOn)
            .unwrap();
        let lists = s.always_on_blocklists().unwrap();
        assert_eq!(lists.len(), 1);
        assert_eq!(lists[0].name, "Adult");
    }

    #[test]
    fn session_save_and_restore() {
        let s = Storage::open_in_memory().unwrap();
        let bl = s.ensure_blocklist("Work", BlocklistKind::Session).unwrap();
        let mut sess = session(bl, LockLevel::Locked);
        sess.id = Some(s.insert_session(&sess).unwrap());
        sess.elapsed_s = 120;
        sess.exit_requested_at_s = Some(60);
        sess.state = SessionState::EmergencyExitPending;
        assert!(s.save_session(&sess).unwrap());
        assert_eq!(s.running_session().unwrap(), Some(sess.clone()));

        sess.state = SessionState::Completed;
        assert!(s.save_session(&sess).unwrap());
        assert_eq!(s.running_session().unwrap(), None);
    }

    #[test]
    fn recovery_ends_sessions_and_blocks_later_saves() {
        let s = Storage::open_in_memory().unwrap();
        let bl = s.ensure_blocklist("Work", BlocklistKind::Session).unwrap();
        let mut sess = session(bl, LockLevel::Locked);
        sess.id = Some(s.insert_session(&sess).unwrap());
        assert_eq!(s.end_running_sessions(SessionState::Recovered).unwrap(), 1);
        assert_eq!(s.running_session().unwrap(), None);
        // The daemon's next save must not bring the session back.
        sess.elapsed_s = 10;
        assert!(!s.save_session(&sess).unwrap());
        assert_eq!(s.running_session().unwrap(), None);
    }

    #[test]
    fn list_remove_rules_and_stats_queries() {
        let mut s = Storage::open_in_memory().unwrap();
        let b = s.ensure_blocklist("b", BlocklistKind::Session).unwrap();
        let a = s.ensure_blocklist("A", BlocklistKind::AlwaysOn).unwrap();
        let r = s
            .add_rule(b, &Rule::block(Target::Domain("x.com".into())))
            .unwrap();
        let names: Vec<String> = s
            .all_blocklists()
            .unwrap()
            .into_iter()
            .map(|l| l.name)
            .collect();
        assert_eq!(names, vec!["A", "b"]);
        assert_eq!(s.rule_blocklist(r).unwrap(), b);
        s.remove_rule(r).unwrap();
        assert!(s.load_blocklist(b).unwrap().rules.is_empty());
        assert!(s.rule_blocklist(r).is_err());
        let _ = a;
        s.record_events(100, EventKind::BlockedSite, Some("b"), 3)
            .unwrap();
        s.record_events(10, EventKind::BlockedSite, Some("b"), 1)
            .unwrap();
        assert_eq!(
            s.events_since(EventKind::BlockedSite, 50).unwrap(),
            vec![(100, Some("b".to_string()), 3)]
        );
        assert_eq!(s.count_events(EventKind::BlockedSite).unwrap(), 4);
    }

    #[test]
    fn events_are_counted() {
        let s = Storage::open_in_memory().unwrap();
        s.record_event(1, EventKind::EmergencyExit, None).unwrap();
        s.record_event(2, EventKind::EmergencyExit, None).unwrap();
        assert_eq!(s.count_events(EventKind::EmergencyExit).unwrap(), 2);
        assert_eq!(s.count_events(EventKind::Recovery).unwrap(), 0);
    }
}
