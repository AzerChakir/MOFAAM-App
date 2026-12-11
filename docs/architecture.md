# MOFAAM Architecture

> Status: draft for review, 2026-12-11. Lines marked **[REVIEW]** need your decision.

## 1. Overview

MOFAAM has one shared brain (the Rust core) and one thin enforcement adapter per platform. The UI never enforces anything. It only asks the enforcer.

```
┌──────────────────────────────────────────────┐
│ Flutter presentation layer                   │  Dashboard · Rules · Sessions · Statistics
└──────────────────────┬───────────────────────┘
                       │ requests only (IPC)
┌──────────────────────▼───────────────────────┐
│ Rust shared core                             │  Policy engine · Rule evaluator · Scheduler · Session manager
└──────────────────────┬───────────────────────┘
                       │ trait calls
┌──────────────────────▼───────────────────────┐
│ Native platform adapters                     │  Linux (v1) · Windows · Android · macOS · iOS
└──────────────────────┬───────────────────────┘
                       │
┌──────────────────────▼───────────────────────┐
│ Operating-system enforcement                 │  Networking · Application monitoring · Native restrictions
└──────────────────────┬───────────────────────┘
                       ▼
                SQLite local database
```

**Key principle: privilege separation.** The process that enforces rules runs with the highest privilege the OS allows, and it is the only one that can change or end a locked session. The UI runs without privileges.

## 2. Components

| Component | Language | Runs as | Responsibility |
| --- | --- | --- | --- |
| Flutter app (`app/`) | Dart | Normal user | Edit rules, start sessions, show status and stats |
| Rust core (`rust/`) | Rust | Linked into the daemon (and into the app through FFI for read-only previews) | All decisions: is X blocked now, can this session end, what's the next schedule |
| Linux daemon `mofaamd` (`platforms/linux/`) | Rust | root, systemd service | Hosts the core, owns the database, runs the enforcers, self-heals |
| Enforcers (inside `mofaamd`) | Rust | root | DNS filter, nftables manager, process watcher, browser policy writer |
| Browser extension (`browser-extension/`) | TypeScript | Browser | URL-pattern blocking, block page, reports blocked attempts to the daemon |

## 3. Rust core modules

```
rust/src/
├── api/          # Public API used by adapters and the Flutter bridge
├── domain/
│   ├── rule.rs       # Rule: target (domain, URL pattern, app, category) + action
│   ├── session.rs    # Session: blocklist ref, start, end, lock level, state
│   └── policy.rs     # Policy: the merged set of active rules at a given moment
├── engine/
│   ├── evaluator.rs  # (policy, request) -> Allow | Block(reason)
│   └── matcher.rs    # Domain/wildcard, URL glob, app identity matching
├── scheduler/    # Recurring schedules -> session starts/ends
├── storage/      # SQLite access (repository pattern), migrations
└── lib.rs
```

Rules for the core:
- **No OS calls.** The core is pure logic plus storage, so it is fully unit-testable and shared by every platform.
- Platforms implement a `PlatformEnforcer` trait, roughly `apply(policy)`, `verify() -> Drift`, `on_event(callback)`. The core tells the adapter what should be true. The adapter makes it true and reports drift back.
- Time comes through a `Clock` trait, so tests and the clock-tamper protection can swap it.

## 4. Data model (SQLite)

| Table | Key fields |
| --- | --- |
| `blocklist` | id, name, kind (`session` / `always_on`) |
| `rule` | id, blocklist_id, target_type (`domain`, `url_pattern`, `app`, `category`), value, exception (bool) |
| `app_identity` | rule_id, exe_path, sha256, flatpak_id / snap_name |
| `schedule` | id, blocklist_id, days_mask, start_time, end_time, lock_level |
| `session` | id, blocklist_id, started_at, ends_at, duration_s, lock_level, state, elapsed_monotonic_s, exit_requested_at_s |
| `event` | id, ts, kind (`blocked_site`, `blocked_app`, `tamper_detected`, `emergency_exit`, `recovery`), target_hash, count |
| `settings` | key, value |

- On Linux the database is at `/var/lib/mofaam/mofaam.db`, owned by root, mode 0600.
- `event` never stores full URLs. It stores only a hash or domain plus counts (see requirements, privacy).

## 5. Session state machine

```
            start (UI or schedule)
  Idle ─────────────────────────────▶ Active
   ▲                                    │
   │  end time reached                  │  lock_level >= Locked
   │◀───────────────────────────────────┤
   │                                    ▼
   │         end time reached        Locked ──▶ EmergencyExitPending ──(delay + challenge done)──▶ Idle
   └────────────────────────────────────┘
```

- `Active` (lock level Off or Friction): the user can stop it. Friction asks them to type random text first.
- `Locked`: only the end time or the emergency exit can end it. It survives reboot.
- Elapsed time is counted on a monotonic clock and saved every 5 seconds, so changing the wall clock doesn't skip time. `ends_at` is for display only. The monotonic clock pauses during suspend, which can only make a session last longer.
- The emergency-exit delay is counted on the same clock (`exit_requested_at_s`), so it also survives reboot and clock changes.
- Session states in the database: `active`, `locked`, `emergency_exit_pending` (running), and `completed`, `stopped`, `emergency_exited`, `recovered` (ended). Only one session runs at a time.

## 6. Linux runtime (v1)

```
 user space                         │ root
 ┌─────────────┐  Unix socket JSON  │ ┌──────────────────────────────────┐
 │ Flutter UI  │ ───────────────────┼▶│ mofaamd                          │
 └─────────────┘  /run/mofaam.sock  │ │  ├─ Rust core                    │
 ┌─────────────┐  native messaging  │ │  ├─ DNS filter (127.0.0.1:5353)  │
 │ Extension   │ ───────────────────┼▶│  ├─ nftables manager             │
 └─────────────┘                    │ │  ├─ process watcher (proc conn.) │
                                    │ │  ├─ browser policy writer        │
                                    │ │  └─ self-heal loop (every 5 s)   │
                                    │ └──────────────────────────────────┘
```

### 6.1 IPC
- Unix socket `/run/mofaam.sock`, newline-delimited JSON, `{ "id", "method", "params" }`.
- The daemon identifies the caller with `SO_PEERCRED` (uid, pid).
- Methods: `status`, `list_blocklists`, `upsert_rule`, `start_session`, `stop_session`, `request_emergency_exit`, `stats`. Milestone 1 implements `status`, `start_session`, `stop_session` and `request_emergency_exit`. Protocol types live in `rust/src/api/`.
- Responses are `{ "id", "result" }` or `{ "id", "error": { "code", "message" } }`. `start_session` creates the named blocklist if it doesn't exist.
- Challenges: `stop_session` (Friction) and `request_emergency_exit` return `{ "outcome": "challenge", "text" }`; the client calls again with `params.response`. The emergency exit first returns `{ "outcome": "waiting", "remaining_s" }` until the delay is over.
- CLI client: `mofaamctl` (`platforms/linux/mofaamctl/`).
- Root recovery (N4): `sudo mofaamd --recover` ends every running session, including locked ones, and logs a `recovery` event. A running daemon notices within 5 seconds.
- `stop_session` and rule edits are refused while a session is `Locked`. Adding rules is always allowed, because it only makes things stricter.
- **[REVIEW]** The extension talks to the daemon through a small native-messaging host binary, or only reads the policy. Suggested: native messaging, so blocked attempts get counted.

### 6.2 Enforcers
| Enforcer | Mechanism | Notes |
| --- | --- | --- |
| DNS filter | Local resolver. Blocked domain → 0.0.0.0 / NXDOMAIN; SafeSearch CNAMEs; canary `use-application-dns.net` → NXDOMAIN; forwards others to upstream | Category lists are loaded from files and refreshed weekly |
| nftables manager | One `inet mofaam` table. Redirect port 53 → filter; drop port 853; drop DoH IP set; drop IP set of blocked domains (filled from DNS answers, with timeout) | IPv4 and IPv6 |
| Process watcher | Netlink proc connector exec events → match `app_identity` → SIGKILL + notify UI | v2: fanotify `FAN_OPEN_EXEC_PERM` to deny before start |
| Browser policy writer | Writes managed policy JSON for Chrome, Chromium, Brave and Firefox: force-install the extension, disable DoH, disable incognito during sessions | Restores the files if they are changed |

### 6.3 Boot and self-healing
1. The systemd unit `mofaamd.service` is ordered `Before=network-pre.target`, with `Restart=always`.
2. On start: open the database → restore the session state → apply the policy → start the enforcers.
3. Every 5 seconds: each enforcer's `verify()` checks rules, files and DNS, re-applies anything that drifted, and logs a `tamper_detected` event.

## 7. Packaging (Linux)
- A `.deb` installs the daemon binary, systemd unit, Flutter app bundle, native-messaging host manifest and default blocklists.
- `prerm` refuses removal while a session is `Locked`.
- Flatpak and Snap aren't possible for the daemon, because they can't install a root system service.

## 8. Later platforms (for orientation only)

| Platform | Enforcement mechanism (planned) |
| --- | --- |
| Windows | Windows service (SYSTEM), Windows Filtering Platform or DNS filter, process watcher (WMI/ETW), browser policies through the registry |
| Android | `VpnService` local DNS filter, Accessibility or UsageStats for app detection, Device Admin to resist uninstall |
| macOS / iOS | Network Extension plus the Screen Time / Family Controls APIs |
| Supervision module | Remote policy push and an admin password held by the parent; it reuses the same core |
