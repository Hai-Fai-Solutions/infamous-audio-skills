# Task 8 review — sub-project 6b (live warp), `beat-smoothing`: Kalman + RTS

Commit a708705 (branch feat/live-warp-task-08), diff 9a0a818..a708705.

**Spec compliance: ✅** · **Quality: not approved yet** (I1 and I2 are small, in-scope fixes; I3 and I4 are
model decisions to escalate, not blockers for this task).

## Verification done

- `cargo test --release -p infamous-beat-smoothing` in a scratch copy: 25 unit + 11 suite tests green;
  clippy `-D warnings` and `fmt --check` clean.
- **Independent reference (numpy):** (a) a textbook KF/RTS in absolute coordinates `x=(t,p)` with full
  matrices, `np.linalg.inv`, and the same gate; (b) a dense batch least-squares of the same model
  (`t_k = t0 + Σ p_j`, since `q_t = 0`; prior on `t0`/`p0`; `(p_k - p_{k-1})²/q_p`; `w_k (z_k - t_k)²/σ²`
  over the beats the KF did not gate). There were 86 cases: random lengths 4..300, random weights
  (0.05..3, floored), σ 2..16 ms, injected slips, the suite's drift/slips seeds 1..10, n = 4..8, and the jump.
  **Worst difference: 8.5e-14 against the textbook KF/RTS and 3.1e-12 against the dense solve.** The model
  (F, Q with `q_t = 0`, `R = σ²/w`, the gate, the initial state) and the RTS pass are correct.
- Joseph form and symmetrisation are algebraically right. Both are equivalent to the short form in exact
  arithmetic, so the mutants that undo them survive, as expected.
- 40 000 beats: 2.7 ms per call (release). A 1e5 s offset on 40 000 beats changes the output by at most
  1.2e-11 s.
- Merge: the branch merges cleanly with tasks 04, 05 and 06. With **07** there is a textual conflict in
  `tests/suite.rs`. Task 7 deleted the blank line after its own slot, so the fault is on Task 7's side. Task 8 kept
  to its own marked lines.

## Mutants (full test suite run on each)

| Mutant | Result |
|---|---|
| identity | killed |
| filter only (no RTS backward pass) | killed (suite drift, 1e5 test) |
| Q ×10 / Q ÷10 | killed / killed |
| Q also on time (`q_t = q_p`, spec says 0) | **survived** |
| R ignoring weights / R·w | killed / killed |
| non-Joseph covariance, no symmetrisation | survived (equivalent mutants) |
| Joseph without the `K R K'` term (a real bug) | **survived** (mean RMS 0.00521 on seeds 1..10, limit 0.0055) |
| RTS gain without `F'` (`C = P_f P_pred⁻¹`, a real bug) | **survived** (mean RMS 0.00522, full max 0.0283 < 0.032) |
| RTS off by one (`predicted[i]`), C transposed, ignore `e`, `next = filtered` | killed |
| initial state: period offset | killed |
| initial covariance ×100 (time) / ×100 (period) | survived / survived (edges only, small effect) |
| no gate / gate 2σ | killed / killed |
| gate 5σ | **survived** (seeds 2..=6 give 0.0130 next to a slip; seeds 1..=40 give **0.037 > 0.02**) |
| gate without R (`v² > 9·a`) | **survived** |
| lower median / mean interval | survived (output change ≤ 1.4e-5, harmless) |
| no singular guard / no non-finite fallback | survived / survived (each one covers for the other) |
| gated beat stops the covariance from growing | killed (jump test) |

## Findings

### Important

**I1. The tests do not pin the smoother's algebra: two real bugs pass everything.** `kalman.rs:52-58`
(Joseph update) and `kalman.rs:106-114` (RTS gain) can each be broken (drop the `K R K'` term; drop `F'`), and
the unit tests and the suite stay green. The suite averages `mean_rms` over `SEEDS = 1..=10`, where the method
measures **0.00448**. The 0.00426 quoted in `suite.rs` is the 40-seed figure. The limit of 0.0055 also lets both
mutants through (0.0052). Fix: add a unit test that pins `Kalman.smooth` to an independent batch solution on a
small weighted input with no gating (n ≈ 12, to 1e-9). That solution is the dense least squares above: unknowns
`t0, p0..p_{n-1}` and a 13×13 normal-equation solve in the test. The pin test also kills "Q on time". In addition,
or instead, tighten `mean_rms` to 0.005.

**I2. Beat 0's weight is ignored, and beat 0 is never gated** (`kalman.rs:80-86`; the measurement loop starts
at 1). The start covariance is `σ²` whatever `weights[0]` is. Measured: a first beat 50 ms off gives
`z0` 24 ms off and `z1` 16 ms off, whether `w0` is 1 or 0.001. That contradicts `R = σ²/w` and the trait's
"small = doubtful", and the first detected beat is a common suspect. The brief literally says `diag(σ², …)`,
but its own rule `R = σ²/w` should apply to `z0` too. Fix: `a: sigma * sigma / weights[0]`, plus a test.
Optionally, start from a diffuse prior and treat `z0` as an ordinary, gateable measurement.

**I3. (Escalate: model decision.) A σ below the real jitter makes Kalman worse than Every beat.** σ goes into R
directly, and the gate is `3·sqrt(S)` with `S ≈ σ²`, so real beats get gated. Mean RMS on drift seeds 1..10, true
jitter 12 ms: σ 2 ms → **0.0151** (identity 0.012), 4 ms → 0.0099, 6 ms → 0.0066, 12 ms → 0.0045. The other
methods calibrate a knob so that the residual is σ; this one does not. If the UI lets the user pick σ as a
tolerance in that range, this method breaks silently there. Options: document it, clamp it, or gate on
`max(S, robust scale of the innovations)`.

**I4. (Escalate: behaviour plus a weak test.) A permanent jump is re-entered only after about 15 beats, and
the smoother turns the gap into a fake tempo ramp.** With a 0.3 s jump at σ 5 ms, 15 beats are gated and
errors reach **0.285 s**. A half-beat phase jump (0.25 s) at σ 12 ms leaves 9 beats more than 30 ms off, with a
maximum of 0.207 s. Without gating, the same jump gives a maximum of 0.114 s. The test
`consecutive_beats_after_a_jump_are_taken_back_in` (`kalman.rs:212-220`) checks only `z[79]`, 40 beats after
the jump, so it would still pass if 35 beats were lost. Fix the test so it bounds the recovery length (for
example `|z[i]-y[i]| < 0.02` for `i ≥ 40 + N`). Consider a re-entry rule: after k consecutive same-sign gated
innovations, accept or inflate P. The spec's gating only foresaw single slips.

### Minor

**M1.** The non-finite fallback to the input time (`kalman.rs:122-128`) is never exercised by any test (its
mutant survives). It would hide a NaN bug that `finish` is designed to report: the output would silently mix raw
and smoothed beats. Remove it and let the frame fail loudly. The singular guard already keeps σ² = ∞ finite.
The "As built" note in the plan, "`R = σ²/w` is always finite", is false for σ ≳ 1.3e154, because σ² overflows.

**M2.** The singular guard (`kalman.rs:101-104`) is sound. Because `q_p > 0` and `p̂ > 0`, `P_pred` is never
singular in exact arithmetic. It fires only when σ² overflows (`det = inf`, seen only with σ = 1e300). The
fallback turns beat i into a barrier: earlier beats lose the information that comes after it. That is acceptable.
Say so in the comment ("only on overflow").

**M3.** The comment above the suite entry (`suite.rs`, Kalman `Limits`) quotes 1..=40 numbers. The test
averages 1..=10 (0.00448). Quote the figures the test actually checks, or both sets.

**M4.** The slip test runs seeds 2..=6 only (`suite.rs`, `robust_methods_are_not_bent_by_a_slip`). A 5σ gate
passes there (0.0130) but fails on 1..=40 (0.037). Make it loop over `SEEDS`. Also add a unit test with a
4–5σ slip (for example 50 ms at σ 10 ms must be gated) and one that pins "inside 3σ is not gated". That kills
the gate-5σ and gate-without-R mutants.

**M5.** `smoothed = filtered.clone()` reuses `Gauss` but carries the filtered covariances, which is misleading.
The backward pass could write the means into `filtered` in place, since `filtered[i]` is read before `i` is
written. This is style only.

**M6.** Called directly through the public `smoother()`, an input of n ≤ 1 panics (`times[0]`, and
`select_nth` on empty gaps). This follows the same convention as `moving_line`: the frame guarantees n ≥ 4. No
action is needed beyond the existing frame contract.

**M7.** `median_interval` takes the upper median for an even count. This is harmless (it is only the reference
line and the Q scale). The O(n) `select_nth_unstable_by(total_cmp)` is fine: the frame guarantees the input has
no NaN.

**M8.** The Task 7 / Task 8 textual conflict in `tests/suite.rs` comes from Task 7 removing its trailing blank
line. It is trivial to resolve at merge, and Task 8 is not at fault.

## SEEDS recommendation

Widen `SEEDS` to `1..=40` in one orchestrator commit after Tasks 4–8 are merged, and re-measure every
method's limits against it. Kalman costs milliseconds there. On 1..=40 the Joseph-without-KRK mutant is
killed by `full_max` (0.0708 at seed 34). Point the slip test at `SEEDS` at the same time (M4).
