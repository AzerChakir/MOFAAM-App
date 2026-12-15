# MOFAAM Platform Limitations and Threat Model

> Status: draft for review, 2026-12-11. Lines marked **Approved** need your decision.

## 1. The honest limit
On a device where the protected person is an admin (root or sudo), **no software can make blocking impossible to undo.** MOFAAM's goal there is friction: undoing a block should be slow, technical and deliberate, so a weak moment passes. Real enforcement is only possible when the protected person is not an admin. That is the supervision use case, or a trusted friend keeping the admin password.

## 2. Threat model

| Level | Who | Typical bypass | MOFAAM response |
| --- | --- | --- | --- |
| L1 Impulsive | Any user, in a weak moment | Close the app, edit hosts, change DNS, browser DoH, incognito, another browser, rename an app binary | **Must block.** Any L1 bypass is a bug. |
| L2 Determined | User with sudo | `systemctl stop`, kill the daemon, `nft flush ruleset`, delete policy files, uninstall, change the clock, reboot, VPN, Tor | **Slow down and self-heal.** Restore within 5 s, refuse uninstall, count clock-proof time, block VPN and Tor apps. Log every attempt. |
| L3 Expert | Technical user with time | Live USB, mount the disk from another OS, edit the database offline, build a custom kernel, use another device | **Accept.** Optionally detect it afterwards (database checksum, boot count). |

## 3. Linux limitations

| Area | Limitation | Consequence or mitigation |
| --- | --- | --- |
| Root | sudo can stop or edit anything, including `sudo mofaamd --recover` and editing `/var/lib/mofaam/mofaam.db` | Friction plus self-healing. Recovery is logged as a `recovery` event. The optional sudo-removal mode (R19) is the only strong answer. |
| Friction text | The challenge can be copied and pasted in a terminal (`mofaamctl`) | The Flutter UI must show it as non-selectable text and refuse paste. The CLI is a developer tool. |
| Suspend | The monotonic clock stops during suspend | Not a bypass: suspended time doesn't count, so the session lasts longer. |
| HTTPS | Network layers can't see paths, only the domain | URL patterns need the browser extension |
| ECH | Encrypted Client Hello hides SNI | Don't rely on SNI inspection; DNS and IP blocking come first |
| DoH inside apps | An app can ship its own DoH with hard-coded IPs | Keep a DoH IP blocklist (it can't be complete). Block those apps if needed. |
| Shared IPs and CDNs | Blocking an IP can block other sites on the same CDN | Only block IPs learned from DNS answers of blocked domains, with a short timeout |
| Unsupported browsers | Some browsers ignore managed policies | Block them as apps during locked sessions |
| Detection gap | Proc connector reports exec after start, so an app can run for a few ms | Acceptable for v1. fanotify in v2 denies before start. |
| Distros | Assumes systemd and nftables | Ubuntu and Debian first. Others are unsupported in v1. **[REVIEW]** Fedora too? |
| Packaging | Flatpak and Snap can't install root services | .deb (and later .rpm) only |
| Uninstall during a lock | Root can run `apt remove mofaam` | L2, refused (R17): the package's `prerm` runs `mofaamd --check-locked`, which reads the database, so stopping the daemon first doesn't help. Way out: the emergency exit, or `sudo mofaamd --recover` (logged). Root can still delete the files by hand or use `dpkg --force-all`: accepted (L2/L3), the same as editing the database |
| Containers and VMs | Apps inside a VM or container use their own network stack | Accepted (L3) |
| Killing the daemon | Root can `kill -9` `mofaamd` or its `nft` child; the owned table goes with it (by design, N3) | L2, slowed: the daemon re-applies within 5 s after its child dies, systemd `Restart=always` restarts the daemon (M6/M7). `nft flush ruleset` and `nft delete table` can't remove the owned table |
| Browser DoH set by hand | A user can turn on DoH in browser settings | Closed for the providers browsers offer (M3: names blocked, their IPs rejected on 443). A custom DoH URL on an unknown server still works: **L1 gap until M4** browser policies turn DoH off |
| DNS caches | A browser may keep a cached address for a site looked up just before the session | Closed for rule domains (looked up at session start, IPs rejected). Category sites are only learned when looked up again: accepted, short (about 1 min) |
| Shared IPs and the IP set | An address shared by a blocked and an allowed site (CDN) is never blocked, so a cached address of such a site keeps working until the browser looks it up again | Accepted, short (L1, about 1 min) |
| Search engines without SafeSearch | Yandex, Brave Search, Startpage and others have no DNS-enforced SafeSearch | Closed: blocked while the adult category is on (decision 2026-12-14). An engine missing from the list stays open: accepted, the list grows over time |
| Category list files | Root can delete or edit `/var/lib/mofaam/categories/*.txt`; the daemon reloads what it finds | L2. Self-healing of the lists comes with M6 |
| Hosts file | Root can map a blocked name to its real address in `/etc/hosts`, which is read before DNS | L2. Rule domains are still caught by the IP set; M6 self-healing should watch `/etc/hosts` |
| Forwarded traffic | The redirect is on the output hook; traffic routed through this machine (VMs, Docker) isn't redirected | Accepted (L3), same as containers and VMs |
| Other devices | Phone, another PC | Out of scope until mobile and supervision exist |

## 4. Later platforms (notes)

| Platform | Main limitation |
| --- | --- |
| Windows | An admin can stop services. Same friction model as Linux. Protected Process Light isn't available to third-party apps without special signing. |
| Android | No root. Must use `VpnService` (only one VPN at a time, so the user can switch to another VPN). Uninstall protection needs Device Admin or Device Owner. Manufacturers kill background apps aggressively. |
| iOS / macOS | Blocking must go through Apple's Screen Time / Family Controls and Network Extension frameworks, which require Apple entitlements |
| Browser extension | Can be disabled unless force-installed by policy. Mobile browsers mostly don't support extensions. |

## 5. Safety requirements that come from these limits
- Every lock needs a designed emergency exit and a documented recovery path.
- A daemon failure must never leave the machine without network (N3).
- Enforcement code is tested in a VM or a container, never on the developer's host.
