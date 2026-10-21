# Task 6 — `beat-smoothing`: LOWESS

> Task 6 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) and section 2.2 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 3 · **Can run in parallel with:** 7, 11, 16 · **Shared files:** **B**

Robust local regression (Cleveland 1979): a tricube-weighted local line around each beat, then two
robustness iterations that down-weight points with large residuals (bisquare of residual / 6·MAD).
That is what makes it shrug off slips without being told where they are. The span (fraction of the
beats each local fit sees) is chosen by `calibrate::bisect` so the RMS residual over the beats whose
final robustness weight is ≥ 0.5 equals σ.

**Which implementation** (decided by Task 0's licence check, inventory section 2.2):
- **`lowess` crate is permissive** → use it with 2 robustness iterations, the tricube kernel and a
  fraction from the calibration; record its API in the module doc.
- **otherwise** → write it: for each `i`, the `k = ceil(span · n)` nearest beats by index, tricube
  weights on index distance, weighted least-squares line, evaluated at `i`; residuals → bisquare
  robustness weights → refit; twice. O(n · k).

Either way the caller's `weights` multiply the robustness weights.

**Files:**
- Create: `crates/beat-smoothing/src/lowess.rs`
- Modify: `src/lib.rs`, `Cargo.toml` (only with the crate), `tests/suite.rs` (`(Method::Lowess, 0.012, true)`)

- [ ] **Step 1: Write the failing tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::BeatSmoother;

    #[test]
    fn a_single_outlier_is_ignored_without_being_told() {
        let mut y: Vec<f64> = (0..60).map(|i| 0.5 * i as f64).collect();
        y[30] += 0.2;
        let z = Lowess.smooth(&y, &vec![1.0; 60], 0.005).unwrap();
        assert!((z[29] - 14.5).abs() < 0.01 && (z[31] - 15.5).abs() < 0.01, "{} {}", z[29], z[31]);
    }

    #[test]
    fn a_wider_span_gives_a_larger_residual() {
        let y: Vec<f64> = (0..80).map(|i| 0.5 * i as f64 + 0.01 * ((i * 7 % 11) as f64 - 5.0)).collect();
        let narrow = fit(&y, &vec![1.0; 80], 0.1);
        let wide = fit(&y, &vec![1.0; 80], 0.8);
        assert!(crate::rms(&wide, &y) > crate::rms(&narrow, &y));
    }
}
```

(`fit(y, w, span)` is the module's span-given function, used by the calibration.)

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p infamous-beat-smoothing lowess`
Expected: FAIL to compile.

- [ ] **Step 3: Implement** as described; `Lowess::smooth` = `fit(times, weights, bisect(4.0 / n, 1.0, sigma, 30, |s| robust_rms(fit(times, weights, s))))`, with the span's lower bound giving at least 4 beats per local fit. Detrend like Task 5 for long lists.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-beat-smoothing --release`
Expected: PASS. The suite's slip test passes weight 0.1 for the slipped beats (Task 5's change);
that LOWESS also manages **without** being told is pinned by the unit test
`a_single_outlier_is_ignored_without_being_told` above.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add Cargo.toml Cargo.lock crates/beat-smoothing
git commit -m "feat(beat-smoothing): robust LOWESS that ignores tracker slips on its own"
```
