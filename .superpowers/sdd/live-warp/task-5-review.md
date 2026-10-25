# Task 5 review — sub-project 6b (Live Warp), `beat-smoothing`: Whittaker–Eilers

Reviewed: `963e82d` (9a0a818..963e82d) in `lw-05`. Experiments in a scratch clone outside the worktree; the worktree was not modified.

**Verdict:** spec ❌ (one slot instruction broken, a one-line fix) · quality **not approved yet**. Fix I1 and I2 first. The maths is correct.

## What was verified

- **Solver against a dense numpy solve:** 400 random systems. n = 1..305 (80 of them with n ≤ 6), λ ∈ {0, 1e-2, 0.5, 2, 100, 1e4, 1e6, 1e9}, weights 1e-3 / 0.1 / 0.2–2.2. The worst error is 0.41·cond·ε, so the solve is backward stable, including n = 1..5 and λ = 1e9 (cond up to 6e10).
- **`smooth` against an independent numpy re-implementation** (weighted index line, bisection, dense solve): 60 cases with offsets 0 / 1e4 / 1e5 s, σ from 1e-6 to 1, mixed weights, and all weights 0.3. The largest difference is 4.4e-11 s. The trusted weighted residual hits σ to about 1e-10 wherever σ can be reached.
- **Monotonicity:** the weighted RMS over the trusted subset was monotone in λ on a 60-point log grid in all 60 cases. The theory does not guarantee this for a subset, but in practice it holds.
- **Detrending:** precision at 1e5 s is good. With a 2nd-order penalty, (W+λDᵀD)L = WL for any line L, so the output does not depend on which line is removed. The detrend matters only for numerical precision (see m4).
- **Pivot lift:** the frame floors weights at 1e-3 and λ ≥ 1e-2, so A is always SPD and the lift never runs through `smooth`. It does not hide anything reachable (see m1 for the doc).
- **Speed:** 40 000 beats take 62 ms in release (41 solves) at every σ.
- **Measurements in the Limits comment reproduced exactly:** interior 0.0141, full 0.0270, worst RMS 0.0058, mean RMS 0.0036, slip neighbours 0.0070 (0.0451 without weights). The 120 ms slip really does need the weights.
- **clippy `--all-targets -D warnings`** and `fmt --check` are clean. 25 unit + 11 suite tests pass.
- **Merge:** pairwise, 963e82d merges cleanly with the real Task 6, 7 and 8 branches and with a hypothetical Task 4. The merge of 05+06+07+08 (conflicts resolved as below) passes: 45 unit + 11 suite tests.

## Mutation results (21 mutants; the suite run separately with `--test suite` to see what it catches on its own)

| Mutant | Unit tests | Suite |
|---|---|---|
| M1 identity | killed | killed (mean RMS) |
| M2 first-order penalty | killed | killed |
| M3 calibration ignores weights (plain RMS over all beats) | — | killed (slip) |
| M4 no detrend / M4b no detrend, no base | killed | killed |
| M5a bisection range 1e-2..1e3 | **survives** | **survives** |
| M5b range 1e2..1e9 | killed | survives |
| M5c 5 bisection steps | **survives** | **survives** |
| M6 last D row dropped | killed (dense test) | survives (full 0.0274, cannot be caught by limits) |
| M6b l2 index off by one in the forward substitution | killed | killed |
| M7 solver ignores weights | killed | killed |
| M7b **final** solve ignores weights (calibration still weighted) | **survives** | **survives** (slip 0.0198 against a 0.02 limit) |
| M8 bad first edge row / M8b bad last edge row | killed | killed |
| M9 / M9b factorisation terms dropped | killed | killed |
| M10 TRUSTED_WEIGHT 0.5 → 0.05 (slips counted in the residual) | **survives** | **survives** (slip 0.0132) |
| M11 unweighted detrend line | survives — *equivalent* (see above) | survives |
| M12 unweighted RMS inside the trusted set | **survives** | **survives** |
| M13 no fallback when no beat is trusted (gives λ = 1e9) | **survives** | **survives** |
| M14 pivot lift removed | survives (unreachable) | survives |

Seven non-equivalent mutants survive; four of them are on the weight path, which is what the commit title promises.

## Findings

### Critical
None.

### Important

**I1 — The blank line after the slot was deleted (`crates/beat-smoothing/tests/suite.rs:65-66`).**
The slot doc ("keep the blank lines around it") and the brief require keeping the blank line. rustfmt did **not** remove it: I restored it and ran `cargo fmt`, and fmt keeps it. As is, Task 5's hunk touches the line just before `// Task 6 …`. A Task 6 that follows the template (replacing its own comment line) then **conflicts** with Task 5; I simulated this. With the blank line restored, the conflict goes away. The real Task 6 branch happens to merge cleanly because it kept its placeholder and replaced the blank line *below* it instead. Fix: put `\n` back between `    },` and `    // Task 6 (Lowess): …`.

**I2 — The weight path is barely tested** (`whittaker.rs:7, 24-25, 54-68`). M7b, M10, M12 and M13 survive both levels. The shared slip limit (0.02) cannot catch them: M7b reaches 0.0198, and Lowess and Kalman need the 0.02. Add unit tests in `whittaker.rs`:
- (a) slips(…) with weight 0.1 on 50/120/170: neighbours within **0.010** (measured 0.0070; M7b 0.0198, M10 0.0132).
- (b) Calibration is exact: with mixed weights (some 2.0, some 0.7, some 0.1), the weighted RMS over beats with w ≥ 0.5 equals σ to 1e-6 relative. This kills M5c, M10 and M12.
- (c) All weights below 0.5 (for example all 0.2): the residual over all beats is σ. This kills M13, which gives λ = 1e9.

**I3 — Plan level, for the orchestrator.** The slip-test edit (`suite.rs:136-140`) applies to every `robust: true` method. Lowess and Kalman (`robust: true`, using `weights` at lowess.rs:49 and kalman.rs:92) are now only tested *with* the slip weights. "Robust LOWESS that ignores tracker slips on its own" is no longer pinned by the suite. Both still pass in the merged tree. Suggestion: make `robust` an enum `{ No, WithWeights, OnItsOwn }`, and run `OnItsOwn` methods with `ones` as well. This is a shared-struct change, so do it once after the merge. Task 5 is not at fault; the brief mandated the edit.

### Minor

**m1 — `whittaker.rs:74-77` (doc of `solve`) is wrong.** With a zero weight and λ = 0, the right-hand side is also 0, so the beat comes out as **0**, not "huge values". Nothing refuses it: the frame only rejects non-finite output. The lift is unreachable through the frame (M14 survives). Replace the sentence, and add `debug_assert!(lambda >= 0.0 && w.iter().all(|&w| w >= 0.0))` so that an indefinite input is not silently "lifted".

**m2 — The bisection bounds are untested** (`whittaker.rs:24`). M5a (cap 1e3) and M5b survive the suite.
- FYI for the user: M5a gets *better* errors against the truth (full 0.0142, mean RMS 0.0029, against 0.0270 / 0.0036). Calibrating so the residual equals σ (spec L4, the discrepancy principle) oversmooths. The looser edges are mostly that bias, not only "one-sided" edges as the Limits comment says.
- Bound sufficiency: 1e9 is a smoothing scale of about 180 beats. Beyond that λ saturates; at 40k beats with σ = 30 ms the residual stays at 25 ms. That is acceptable.
- The 1e-2 floor means σ far below the jitter cannot be reached; that is near the identity, which is acceptable.
- Forty steps is overkill (final width in ln λ ≈ 2e-11) but cheap.
- One sentence in the `smooth` doc about both saturations would help.

**m3 — `suite.rs:62` `full_max: 0.04` is loose** (48 % over 0.0270; the other entries use 25–35 %). 0.035 would be consistent. Mutation found nothing that lives in 0.035–0.04 except M5c (0.0301), so this is low value.

**m4 — `weighted_line` (`whittaker.rs:34-51`): the weights have no effect on the result** (M11 is equivalent; proof above). An unweighted line, or the brief's `times[0] + i·mean_period`, would be simpler. Keep it if you prefer, but drop the implication that the weighting matters.

**m5 — The 1e-7 raw-solve tolerance (`whittaker.rs:145`) is reasonable.** The worst-case bound is cond·ε·|y| ≈ 1.6e7 · 2.2e-16 · 25 ≈ 9e-8; observed ≈ 3e-9. The task-file correction is properly recorded.

**m6 — The report's conflict warning is inaccurate.** No other task edits `robust_methods_are_not_bent_by_a_slip`, and Task 6's brief relies on Task 5's change. The real conflicts come from Tasks 6/7/8 deleting their own blank lines (6↔7, 7↔8).

**m7 — `tiny_systems_do_not_panic` (`whittaker.rs:194`) checks only the length.** For n < 3 it could assert `z == y` (no D rows).

## Proposed merge resolution (`CASES` in `tests/suite.rs`, merging 05, 06, 07, 08)

The slip-test body merges automatically: only Task 5 touches it. Resolve `CASES` to exactly this, keeping Task 4's placeholder until Task 4 lands, a blank line between slots, and no leftover placeholders for landed tasks:

```rust
    // Task 4 (Spline): replace this line with its `Limits { .. }` entry.

    // λ is bisected so the weighted residual is sigma; … (Task 5's comment as committed)
    Limits {
        method: Method::WhittakerEilers,
        interior_max: 0.02,
        full_max: 0.04,
        mean_rms: 0.0048,
        robust: true,
    },

    // The span is chosen so the RMS residual of the kept beats is sigma, … (Task 6's comment)
    Limits {
        method: Method::Lowess,
        interior_max: 0.024,
        full_max: 0.03,
        mean_rms: 0.0075,
        robust: true,
    },

    // The window is chosen so the residual is sigma; … (Task 7's comment)
    Limits {
        method: Method::SavitzkyGolay,
        interior_max: 0.02,
        full_max: 0.022,
        mean_rms: 0.0045,
        robust: false,
    },

    // The filter gates slips and follows the drift; … (Task 8's comment)
    Limits {
        method: Method::Kalman,
        interior_max: 0.025,
        full_max: 0.032,
        mean_rms: 0.0055,
        robust: true,
    },
];
```

Drop Task 6's leftover `// Task 6 (Lowess): replace this line …` comment; its branch kept it above its entry. `lib.rs` merges cleanly. Merging in the order 05 → 06 → 07 → 08 gives a conflict at 07 and again at 08, both resolved to the block above. The merged tree passes (45 unit + 11 suite tests in release).
