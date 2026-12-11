---
name: git-workflow
description: Use when starting a milestone or feature, committing, pushing, or opening a pull request in MOFAAM. Covers branch names, conventional commits, and the PR flow with CI.
---

# MOFAAM Git workflow

`main` is protected: it only changes through pull requests with green CI.

1. **Start**: `git switch main && git pull`, then create a branch:
   - `feat/<scope>-<short-name>` (e.g. `feat/linux-dns-filter`)
   - `fix/<scope>-<short-name>`, `docs/<name>`, `ci/<name>`, `chore/<name>`
   - Scopes: `core`, `linux`, `app`, `extension`, `docs`, `ci`, `deps`
2. **Commit** small, working steps with Conventional Commits (the `commit-msg` hook enforces it):
   - `feat(linux): add nftables DNS redirect`
   - `fix(core): use monotonic clock for locked sessions`
   - `docs: record decision on emergency exit delay`
   - Breaking change: `feat(core)!: ...`
   Never commit secrets, `.env`, keystores, `*.db` or build output.
3. **Before pushing**: run `cargo fmt`, `cargo clippy`, `cargo test` (and `flutter analyze` / `flutter test` if the app changed).
4. **Push and open a PR**: `git push -u origin HEAD`, then `gh pr create --fill` with a conventional PR title (CI checks it) and the template filled in: what, why (requirement ID), how to test.
5. **CI must pass** (`.github/workflows/ci.yml`): Rust, Flutter, extension, and Linux integration tests (run as root on the disposable runner).
6. **Merge** with "Squash and merge". `release.yml` (release-please) then updates the release PR and CHANGELOG automatically. Merging that release PR tags a version and attaches the `.deb`.

Ask the user before: pushing, opening or merging a PR, force-pushing, or deleting branches.
