#!/usr/bin/env bash
# Starts a development daemon you can play with. Safe: no firewall (--no-nft),
# its own socket, database and DNS port in /tmp/mofaam-dev, and a 20-second
# emergency-exit delay instead of 30 minutes. Stop it with Ctrl+C.
#
#   scripts/dev-daemon.sh          keep the data from last time
#   scripts/dev-daemon.sh --fresh  start with an empty database and demo lists
#
# Then, in another terminal: scripts/run-app.sh
# Or ask its DNS filter directly: dig @127.0.0.1 -p 15390 reddit.com +short
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEV=/tmp/mofaam-dev
SOCK="$DEV/mofaam.sock"
FRESH=0
[[ "${1:-}" == "--fresh" ]] && FRESH=1

cd "$ROOT"
cargo build -q -p mofaamd -p mofaamctl
BIN="${CARGO_TARGET_DIR:-$ROOT/target}/debug"

[[ $FRESH == 1 ]] && rm -rf "$DEV"
mkdir -p "$DEV/lists"
# Tiny category lists so the category rules have something to block.
[[ -f "$DEV/lists/adult.txt" ]] || printf '0.0.0.0 adult-test.example\n' >"$DEV/lists/adult.txt"
[[ -f "$DEV/lists/gambling.txt" ]] || printf '0.0.0.0 gambling-test.example\n' >"$DEV/lists/gambling.txt"
[[ -f "$DEV/lists/social.txt" ]] || printf '0.0.0.0 social-test.example\n' >"$DEV/lists/social.txt"

if [[ $FRESH == 1 ]]; then
  # Add demo lists once the daemon answers.
  (
    for _ in $(seq 100); do [[ -S "$SOCK" ]] && break; sleep 0.1; done
    ctl() { "$BIN/mofaamctl" --socket "$SOCK" "$@" >/dev/null; }
    ctl add --blocklist "Deep Work" --domain reddit.com
    ctl add --blocklist "Deep Work" --domain youtube.com
    ctl add --blocklist "Deep Work" --category social
    ctl add --blocklist "Adult filter" --category adult --always-on
    echo "mofaamd: demo lists added (Deep Work, Adult filter)" >&2
  ) &
fi

echo "Dev daemon: socket $SOCK, DNS filter 127.0.0.1:15390. Ctrl+C to stop." >&2
MOFAAM_DEV_EMERGENCY_DELAY_S=20 exec "$BIN/mofaamd" --no-nft \
  --socket "$SOCK" --db "$DEV/mofaam.db" --lists-dir "$DEV/lists" --dns-port 15390
