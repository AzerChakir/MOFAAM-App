# MOFAAM Requirements

> Status: draft for review, 2026-12-11. Lines marked **Approved** need your decision.

## 1. Vision
MOFAAM helps people focus and protects them from harmful digital habits (adult content, endless scrolling, compulsive apps) by blocking websites and apps in a way that is hard to bypass in a weak moment. Later it adds supervision, so parents or a trusted adult can manage protection for someone else.

## 2. Scope of v1
- **Platform:** Linux only (Ubuntu/Debian, systemd, nftables). The browser extension supports Chrome-family browsers and Firefox.
- **Out of v1:** Windows, Android, macOS, iOS, supervision module, cloud sync, accounts.

## 3. Users
| Persona | Need |
| --- | --- |
| Student or worker | Block distractions during study or work hours |
| Person breaking a habit | Always-on blocking of adult content, hard to switch off |
| (Later) Parent | Set rules for a child's device that the child can't remove |

## 4. Functional requirements

### Blocking targets
- **R1** Block domains, including all subdomains (`reddit.com` blocks `old.reddit.com`).
- **R2** Block URL patterns in the browser (`youtube.com/shorts/*`).
- **R3** Block desktop apps (native, Flatpak, Snap), recognized by executable path and hash, not by name.
- **R4** Block categories from maintained blocklists. v1 ships `adult`, `gambling` and `social` (StevenBlack/hosts, MIT), updated weekly. Gaming waits for a maintained list. **[REVIEW]** Confirm the three categories.
- **R5** Exceptions inside a blocklist (block `youtube.com` except `youtube.com/watch?v=<lecture>`).
- **R6** Force SafeSearch on Google, Bing, YouTube and DuckDuckGo while the adult category is blocked. Search engines whose SafeSearch can't be forced (Yandex, Brave Search, Startpage, Ecosia, Yahoo and others) are blocked while the adult category is on.

### Blocklists and sessions
- **R7** The user creates named blocklists, for example "Deep Work" or "Social".
- **R8** Start a session manually for a set length (15 min to 24 h). **[REVIEW]** Maximum length?
- **R9** Weekly schedules (days plus time range) start sessions automatically.
- **R10** An always-on blocklist (for example adult content) that runs outside sessions.
- **R11** Lock levels per session:
  - `Off`: can stop at any time.
  - `Friction`: must type a random 100-character text to stop.
  - `Locked`: can't stop until the end. It survives reboot, and the clock can't be changed to escape it.
- **R12** Emergency exit from `Locked`: wait 30 minutes, then type 300 random characters. Every use is logged. **[REVIEW]** Delay and length?
- **R13** While locked, the user can add rules but can't remove or weaken them.

### Tamper resistance
- **R14** Closing or killing the UI doesn't affect blocking.
- **R15** Blocking holds when the user changes DNS, enables browser DoH, uses incognito, or installs another supported browser.
- **R16** The daemon restarts automatically and restores its rules within 5 seconds of tampering.
- **R17** The app can't be uninstalled through the package manager during a locked session.
- **R18** During locked sessions, other unsupported browsers, VPN clients and Tor Browser are blocked as apps by default. **[REVIEW]** Do you agree?
- **R19** Optional "give away the keys" mode: removes the user's sudo rights during a lock. It's off by default and has a tested recovery path. **[REVIEW]** In v1 or v2?

### UI
- **R20** Dashboard: current session, time left, lock level, next schedule.
- **R21** Rule editor for domains, URL patterns, apps (pick from installed apps) and categories.
- **R22** Statistics: blocked attempts per day per blocklist, and focus time per day.
- **R23** A block page in the browser with a short motivational message. **[REVIEW]** Do you want custom messages?

## 5. Non-functional requirements
- **N1 Privacy:** everything stays on the device. No visited URLs are stored, only counts per domain or app. No telemetry in v1.
- **N2 Performance:** under 1% average CPU, under 50 MB RAM for the daemon, and under 5 ms added to DNS lookups.
- **N3 Reliability:** a daemon crash never leaves the network broken. If the DNS filter dies, the nftables redirect falls back or is removed safely.
- **N4 Recoverability:** there is a documented root recovery command, plus an uninstall script that removes every change.
- **N5 Testability:** the Rust core has unit tests, and enforcement tests run in a VM or a container.

## 6. Decisions log
| Date | Decision | Reason |
| --- | --- | --- |
| 2026-12-11 | Linux first, hard-to-bypass blocking | Developer's main OS, and full root control makes it possible |
| 2026-12-11 | Architecture: Flutter UI, Rust core, native adapters, SQLite | One core shared by every platform |
| 2026-12-11 | Linux enforcement runs in a root daemon; UI is unprivileged | Closing the UI must not end blocking |
| 2026-12-11 | Ship as .deb, not Flatpak or Snap | Sandboxed packages can't install a root service |
| 2026-12-11 | Detect apps with the proc connector in v1, fanotify in v2 | Simpler first; stronger later |
| 2026-12-11 | nftables table uses the `owner` flag, held by an `nft -i` child of the daemon | The kernel removes the redirect when the daemon dies, so a crash never breaks DNS (N3) |
| 2026-12-11 | Blocked names answer `0.0.0.0` / `::` for A/AAAA, NXDOMAIN for other types | Connections fail at once instead of timing out |
| 2026-12-11 | Upstream DNS comes from systemd-resolved's upstream file, else resolv.conf without loopback entries | Forwarding to a local resolver would loop through the redirect |
| 2026-12-11 | DNS filter port 5390, not 5353 | 5353 is mDNS (Avahi) |
| 2026-12-11 | Category lists come from StevenBlack/hosts "-only" lists, downloaded by `mofaam-update-lists` (curl, weekly timer), not by the daemon | Keeps TLS and downloads out of the root daemon; a bad download keeps the old list |
| 2026-12-11 | SafeSearch through DNS CNAMEs (`forcesafesearch.google.com`, `strict.bing.com`, `restrict.youtube.com`, `safe.duckduckgo.com`); HTTPS records of those names answered empty | The engines' own documented method; works in every browser |
| 2026-12-11 | During any blocklist: DoH server names blocked, HTTPS (TCP/UDP 443) to known DoH IPs rejected | Closes the "DoH set by hand" L1 gap for the providers browsers offer |
| 2026-12-11 | Blocked-site IP set: addresses learned from DNS, rejected for 5 min; an address seen for an allowed name is never blocked | Closes the DNS-cache gap without breaking other sites on shared CDNs |
| 2026-12-14 | With the adult category on, search engines without enforceable SafeSearch are blocked (`engine::safesearch::UNSAFE_SEARCH`), including their other services | An unfiltered image search is the easiest way around adult blocking; Google, Bing and DuckDuckGo still work |
| 2026-12-15 | Build the Flutter UI (M7) before browser policies, app blocking and locks (M4 to M6); the `.deb` comes with it | The user wants a usable app first; the daemon already blocks sites and categories |
