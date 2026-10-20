# Sub-project 4 — progress ledger

One row per task. **Append only** — never rewrite or delete a row; this file is what survives a crash,
an interruption or a context loss. Read it first to find where to resume. **Only the orchestrator writes
here**, after merging a task into `feat/app-shell` (workers report a one-line note instead), so parallel
workers never conflict on this file.

**Plan:** `docs/superpowers/plans/2026-10-18-app-shell/`
**Integration branch:** `feat/app-shell` (from `design/rust-rewrite`)
**Worktrees:** `../infamous-audio-skills-wt/task-NN` on `feat/app-shell-task-NN`
**Started:** –

Statuses: `pending` · `in-progress` · `done` · `blocked`. To record progress append a new line below the
table in the **Log** (task, status, commit, note) — the table is the initial state only.

| Task | Round | Status | Commit | Note |
|---|---|---|---|---|
| 0 | 1 | pending | | |
| 1 | 2 | pending | | |
| 2 | 2 | pending | | |
| 3 | 3 | pending | | |
| 4 | 4 | pending | | |
| 5 | 3 | pending | | |
| 6 | 4 | pending | | |
| 7 | 5 | pending | | |
| 8 | 6 | pending | | |
| 9 | 7 | pending | | |
| 10 | 8 | pending | | |
| 11 | 9 | pending | | |
| 12 | 10 | pending | | |
| 13 | 11 | pending | | |
| 14 | 12 | pending | | |
| 15 | 12 | pending | | |
| 16 | 2 | pending | | |
| 17 | 8 | pending | | |
| 18 | 9 | pending | | |
| 19 | 9 | pending | | |
| 20 | 10 | pending | | |
| 21 | 10 | pending | | |
| 22 | 13 | pending | | |
| 23 | 3 | pending | | |
| 24 | 9 | pending | | |
| 25 | 14 | pending | | |
| 26 | 15 | pending | | |
| 27 | 16 | pending | | |
| 28 | 17 | pending | | |
| 29 | 18 | pending | | |
| 30 | 18 | pending | | |
| 31 | 19 | pending | | |
| 32 | 18 | pending | | |
| 33 | 19 | pending | | |
| 34 | 20 | pending | | |
| 35 | 18 | pending | | |
| 36 | 19 | pending | | |
| 37 | 21 | pending | | |

## Log

(append below: `- <date> — Task N <status> at <commit>: <note>`)

- 2026-10-20 — Task 0 done at ecb413f (merged 760f548): API inventory written; 6 task files corrected (Vizia fork path, EffectParam f64, fakes/feature, SliderTrack names, Ticker, PluginRestartFailed/plugin_failures/update_available).
- 2026-10-20 — Task 0 done at a9b2bef (merged b9a8277, round-1 review fixes): inventory corrected (Vizia registry copy exists, Popover is in-window, save_dialog example is a separate window, 6 line numbers, EventContext::modifiers); task-25/29/30 corrected (PluginDirs::for_os Result, ValueRange::UNIT/ValueFormat::Percent, Meter::new takes 4 args).
- 2026-10-20 — Task 1 done at 7c5b322 (merged 27c2c47): workspace deps toml 0.9, rfd 0.15 (xdg-portal, no GTK), tokio 1, rmcp 3.6 — all licence-clean, 198-crate probe tree, cargo deny green; Cargo.lock/deny.toml unchanged.
- 2026-10-20 — Task 2 done at 9e394c2 (merged d1695f9): the validated ProjectName in the domain crate.
- 2026-10-20 — Task 16 done at ef9e597 (merged d1890c2): a graph load no longer rebuilds plugins whose only difference is their values; the master chain uses the same rule.
- 2026-10-20 — Round-2 review fixes merged: 2015193 (Task 1: dependency order + API inventory), f32e8b1 (Task 2: length measured in characters), 73421d2 (Task 16: reordered-chain test + doc).
- 2026-10-20 — Unplanned fix at 2586444 (merged 3ede706): the engine published the end of a source before its frames were in the ring — a real race that made `live::tests::a_starved_reader_is_exactly_one_underrun` flaky (6/100 failures under load, now 0/100). Known residual: `live_changes_tests::set_loop_within_a_pending_swap_updates_its_region` still drifts under extreme load (~1/200), a different, pre-existing bug.
