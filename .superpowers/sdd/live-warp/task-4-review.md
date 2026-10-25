# Task 4 review — sub-project 6b (Live Warp), `beat-smoothing`: Spline (`splinefit`)

Commit 53c1988 on `feat/live-warp-task-04` (base 9a0a818). Worktree `lw-04`, read-only. All experiments
ran in scratch copies outside it (registry `splinefit 0.4.1`, plus an instrumented copy).

**Spec compliance: ❌** (a 3-hour grid can still hang at the default σ; the guard returns RMS 0, not RMS = σ (spec §4 table, L4))
**Quality: not approved** (the guard does not fix the root cause; the fix is two lines in splinefit)

## What I verified

- `cargo test --release -p infamous-beat-smoothing`: 18 + 5 + 11 tests pass.
- Golden agreement: the six goldens are read, a missing one fails, and the 3 ms bound holds with the
  reported margin (1e-14 to 6e-13 s). The detrend (first time plus the line through the ends) gives the
  same knots and residuals, because a line is in the spline space. So the goldens still match.
- `sigma * 1.001`: correct. FITPACK accepts |fp − s| < 0.001·s, so the RMS may be up to about 0.05 % over σ.
- `n < 4` gives `TooFewBeats`. The frame already checks this. The method's own check stops a panic in
  `jitter` (`third[0]` on an empty vector) if the method is called directly. No test covers that.
- `=0.4.1` is pinned, MIT OR Apache-2.0. It pulls in `csv`, `serde`, `serde_json` and `spliny`. The crate
  has `crate-type = ["cdylib","rlib"]` and an `unsafe extern "C" curfit_`. That is allowed: `unsafe` is
  forbidden only in our crates. Attribution is present.
- Slot discipline: the edits sit only in the Task 4 slots (`mod spline;`, the arm, `CASES`, the dependency
  line), plus the root workspace dependency, `Cargo.lock` and the corrections section of the task file. OK.
  One small thing: the arm comment was changed to `// Task 4 (Spline)` instead of being kept word for word. Harmless.

## The hang: root cause (from reading and instrumenting the splinefit source)

Two places where the port differs from Fortran FITPACK cause **both** faults the implementer saw. Real
FITPACK (SciPy `UnivariateSpline`) handles the same inputs without trouble.

1. **Hang: `dierckx.rs:884` and `:961`** (`fpcurf`, Givens loop): `if piv.abs() < f64::EPSILON { continue; }`.
   Fortran has `if (piv.eq.0.)`. When the fit nearly interpolates, a coefficient whose only support is a
   tiny pivot (about 1e-18) is skipped. The diagonal becomes exactly 0, `fpback` divides by 0, and every
   `fpint` becomes NaN. `fpknot` then finds no interval, because `fpmax < NaN` is false, and returns
   without adding a knot (`:262`, a check the port added). `n` stops growing and `fp` stops changing, so
   `nplus` doubles every outer pass (`:1000`). The knot loop then makes about 2³¹ calls that do nothing,
   each costing O(nrint): effectively a hang of hours. In a debug build `nplus * 2` overflows i32 and
   **panics** instead.
   - Instrumented, drift seed 12 at 1 ms: at n = 183 the smallest diagonal is 0, and all 21 intervals that
     contain data are NaN. With `piv == 0.0` the same fit returns in 5 ms with RMS 0.9999 ms. SciPy
     returns 185 knots and no warning.
2. **Give-up: `dierckx.rs:985`**: in Part 1, `if fpms.abs() < acc { break 'outer; }` falls through into
   Part 2. Fortran jumps to the end (`go to 440`). Part 2 then starts with f(p = ∞) > 0, drives p toward
   0 for 20 iterations, and returns ier = 3 ("s too small"). Drift seed 24 at 12 ms: Part 1 had already
   reached fp = s·1.00065, which is within tolerance. SciPy returns that curve (one interior knot, RMS
   12.0039 ms) with no warning. The retry at 0.97σ gives a **different curve from v0.11.0** on such inputs.

## Fuzzing (child processes under `timeout`; the guard and the retries active, exactly as in `spline.rs`)

| campaign | cases | result |
|---|---|---|
| broad: n 4..40k, σ 1e-6..1, jitter 1e-6..0.3, offsets to 1e5, 1 µs spacing, near-duplicates, slips, steps, missed beats | 600 | 0 errors that were not expected, 1 ERR (n=100, σ 5 µs, "s too small"), 11 over 5 s (see speed), **1 hang** |
| realistic: n ≤ 3000, σ 5–30 ms, jitter 0–60 ms, the 9 kinds | 3000 | all OK (646 returned unchanged) |
| targeted near the guard (σ 0.25–3× the local jitter, uneven jitter) | 2500 | all OK |
| large: n 10k/20k/40k, σ 5–30 ms | 72 | **2 hangs**, 66 OK, 4 unchanged |

**A hang despite the guard, at the defaults:** 40 000 beats at about 120 BPM with a ±5 % tempo wobble
(period about 125 beats), 12 ms jitter, **σ = 12 ms**. The guard does not fire (σ ≥ 0.3·jitter). The
registry `splinefit` had not returned after **900 s** (killed). It reaches the NaN no-knot state at
n = 1287, the same for amplitudes 5 %, 10 %, 20 %, 30 % and 50 %. With the `piv == 0.0` patch it returns
in **0.24 s** (RMS 0.9999σ). SciPy takes 0.6 s (2224 knots). So "σ far below the jitter" is not the
condition. The condition is a near-singular local fit, which long grids hit even at σ ≈ jitter.

**Speed (single thread, release):** the 40k suite test passes only trivially. Its 4 ms jitter at σ = 12 ms
means a single cubic polynomial fits, in 0.02 s. With slips or missed and double beats, 40k beats take
**24 s** (10 % slips) and **52 s** (3 % missed/double beats, 23 k knots). SciPy is just as slow (50.8 s,
23 244 knots), so this is FITPACK itself (O(m · knots)), not the port.

## Findings

1. **Critical — the guard does not prevent the hang** (`crates/beat-smoothing/src/spline.rs:16`, `:36`).
   A 40k-beat grid with a ±5 % tempo wobble at σ = 12 ms (the default) hangs (> 900 s) inside `splinefit`.
   The root cause is the port's `EPSILON` pivot skip (`splinefit-0.4.1/src/dierckx.rs:884/961`) combined
   with a `fpknot` that adds no knot and the `nplus` doubling (`:262`, `:1000`). It has nothing to do with
   the σ/jitter ratio. The module doc ("no hang … from 0.15 times the jitter up") is wrong.
   **Recommendation: (c) vendor/patch `splinefit`**, with a (b)-style backstop inside it:
   - `piv == 0.0` at `:884/:961` (as in Fortran);
   - `return` at `:985` (Part 1 within tolerance skips Part 2, as in Fortran `go to 440`);
   - a backstop: if `fpknot` adds no knot, or `fp` is not finite, stop and return an error (ier = 1-like)
     instead of looping; use saturating `nplus`.

   Then delete `JITTER_FLOOR` and `jitter()`. Keep `RETRY_SHRINK` only as an error path, or drop it.
   Report both bugs upstream (harbik/splinefit) and go back to the crate once a release fixes them.
   Vendoring is a `[patch]` or path crate plus a licence note (MIT/Apache, same as now); `cargo deny`
   stays green. (a) is shown insufficient above. (b) as an outer limit alone is impossible without
   threads: the library has no cancel or iteration knob. A watchdog thread cannot kill a running
   computation, and leaking a spinning thread is not acceptable. (d), an own FITPACK-style fit, is a lot
   of work to match v0.11.0 to 1e-13. A Reinsch/penalised spline is a different curve, which breaks L4's
   "the v0.11.0 curve" and the goldens. Not for the default.
2. **Important — "return the beats unchanged" breaks the contract and gives a cliff** (`spline.rs:34-38`).
   Spec §4: the Spline sets "RMS = σ directly". Below 0.3 × the estimated jitter the user gets **no
   smoothing at all** (RMS 0). Just above the threshold they get a spline with RMS = σ. On real material
   the goldens estimate 1.8–5.3 ms of jitter, so the threshold (0.5–1.6 ms) is far below the app's 5–30 ms
   and invisible. But a sloppy tracker (more than about 16.7 ms of jitter at σ = 5 ms) silently gets raw
   beats, and nothing tells the user. This goes away with Finding 1's fix (the patched fit handles σ ≪
   jitter: seed 12 at 1 ms gives RMS = σ). If any fallback stays, it must be documented in the method's
   doc and in the UI.
3. **Important — the "s too small" retry changes the curve against v0.11.0** (`spline.rs:19`, `:55-66`;
   the test `spline_goldens.rs:72-81`). For inputs like drift seed 24 at 12 ms, SciPy and v0.11.0 return
   the Part 1 curve (one knot). The port gives up, and the retry at 0.97σ produces a tighter fit with more
   knots. That is a port bug (`dierckx.rs:985`), not FITPACK behaviour. The test therefore pins a
   workaround, and its comment ("SciPy returns the last curve with a warning") is wrong: SciPy gives no
   warning there. After the patch, assert the golden-like curve instead.
4. **Important — the 40k speed test proves nothing for the spline, and real long grids take 25–50 s**
   (`tests/suite.rs:288-308`). The test grid has jitter 4 ms below σ = 12 ms, so the polynomial is
   returned at once. With slips or missed beats FITPACK needs about 20 k knots: 24 s and 52 s on 40k beats
   (SciPy matches). Add a 40k drift-with-slips case for the spline with a stated limit. Make sure the
   analysis job runs smoothing off the UI thread and can be cancelled. Or, in the vendored copy, cap
   `nest` (for example m/4) so a fit that needs that many knots stops with ier = 1 and falls back.
   Surface this to the orchestrator as a planning risk for the Task 12 "a long grid plans quickly" test.
5. **Minor — the hang regression tests cover only the case the guard was tuned on**
   (`spline_goldens.rs:52-68`, drift seeds at 0.5–1.2 ms). Add the 40k wobble case
   (`period = 0.5·(1 + 0.05·sin(0.05 i))`, jitter 12 ms, σ 12 ms), run in a child process or thread with a
   deadline so that a regression fails instead of hanging CI.
6. **Minor — mutants that survived** (15 run; 10 caught):
   - `JITTER_FLOOR` 0.3 → 0.15;
   - 0.6745 → 1 in `jitter` (a 1.48× change in the threshold);
   - `<` → `<=` at `:36` (equivalent);
   - slope `/(n−1)` → `/n` (equivalent: any line is in the spline space);
   - slope → 0 (detrend removed; only the far offset needs `start`, and that one is caught);
   - `n < MIN_BEATS` → `n < 1` at `:31`: a direct `smoother(Spline).smooth(&[a,b,c], …)` then **panics**
     on `third[third.len()/2]` (`:87`). Add a direct-call test for n = 0..3.

   The threshold mutants matter only while the guard exists (see Finding 1).
7. **Minor — debug builds panic instead of hanging** (`dierckx.rs:1000`, i32 overflow on `nplus * 2`).
   The suite's debug runs would turn a regression into a panic inside an analysis job. This is covered by
   the saturating fix in Finding 1.
8. **Minor — style.** `index.clone()` and `residual.clone()` on every retry (`spline.rs:56`) cost up to
   5 × 2 × n copies. That is fine, but the API takes `Vec` by value, so cloning only on the retry path is
   simple. The comment "Over 86 inputs … no hang … from 0.15" (`:14-15`) states a guarantee that does not
   hold. The task-file corrections are good, honest and complete apart from the root cause.

## Mutants run (scratch copy, `cargo test --release`)

guard off ✔ killed · guard 0.15 ✘ survived · guard 1.0 ✔ · no retry ✔ · retry → 0.5 ✔ · no detrend ✘ ·
no start offset ✔ (odd_tolerances) · slope /n ✘ · median → max ✔ · no √20 ✔ · 0.6745 → 1 ✘ ·
`<` → `<=` ✘ (equivalent) · n<4 check removed ✘ · wrong sign in the third difference ✔ · shrink ignored ✔
