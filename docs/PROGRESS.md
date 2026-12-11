# MOFAAM progress

> Snapshot, not a log. Keep under about 60 lines. Updated at the end of each milestone (`build-feature` skill).

## Current
- **Milestone:** M3 done on branch `feat/linux-blocklists-safesearch` (PR open). Next: **M4, browser policies and extension**.
- **Platform focus:** Linux v1 only.

## Done
- M1: Rust core (rules, sessions, lock levels, evaluator, SQLite) + `mofaamd` + `mofaamctl`, Unix socket IPC, root recovery.
- M2: DNS filter on port 5390 + owned `inet mofaam` nftables table (redirect 53, drop 853), crash-safe.
- M3: category lists (adult, gambling, social), SafeSearch CNAMEs, DoH blocking (names + IP sets), blocked-site IP set learned from DNS.

## How to test
- `platforms/linux/tests/dev-run.sh`: normal user, changes nothing on the system (50 checks).
- `platforms/linux/tests/integration.sh`: root, CI or a disposable VM only (nft, DoH, IP set, SafeSearch).
- `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test`.

## Where things are
- Core decisions: `rust/src/engine/` (`dns.rs` verdict, `categories.rs`, `safesearch.rs`, `doh.rs`, `iplearn.rs`).
- Daemon: `platforms/linux/mofaamd/src/` (`dns/` filter, `nft.rs`, `enforce.rs`, `lists.rs`).
- List updater: `platforms/linux/mofaam-update-lists` + `platforms/linux/systemd/mofaam-update-lists.{service,timer}` (installed by the .deb in M7).

## Decisions made in code (also in docs)
- Lists are downloaded by a curl script, not the daemon; the daemon only reads `/var/lib/mofaam/categories/*.txt` and reloads within 10 s.
- IP set: 5 min timeout; addresses seen for allowed names are never blocked (CDN safety); only public unicast addresses.
- Rejects (not drops) DoH and blocked-site traffic so browsers fail fast.

## Open questions for the user
- R4: confirm v1 categories (adult, gambling, social).
- R6: block search engines that have no enforceable SafeSearch (Yandex, Brave Search, Startpage) with the adult category?
- Still open from before: R8 max length, R12 delay/length, R18, R19, R23, Fedora support.

## Known issues / gaps
- L1 until M4: a custom DoH URL on an unknown server; browser policies will turn DoH off.
- No IPC to create always-on lists yet (R10): categories only apply inside sessions.
- `/etc/hosts` and list files aren't self-healed yet (M6).
- Release workflow needs the repo setting "Allow GitHub Actions to create and approve pull requests".
