# Plugin SDK follow-ups — progress ledger

One row per task. **Append only** — never rewrite or delete a row; this file is what survives a crash, an
interruption or a context loss. Read it first to find where to resume. **Only the orchestrator writes
here**, after merging a task into `fix/plugin-sdk-followups` (workers report a one-line note instead), so
parallel workers never conflict on this file.

**Plan:** `docs/superpowers/plans/2026-10-18-plugin-sdk-followups/`
**Integration branch:** `fix/plugin-sdk-followups`
**Worktrees:** `../infamous-audio-skills-wt/task-NN` on `fix/plugin-sdk-followups-task-NN`
**Start point:** the branch that contains `8e67782` (`fix/compressor-db-knee` or what it was merged into); never `main` or `design/rust-rewrite`
**Started:** 2026-10-18

Statuses: `pending` · `in-progress` · `done` · `blocked`. To record progress append a new line below the
table in the **Log** (task, status, commit, note) — the table is the initial state only.
`Gates 4` = sub-project 4 (app shell) must not build on the affected area before this task is `done`.

| Task | Finding | Round | Gates 4 | Status | Commit | Note |
|---|---|---|---|---|---|---|
| 0 | inventory, branch | 1 | – | done | cb6326f | V1-V5,V7,V10 confirmed; V6/V9 carried forward |
| 1 | I1 | 2 | **yes** | done | f99b776 | |
| 2 | I2 (ledger primitives) | 2 | **yes** | done | 1f3eb98 | |
| 3 | I2 (catalog, CLI test) | 3 | **yes** | done | 9d2318f | |
| 4 | M3 | 3 | no (advised before app-shell Tasks 13 and 15: new `EngineEvent` variant) | done | d69bd47 | |
| 5 | M1 | 4 | no (advised before app-shell Tasks 15 and 26: new `EngineHealth` field) | done | db43860 | |
| 6 | I3 | 2 | no | done | fe36ed3 | manual third-party-editor check not exercised |
| 7 | M2 | 3 | no | done | de49afc | release twins run by hand |
| 8 | M9 | 4 | no | done | 9e81b92 | mutation check seen |
| 9 | M10 | 5 | no (advised before app-shell Task 31) | done | 550cd0f | behavioural test verified by mutation at merge |
| 10 | M15, M8 (HOME) | 2 | no | done | 3990b23 | one unreproduced CLI test flake seen once |
| 11 | M8 (helper, bundled dir), P6 | 3 | no (advised before app-shell Task 25) | done | f141341 | dist walk-through ok |
| 12 | M8 (confirm) | 4 | no | done | 9ea09a4 | |
| 13 | M7 | 5 | no (advised before app-shell Task 32: new `PluginInfo` field) | done | f6deb89 | |
| 14 | M5 | 6 | no | done | 826c338 | bound pinned by a peak-concurrency test after the worker's mutation showed the first test did not catch an unbounded spawn |
| 15 | M4 | 4 | no | done | bfd1bd0 | |
| 16 | M6 | 7 | no | done | 6d7ad48 | plan's 2^40 claim was wrong (ELOOP aborts the walk); canonicalize step in install untested |
| 17 | I4 | 5 | no | done | 45689a0 | mutation check seen |
| 18 | M17 (fuzz) | 6 | no | done | 8c2a2c6 | V6 answered: compressor recovers from NaN/inf bursts; plan test strengthened (block_len) |
| 19 | M17 (stress) | 6 | no | done | cbf4290 | bench numbers taken under load; smoke test mutation-checked at merge |
| 20 | M12 | 5 | no | done | 7cf90a4 | two mutation checks seen |
| 21 | M13 | 7 | no | done | 85b674f | plan's "once" test replaced; leak accepted + pinned |
| 22 | M14 | 6 | no | done | 4e3e657 | write-side assertion not exercised by the mutation |
| 23 | M16 (drift) | 8 | no | done | 3c9f855 | all 19 test names verified to exist; fuzz attribution not re-run (no clap-validator); post-plan fixes file not created |
| 24 | M16 (record), P1, P5, closure | 9 | no | done | fca6c65 | numbering of some final-review ids not verifiable; recorded as such |

## Log

(append below: `- <date> — Task N <status> at <commit>: <note>`)
- 2026-10-18 — Task 0 done at cb6326f: probes confirmed (V6 needs Task 18, V8 out of scope); inventory row for the fixture Gain corrected. Baseline rs-check green.
- 2026-10-18 — Round 2 merged (Tasks 1, 2, 6, 10) at 2059113; `mise run rs-check` green after the four merges (gated once, files disjoint). Task 6: manual third-party-editor check not exercised (no such plugin available). Task 10: `logs_do_not_need_a_home_directory` failed once on a first run, not reproduced (suspected stale binary); watch it.
- 2026-10-18 — Round 3 merged (Tasks 3, 4, 7, 11) at 919ee4d; merges clean (`apps/cli/tests/cli.rs` auto-merged); `mise run rs-check` green with no workers running. **Phase A (Tasks 1-3, the sub-project 4 gates) is done.** Workers saw load-related flakes on the shared target dir (`live::tests::a_starved_reader_is_exactly_one_underrun`, two CLI ledger tests) that passed on rerun; none reproduced in the clean gate.
- 2026-10-18 — Round 4 merged (Tasks 5, 8, 12, 15) at 6da1e3f; `mise run rs-check` green with no workers running. Phase A review (195b615..893e539): no critical issues. Important: (1) CLI test `a_plugin_command_leaves_a_running_apps_ledger_entry_alone` lacks `--scan-helper` and depends on a pre-built helper; (2) Task 7's release-profile tests do not run in the gate (decision 7); (3) `locate` loads a third-party plugin even when its ledger claim fails (fails open). Items 1 and 3 plus minor findings (stale lease sweep, `FolderCatalog::crash` doc warning) go to the "R4 fixes" worker below; the other minors are accepted/logged: shutdown-in-Drop can wait up to LOCK_PATIENCE; `flags.flush.store(false)` after a successful run could drop a racing request; Lease needs flock support; a clean CLI shutdown clears `unverified`.
- 2026-10-18 — Round 5 merged (Tasks 9, 17, 20 and the R4 fixes) at bb5dd30; `mise run rs-check` green with no workers running. R4 (3d4d6be, 0a0ee34): the CLI ledger test passes its own `--scan-helper` and asserts the unknown-plugin message; `locate` fails closed (`LocateError::Unusable`) when a third-party claim cannot be recorded; `open` sweeps stale lease files; `Lease::acquire` now takes the ledger lock so create+lock cannot interleave with the sweep (lock order: ledger lock, then non-blocking lease try_lock); `crash` doc warning. Task 9's worker skipped the behavioural red; the orchestrator removed the pre-check from `SlotControls::set_param` and `a_later_copy_that_cannot_take_the_change_stops_it_before_any_copy_moves` failed as it should (restored). Round-5 session-limit interruption: all four workers were relaunched from clean worktrees.
- 2026-10-18 — Round 6 merged (Tasks 13, 18, 19, 22) at 17094f1; `mise run rs-check` green with no workers running. Orchestrator mutation check on Task 19's smoke test (plugins removed from the graph) failed as it should (`left: 0, right: 6`), file restored. Task 13's worker saw a stale-artifact compile error in the shared target that cleared on rerun. Tasks 14 and 21 now start; 16 follows 14.
- 2026-10-18 — Round 7a merged (Tasks 14, 21) at cf81e62. `tests/catalog.rs` conflicted (both append tests); resolved by keeping both sides — the first resolution committed a misplaced `}` and was amended before the gate (the gate was never run on the broken commit). `mise run rs-check` green with no workers running. Remaining: 16, then 23, then 24.
- 2026-10-18 — Task 16 merged at d0eac3f; `mise run rs-check` green. Remaining: 23, 24 (documents).
- 2026-10-18 — Task 23 merged; gate green. clap-validator is not installed here, so the fuzz attribution in mise.toml says "per the 2026-10-17 ledger entry; not re-run". Remaining: 24.
- 2026-10-18 — Task 24 merged; all 25 tasks (0-24) and the R4 fixes are on fix/plugin-sdk-followups. Final gate below.
- 2026-10-18 — Post-plan decisions applied: decision 7 (release-profile block-contract tests run in CI, `fe4310b`, `mise run rs-test-release`) and decision 8 (a restart that leaves a placeholder is `PluginRestartFailed`, `c0fcf67`, merged at e119b84). Gate green before the merge into design/rust-rewrite.
