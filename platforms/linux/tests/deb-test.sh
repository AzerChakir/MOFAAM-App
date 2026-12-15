#!/usr/bin/env bash
# Tests the .deb: install, files, the locked-session removal guard (R17),
# its way out (root recovery) and purge. INSTALLS AND REMOVES A PACKAGE, so
# it only runs inside a throwaway container or VM:
#
#   platforms/linux/build-deb.sh
#   docker run --rm -v "$PWD/dist":/dist:ro -v "$PWD/platforms/linux/tests":/t:ro \
#     -e MOFAAM_ALLOW_DEB_TEST=1 ubuntu:24.04 /t/deb-test.sh /dist/mofaam_*.deb
#
# The container has no systemd, so the package scripts skip systemctl and the
# script starts the daemon itself (without nftables).
set -euo pipefail

if [[ "${MOFAAM_ALLOW_DEB_TEST:-}" != "1" ]]; then
  echo "deb-test.sh: only for a throwaway container (set MOFAAM_ALLOW_DEB_TEST=1)." >&2
  exit 2
fi
DEB="${1:?usage: deb-test.sh PATH.deb}"

pass=0
ok() { echo "ok   $*"; pass=$((pass + 1)); }
fail() { echo "FAIL $*" >&2; exit 1; }

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq >/dev/null
cp "$DEB" /tmp/mofaam.deb
apt-get install -y -qq /tmp/mofaam.deb >/tmp/apt.log 2>&1 || { cat /tmp/apt.log; fail "install"; }
ok "installs with its dependencies"

for f in /usr/bin/mofaamd /usr/bin/mofaamctl /usr/bin/mofaam-update-lists /usr/bin/mofaam \
  /lib/systemd/system/mofaamd.service /lib/systemd/system/mofaam-update-lists.timer \
  /usr/share/applications/mofaam.desktop; do
  [[ -e "$f" ]] || fail "missing $f"
done
ok "binaries, app, units and desktop entry are in place"
[[ "$(stat -c %a /)" == 755 ]] || fail "package changed the mode of /"
ok "root folder mode unchanged"
ldd /usr/lib/mofaam/app/mofaam | grep -q "not found" && fail "app has missing libraries"
ok "app links against installed libraries"

mofaamd --check-locked && fail "check-locked says locked with no database"
ok "no database: not locked"

mofaamd --no-nft >/tmp/d.log 2>&1 &
DPID=$!
for _ in $(seq 50); do [[ -S /run/mofaam.sock ]] && break; sleep 0.1; done
mofaamctl start --blocklist Test --minutes 30 --lock locked --block example.com >/dev/null
mofaamd --check-locked >/dev/null || fail "check-locked misses the locked session"
ok "locked session detected"

if apt-get remove -y -qq mofaam >/tmp/rm.log 2>&1; then fail "removed during a locked session"; fi
grep -q "can't be removed" /tmp/rm.log || { cat /tmp/rm.log; fail "no clear message"; }
[[ -x /usr/bin/mofaamd ]] || fail "files gone after a refused removal"
ok "removal refused during the locked session, with a way out"

kill "$DPID"; wait "$DPID" 2>/dev/null || true
mofaamd --check-locked >/dev/null || fail "stopping the daemon unlocked removal"
ok "still refused with the daemon stopped"

mofaamd --recover >/dev/null
mofaamd --check-locked && fail "still locked after recovery"
ok "root recovery ends the lock"

apt-get purge -y -qq mofaam >/tmp/rm.log 2>&1 || { cat /tmp/rm.log; fail "purge after recovery"; }
[[ ! -e /usr/bin/mofaamd && ! -e /var/lib/mofaam ]] || fail "purge left files behind"
ok "purge removes the package and /var/lib/mofaam"

echo "$pass checks passed"
