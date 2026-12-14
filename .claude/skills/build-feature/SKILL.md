---
name: build-feature
description: Use when implementing any MOFAAM feature or milestone, from a new rule type to a whole enforcer. Plans against the project docs before writing code.
---

# Build a MOFAAM feature

0. **Start from `docs/PROGRESS.md`** (already loaded). Don't re-explore the codebase to find the state.
1. **Read only the docs, or doc sections, that matter for this feature.**
   - `docs/requirements.md`: find the requirement or decision this feature serves. If none exists, stop and ask whether to add one.
   - `docs/architecture.md`: find which layer owns the work (Flutter UI, Rust core, Linux adapter, extension) and how it talks to the other layers.
   - `docs/platform-limitations.md`: check what the target OS allows and which bypasses are already accepted.
2. **Post a short plan in plain words:** what you'll build, which files change, what's out of scope, and how the user can test it. Wait for a go-ahead if the plan changes a doc decision.
3. **Put logic in the right layer.**
   - Decisions about rules, schedules and sessions go in the Rust core (`rust/`). They must be pure and testable, with no OS calls.
   - OS calls go in the platform adapter (`platforms/linux/`).
   - The UI only sends requests and shows state.
4. **Build in small steps,** with unit tests for the Rust core and a manual test script for enforcement. Enforcement tests run in a VM or a container, never on the host (see the safety rules in `CLAUDE.md`).
5. **Finish:**
   - Run the `bypass-review` skill if the feature blocks anything.
   - Run the `update-docs` skill if a decision, module or limitation changed.
   - Update `docs/PROGRESS.md` (keep it under about 60 lines, as a snapshot, not a log): move the milestone to Done (one line), set the current milestone, branch and next step, add any decisions made in code that the docs don't cover yet, and list known issues. It is gitignored (local agent memory): don't commit it. If it is missing, ask for it or read the project files copy.
   - Summarize what was built and how to test it, in plain words.
