# Review — sub-project 6b (live warp), Task 2: smoothing goldens from v0.11.0

Commit reviewed: e04a72c (d604618..e04a72c), worktree lw-02.

**Spec: ✅  Quality: approved** (one Important follow-up that lives in another task's text)

## Verified

- **Faithful to v0.11.0.** `git show v0.11.0:src/infamous_audio/domain/beats.py`: `TRACKER_JITTER_SECONDS = 0.012`;
  `smooth_beats(times, jitter=TRACKER_JITTER_SECONDS)` = `UnivariateSpline(np.arange(n), times, k=3, s=n*jitter**2)(index)`.
  The script imports both from `src/` and calls `smooth_beats(times)` unchanged.
- **Inputs match what Rust feeds.** times are seconds (mir goldens: `beats` frames × hop / sr; tes: saved seconds),
  index implicit 0..n (Task 4 builds the same), jitter 0.012 recorded. The JSON keys are exactly `{sr, times, smoothed, jitter}`, which Task 3's `golden()` helper reads.
- **Determinism.** Rerun in a fresh `git worktree add … v0.11.0` with the README command (resolved Python 3.11.17, numpy 2.4.6,
  scipy 1.17.1, librosa 0.11.0, the same as the README says): the 5 non-private files are **byte-identical**. I could not rerun tes_old because its source is private and not on disk. The tes input uses no RNG, so it cannot change the synthetic files.
- **Independent recompute** (scipy 1.17.1, `UnivariateSpline(k=3, s=n·0.012²)` on each file's `times`): `array_equal` to
  `smoothed` for **all six** files, tes_old included (max diff 0).
- **Floats round-trip exactly.** `json.dumps(json.loads(raw)) == raw` for every file. Python writes the shortest repr.
- **Synthetic cases are real.** drift: the smoothed tempo runs from 118.1 to 126.6 BPM (first and last 16 beats), and the residual RMS is 12.00 ms, the bound (ssr/(nσ²) = 0.999).
  slips: largest residuals sit at beats 170 and 50, with 120 in the top four (the spline bends towards slips, which is v0.11.0 behaviour and matches Task 4's `(Spline, 0.010, false)`).
- **Coverage note.** For click_120 and drums_100, ssr/(nσ²) = 0.015 and 0.018. FITPACK satisfies `s` with no interior knots there, so they only test the plain cubic fit.
  ramp, both synthetic files and tes_old (ssr/(nσ²) = 1.000) test knot placement. That is enough for Task 4.
- **Privacy.** tes_old holds only `sr`, `times`, `smoothed` and `jitter` (635 beats). There are no paths, user names or audio in the JSON, README, script or task text.
  The README names the project "tes" (~213 s, ~181 BPM) and says it is private. I find that acceptable, given the user was told.
- **README.** Versions, date, command, "never regenerate with another SciPy version" and the per-file table are all accurate. The beat counts match.
- **Naming.** The files are named `{click_120,drums_100,ramp_100_130,tes_old,synthetic_drift,synthetic_slips}.smooth.json`, as the corrected brief says.

## Findings

1. **Important — Task 4 cannot see `tes_old`.** `docs/superpowers/plans/2026-10-21-live-warp/task-04-spline.md:34` still lists
   `"rehearsal"`. `golden()` returns `None` for a missing file, so Task 4 would silently skip the only real-world and largest golden.
   The brief was corrected in task-02 but not where the golden is used. Replace `"rehearsal"` with `"tes_old"` in task-04 (orchestrator, or as a fix-up of this task).
2. **Minor — the task text is out of step with itself.** In `task-02-smoothing-goldens.md:20-75`, the Step 1 script block is still the old one: it loops over `"rehearsal"`,
   reads no third argument and has no asserts. Step 2 (`:82-84`) now passes `<tes>/beats.json`, which that script would ignore.
   Either replace the block with the committed script or say "see the committed `capture_smoothing.py`".
3. **Minor — dead branch.** `crates/beat-smoothing/tests/fixtures/capture_smoothing.py:35` has `expected is None or …`. No value in
   `EXPECTED_BEATS` is `None`, and `EXPECTED_BEATS[name]` (`:34`) raises `KeyError` first. Drop `expected is None or`.
4. **Minor — the cleanup step fails as written.** `uv run` inside the v0.11.0 checkout rewrites its `uv.lock`, and the copied script is
   untracked. So `git worktree remove /tmp/ia-v0110` (task-02 `:85`, implied by README `:23`) refuses, and `--force` is needed.
   The versions it resolved still equal v0.11.0's lock entries.
5. **Minor (note only) — a possible 1-ULP difference.** Unless serde_json's `float_roundtrip` feature is enabled, its default float parser can be off by 1 ULP.
   That is about 1e-16 s, irrelevant at Task 4's 3 ms tolerance. Nothing to do.
