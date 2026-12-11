#!/usr/bin/env bash
# Enforcement integration tests (milestone 2): DNS filter + nftables.
#
# Needs root and CHANGES THE MACHINE'S FIREWALL while it runs. Run it only
# on a disposable machine: the CI runner, a VM or a throwaway container
# with NET_ADMIN. It refuses to start elsewhere unless
# MOFAAM_ALLOW_INTEGRATION=1 is set. Everything it adds is removed on exit,
# and the nftables table dies with the daemon anyway (owner flag).
#
# Uses real DNS: the runner needs internet access.
set -euo pipefail

if [[ $EUID -ne 0 ]]; then
  echo "integration.sh: needs root (it adds nftables rules)." >&2
  exit 2
fi
if [[ "${CI:-}" != "true" && "${MOFAAM_ALLOW_INTEGRATION:-}" != "1" ]]; then
  echo "integration.sh: refusing to run outside CI. On a disposable VM, set MOFAAM_ALLOW_INTEGRATION=1." >&2
  exit 2
fi
for tool in nft dig cargo; do
  command -v "$tool" >/dev/null || { echo "integration.sh: $tool is missing" >&2; exit 2; }
done

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
cargo build -q -p mofaamd -p mofaamctl
BIN="${CARGO_TARGET_DIR:-$ROOT/target}/debug"

WORK="$(mktemp -d)"
SOCK="$WORK/mofaam.sock"
DB="$WORK/mofaam.db"
LOG="$WORK/daemon.log"
DAEMON_PID=""
# A public resolver queried directly: proves that DNS sent anywhere on
# port 53 goes through the filter, not only the system resolver.
PUBLIC=1.1.1.1

cleanup() {
  [[ -n "$DAEMON_PID" ]] && kill -9 "$DAEMON_PID" 2>/dev/null || true
  sleep 0.5
  nft delete table inet mofaam 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

PASS=0
pass() { PASS=$((PASS + 1)); echo "  ok  $1"; }
fail() {
  echo "  FAIL $1"
  echo "--- ruleset ---"; nft list ruleset || true
  echo "--- daemon log ---"; cat "$LOG"
  exit 1
}

start_daemon() {
  # A daemon killed with -9 leaves its socket file behind. Remove it so the
  # wait below sees the new daemon's socket, not the stale one.
  rm -f "$SOCK"
  "$BIN/mofaamd" --socket "$SOCK" --db "$DB" >>"$LOG" 2>&1 &
  DAEMON_PID=$!
  for _ in $(seq 50); do [[ -S "$SOCK" ]] && return; sleep 0.1; done
  fail "daemon did not start"
}
ctl() { "$BIN/mofaamctl" --socket "$SOCK" "$@"; }
table_present() { nft list table inet mofaam >/dev/null 2>&1; }
# wait_table yes|no: waits up to 8 s (the daemon checks every second and
# retries a failed apply after 5 s).
wait_table() {
  for _ in $(seq 80); do
    if [[ $1 == yes ]] && table_present; then return 0; fi
    if [[ $1 == no ]] && ! table_present; then return 0; fi
    sleep 0.1
  done
  return 1
}
dq() { dig +short +time=3 +tries=2 "$@" | tail -1; }
dstatus() { dig +time=3 +tries=2 "$@" | grep -o 'status: [A-Z]*'; }
is_real_ip() { [[ "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ && "$1" != "0.0.0.0" ]]; }
dot_open() { timeout 4 bash -c "</dev/tcp/$PUBLIC/853" 2>/dev/null; }

echo "1. Baseline, no session"
nft delete table inet mofaam 2>/dev/null || true
start_daemon
sleep 1.5
! table_present && pass "no table without a session" || fail "table present without a session"
is_real_ip "$(dq @$PUBLIC example.com)" && pass "DNS works" || fail "no DNS before the test; check the runner network"
DOT_BEFORE=no; dot_open && DOT_BEFORE=yes
echo "      (port 853 reachable before the session: $DOT_BEFORE)"

echo "2. Session blocks example.org and its subdomains"
ctl start --blocklist Web --minutes 15 --block example.org >/dev/null
wait_table yes && pass "inet mofaam table added" || fail "table not added"
[[ "$(dq @$PUBLIC example.org)" == "0.0.0.0" ]] && pass "example.org blocked (udp, any server)" || fail "example.org: $(dq @$PUBLIC example.org)"
[[ "$(dq @$PUBLIC +tcp www.example.org)" == "0.0.0.0" ]] && pass "www.example.org blocked (tcp)" || fail "www over tcp"
[[ "$(dq @$PUBLIC AAAA example.org)" == "::" ]] && pass "AAAA blocked" || fail "aaaa"
command -v resolvectl >/dev/null && resolvectl flush-caches 2>/dev/null || true
[[ "$(dq sub.example.org)" == "0.0.0.0" ]] && pass "blocked through the system resolver" || fail "system resolver: $(dq sub.example.org)"
is_real_ip "$(dq @$PUBLIC example.com)" && pass "example.com still resolves" || fail "example.com: $(dq @$PUBLIC example.com)"
is_real_ip "$(dq @$PUBLIC +tcp example.com)" && pass "forwarding over tcp works" || fail "tcp forward"
[[ "$(dstatus @$PUBLIC use-application-dns.net)" == "status: NXDOMAIN" ]] && pass "DoH canary NXDOMAIN" || fail "canary"
! dot_open && pass "DNS over TLS (853) dropped" || fail "port 853 still open"
! nft delete table inet mofaam 2>/dev/null && table_present && pass "other processes can't delete the table" || fail "table deleted by another process"

echo "3. Session end removes everything"
ctl stop >/dev/null
wait_table no && pass "table removed" || fail "table still there after stop"
is_real_ip "$(dq @$PUBLIC example.org)" && pass "example.org resolves again" || fail "after stop: $(dq @$PUBLIC example.org)"
if [[ $DOT_BEFORE == yes ]]; then dot_open && pass "port 853 open again" || fail "853 still blocked"; fi

echo "4. Crash safety (N3): kill -9 never leaves the network broken"
ctl start --blocklist Web --minutes 15 >/dev/null
wait_table yes || fail "table not added"
kill -9 "$DAEMON_PID"; wait "$DAEMON_PID" 2>/dev/null || true; DAEMON_PID=""
wait_table no && pass "table gone with the daemon" || fail "table survived a crash"
is_real_ip "$(dq @$PUBLIC example.com)" && pass "DNS works after the crash" || fail "DNS broken after crash"

echo "5. Restart restores the session and its blocking"
start_daemon
wait_table yes && pass "table back after restart" || fail "no table after restart"
[[ "$(dq @$PUBLIC example.org)" == "0.0.0.0" ]] && pass "still blocked after restart" || fail "not blocked after restart"
ctl stop >/dev/null
wait_table no || fail "table still there"

echo
echo "All $PASS checks passed."
