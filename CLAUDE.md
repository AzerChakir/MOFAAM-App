# MOFAAM-App

MOFAAM is a blocking, focus and mental-health app, similar to Cold Turkey. It blocks websites and apps to help users focus and to protect them from harmful habits (adult content, endless scrolling). It will be cross-platform: Linux, Windows, Android and a browser extension. A parental supervision module comes after v1.

**Current focus: v1 on Linux, with blocking that is hard to bypass.** Don't start work on other platforms unless asked.

## Source of truth

These three docs define the product. Read them before you plan any feature, and follow them over your own assumptions:

- @docs/requirements.md: what v1 must do, and the decisions already made
- @docs/architecture.md: the layers, modules and how they talk to each other
- @docs/platform-limitations.md: what each OS allows, what can't be enforced, and the threat model

If a request conflicts with these docs, stop and say so before you write code. When a decision changes, update the doc in the same change (use the `update-docs` skill).

## Architecture in one breath

Flutter UI → Rust shared core (policy engine, rule evaluator, scheduler, session manager) → native platform adapter → OS enforcement, with a local SQLite database.

On Linux, the adapter is a **root systemd daemon (`mofaamd`)** that does all the blocking. The Flutter UI runs as the normal user and can only send requests over a Unix socket. The UI must never be able to end a locked session.

## Repo layout

| Path | What goes there |
| --- | --- |
| `rust/` | Shared Rust core: `api/`, `domain/` (rule, session, policy), `engine/` (evaluator, matcher), `scheduler/`, `storage/` |
| `platforms/linux/` | Linux daemon, enforcers (DNS filter, nftables, process watcher, browser policies), systemd unit, packaging |
| `platforms/{android,windows,macos,ios}/` | Later platforms, not v1 |
| `app/` | Flutter UI (`app/lib/`) |
| `browser-extension/` | WebExtension that blocks by full URL pattern |
| `docs/` | Product docs (see above) |

## Design system: Material 3

- Flutter UI uses **Material 3** only: `ThemeData(useMaterial3: true, colorScheme: ColorScheme.fromSeed(seedColor: Color(0xFF2F7A73)))`, defined once in `app/lib/theme/`. Seed is "Focus teal" `#2F7A73`.
- Use built-in Material widgets. Don't add third-party UI kits, and don't hard-code colors, sizes or fonts in widgets. Read them from `Theme.of(context)`.
- Light and dark themes are both required (`ThemeMode.system`). Check every screen in both.
- Style: calm, flat, lots of space. Use the error color only for destructive actions, never on the block page.
- Copy is supportive, never shaming ("You chose to protect this time", not "Access denied").
- The browser extension reuses the same colors as CSS variables, so it looks like the app.
- The Dart and Flutter Claude Code plugin should be installed (`claude plugin install dart-and-flutter@anthropic-plugin-directory`). Use its analyzer and test tools to check UI code.

## How to work with me

I'm directing the work and I don't want to learn every technology in depth. So:

- Before coding a feature, give a short plan in plain words: what you'll build, which files change, and how I can test it.
- After a blocking feature, list how a user could get around it and whether `docs/platform-limitations.md` accepts that gap (use the `bypass-review` skill).
- Explain new concepts in one or two sentences, not a lecture.
- Keep changes small enough to test in one go.

## Git and CI

- Follow the `git-workflow` skill: branch per milestone, Conventional Commits, PR to `main`, squash merge.
- CI (`.github/workflows/ci.yml`) runs Rust fmt/clippy/test, Flutter analyze/test and extension checks. Enforcement integration tests go in `platforms/linux/tests/integration.sh` (run as root on the disposable CI runner).
- Releases are automated by release-please. The `.deb` is built by `platforms/linux/build-deb.sh` (to be written in milestone 7).

## Safety rules

- Never run commands that change the system's firewall, DNS, hosts file, systemd services, sudoers or browser policies on my machine. Write the code and scripts, then test them in a VM or a container. A mistake here can cut off my network or lock me out.
- Every lock feature needs a tested way out (emergency exit or recovery path) before it ships.
- Store no visited URLs. Only counts and blocked attempts, on the device.
