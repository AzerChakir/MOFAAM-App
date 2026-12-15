# Local testing in VS Code

How to check MOFAAM on your own machine before every release, and how to open the app.
Everything on this page is **safe on your main computer**: no firewall, DNS, systemd or browser change.
The development daemon runs without the firewall (`--no-nft`), on its own socket, database and DNS port in `/tmp/mofaam-dev`.

## One-time setup

1. Install the tools: Rust (`rustup`), Flutter with Linux desktop support (`flutter doctor` must show "Linux toolchain" as OK), and `sudo apt install dnsutils sqlite3`. Docker is optional, and only needed for the package test.
2. Open the repo folder in VS Code (**File → Open Folder…**). Accept the prompt to install the **recommended extensions**. They include Rust, Flutter/Dart, TOML, ShellCheck and GitHub Actions.
3. Turn on the Git hooks once: `git config core.hooksPath .githooks`.

## 1. Quick test (about 1 to 4 minutes)

In VS Code: **Ctrl+Shift+P → "Tasks: Run Test Task"**, which runs **MOFAAM: Quick test**.
In a terminal, it's the same command:

```bash
scripts/quick-test.sh
```

It runs what CI runs, apart from the root firewall tests:

| Step | What it proves |
| --- | --- |
| Rust format, lint, unit tests | The core and the daemon code are clean and every function behaves |
| Daemon end-to-end (`dev-run.sh`, 64 checks) | The real daemon and CLI: sessions, locks, emergency exit, recovery, DNS blocking, SafeSearch, DoH, categories, rules, stats |
| Flutter format, analyze, widget tests | The app's code is clean and its screens behave |

It ends with a summary, where ✔ means passed, ✘ means failed and – means skipped. On a failure it shows the last lines of the output.

**Before a release**, also test the package (needs Docker):
**Tasks: Run Task → MOFAAM: Quick test + package**, or `scripts/quick-test.sh --package`.
This builds the `.deb` and installs, locks, recovers and removes it in a throwaway Ubuntu container.

## 2. Open the app (see the GUI)

**The easy way, with F5:**
1. Open **Run and Debug** (Ctrl+Shift+D).
2. Pick **"MOFAAM app + dev daemon"** and press **F5**.

VS Code then starts the dev daemon in its own terminal, waits until it listens, and opens the app window.
While the app runs, save a `.dart` file to **hot reload** it: the window updates without restarting.

**The terminal way, with two terminals:**
```bash
scripts/dev-daemon.sh --fresh    # terminal 1: empty database + demo lists ("Deep Work", "Adult filter")
scripts/run-app.sh               # terminal 2: the app window (press r = reload, q = quit)
```
Leave out `--fresh` to keep the lists and stats from last time. Use `scripts/run-app.sh --release` to see the optimized build that users get.

## 3. Manual checks (about 5 minutes; do them before each release)

With the app open on the dev daemon:

1. **Focus → Start a focus session.** Pick "Deep Work", 15 min, **Friction**. The countdown runs.
2. In a terminal, check that blocking works:
   ```bash
   dig @127.0.0.1 -p 15390 reddit.com +short            # 0.0.0.0 = blocked
   dig @127.0.0.1 -p 15390 social-test.example +short   # 0.0.0.0 (social category)
   dig @127.0.0.1 -p 15390 example.com +short           # a real address = allowed
   ```
   Your real browser is **not** blocked: the dev daemon has no firewall redirect.
3. **Blocklists → Deep Work.** The remove buttons are greyed out ("Locked until the session ends"). Add `x.com`, which is allowed, because adding only makes things stricter.
4. **Focus → End session.** You must type the text. Pasting does nothing.
5. Start a **Locked** session. "End session" is replaced by **Emergency exit**. Request it, wait 20 s (the dev delay; real installs wait 30 min), then type the 300 characters.
6. **Statistics.** Blocked attempts from step 2 are counted ("Deep Work"). Switch between 7 and 30 days, and open the table view.
7. Stop the daemon (the trash icon on its terminal, or Ctrl+C). Within a second the app says the protection service isn't running. Start it again, and the app comes back.
8. Switch your desktop to **dark mode**. The app follows.

Optional checks:
- Look inside the database: `sqlite3 /tmp/mofaam-dev/mofaam.db 'select * from event order by id desc limit 5;'`. It holds counts only, never URLs.
- Try the root recovery: `./target/debug/mofaamd --recover --db /tmp/mofaam-dev/mofaam.db`.

## 4. Release checklist

1. `git switch main && git pull`.
2. **Quick test + package** shows all ✔.
3. Run the manual checks in section 3.
4. Optional but recommended once per milestone: install the `.deb` from `dist/` in a **virtual machine** (Ubuntu 24.04 in GNOME Boxes or VirtualBox). Then check `systemctl status mofaamd`, start a session in the app, and see a blocked site fail in Firefox. Never install it on your main PC just to test: a Locked session there really locks.
5. Merge the open **"chore(main): release mofaam X.Y.Z"** PR on GitHub. That creates the tag and the release, and CI attaches the `.deb`.

## When something fails

- Run the failing step alone to see the whole output, for example `cargo test`, `platforms/linux/tests/dev-run.sh`, or `cd app && flutter test`.
- `dart format` or `cargo fmt` failed? Run `cargo fmt` or `cd app && dart format .`, then commit.
- "another mofaamd is already listening": a dev daemon is still running. Stop it, or use the app-only launch configuration.
- The app says the service isn't running: start the dev daemon first, or check that `MOFAAM_SOCKET` is `/tmp/mofaam-dev/mofaam.sock`.
