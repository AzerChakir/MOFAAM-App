-- Migration 1: initial schema (docs/architecture.md §4).
CREATE TABLE blocklist (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL CHECK (kind IN ('session', 'always_on'))
);

CREATE TABLE rule (
    id           INTEGER PRIMARY KEY,
    blocklist_id INTEGER NOT NULL REFERENCES blocklist(id) ON DELETE CASCADE,
    target_type  TEXT NOT NULL CHECK (target_type IN ('domain', 'url_pattern', 'app', 'category')),
    value        TEXT NOT NULL,
    exception    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE app_identity (
    rule_id    INTEGER PRIMARY KEY REFERENCES rule(id) ON DELETE CASCADE,
    exe_path   TEXT,
    sha256     TEXT,
    flatpak_id TEXT,
    snap_name  TEXT
);

CREATE TABLE schedule (
    id           INTEGER PRIMARY KEY,
    blocklist_id INTEGER NOT NULL REFERENCES blocklist(id) ON DELETE CASCADE,
    days_mask    INTEGER NOT NULL,
    start_time   TEXT NOT NULL,
    end_time     TEXT NOT NULL,
    lock_level   TEXT NOT NULL
);

CREATE TABLE session (
    id                  INTEGER PRIMARY KEY,
    blocklist_id        INTEGER NOT NULL REFERENCES blocklist(id),
    started_at          INTEGER NOT NULL,
    ends_at             INTEGER NOT NULL,
    duration_s          INTEGER NOT NULL,
    lock_level          TEXT NOT NULL,
    state               TEXT NOT NULL,
    elapsed_monotonic_s INTEGER NOT NULL DEFAULT 0,
    exit_requested_at_s INTEGER
);

CREATE TABLE event (
    id          INTEGER PRIMARY KEY,
    ts          INTEGER NOT NULL,
    kind        TEXT NOT NULL,
    target_hash TEXT,
    count       INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
