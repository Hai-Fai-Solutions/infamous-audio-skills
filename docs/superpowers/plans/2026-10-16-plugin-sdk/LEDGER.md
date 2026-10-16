# Sub-project 2 — progress ledger

One row per task. **Append only** — never rewrite or delete a row; this file is what survives a
crash, an interruption or a context loss. Read it first to find where to resume.

**Plan:** `docs/superpowers/plans/2026-10-16-plugin-sdk/`
**Branch:** `feat/plugin-sdk`
**Worktree:** `/home/chris/develop/hai-fa-solutions/infamous-audio-skills-plugin-sdk`
**Started:** 2026-10-16

Statuses: `pending` · `in-progress` · `done` · `blocked`

| Task | Status | Commit | Note |
|---|---|---|---|
| 0 | done | 95fd5ae | Inventory written to `api-inventory.md`; all signatures matched, four deviations (see the inventory). |
| 1 | done | 167ac69 | `PluginSdk` layer plus its edges (`Plugin`/`App` → `PluginSdk`, `PluginSdk` → `units`,`dsp`) and the one-way rule in `ARCHITECTURE.md`; 12 `xtask` tests, `arch-check` and `rs-check` green. |
| 2 | pending | | |
| 3 | pending | | |
| 4 | pending | | |
| 5 | pending | | |
| 6 | pending | | |
| 7 | pending | | |
| 8 | pending | | |
| 9 | pending | | |
| 10 | pending | | |
| 11 | pending | | |
| 12 | pending | | |
| 13 | pending | | |
| 14 | pending | | |
| 15 | pending | | |
| 16 | pending | | |
| 17 | pending | | |
| 18 | pending | | |
| 19 | pending | | |
| 20 | pending | | |
| 21 | pending | | |

## Log

- 2026-10-16 — worktree created at `ea1f0c2`, branch `feat/plugin-sdk`.
- 2026-10-16 — Task 0 done at `95fd5ae`: every recorded signature matched the code; the compile
  path gained a sixth production caller (`render.rs`) and the `create` rewrite was corrected from
  Task 16 to Task 17; `mise run rs-check` green, no Rust files touched.
- 2026-10-16 — Task 1 done at `167ac69`: `Layer::PluginSdk` added with its `of`/`may_depend_on`
  rules and the `ARCHITECTURE.md` row + one-way paragraph; red step failed to compile exactly as
  predicted, and test 3 (`an_adapter_depending_on_the_sdk_is_a_violation`) was already green
  beforehand as the plan noted; `cargo test -p xtask` (12), `arch-check`, clippy, fmt and
  `mise run rs-check` all green.
