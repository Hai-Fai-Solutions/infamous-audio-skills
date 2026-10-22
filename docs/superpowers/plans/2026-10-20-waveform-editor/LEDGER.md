# Sub-project 5 — progress ledger

One row per task. **Append only** — never rewrite or delete a row; this file is what survives a crash,
an interruption or a context loss. Read it first to find where to resume. **Only the orchestrator writes
here**, after merging a task into `feat/waveform-editor`.

**Plan:** `docs/superpowers/plans/2026-10-20-waveform-editor/`
**Integration branch:** `feat/waveform-editor` (from `design/rust-rewrite`, after sub-project 4 is merged)
**Worktrees:** `../infamous-audio-skills-wt/wf-NN` on `feat/waveform-editor-task-NN`
**Started:** 2026-10-21

Statuses: `pending` · `in-progress` · `done` · `blocked`. Record progress in the **Log** below the
table (task, status, commit, note); the table is the initial state only.

| Task | Round | Status | Commit | Note |
|---|---|---|---|---|
| 0 | 1 | pending | | |
| 1 | 2 | pending | | |
| 3 | 2 | pending | | |
| 8 | 2 | pending | | |
| 14 | 2 | pending | | |
| 2 | 3 | pending | | |
| 4 | 3 | pending | | |
| 15 | 3 | pending | | |
| 17 | 3 | pending | | |
| 5 | 4 | pending | | |
| 11 | 4 | pending | | |
| 16 | 4 | pending | | |
| 6 | 5 | pending | | |
| 7 | 6 | pending | | |
| 9 | 7 | pending | | |
| 12 | 7 | pending | | |
| 10 | 8 | pending | | |
| 13 | 9 | pending | | |
| 18 | 10 | pending | | |
| 19 | 11 | pending | | |
| 20 | 12 | pending | | |
| 21 | 13 | pending | | |
| 22 | 14 | pending | | |

## Log

| When | Task | Status | Commit | Note |
|---|---|---|---|---|
| 2026-10-21 | setup | done | – | Integration branch `feat/waveform-editor` created from `design/rust-rewrite` at `97626b9` (the sub-project-4 merge, verified `MERGED`). Orchestrator runs in worktree `wf-orchestrator` on that branch; task worktrees at `../infamous-audio-skills-wt/wf-NN`. Note: the plan gives branch creation to Task 0, but the orchestrator must sit on the integration branch to merge, so the orchestrator made it and Task 0 verifies it instead (its task file corrected). |
| 2026-10-21 | 0 | done | `65b2148` | Round 1. Base verified; `api-inventory.md` written (Vizia @ `a644494`, v0.11.0 blobs, app-shell shell/shortcuts/model facts). Gate green: `rs-check` exit 0, `desktop-headless` exit 0. Six plan-vs-code disagreements corrected in `task-00` in the same commit (see the inventory's "Plan corrections"). |
| 2026-10-21 | 1, 3, 8, 14 | done | `0712dce`, `3eb2037`, `1bc2ed6`, `ec411b9` | Round 2, four workers in parallel in `wf-01/03/08/14`. Merged task-number order as `54a7cfa`, `93059b9`, `cb51b15`, and the timeline merge. Gate green after the round (`RS_CHECK_EXIT=0`, arch-check ok, cargo-deny ok, workspace crates verified recompiled). Domain region values (8 tests), dsp peak pyramid (11 tests), `export_path`/`export_slug`, headless ui-kit timeline model (22 tests). |
| 2026-10-22 | 2, 4, 15, 17 | done | `ca564f4`, `de6b60a`, `d8c22c8`, `80c5e64` | Round 3. Merged as `4ac8e8e`, `1de87fb`, `a871a11`, `10614f5`. The predicted **K** conflict arrived in `ui-kit/assets/themes/widgets.css` (Tasks 15 ∥ 17) — resolved by keeping both blocks, each side's final rule re-closed since both had relied on the shared trailing brace; `gui/mod.rs`, both token files and `theme_contract.rs` auto-merged to the union, and the review verified the hand merge byte-for-byte. |
| 2026-10-22 | 2, 4, 15, 17 | done | `b3d4473` | Round 3 review: no blocking; 3 should-fix fixed. `TextField` now commits on Tab/programmatic focus loss (the code wrongly assumed Vizia submits on focus loss — only a press-outside/`Blur` does); the `Waveform` redraw key now holds the `Arc` and compares with `Arc::ptr_eq` instead of a raw address (ABA reproduced and fixed); the stem-removal test now covers two regions. Review note recorded: Task 21 must clear shortcut suspension when a field entity disappears. Gate `RS_CHECK_EXIT=0`. |
| 2026-10-22 | 5, 11, 16 | in-progress | | Round 4. **Merge order forced by round-3 review finding 5: Task 11 (storage v2) MUST merge before Task 5 (region commands)** — otherwise a region created and saved before 11 lands is silently dropped on reload (`convert.rs` `to_file` writes no regions for v1). Merge order 11 → 16 → 5. |
| 2026-10-21 | 0 | done | `dce83da` | Round 1 review (fresh reviewer, ~60 claims spot-checked). 1 blocking + 1 should-fix + 3 notes fixed: the inventory had recorded Task 4's *future* loop-aware `RenderRequest` as present fact; `cache_dir` trait-vs-fake imprecision; `OfflineRenderer` cited the impl not the trait; `<key>.peaks` marked plan convention, not read fact; header base hash annotated. Sections 1–5 and the rest of §6 verified clean. |

