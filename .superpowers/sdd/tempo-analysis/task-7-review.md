# Task 7 review — sub-project 6a (tempo analysis): `Project` tempo settings, beat grid, analysis inputs

Commit reviewed: `b5e2795` (range `bafa808..b5e2795`), worktree `ta-07`.

**Spec compliance: ✅** · **Quality: approved** (minor findings only)

## Verification

- `cargo test -p infamous-domain -p infamous-adapter-storage` on a scratch copy: domain 110, storage 79 pass.
- `cargo clippy --all-targets -D warnings` (both crates) clean; `cargo fmt --check` clean; `cargo build --workspace --all-targets` clean (the only `ProjectParts { … }` literals are `convert.rs:369` and `Project::parts`).

## Interfaces (brief vs. code)

All present with the brief's signatures: `ProjectParts.tempo/beat_grid`, `tempo()`, `set_tempo()` (UnknownStem, nothing changed on refusal), `beat_grid()`, `set_beat_grid()`, `TempoInputs { ready, waiting }` (+ `Debug, Clone, PartialEq, Eq, Default`, exported from `lib.rs`), `tempo_inputs()`, `analysis_key(algorithm)` (`None` when `ready` empty), `remove_stem` drops the exclusion, `restore` checks exclusions (shared `check_exclusions`), `convert.rs` literal with defaults. `new`/`from_graph` use defaults.

## Semantics checked

- **Dirty / undo of a grid.** `SessionHandler::is_dirty` is `saved != project` (PartialEq). The grid being part of `PartialEq` is *required*: spec T12 says "a finished analysis is not an undo step **but marks the project as having unsaved changes**", and Task 9's `a_result_makes_the_project_dirty_but_is_no_undo_step` relies on it. Not being an undo step is the session's job (no `history.record` on the result — Task 9), exactly like `StemPrepared` (`import.rs:356-372`, `prepared` is also inside `PartialEq`). So installing a grid dirtying the project is correct, not a finding.
- **Snapshot carries the grid**: `Project: Clone`, history snapshots are whole-project clones, `apply_project` installs the snapshot as is (only ids and plugin states are fixed up), so an undo of a factor change restores the grid whose key matches `analysis_key` again — tested (`a_clone_carries_the_grid_so_an_undo_brings_it_back`). See finding 1 for the spec/plan tension.
- **Exclusions**: `BTreeSet` (no duplicates); removed stem → no stale id (tested, incl. full equality); stems added later are included by default (T3) — untested (finding 4); all excluded / empty project → empty inputs, `None` key (tested).
- **Muted stems** count as inputs (T3 "all stems summed", T9 reads the raw `cache/`); tested.
- **Key**: built by `AnalysisKey::new`, which sorts the cache keys (Task 6); factor included (tested `f0`→`f1`). Same audio imported twice gives `…|ka|ka`, consistent with summing both.
- **NaN**: `BeatGrid::new` refuses non-finite estimates, so `Project: PartialEq` with an `f64` inside cannot become non-reflexive.

## Mutants (12 run on a scratch copy, all killed)

| # | Mutant | Killed by |
|---|---|---|
| 1 | `tempo_inputs` ignores exclusions | `an_excluded_stem_is_not_an_input`, `all_stems_excluded…` |
| 2 | `remove_stem` keeps the stale exclusion | `removing_a_stem_takes_it_out_of_the_exclusions`, `settings_equal_to_the_default…` |
| 3 | key built with factor 0 | `the_key_follows_the_ready_inputs_and_the_factor` |
| 4 | `parts()` drops the grid | `tempo_and_grid_survive_parts_and_restore` |
| 5 | `restore` skips the exclusion check | `restore_refuses_an_excluded_stem_that_does_not_exist` |
| 6 | `set_tempo` skips the check | `an_unknown_excluded_stem_is_refused_and_changes_nothing` |
| 7 | key `Some` with no ready input | `all_stems_excluded…`, `the_key_follows…` |
| 8 | `restore` drops the settings | `restore_refuses…`, `tempo_and_grid_survive…` |
| 9 | muted stems left out | `a_muted_stem_is_still_an_input` |
| 10 | `set_tempo` stores before checking | `an_unknown_excluded_stem_is_refused_and_changes_nothing` |
| 11 | exclusions only drop *waiting* stems (excluded ready stem still in `ready`) | only `all_stems_excluded…` |
| 12 | `restore` drops the grid | `tempo_and_grid_survive…` |

Survivors: none. "Grid not cloned on snapshot" cannot be expressed as a mutant (derived `Clone`); covered by 4/12 and the clone test.

## Findings

### Critical
None.

### Important
None.

### Minor

1. **Spec vs. plan tension on undoing the grid (for the orchestrator, not the implementer).** Spec §2 (`docs/superpowers/specs/2026-10-21-tempo-analysis-design.md:106-107`) says `beat_grid` is "never undone"; the plan (task-07 header, Task 9 `undoing_the_factor_brings_back_the_grid_that_belonged_to_it`, Task 16 walk) deliberately lets snapshots carry it. The code follows the plan, which is the better behaviour (no re-analysis after undo). Consequences to keep in mind for Task 9: (a) undoing an edit made *before* a result arrived drops that newer grid (key goes stale → the pump re-analyses; harmless); (b) `History::end_gesture` (`crates/application/src/history.rs:41-43`) compares `before != current`, so a result landing mid-gesture turns a no-op gesture into an undo step whose undo only removes the grid — contrary to T12. Same pre-existing behaviour as `StemPrepared`. Suggest the spec line be amended to "carried by snapshots" and Task 9 be told about (b).
2. `crates/domain/src/project.rs:802` — `use crate::{TempoFactor, TempoSettings as Settings};` sits in the middle of the tests module, and the alias is unnecessary (`use super::*` already brings `TempoSettings`, `AnalysisKey`, `BeatGrid`). Move it to the module's import block at `:782-788` and drop the alias; the tests then read like the brief (`TempoSettings::default()`).
3. `crates/domain/src/project.rs:226-229` (`restore` doc) and the `ProjectParts` doc (`:55-59`) list the invariants `restore` checks but not the new one (every excluded stem must exist). `check_exclusions` (`:274`) has no doc line while its private neighbours (`counter_above`) do.
4. Test gaps (no surviving mutant, but the rules are only covered indirectly): `an_excluded_stem_is_not_an_input` (`:397`) only checks `waiting`; an excluded *ready* stem leaving `ready` and the key (mutant 11) is caught only by the combined all-excluded test. No test that a stem added after an exclusion is an input (T3 default), nor a two-ready-stem key through the project (ordering lives in Task 6's tests).
5. Process: implementation was written before the tests (red run was a stand-in with exclusion removal disabled, no compile-red for the new API). The mutant run above makes up for it; no action needed.
