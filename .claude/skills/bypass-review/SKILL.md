---
name: bypass-review
description: Use after building or changing any blocking or locking feature, to list how a user could get around it and compare that with the threat model in docs/platform-limitations.md.
---

# Bypass review

1. Read the threat model in `docs/platform-limitations.md`. It has three levels: impulsive user, determined user with sudo, and expert (live USB or another OS).
2. For the feature you just built, list every bypass you can think of. Check at least these:
   - closing or killing the UI or the daemon
   - editing files or the database
   - changing DNS, using DoH, DoT, a VPN, a proxy, Tor or IPv6
   - another browser, incognito, or disabling the extension
   - renaming or copying an app binary
   - changing the system clock, rebooting, or uninstalling
3. Give a table: bypass | threat level | blocked, slowed or accepted | how.
4. If a bypass at the impulsive level isn't blocked, flag it as a bug. If a new accepted gap isn't in `docs/platform-limitations.md`, propose adding it with the `update-docs` skill.
