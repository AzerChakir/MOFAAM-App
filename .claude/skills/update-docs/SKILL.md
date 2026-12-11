---
name: update-docs
description: Use when a product decision, module, interface or platform limitation changes, to keep docs/requirements.md, docs/architecture.md and docs/platform-limitations.md in sync with the code.
---

# Update the MOFAAM docs

The docs in `docs/` are the source of truth that `CLAUDE.md` imports into every session. Keep them short and current.

- **A decision or scope change** goes in `docs/requirements.md`, with the date and a one-line reason.
- **A new or changed module, layer, data model or IPC message** goes in `docs/architecture.md`.
- **A new OS constraint or accepted bypass** goes in `docs/platform-limitations.md`, under the right platform and threat level.

Rules:
- Edit the existing section. Don't append duplicates.
- Show the user the doc diff and say in one line why it changed.
- Never silently change a decision that the user made. Ask first.
