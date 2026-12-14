# MOFAAM

**Block distractions. Protect your time. Build better habits.**

MOFAAM is an open-source blocking, focus and mental-health app, similar to Cold Turkey. It blocks websites and apps to help you focus, and to protect you from harmful habits like adult content or endless scrolling, in a way that is hard to undo in a weak moment.

> 🚧 **Status: early development.** v1 targets **Linux**. Windows, Android and a parental supervision module come later.

## Features (v1 plan)

- **Block websites** by domain (all subdomains included) or by URL pattern (`youtube.com/shorts/*`)
- **Block desktop apps**: native, Flatpak and Snap
- **Category blocking**: adult, social media, gaming and gambling, with SafeSearch forced
- **Focus sessions and schedules**: manual timers or weekly schedules
- **Lock levels**: Off, Friction (type random text to stop), or Locked (survives reboot and clock changes)
- **Tamper resistance**: a root daemon that self-heals, blocks DNS-over-HTTPS and incognito, and protects itself from uninstall
- **Private by design**: everything stays on your device, and no browsing history is stored

See [`docs/requirements.md`](docs/requirements.md) for the full list.

## Architecture

```
Flutter UI  →  Rust shared core  →  Platform adapter  →  OS enforcement
(Dashboard,    (policy engine,      (Linux daemon        (DNS filter, nftables,
 rules, stats)  scheduler, sessions)  mofaamd, root)       process watcher, browser policies)
                         ↘ SQLite
```

The UI has no power: it only sends requests to a root daemon, so closing the app never ends a block. Details are in [`docs/architecture.md`](docs/architecture.md). Honest limits and the threat model are in [`docs/platform-limitations.md`](docs/platform-limitations.md).

## Repository layout

| Path | Contents |
| --- | --- |
| `app/` | Flutter app (Material 3) |
| `rust/` | Shared Rust core |
| `platforms/linux/` | `mofaamd` daemon, enforcers, systemd unit, packaging |
| `platforms/{windows,android,macos,ios}/` | Future platforms |
| `browser-extension/` | Chrome and Firefox extension for URL blocking |
| `docs/` | Requirements, architecture, platform limitations |
| `.claude/` | Claude Code project skills and settings |

## Tech stack

Flutter (Material 3) · Rust · SQLite · nftables · systemd · WebExtensions

## Getting started

> Build instructions will be added once milestone 1 (the Rust core plus the daemon skeleton) lands.

Requirements (planned): Rust stable, Flutter stable, Ubuntu/Debian with systemd and nftables.

⚠️ **Test enforcement code in a VM**, not on your main machine. Firewall and DNS changes can cut off your network.

## Roadmap

- [x] Milestone 1: Rust core and daemon skeleton (sessions, lock levels, Unix socket IPC)
- [x] Milestone 2: DNS filter and nftables
- [x] Milestone 3: Blocklists, SafeSearch, IP blocking
- [ ] Milestone 4: Browser policies and extension
- [ ] Milestone 5: App blocking
- [ ] Milestone 6: Locks, self-healing, emergency exit
- [ ] Milestone 7: Flutter UI and `.deb` package
- [ ] Later: Windows, Android, supervision module

## Development with Claude Code

This repo is set up for [Claude Code](https://claude.com/claude-code). `CLAUDE.md` loads the docs into every session, and `.claude/skills/` holds the project workflows (`build-feature`, `linux-enforcement`, `bypass-review`, `update-docs`).

## License

[MIT](LICENSE) © 2026 Azer Benchkir
