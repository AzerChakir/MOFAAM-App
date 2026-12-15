# MOFAAM Architecture

> Status: draft for review, 2026-12-11. Lines marked **Approved** need your decision.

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
 ┌─────────────┐  native messaging  │ │  ├─ DNS filter (127.0.0.1:5390)  │
 │ Extension   │ ───────────────────┼▶│  ├─ nftables manager             │
 └─────────────┘                    │ │  ├─ process watcher (proc conn.) │
                                    │ │  ├─ browser policy writer        │
                                    │ │  └─ self-heal loop (every 5 s)   │
                                    │ └──────────────────────────────────┘
```

### 6.1 IPC
- Unix socket `/run/mofaam.sock`, newline-delimited JSON, `{ "id", "method", "params" }`.
- The daemon identifies the caller with `SO_PEERCRED` (uid, pid).
- Methods: `status`, `start_session`, `stop_session`, `request_emergency_exit`, `list_blocklists`, `add_rule`, `remove_rule`, `stats`. Protocol types live in `rust/src/api/`.
- `list_blocklists` returns every list with its rules (rule ids), the running session's lock level on the list it uses (`session_lock`) and the known categories. `add_rule {blocklist, kind?, target, exception?}` creates the list if needed; `remove_rule {rule_id}`. Weakening a list (removing a block rule, adding an exception) is refused while its session is at Friction or Locked (`domain::edit`, R13). `stats {days}` returns per local day: focus seconds (sessions started that day) and blocked attempts, total and per blocklist (R22). The DNS filter counts a blocked host at most once a minute and saves only the blocklist name and a count (N1).
- Responses are `{ "id", "result" }` or `{ "id", "error": { "code", "message" } }`. `start_session` creates the named blocklist if it doesn't exist. Its optional `block_domains` list adds domain rules first (always allowed: it only adds blocks). CLI: `mofaamctl start ... --block DOMAIN`.
- Challenges: `stop_session` (Friction) and `request_emergency_exit` return `{ "outcome": "challenge", "text" }`; the client calls again with `params.response`. The emergency exit first returns `{ "outcome": "waiting", "remaining_s" }` until the delay is over.
- CLI client: `mofaamctl` (`platforms/linux/mofaamctl/`).
- Root recovery (N4): `sudo mofaamd --recover` ends every running session, including locked ones, and logs a `recovery` event. A running daemon notices within 5 seconds.
- `stop_session` and rule edits are refused while a session is `Locked`. Adding rules is always allowed, because it only makes things stricter.
- **[REVIEW]** The extension talks to the daemon through a small native-messaging host binary, or only reads the policy. Suggested: native messaging, so blocked attempts get counted.

### 6.2 Enforcers
| Enforcer | Mechanism | Notes |
| --- | --- | --- |
| DNS filter | Local resolver on `127.0.0.1:5390` and `[::1]:5390` (UDP and TCP; not 5353, which is mDNS). Blocked domain and subdomains → `0.0.0.0` (A) / `::` (AAAA) / NXDOMAIN (other types), TTL 10 s; while any blocklist applies, DoH server names (`engine::doh`) are blocked too; while the adult category is on, search engines get a CNAME to their SafeSearch server plus its addresses (TTL 60 s; HTTPS records empty, `engine::safesearch`); canary `use-application-dns.net` → NXDOMAIN at all times; forwards others unchanged to upstream. Verdict: `engine::dns_verdict` in the core | Upstream = `/run/systemd/resolve/resolv.conf`, else `/etc/resolv.conf`, loopback entries skipped (they would loop), re-read every 10 s; `--upstream` overrides. Forwarded packets carry mark `0x4d4f` so the redirect skips them. Category lists: `/var/lib/mofaam/categories/<category>.txt` (hosts format), written by `mofaam-update-lists` (weekly systemd timer), reloaded within 10 s of a change (`--lists-dir` overrides). About 11 MB RAM with all three lists. While the table exists, blocked names are looked up upstream (at most once a minute each) to fill the IP set; rule domains (and `www.`) are looked up as soon as the table is applied |
| nftables manager | One `inet mofaam` table with `flags owner`. Marked packets pass; redirect output UDP/TCP port 53 → filter; drop port 853; reject TCP/UDP 443 to the `doh4`/`doh6` sets (fixed DoH resolver IPs); reject everything to `blocked4`/`blocked6` (learned addresses of blocked sites, 5 min timeout, `engine::iplearn`). Addresses seen in allowed answers are never added and are removed if present (shared CDNs). Set entries are added through the owner `nft -i` child | IPv4 and IPv6. On while any blocklist applies (a session or an always-on list). Owned by a long-lived `nft -i` child of `mofaamd`: see 6.3 |
| Process watcher | Netlink proc connector exec events → match `app_identity` → SIGKILL + notify UI | v2: fanotify `FAN_OPEN_EXEC_PERM` to deny before start |
| Browser policy writer | Writes managed policy JSON for Chrome, Chromium, Brave and Firefox: force-install the extension, disable DoH, disable incognito during sessions | Restores the files if they are changed |

### 6.3 Boot and self-healing
1. The systemd unit `mofaamd.service` is ordered `Before=network-pre.target`, with `Restart=always`.
2. On start: open the database → restore the session state → apply the policy → start the enforcers.
3. Every 5 seconds: each enforcer's `verify()` checks rules, files and DNS, re-applies anything that drifted, and logs a `tamper_detected` event.
4. Crash safety (N3): the DNS filter starts before any redirect, and the redirect is only applied after the filter answers a self-check (the canary). While the redirect is on, the daemon checks the filter every 5 s and removes the redirect if it stops answering. The `inet mofaam` table has the nftables `owner` flag: the kernel deletes it when its owner's netlink socket closes. The owner is an `nft -i` child reading from a pipe held by `mofaamd`, so if the daemon dies (even `kill -9`) the pipe closes, `nft` exits and DNS goes back to normal. Owned tables also can't be deleted by other processes, and `nft flush ruleset` skips them. Needs kernel 5.12+ and nft 1.0+ (Ubuntu 22.04+, Debian 12+). At startup a leftover plain `mofaam` table is deleted.
5. Development: `mofaamd --no-nft --dns-port N --upstream ADDR` runs the filter alone, as a normal user (`dev-run.sh`). `integration.sh` tests the real redirect as root, in CI or a container only.

### 6.4 Flutter app (`app/`)
- Runs as the normal user and only sends requests to the daemon socket (one connection per request). `MOFAAM_SOCKET` overrides the path for development.
- Screens: Focus (start a session, countdown, end it through the challenge; a Locked session only offers the emergency exit), Blocklists (lists, rules, add and remove), Statistics (focus time and blocked attempts per day, 7 or 30 days, with a table view).
- The daemon decides every refusal (R13). The app only greys out what the daemon would refuse and shows the daemon's message.
- Challenge input accepts typing only: pasting and multi-character inserts are rejected, and the challenge text can't be selected or copied.
- Layers: `lib/daemon/` (socket client and models), `lib/state/` (one `ChangeNotifier`, status polled each second), `lib/screens/`, `lib/widgets/`, `lib/theme/`. Widget tests use an in-memory fake daemon (`test/fake_client.dart`).

## 7. Packaging (Linux)
- `platforms/linux/build-deb.sh` builds `dist/mofaam_<version>_<arch>.deb` (amd64 or arm64). The release workflow runs it on each release and attaches the file.
- Contents: `/usr/bin/mofaamd`, `mofaamctl`, `mofaam-update-lists`; the Flutter bundle in `/usr/lib/mofaam/app/` with `/usr/bin/mofaam` pointing to it; a desktop entry and icon; `mofaamd.service` (`Restart=always`, `StateDirectory=mofaam`) and the list-update service and weekly timer in `/lib/systemd/system/`. Package files: `platforms/linux/debian/`.
- `postinst` enables and starts `mofaamd.service` and the timer, and starts the first list download in the background. An upgrade restarts the daemon; a running session is kept.
- `prerm` refuses removal while `mofaamd --check-locked` reports a Locked session with time left (R17), and names the way out. `postrm purge` deletes `/var/lib/mofaam` (N4). The nftables table needs no cleanup: it dies with the daemon.
- Later: the native-messaging host manifest (M4) and default blocklists.
- `platforms/linux/tests/deb-test.sh` installs, checks and removes the package inside a throwaway container.
- Flatpak and Snap aren't possible for the daemon, because they can't install a root system service.

## 8. Later platforms (for orientation only)

| Platform | Enforcement mechanism (planned) |
| --- | --- |
| Windows | Windows service (SYSTEM), Windows Filtering Platform or DNS filter, process watcher (WMI/ETW), browser policies through the registry |
| Android | `VpnService` local DNS filter, Accessibility or UsageStats for app detection, Device Admin to resist uninstall |
| macOS / iOS | Network Extension plus the Screen Time / Family Controls APIs |
| Supervision module | Remote policy push and an admin password held by the parent; it reuses the same core |
