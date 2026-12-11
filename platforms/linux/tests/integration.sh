#!/usr/bin/env bash
# Enforcement integration tests (milestones 2 and 3): DNS filter, nftables,
# categories, SafeSearch, DoH blocking and the blocked-site IP set.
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
LISTS="$WORK/lists"
mkdir -p "$LISTS"
printf '0.0.0.0 adult-test.invalid-mofaam.example\n' >"$LISTS/adult.txt"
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
  "$BIN/mofaamd" --socket "$SOCK" --db "$DB" --lists-dir "$LISTS" >>"$LOG" 2>&1 &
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
tcp_open() { timeout 4 bash -c "</dev/tcp/$1/$2" 2>/dev/null; }
set_has() { nft list set inet mofaam "$1" 2>/dev/null | grep -q "$2"; }
# The first address in a blocked-site set, or nothing.
learned_ip() { nft list set inet mofaam blocked4 2>/dev/null | grep -Eo '([0-9]+\.){3}[0-9]+' | head -1 || true; }

echo "1. Baseline, no session"
nft delete table inet mofaam 2>/dev/null || true
start_daemon
sleep 1.5
! table_present && pass "no table without a session" || fail "table present without a session"
is_real_ip "$(dq @$PUBLIC example.com)" && pass "DNS works" || fail "no DNS before the test; check the runner network"
DOT_BEFORE=no; dot_open && DOT_BEFORE=yes
echo "      (port 853 reachable before the session: $DOT_BEFORE)"
DOH_BEFORE=no; tcp_open "$PUBLIC" 443 && DOH_BEFORE=yes
echo "      (DoH $PUBLIC:443 reachable before the session: $DOH_BEFORE)"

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

echo "6. DoH blocking, blocked-site IP set and SafeSearch (M3)"
ctl start --blocklist Protect --minutes 15 --block wikipedia.org --category adult >/dev/null
wait_table yes || fail "table not added"
set_has doh4 "1.1.1.1" && pass "DoH address set loaded" || fail "doh4 set"
if [[ $DOH_BEFORE == yes ]]; then
  ! tcp_open "$PUBLIC" 443 && pass "HTTPS to a DoH server rejected" || fail "DoH $PUBLIC:443 still open"
fi
[[ "$(dq @$PUBLIC dns.google)" == "0.0.0.0" ]] && pass "DoH server name blocked" || fail "dns.google: $(dq @$PUBLIC dns.google)"
[[ "$(dq @$PUBLIC adult-test.invalid-mofaam.example)" == "0.0.0.0" ]] && pass "adult category blocked" || fail "category"
[[ "$(dig +short +time=3 +tries=2 @$PUBLIC www.google.com | head -1)" == "forcesafesearch.google.com." ]] \
  && pass "Google SafeSearch CNAME" || fail "safesearch: $(dig +short @$PUBLIC www.google.com)"
[[ "$(dig +short +time=3 +tries=2 @$PUBLIC www.youtube.com | head -1)" == "restrict.youtube.com." ]] \
  && pass "YouTube restricted mode CNAME" || fail "youtube"
# The rule domain is looked up as soon as the sets exist.
IP=""
for _ in $(seq 50); do IP="$(learned_ip)"; [[ -n "$IP" ]] && break; sleep 0.2; done
[[ -n "$IP" ]] && pass "blocked site's address learned ($IP)" || fail "blocked4 set stayed empty"
! tcp_open "$IP" 443 && pass "a browser that remembered $IP can't connect" || fail "$IP:443 still reachable"
ctl stop >/dev/null
wait_table no && pass "everything removed after the session" || fail "table still there"
if [[ $DOH_BEFORE == yes ]]; then tcp_open "$PUBLIC" 443 && pass "DoH reachable again" || fail "DoH still blocked"; fi
tcp_open "$IP" 443 && pass "$IP reachable again" || fail "$IP still blocked"

echo
echo "All $PASS checks passed."
