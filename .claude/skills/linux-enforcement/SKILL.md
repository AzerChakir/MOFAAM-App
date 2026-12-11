---
name: linux-enforcement
description: Use when working on the Linux daemon (mofaamd) or its enforcers, such as the DNS filter, nftables, process watcher, browser policies, systemd unit or tamper resistance.
---

# Linux enforcement for MOFAAM

Read `docs/architecture.md` (Linux adapter section) and `docs/platform-limitations.md` (Linux section) first. Those docs win over this file if they disagree.

## Core rule: privilege separation
- `mofaamd` runs as root under systemd (`Restart=always`, starts before network at boot) and does all blocking.
- The Flutter UI runs as the user and talks to the daemon over a Unix socket (JSON messages). The daemon checks every request against the session state. A locked session can't be ended from the UI.
- State lives in SQLite under `/var/lib/mofaam/`, owned by root, mode 0700.

## Website blocking layers (all of them, not one)
1. **Local DNS filter** in the daemon: answers blocked domains (with wildcards) with 0.0.0.0 or NXDOMAIN, forwards the rest, and loads category blocklists. It forces SafeSearch (`forcesafesearch.google.com`, `restrict.youtube.com`) and answers the Firefox canary domain `use-application-dns.net` with NXDOMAIN.
2. **nftables** (`inet` family, so IPv4 and IPv6): redirects all outgoing port 53 to the local filter, blocks port 853 (DNS over TLS) and known DoH endpoints, and drops IPs of blocked domains through sets with timeouts. Use one MOFAAM table so the daemon can check and restore it.
3. **Browser policies** (root-owned files): force-install the extension and turn off browser DoH and incognito during sessions. The paths are Chrome `/etc/opt/chrome/policies/managed/`, Chromium `/etc/chromium/policies/managed/`, Brave `/etc/brave/policies/managed/` and Firefox `/etc/firefox/policies/policies.json`. Check the current paths before you write them.
4. **Extension**: URL-pattern blocking (`declarativeNetRequest` in Chrome, the WebExtension API in Firefox).
5. The SNI inspection layer is optional, comes later, and is weakened by ECH.

## App blocking
- v1 detects new processes through the **netlink proc connector**. v2 moves to **fanotify `FAN_OPEN_EXEC_PERM`**.
- Match by real executable path (`/proc/<pid>/exe`), file hash, and the Flatpak or Snap app ID, never by name alone.
- Stop the app with SIGKILL plus a UI notification, or cut its network with an nftables cgroup match.

## Tamper resistance
- Self-heal: every few seconds, check that the nftables table, policy files and DNS settings are in place, and restore them if not.
- Timers use a monotonic clock or network time, so changing the system clock can't end a lock.
- Package removal is refused during a locked session.
- There is always a designed emergency exit (delay plus random text) and a documented recovery path.
- Be honest: a user with sudo can always undo it. The goal is friction, unless the protected user isn't an admin.

## Testing
Never apply firewall, DNS, policy or systemd changes on the developer's host. Use a VM or a disposable container with `--cap-add NET_ADMIN`, and provide a script that removes everything MOFAAM installed.
