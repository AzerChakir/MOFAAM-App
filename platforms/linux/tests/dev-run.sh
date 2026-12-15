#!/usr/bin/env bash
# End-to-end test of mofaamd + mofaamctl (milestones 1 to 3).
#
# Safe on a developer machine: runs as the normal user, uses a temp folder
# for the socket and database, and changes nothing on the system (no DNS,
# firewall, systemd or policy files). The daemon runs with --no-nft, so the
# DNS filter is tested directly on a high port against a fake upstream. Uses a debug build, which allows a
# short emergency-exit delay through MOFAAM_DEV_EMERGENCY_DELAY_S.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"
cargo build -q -p mofaamd -p mofaamctl
BIN="$ROOT/target/debug"

WORK="$(mktemp -d)"
SOCK="$WORK/mofaam.sock"
DB="$WORK/data/mofaam.db"
LOG="$WORK/daemon.log"
LISTS="$WORK/lists"
DAEMON_PID=""
UPSTREAM_PID=""
DNS_PORT=$((20000 + RANDOM % 20000))
UP_PORT=$((DNS_PORT + 1))

cleanup() {
  [[ -n "$DAEMON_PID" ]] && kill "$DAEMON_PID" 2>/dev/null || true
  [[ -n "$UPSTREAM_PID" ]] && kill "$UPSTREAM_PID" 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

PASS=0
pass() { PASS=$((PASS + 1)); echo "  ok  $1"; }
fail() {
  echo "  FAIL $1"
  echo "--- daemon log ---"; cat "$LOG"
  exit 1
}

# Tiny category lists (the real ones come from mofaam-update-lists).
mkdir -p "$LISTS"
printf '# test list\n0.0.0.0 adult-test.example\n' >"$LISTS/adult.txt"
printf 'casino-test.example\n' >"$LISTS/gambling.txt"

start_daemon() {
  MOFAAM_DEV_EMERGENCY_DELAY_S=3 "$BIN/mofaamd" --socket "$SOCK" --db "$DB" \
    --no-nft --dns-port "$DNS_PORT" --upstream "127.0.0.1:$UP_PORT" \
    --lists-dir "$LISTS" >>"$LOG" 2>&1 &
  DAEMON_PID=$!
  for _ in $(seq 50); do [[ -S "$SOCK" ]] && return; sleep 0.1; done
  fail "daemon did not start"
}

stop_daemon() {
  kill "$DAEMON_PID"; wait "$DAEMON_PID" 2>/dev/null || true; DAEMON_PID=""
  # The killed daemon leaves its socket file; start_daemon waits for a new one.
  rm -f "$SOCK"
}

ctl() { "$BIN/mofaamctl" --socket "$SOCK" "$@"; }

# Runs ctl and captures stdout+stderr and the exit code.
run() { set +e; OUT="$(ctl "$@" 2>&1)"; CODE=$?; set -e; }

challenge_from() { grep -Eo '^[A-Za-z0-9]{100,}$' <<<"$1" | head -1; }

echo "Work dir: $WORK"
start_daemon

echo "1. Status with no session"
run status
[[ $CODE -eq 0 && "$OUT" == *"No session running."* ]] && pass "no session" || fail "status: $OUT"

echo "2. Off session stops at once"
run start --blocklist "Deep Work" --minutes 15 --lock off
[[ $CODE -eq 0 && "$OUT" == *"lock: off"* ]] && pass "started" || fail "start off: $OUT"
run start --blocklist Other --minutes 15
[[ $CODE -eq 1 && "$OUT" == *"already running"* ]] && pass "second session refused" || fail "$OUT"
run stop
[[ $CODE -eq 0 && "$OUT" == *"has ended"* ]] && pass "stopped" || fail "stop off: $OUT"

echo "3. Session length limits (R8)"
run start --blocklist X --minutes 5
[[ $CODE -eq 1 && "$OUT" == *"between 15 min and 24 h"* ]] && pass "5 min refused" || fail "$OUT"

echo "4. Friction needs the exact text"
run start --blocklist Social --minutes 30 --lock friction
[[ $CODE -eq 0 ]] || fail "start friction: $OUT"
set +e; OUT="$(ctl stop </dev/null 2>&1)"; set -e
TEXT="$(challenge_from "$OUT")"
[[ ${#TEXT} -eq 100 ]] && pass "100-character challenge shown" || fail "no challenge: $OUT"
run status
[[ "$OUT" == *"lock: friction"* ]] && pass "still running after empty answer" || fail "$OUT"
run stop --response "wrong text"
[[ $CODE -eq 1 && "$OUT" == *"didn't match"* ]] && pass "wrong text refused" || fail "$OUT"
run stop --response "$TEXT"
[[ $CODE -eq 0 && "$OUT" == *"has ended"* ]] && pass "right text stops it" || fail "$OUT"

echo "5. Locked can't be stopped, and survives a restart"
run start --blocklist Focus --minutes 60 --lock locked
[[ $CODE -eq 0 && "$OUT" == *"lock: locked"* ]] || fail "start locked: $OUT"
run stop
[[ $CODE -eq 1 && "$OUT" == *"You chose to protect this time"* ]] && pass "stop refused" || fail "$OUT"
stop_daemon
start_daemon
run status
[[ "$OUT" == *"Session \"Focus\" · lock: locked"* ]] && pass "restored after restart" || fail "$OUT"
run stop
[[ $CODE -eq 1 ]] && pass "still refused after restart" || fail "$OUT"

echo "6. Emergency exit: delay, then 300 characters (dev delay 3 s)"
run emergency-exit
[[ $CODE -eq 0 && "$OUT" == *"come back in"* ]] && pass "delay started" || fail "$OUT"
run emergency-exit
[[ $CODE -eq 0 && "$OUT" == *"come back in"* ]] && pass "still waiting" || fail "$OUT"
sleep 4
set +e; OUT="$(ctl emergency-exit </dev/null 2>&1)"; set -e
TEXT="$(challenge_from "$OUT")"
[[ ${#TEXT} -eq 300 ]] && pass "300-character challenge shown" || fail "no challenge: $OUT"
run emergency-exit --response "nope"
[[ $CODE -eq 1 ]] && pass "wrong text refused" || fail "$OUT"
run emergency-exit --response "$TEXT"
[[ $CODE -eq 0 && "$OUT" == *"has ended"* ]] && pass "emergency exit ends the session" || fail "$OUT"
grep -q "used the emergency exit" "$LOG" && pass "exit logged" || fail "exit not logged"

echo "7. Root recovery command ends a locked session"
run start --blocklist Focus --minutes 60 --lock locked
[[ $CODE -eq 0 ]] || fail "start locked: $OUT"
"$BIN/mofaamd" --recover --db "$DB" | grep -q "Ended 1 running session" && pass "recover ended 1 session" || fail "recover"
sleep 6
run status
[[ "$OUT" == *"No session running."* ]] && pass "daemon dropped the recovered session" || fail "$OUT"
stop_daemon
start_daemon
run status
[[ "$OUT" == *"No session running."* ]] && pass "stays ended after restart" || fail "$OUT"

echo "8. Bad requests don't crash the daemon"
python3 - "$SOCK" <<'EOF'
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); f = s.makefile("rw")
for line in ['not json', '{"id":1,"method":"nope"}', '{"id":2,"method":"start_session"}']:
    f.write(line + "\n"); f.flush()
    r = json.loads(f.readline())
    assert "error" in r, r
print("ok")
EOF
run status
[[ $CODE -eq 0 ]] && pass "daemon still answers" || fail "$OUT"

echo "9. DNS filter (M2): blocks with subdomains, canary, forwards the rest"
command -v dig >/dev/null || fail "dig is missing (apt install dnsutils)"
# Fake upstream: answers every query with A 192.0.2.1 (a test address).
python3 -c '
import socket, sys
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.bind(("127.0.0.1", int(sys.argv[1])))
while True:
    q, a = s.recvfrom(4096)
    end = 12
    while q[end]: end += q[end] + 1
    end += 5
    r = q[:2] + b"\x81\x80\x00\x01\x00\x01\x00\x00\x00\x00" + q[12:end]
    r += b"\xc0\x0c\x00\x01\x00\x01\x00\x00\x00\x3c\x00\x04\xc0\x00\x02\x01"
    s.sendto(r, a)
' "$UP_PORT" &
UPSTREAM_PID=$!
sleep 0.3
dq() { dig +short +time=3 +tries=1 @127.0.0.1 -p "$DNS_PORT" "$@"; }
dstatus() { dig +time=3 +tries=1 @127.0.0.1 -p "$DNS_PORT" "$@" | grep -o 'status: [A-Z]*'; }

[[ "$(dq example.org)" == "192.0.2.1" ]] && pass "no session: forwarded" || fail "forward: $(dq example.org)"
[[ "$(dstatus use-application-dns.net)" == "status: NXDOMAIN" ]] && pass "canary NXDOMAIN without session" || fail "canary"
run start --blocklist Web --minutes 15 --block "bad domain!"
[[ $CODE -eq 1 && "$OUT" == *"doesn't look like a website"* ]] && pass "invalid domain refused" || fail "$OUT"
run start --blocklist Web --minutes 15 --block Example.ORG
[[ $CODE -eq 0 ]] || fail "start with --block: $OUT"
[[ "$(dq example.org)" == "0.0.0.0" ]] && pass "blocked domain -> 0.0.0.0" || fail "block: $(dq example.org)"
[[ "$(dq www.example.org)" == "0.0.0.0" ]] && pass "subdomain blocked" || fail "subdomain"
[[ "$(dq AAAA example.org)" == "::" ]] && pass "AAAA -> ::" || fail "aaaa: $(dq AAAA example.org)"
[[ "$(dq +tcp example.org)" == "0.0.0.0" ]] && pass "blocked over TCP too" || fail "tcp"
[[ "$(dq example.com)" == "192.0.2.1" ]] && pass "other domain forwarded" || fail "other: $(dq example.com)"
[[ "$(dq notexample.org)" == "192.0.2.1" ]] && pass "lookalike not blocked" || fail "lookalike"
run stop
[[ $CODE -eq 0 ]] || fail "stop: $OUT"
[[ "$(dq example.org)" == "192.0.2.1" ]] && pass "unblocked after the session" || fail "after: $(dq example.org)"

echo "10. Categories, SafeSearch and DoH (M3)"
grep -q "category lists loaded: adult 1, gambling 1" "$LOG" && pass "lists loaded" || fail "lists not loaded"
run start --blocklist Web --minutes 15 --category gaming
[[ $CODE -eq 1 && "$OUT" == *"isn't a category"* ]] && pass "unknown category refused" || fail "$OUT"
[[ "$(dq www.google.com)" == "192.0.2.1" ]] && pass "no session: search engines untouched" || fail "google before"
run start --blocklist Protect --minutes 15 --category Adult --category gambling
[[ $CODE -eq 0 ]] || fail "start with --category: $OUT"
[[ "$(dq adult-test.example)" == "0.0.0.0" ]] && pass "adult category blocked" || fail "adult: $(dq adult-test.example)"
[[ "$(dq www.adult-test.example)" == "0.0.0.0" ]] && pass "category subdomain blocked" || fail "adult sub"
[[ "$(dq casino-test.example)" == "0.0.0.0" ]] && pass "gambling category blocked" || fail "gambling"
[[ "$(dq www.google.com | tr '\n' ' ')" == "forcesafesearch.google.com. 192.0.2.1 " ]] \
  && pass "Google -> forcesafesearch" || fail "google: $(dq www.google.com)"
[[ "$(dq google.fr | head -1)" == "forcesafesearch.google.com." ]] && pass "google.fr too" || fail "google.fr"
[[ "$(dq www.bing.com | head -1)" == "strict.bing.com." ]] && pass "Bing -> strict" || fail "bing"
[[ "$(dq www.youtube.com | head -1)" == "restrict.youtube.com." ]] && pass "YouTube -> restrict" || fail "youtube"
[[ "$(dq +tcp www.google.com | head -1)" == "forcesafesearch.google.com." ]] && pass "SafeSearch over TCP" || fail "safesearch tcp"
[[ -z "$(dq TYPE65 www.google.com)" && "$(dstatus TYPE65 www.google.com)" == "status: NOERROR" ]] \
  && pass "HTTPS record of a search engine: empty" || fail "type65"
[[ "$(dq mail.google.com)" == "192.0.2.1" ]] && pass "other Google names forwarded" || fail "mail.google"
[[ "$(dq yandex.ru)" == "0.0.0.0" ]] && pass "search engine without SafeSearch blocked" || fail "yandex: $(dq yandex.ru)"
[[ "$(dq dns.google)" == "0.0.0.0" ]] && pass "DoH server blocked during a session" || fail "doh"
[[ "$(dq mozilla.cloudflare-dns.com)" == "0.0.0.0" ]] && pass "Firefox DoH server blocked" || fail "doh cf"
run stop
[[ $CODE -eq 0 ]] || fail "stop: $OUT"
[[ "$(dq www.google.com)" == "192.0.2.1" ]] && pass "SafeSearch off after the session" || fail "google after"
[[ "$(dq dns.google)" == "192.0.2.1" ]] && pass "DoH allowed again after the session" || fail "doh after"
[[ "$(dq yandex.ru)" == "192.0.2.1" ]] && pass "other search engines allowed again" || fail "yandex after"
printf '0.0.0.0 social-test.example\n' >"$LISTS/social.txt"
sleep 11
grep -q "social 1" "$LOG" && pass "a changed list is reloaded without restart" || fail "no reload"

echo "11. Rules and statistics for the app (M7)"
run add --blocklist Social --domain Reddit.com
[[ $CODE -eq 0 && "$OUT" == *"block domain reddit.com"* ]] && pass "add a domain rule" || fail "add: $OUT"
run add --blocklist Social --category Social
[[ $CODE -eq 0 && "$OUT" == *"block category social"* ]] && pass "add a category rule" || fail "add cat: $OUT"
run add --blocklist Social --domain "bad domain!"
[[ $CODE -eq 1 && "$OUT" == *"doesn't look like a website"* ]] && pass "invalid domain refused" || fail "$OUT"
run lists
[[ $CODE -eq 0 && "$OUT" == *"Social (session)"* && "$OUT" == *"Categories: adult, gambling, social"* ]] \
  && pass "lists shows the list and categories" || fail "lists: $OUT"
RID="$(grep -Eo '#[0-9]+ +block domain reddit.com' <<<"$OUT" | grep -Eo '[0-9]+' | head -1)"
run start --blocklist Social --minutes 30 --lock friction
[[ $CODE -eq 0 ]] || fail "start: $OUT"
run lists
[[ "$OUT" == *"Social (session) · session running, lock: friction"* ]] && pass "lists shows the running lock" || fail "$OUT"
run remove "$RID"
[[ $CODE -eq 1 && "$OUT" == *"You chose to protect this time"* ]] && pass "removing a rule refused under friction" || fail "remove: $OUT"
run add --blocklist Social --domain old.reddit.com --exception
[[ $CODE -eq 1 ]] && pass "adding an exception refused under friction" || fail "exception: $OUT"
run add --blocklist Social --domain x.com
[[ $CODE -eq 0 ]] && pass "adding a rule allowed under friction" || fail "add during: $OUT"
[[ "$(dq x.com)" == "0.0.0.0" ]] && pass "a rule added during the session blocks at once" || fail "x.com: $(dq x.com)"
[[ "$(dq www.reddit.com)" == "0.0.0.0" ]] && pass "blocked attempt" || fail "reddit"
sleep 6
set +e; OUT="$(ctl stop </dev/null 2>&1)"; set -e
run stop --response "$(challenge_from "$OUT")"
[[ $CODE -eq 0 ]] || fail "stop: $OUT"
run remove "$RID"
[[ $CODE -eq 0 && "$OUT" == *"Rule removed."* && "$OUT" != *"reddit.com"* ]] && pass "rule removed after the session" || fail "remove after: $OUT"
run stats --days 3
[[ $CODE -eq 0 && $(wc -l <<<"$OUT") -eq 3 && "$(tail -1 <<<"$OUT")" =~ blocked\ [1-9] ]] \
  && pass "stats: 3 days, blocked attempts counted today" || fail "stats: $OUT"

echo
echo "All $PASS checks passed."
