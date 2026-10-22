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
| 2026-10-22 | 5, 11, 16 | done | `347c932`, `4078720`, `9e8f956` | Round 4. **Merge order forced by round-3 review finding 5: Task 11 merged before Task 5**, so `project.json` persists `regions` before any region can be created and saved — otherwise `convert.rs` `to_file` (v1, no regions field) dropped them silently on reload. Merges `2234daa` (11) → `9c94a62` (16) → `0389ae7` (5), order as forced. |
| 2026-10-22 | 5, 11, 16 | done | `5bdc5b7` | Round 4 review: **1 BLOCKING** — `region_bar.rs`/`ruler.rs` computed `logical(cursor) - bounds.x`, mixing physical and logical pixels (vizia bounds are physical), so at any scale ≠ 1 every region-row press hit row 0 and rows 1–2 were unclickable; tests passed only because the harness defaults to scale 1.0. Fixed to `logical(cursor - bounds.x)`, with a real scale-2.0 regression test. Also fixed light `--ui-region-3` contrast (3.08:1 → 4.5:1+) with `TEXT_PAIRS` extended to all 8 regions, and long region names now clipped. Gate `RS_CHECK_EXIT=0`. |
| 2026-10-22 | 6 | done | `a3fd802` | Round 5 (single-task). `CancelGesture` restores the gesture-start snapshot and records no undo step; failure path re-opens the gesture so `EndGesture` still records exactly one step anchored at the gesture start. Merge `8315e45`. Red-first: `Command::CancelGesture`/`History::cancel_gesture` missing → 5×E0599. |
| 2026-10-22 | 6 | done | `e00fd88` | Round 5 review: no blocking. Fixed a test that PASSED EVEN WITH THE ENGINE RESYNC REMOVED (it scanned for the last `Load`, which the initial `session()` load already satisfied — now asserts the last call overall). Added the previously-untested failure path. Recorded as a DECISION for Task 18/06: a job result landing mid-gesture is destroyed by `CancelGesture` with no undo entry (spec-literal, needs a human call). Gate `RS_CHECK_EXIT=0`. |
| 2026-10-22 | 7 | done | `30ecee0` | Round 6 (single-task). `PeakStore` port + peaks job, keyed by `CacheKey` (not `StemId`), built only on job threads, `Arc<PeakPyramid>` crossing without a lock; epoch guard drops late results. Merge `2b2b8f6`. Plan disagreed in 5 places (epoch bumped in `mix.rs` too; `start_for` visibility; two unused imports; `CacheKey` not `Copy`) — all fixed in the task file. |
| 2026-10-22 | 7 | done | `1cb3fd8` | Round 6 review: no blocking. Added the OPPOSITE epoch-guard test (a new project denied its peaks) with red evidence for each of the three `peaks_requested.clear()` sites removed one at a time; corrected a false comment about failed/cancelled jobs re-requesting; implemented the fake's shared-key hook so key-dedup is testable separately from name-dedup. Gate `RS_CHECK_EXIT=0`. |
| 2026-10-22 | 9, 12 | done | `624e6ad`, `f16af32` | Round 7. Task 9 `ExportRegion` (merge `182be7f`), Task 12 `FilePeakStore` (merge `b111cc3`). Task 12's tree was byte-identical to the integration tip after its rebase, so its gate covered the whole round. **All three round-2 review notes HONOURED** (verified by the reviewer in code): exclusive file creation, fake failure lever, and the 64 MiB cap checked BEFORE any `Vec<PeakPair>`. |
| 2026-10-22 | 9, 12 | done | `b31bd9b` | Round 7 review: no blocking, 2 should-fix. Real defect fixed: duplicate stem slugs handed TWO stems the same export path, which with `create_exclusive` failed the whole stems export (worker found the reviewer's stated trigger couldn't reproduce — `Project::from_graph` requires ascending ids — and found the working one). Added a self-consistent ~79 MiB cap test that fails if the cap line is deleted, and pinned mixdown-through-master. Gate `RS_CHECK_EXIT=0`. |
| 2026-10-22 | 10 | done | `f7965fe` | Round 8 (single-task). Legacy regions flow into the session; stem ids fill in from old file names as import jobs land; verified the v0.11.0 field facts against the tag (`ui/regions.py`, `domain/regions.py`, `beats_json.py`, `waveform_routes.py` — `stems` are file names WITH extension). Merge `7f973c4`. |
| 2026-10-22 | 10 | done | `e73c8f9` | Round 8 review: the old-format mapping (highest risk) verified correct. Fixed: placed regions emitted **no `ProjectChanged`** at all, so the model showed no regions until an import landed — and NEVER when `audio_files` was empty; and `load_graph` bumped the epoch without clearing `legacy_region_stems`/`import_files`. Red evidence for both. Gate `RS_CHECK_EXIT=0`. |
| 2026-10-22 | 13 | done | `628bb18` | Round 9 (single-task). `regions.json`/`beats.json` reader: three conversion paths, hostile-input caps, symlink refusal, `RawValue` so one bad element doesn't lose the whole file. Merge `82bc39b`. **Provenance disclosed honestly:** `beats.json` is byte-verbatim from the committed v0.11.0 fixture; `regions.json` is HAND-WRITTEN (no such file ever existed in the tag). Red-run artifacts were lost in the earlier restart, so the worker proved each test bites by mutation instead. |
| 2026-10-22 | 13 | done | `aa932d2` | Round 9 review: no blocking, 3 should-fix. **Spec violation fixed:** regions whose beats fell outside the analysed range were abandoned even with valid anchors, though spec §8 step 2 requires anchors then (the old app wrote range-checked regions at create time, so out-of-range means the grid was re-analysed). Also pinned the "exactly ONE `regions.json` line" contract (reproduced: `left: 2, right: 1`), and fixed a user-facing miscount where `regions.json (3 regions)` was counted as an audio file (`4 audio files` → `3`). Gate `RS_CHECK_EXIT=0`. |
| 2026-10-22 | 18 | done | `ba96896` | Round 10 (single-task). The desktop editor model, the big integration step (+955): `editor.rs` (705 lines) with `EditorState`/`LaneHeight`/`BottomTab`/`Gesture`, `AppModel::{regions,waveforms,selected_region}`, and **`impl PeakLevels for Waveform`** bridging `dsp::PeakPyramid` onto ui-kit's trait without leaking our types into ui-kit. Merge `4216c73`. The worker's report was LOST in a server restart, so the reviewer reconstructed the deliverables from the diff — all present. |
| 2026-10-22 | 18 | done | `b1655e0` | Round 10 review: no blocking, 3 should-fix — all test-strength gaps in the plan's OWN headline tests. `peaks_survive_a_project_rebuild` could not catch a stem-tethered implementation (it used a key the project still held); now it seeds an orphan key and a prune-line mutation makes it fail. Added the missing move/resize/seek mapping table test (swap start/end mutation reproduced) and asserted `region_view()`'s full field mapping. Also fixed `EditorState` never clearing an open gesture on `ProjectClosed`. Recorded two handoffs for Task 20. Gate `RS_CHECK_EXIT=0`. |
| 2026-10-22 | 19 | done | `85f6d09` | Round 11 (single-task). The bottom area with `Editor | Rack` tabs (+523): default tab is Editor, `M ▾` opens a stem's rack, editor zoom/scroll is structurally independent of the mixer. Merge `652ad5f`. **Walkthrough genuinely ran** (the environment has a Wayland display): window opened, screenshots confirm the W5 layout, exit 0 — but click steps were NOT run (no pointer-injection tool), and the task file says so. A duplicate concurrent agent committed the same work; folded into one commit. |
| 2026-10-22 | 19 | done | (pending) | Round 11 review: no blocking; gate `RS_CHECK_EXIT=0` (css_contract 12/12). 1 should-fix in progress — the `M ▾` button's emission (W5's headline click) had **no test**: deleting its `on_press` left the whole suite green. Test written, bite-check performed, then the worker was killed mid-mutation leaving `on_press` removed; the orchestrator restored it, fixed a rustfmt diff, and is re-running the gate. Verified correct: the Vizia API corrections (no `Handle::toggle_class`, `Res` has no `map` → `Memo` pattern) checked against rev `a644494`. Notes recorded for Tasks 20 and 22. |

