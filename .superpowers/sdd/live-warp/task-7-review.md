# Task 7 review — sub-project 6b (Live Warp), `beat-smoothing`: Savitzky–Golay

Reviewed: `9a0a818..f4e7f8b` on `feat/live-warp-task-07` (worktree `lw-07`, untouched; all
experiments in a scratch copy). Gate re-run: `cargo test --release -p infamous-beat-smoothing`
26 + 11 green, clippy `-D warnings` clean.

**Spec compliance: ✅** — **Quality: approved once finding 1 is fixed** (one blank line).

## Independent verification

- **Coefficients** `coefficients(w)` for every odd w 3…65 against `scipy.signal.savgol_coeffs(w, 2)`:
  worst difference 5.9e-15.
- **filter vs `savgol_filter(..., mode="interp")`** on 15 noisy vectors (n 4…200, w 3…65, n == w,
  n == w+1, offsets 0…1e5): interior and both edges agree to ≤ 2e-13 at small offsets.
  At 1e5 s offset SciPy differs by 1.5e-9; an exact rational (`Fraction`) least-squares
  reference shows the Rust code is within 1.46e-11 (= 1 ulp of 1e5) and SciPy is the one
  losing precision. The centre-relative claim in the doc comment holds.
- **Measured limits reproduced exactly** (seeds 1..=40): worst interior 0.0134, full 0.0146,
  worst RMS 0.0051, mean RMS 0.0029. Limits 0.02 / 0.022 / 0.0045 have ~35–50 % margin and
  `mean_rms` is far below Every beat's 0.012.
- **Small n through the frame** (n = 4…8 at 1e5 s): no panic, finite; n = 4 gets window 3, which is
  the exact identity (`[0, 1, 0]`, and a quadratic through 3 points) — correct, not a bug.
  `filter` for n = 0…7 × window {0,1,2,3,4,65} never panics (unit test + own check).
- **Cost:** 40 000 beats, all 32 candidate windows: 31 ms release. O(n·w) per window as documented.
- **Window selection:** `best_odd_window` is used as specified. Chosen vs oracle (best against
  truth) for seeds 1–10: chosen 15/17/31/41 on seeds 10/8/1/6 where the oracle is 65 (RMS 0.0049 vs
  0.0019 on seed 10). That comes from the shared σ-matching rule (L4): an SG fit's residual on pure
  noise is σ·√(1−c₀) < σ, so "residual closest to σ" lands wherever the per-seed sample noise
  happens to cross it. Not a defect of this task; noted for whoever tunes `calibrate` later.

## Mutation testing (17 mutants, lib + suite, `--release --no-fail-fast`)

| # | Mutant | Result |
|---|---|---|
| M1 | identity (`times.to_vec()`) | killed (suite drift, raw-output) |
| M2 | sign flip on the last coefficient | killed (8 tests) |
| M3 | `15k²` → `16k²` | killed (5 unit tests) |
| M4 | chosen window + 2 | **survived** (see finding 4) |
| M5 | window always 3 | killed (suite drift: mean RMS) |
| M6 | no edge fit (edges = input) | killed (drift, noisy-edge test) |
| M7 | zero padding at edges | killed (6 tests) |
| M8 | left edge evaluated one position right | killed |
| M9 | right edge evaluated one position left | killed |
| M10 | edge evaluated at unscaled x | killed |
| M11 | order 1 everywhere (mean + linear edges) | killed |
| M12 | edges linear only | killed |
| M13 | ignore offset: raw convolution, not centre-relative | **survived** (even with the 1e5 test tightened to 1e-10) |
| M14 | ignore offset in edges: raw y, x = j | survived at 1e-8; killed if `a_parabola_far_from_zero_passes_unchanged` is tightened to 1e-10 |
| M15 | interior slice one short | killed |
| M16 | edge fit over h+1 values | killed |
| M17 | max window not capped by n in `smooth` | survived — equivalent mutant (`filter` caps again; ties pick the smallest) |

The tests have real power on every behavioural mutant. The survivors are precision-only (M13/M14,
≈1 ns at 1e5 s), equivalent (M17), or a ±1 step in the knob (M4). The red run was weak (the
implementer says so), but the final suite makes up for it.

## Findings

### Critical
None.

### Important
1. **The blank line between the Task 7 and Task 8 slots in `CASES` was deleted: Task 8 will hit a
   textual merge conflict.** `crates/beat-smoothing/tests/suite.rs:76-77` — the closing `},` of the
   SavitzkyGolay `Limits` is now directly followed by `// Task 8 (Kalman): …`. I reproduced it: base
   `9a0a818` + a simulated Task 8 slot fill, merged with f4e7f8b → `CONFLICT (content) in suite.rs`.
   With the blank line restored, the same merge (and a simulated Task 6 merge) is clean. The brief
   and the file's own doc say "keep the blank lines around it". Fix: add an empty line after
   `    },` at suite.rs:76.

### Minor
2. `crates/beat-smoothing/src/savgol.rs:15` — `MAX_WINDOW.min(fitting_window(MAX_WINDOW, n))`: the
   outer `min` does nothing (`fitting_window` already returns ≤ `MAX_WINDOW`). Just
   `fitting_window(MAX_WINDOW, times.len())`.
3. `crates/beat-smoothing/src/savgol.rs:165-171` — `a_parabola_far_from_zero_passes_unchanged`
   allows 1e-8, while the real error is ~1e-11. At that tolerance the centre-relative edge fit (the
   doc comment's precision claim at savgol.rs:53-54) is not tested (M14 survives); 1e-10 kills M14.
   M13 (raw interior convolution) survives anyway, which is fine: it costs ~1 ns.
4. Nothing pins *which* window is chosen (M4 survives). A small unit test with a hand-built `fit`,
   like calibrate's, isn't needed for SG; optionally one assertion that the chosen window's
   residual is the closest to σ among the candidates on `drift(1)`. Low value; optional.
5. No SciPy golden. Edge correctness is pinned only by the parabola tests and the "5 values, one
   global quadratic" test. They killed every edge mutant I tried, but one 10–15-value vector with
   `savgol_filter(y, 7, 2, mode="interp")` values (it agrees to 1e-14, see above) would pin "SciPy's
   interp edges" literally, as the commit title claims. Optional.
6. Task file `task-07-savitzky-golay.md:16` still says "subtract `times[0]` and the index line
   before fitting". The code does centre-relative sums instead. That is equivalent: SG keeps lines
   exactly, and the result is 1 ulp at 1e5. The edited Step 3 (line 56) documents the centre-relative
   way, so the file now contradicts itself. Add a clause to line 16 ("SG: centre-relative sums
   instead, see Step 3"). The report also says the "Limits tuple was replaced" in the task
   file, but that change is not in this diff (it was already in the base).
7. `the_edges_are_a_local_fit_not_zero_padding` (savgol.rs:173-182): the comment says "the first value
   must differ from the input only slightly". The test checks only an upper bound, so the identity
   passes it too (M6 is killed by the other test). Fine as a zero-padding guard; the comment could say
   just that.

## Contracts and style
- Interfaces match the brief: `savgol::SavitzkyGolay`, `pub(crate) coefficients`, `pub(crate) filter`.
- Ignores weights, as `BeatSmoother`'s doc allows ("methods without weights ignore it"); the spec
  table gives SG no weights. Output length, finiteness and monotone raw output are checked by the
  suite. `finish()` is untouched.
- Never panics: `solve3` pivots partially and the 3×3 system is non-singular for h ≥ 1 (x ∈ [−1,1]);
  `unwrap_or(col)` only satisfies the lint. NaN input is refused by the frame.
- `lib.rs` edits are exactly the two marked slots, with their blank lines kept. `suite.rs` is in
  its own slot apart from finding 1.
- Comment density, naming (`edge_fit`, `fitting_window`, `solve3`) and test names follow
  `moving_line.rs` and the repo style. The commit is one Conventional Commit.
