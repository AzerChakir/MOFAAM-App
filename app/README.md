# MOFAAM app (Flutter, Linux)

The window you use to start focus sessions, edit blocklists and see your statistics.
It never blocks anything itself: it sends requests to the `mofaamd` daemon over
`/run/mofaam.sock`.

Quickest way: see `docs/LOCAL-TESTING.md` (F5 in VS Code, or `scripts/dev-daemon.sh --fresh` then `scripts/run-app.sh`).

## Run it against a dev daemon by hand (changes nothing on your system)

```sh
# 1. In the repo root: a daemon with no firewall, its own socket and database
#    (needs the list_blocklists, rule and stats requests from PR #17)
cargo build -p mofaamd
./target/debug/mofaamd --no-nft --socket /tmp/mofaam.sock --db /tmp/mofaam.db

# 2. In app/
MOFAAM_SOCKET=/tmp/mofaam.sock flutter run -d linux
```

Check `mofaamd --help` if a flag differs. Without `MOFAAM_SOCKET` the app talks to
the real `/run/mofaam.sock`.

## Checks (same as CI)

```sh
dart format --output=none --set-exit-if-changed .
flutter analyze
flutter test
```
