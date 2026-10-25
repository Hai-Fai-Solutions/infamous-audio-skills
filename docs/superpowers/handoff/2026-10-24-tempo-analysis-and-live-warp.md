# Handoff — sub-projects 6a (tempo analysis) and 6b (live warp)

Written 2026-10-24 by the controlling agent. Read this file first, then the two ledgers.
Everything is **local**: nothing in this handoff was pushed, except what the user pushed earlier
(`design/rust-rewrite` at 2ce2bdf with the specs and plans).

## 1. What exists and where

All paths are under `/home/chris/develop/hai-fa-solutions/`.

| Thing | Location |
|---|---|
| Main checkout | `infamous-audio-skills/` on `design/rust-rewrite` (contains sub-project 5, merged at 9388790) |
| 6a integration branch | `feat/tempo-analysis`, worktree `infamous-audio-skills-wt/ta-orchestrator` |
| 6a ledger (git-ignored) | `ta-orchestrator/.superpowers/sdd/progress.md`; reports `task-N-report.md`, reviews `task-N-review.md` |
| 6b integration branch | `feat/live-warp` (based on `feat/tempo-analysis` at a0b47f0, i.e. before SP5 was merged into it), worktree `infamous-audio-skills-wt/lw-orchestrator` |
| 6b ledger (git-ignored) | `lw-orchestrator/.superpowers/sdd/progress.md`; reports/reviews in the same folder |
| Task worktrees | `ta-NN` / `lw-NN`, branches `feat/tempo-analysis-task-NN` / `feat/live-warp-task-NN` (all merged ones can be removed with `git worktree remove`) |
| Plans / specs | `docs/superpowers/plans/2026-10-21-tempo-analysis/`, `…/2026-10-21-live-warp/`, `docs/superpowers/specs/2026-10-21-*-design.md` |
| Real rehearsal material (git-ignored, NEVER commit) | `infamous-audio-skills/samples/tes/` (whole old project, 905 MB) and `samples/tes-excerpt/rehearsal_{mono,stereo}_30s.wav` |
| Stretcher listening renders | `/tmp/stretch-listening/rehearsal_*` (may be gone after a reboot; the spike doc has how to rebuild) |
| Spike record | `docs/superpowers/spikes/2026-10-21-stretcher-listening.md` (on `feat/live-warp`) |

Method: subagent-driven development. Implementers: Sonnet (Haiku only for tiny mechanical edits).
Reviewers: Opus, with a scoped re-review after each fix round. Fix loop max 5 rounds, resume the
implementer for rounds 1-3. The controller never fixes code findings itself. Review packages:
`bash ~/.claude/plugins/cache/claude-plugins-official/superpowers/6.4.1/skills/subagent-driven-development/scripts/review-package <plan README> <BASE> <HEAD>`.
Gate per task: targeted tests + clippy `-D warnings` + `cargo fmt --check` + `cargo xtask arch-check`;
the full `mise run rs-check` (slow, 25+ min) is run on the integration branch between rounds.

## 2. Sub-project 6a — tempo analysis (`feat/tempo-analysis`)

Merged into `feat/tempo-analysis` (all reviewed by Opus):

| Task | What | Tip |
|---|---|---|
| 1-6 | mir librosa-0.11.0 port (STFT, mel, onset, tempo, DP tracker, `infamous_mir::beats::*`), domain tempo types | a0b47f0 |
| 0 | api inventory against merged SP5; gates green on the base (rs-check 1924 tests, desktop-headless) | bafa808 |
| 7 | `Project` holds `tempo` + `beat_grid` | 5429234 |
| 8 | tempo commands (no-op correction = no event/undo step) | 4dc302f |
| 10 | storage format 3 + `analysis/tempo.json` (untrusted-file hardening, FIFO/regular-file check, 8 MiB cap, `MAX_TEMPO_FRAME` 2^40) | 90de893 |
| 9 | `TempoAnalyzer` port + analysis job (carry grid across undo/redo, user cancel -> `TempoFailed`, retry only on a different key) | a15198f |
| 11 | `FileTempoAnalyzer` (block-wise mix, 3 h song = 61 s, 63 MB) | 7a2ebaa |
| 12 | ui-kit grid lines/bar ticks/snapping/curve geometry (`snap_outcome(..., span)`) | 92412b8 |
| 13 | `BeatGridOverlay`, `TempoCurve`, `Ruler` bar labels | 1f2e792 |

**In flight when this was written — Task 14 (desktop tempo model, pump 2 s wait, snapping):**
branch `feat/tempo-analysis-task-14` (worktree `ta-14`), first commit 85b2c58 reviewed by Opus
(spec ❌: 1 Critical, 5 Important — full list in `ta-orchestrator/.superpowers/sdd/task-14-review.md`).
Fix round 1 was being done by implementer agent `a423ddb904346aecf` (uncommitted edits in `ta-14`
when this file was written). See section 5 for the exact state at hand-over.

Remaining for 6a after Task 14:
- **Task 15** `desktop`: tempo controls, overlay, curve lane, transport (needs 13, 14). Notes: root must set `EditorState.alt` from `modifiers.alt()` before every `commands_for` (loop drags too); `position_label`/`grid_beats` must be cached (Task 14 fix); the UI may offer an "Analyse again" action (a failed/cancelled key is only retried when the key changes); the hover label/overlay perf notes; failure text expected bare.
- **Task 16** headless walk, docs, final algorithm + whole-branch review (Opus, most capable model). The headless walk runs in debug under rs-check and its `until` stops after 10 s — may flake. The rehearsal golden is intentionally absent from the repo: the review must use `samples/tes-excerpt/` by path.
- Seam reviews after rounds 6 and 9 (tracker↔goldens, key↔storage↔job, snap↔editor) per the plan README.
- **Follow-up (mir):** `analyse` runs the tempogram twice (estimate_tempo, then track_beats re-runs it). Split the tempogram from the prior pick and pass the sum to the tracker — bit-identical output, 3 h goes 61 s -> ~41 s. Update spec §4/§7 timing (spec says ~30 s).
- **Follow-ups** (deferred minors are listed in the ledger): Task 13 N1 (hover pointer clear untested), N2 (`draw` copies the polyline per draw — fix by borrowing or caching); Task 10 FIFO swap race (needs non-blocking open), stale comment `session/tempo.rs` "Never refused" (a downbeat > 2^40 now returns `AppError::Project(DownbeatOutOfRange)`); Task 9 N3 (`cache_dir` errors swallowed -> a read-only project never gets a tempo, no status), tests for result-between-undo-and-redo and `is_preparing` epoch; Task 7 minor docs/tests.
- Final: whole-branch Opus review, `mise run rs-check` + `mise run desktop-headless`, report with the "Rulings I made" list (all `Ruling:` lines in the ledger).

## 3. Sub-project 6b — live warp (`feat/live-warp`)

Merged into `feat/live-warp` (reviewed, all `mise run rs-check` green at d604618; later merges tested
with targeted suites only):

| Task | What |
|---|---|
| 1 | stretcher listening spike -> record. **Verdict not given by the user**: ruling = Signalsmith stays the default (provisional); both are implemented and selectable per project. Renders for listening were in `/tmp/stretch-listening/`. |
| 9 | `domain`: `PracticeSettings`, `Speed`, `SteadyTempo`, `Semitones`, `SmoothingMethod`, `JitterTolerance`, `StretcherKind` (default Signalsmith), `WarpMap` |
| 15 | stretcher port (`application::stretch_ports`), crate `crates/adapters/stretch-ffi` (the ONLY crate with `unsafe`, by the user's choice), Signalsmith adapter `crates/adapters/stretch` |
| 16 | Bungee adapter. Limits: speed 1/8..=4, pitch 0.5..=2, rates 8k..768k; prefill/reset cost 2-10 ms per stem (engine must not do it on the audio thread); delay = input/speed + output |
| 2 | smoothing goldens from v0.11.0 (`crates/beat-smoothing/tests/fixtures`, incl. `tes_old` from the user's private project's beat times) |
| 3-8 | `crates/beat-smoothing`: frame + shared suite (3), Spline (4), Whittaker-Eilers (5), LOWESS hand-written (6), Savitzky-Golay (7), Kalman+RTS (8) |

Tip of `feat/live-warp` when written: 8fde409 (Task 4 merge). `feat/live-warp` does NOT yet contain
sub-project 5 or 6a Tasks 0, 7-14.

Remaining for 6b:
- **Smoothing clean-up commit** (queued, not started): widen the shared `SEEDS` 1..=10 to 1..=40 and re-measure every method's limits; make `robust: bool` in the suite `Limits` a 3-way `{No, WithWeights, OnItsOwn}` (Tasks 6 and 8 are only tested with slip weights); add a tempo-step case for all methods; sweep deferred minors; update spec §4 timing; then the **whole-crate Opus seam review** of `beat-smoothing` and `third_party/splinefit`, then `mise run rs-check`.
- **Merge `feat/tempo-analysis` (6a, after it is finished) into `feat/live-warp`**, then run 6b **Task 0** (api inventory for 6a's real names), and continue: Tasks 10, 11 (storage format 4), 12 (`WarpPlan`), 13 (practice commands), 14 (as-heard exports + verify), 17 (engine real-time warp stage), 18 (offline warp + desktop verify), 19 (desktop wiring + fallback), 20 (UI), 21 (headless walk, docs, final review). The plan README has the schedule and the dependency table.
- **Carry into briefs** (from the 6b ledger "FOR TASK 17/19"): Bungee prefill/reset cost off the audio thread; `source_frames >= 1` (blocks < 4 frames at rate 0.25); clamp the gliding pitch to [0.5,2] and speed to [1/8,4]; playhead delay = input/speed + output (Bungee ~202 ms @48k speed 1, Signalsmith total 5760 @48k); `FakeStretcher` in application must follow the port rules (prefill forgets all history first; reset forgets without allocating); `Quality` ignored for Bungee. LOWESS is documented as unsuitable for sudden tempo changes (spec §4 row) — the UI should warn. Spline can silently fall back to Whittaker-Eilers (see section 4).

## 4. Decisions waiting for the user

1. **`unsafe` outside `stretch-ffi`:** the vendored, patched `third_party/splinefit` (Spline method) contains `unsafe` in 6 files; `xtask` has `Layer::Vendored` + an exact `unsafe_scan` allow-list. Alternative: drop the vendored library and write our own fit (loses exact old-curve parity). Proceeding with the vendored copy until told otherwise.
2. **Silent Spline -> Whittaker-Eilers fallback:** a caller cannot tell which method answered (and Whittaker uses weights, the spline ignores them). Recommended: return the method used and show a note in the UI; plan it into 6b Task 12.
3. **Stretcher default:** Signalsmith (provisional). The user can listen (`/tmp/stretch-listening/` or rebuild from the spike appendix) and flip `StretcherKind::default()` with a one-line change (6b Task 9's file).
4. **Real audio in the repo:** the user said NOT to commit the rehearsal excerpt. The rehearsal golden for the beat tracker is therefore absent; reviews use the local files by path.
5. **Pushes:** nothing is pushed. `feat/tempo-analysis`, `feat/live-warp`, all task branches and `~/develop/knowledge-base-ai` commit f115842 are local. Ask before pushing.
6. **Upstream bug reports** for the two `splinefit` bugs (pivot < EPSILON skip, Part-1 -> Part-2 fall-through) are not filed; they are described in `third_party/splinefit/NOTICE.md`.
7. **Global side effects:** an implementer installed the rustup `nightly` toolchain + `miri` component (nothing in the repo depends on them; `rustup toolchain uninstall nightly` removes it). 3 Dependabot alerts on `main` (1 high, 1 moderate, 1 low) are untouched.

## 5. State at hand-over (filled in last)

See the "STATE AT HAND-OVER" section appended below.
