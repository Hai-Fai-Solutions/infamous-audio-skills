# Task 5 — `beat-smoothing`: Whittaker–Eilers

> Task 5 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 3 · **Can run in parallel with:** 4, 10, 15 · **Shared files:** **B**

Penalised least squares (spec section 4): minimise `Σ wᵢ (zᵢ − yᵢ)² + λ Σ (Δ²z)ᵢ²`, i.e. solve
`(W + λ DᵀD) z = W y` with `D` the second-difference matrix — a symmetric positive-definite
**pentadiagonal** system, solved in O(n) by a banded Cholesky (LDLᵀ). λ is chosen by
`calibrate::bisect` so the **weighted** RMS residual over the beats with weight ≥ 0.5 is σ. The
caller gives suspect beats weight 0.1, so a slip barely pulls the curve.

**Files:**
- Create: `crates/beat-smoothing/src/whittaker.rs`
- Modify: `src/lib.rs` (`mod whittaker;`, the arm), `tests/suite.rs` (move to `CASES` as `(Method::WhittakerEilers, 0.010, true)`)

**Interfaces:** `whittaker::WhittakerEilers`; `pub(crate) fn solve(y: &[f64], w: &[f64], lambda: f64) -> Vec<f64>`.

The suite's slip test gives every beat weight 1.0, so robustness there must come from λ alone — not
enough for a 120 ms slip. Pass weights in the suite's slip case: change that test so methods marked
robust receive `weights[i] = 0.1` for the three slipped beats (the plan's `WarpPlan` does the same
for 6a's suspect intervals). Make that change to `tests/suite.rs` in this task.

- [ ] **Step 1: Write the failing tests**

In `src/whittaker.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_straight_line_is_left_alone() {
        let y: Vec<f64> = (0..50).map(|i| 0.5 * i as f64 + 1.0).collect();
        let z = solve(&y, &vec![1.0; 50], 1e6);
        assert!(y.iter().zip(&z).all(|(a, b)| (a - b).abs() < 1e-9), "Δ² of a line is zero");
    }

    #[test]
    fn lambda_zero_returns_the_data() {
        let y = vec![0.0, 1.1, 1.9, 3.2, 4.0, 4.8];
        let z = solve(&y, &vec![1.0; 6], 0.0);
        assert!(y.iter().zip(&z).all(|(a, b)| (a - b).abs() < 1e-12));
    }

    #[test]
    fn a_zero_weight_point_is_interpolated() {
        let mut y: Vec<f64> = (0..20).map(|i| i as f64).collect();
        y[10] = 100.0;
        let mut w = vec![1.0; 20];
        w[10] = 0.0;
        let z = solve(&y, &w, 10.0);
        assert!((z[10] - 10.0).abs() < 1e-6, "{}", z[10]);
    }

    #[test]
    fn the_solver_matches_a_dense_solve_on_a_small_system() {
        let y = vec![0.3, 1.2, 1.8, 3.5, 3.9, 5.2, 6.1];
        let w = vec![1.0, 0.5, 1.0, 1.0, 0.2, 1.0, 1.0];
        let z = solve(&y, &w, 2.0);
        // Dense: (W + λ DᵀD) z = W y with D the 5×7 second-difference matrix.
        let n = y.len();
        let mut a = vec![vec![0.0; n]; n];
        for i in 0..n { a[i][i] = w[i]; }
        for r in 0..n - 2 {
            let d = [(r, 1.0), (r + 1, -2.0), (r + 2, 1.0)];
            for &(i, di) in &d { for &(j, dj) in &d { a[i][j] += 2.0 * di * dj; } }
        }
        let b: Vec<f64> = (0..n).map(|i| w[i] * y[i]).collect();
        let residual: f64 = (0..n).map(|i| ((0..n).map(|j| a[i][j] * z[j]).sum::<f64>() - b[i]).abs()).fold(0.0, f64::max);
        assert!(residual < 1e-9, "{residual}");
    }
}
```

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p infamous-beat-smoothing whittaker`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`solve`: build the five diagonals of `A = W + λ DᵀD` (main, ±1, ±2: for second differences
`DᵀD` has the stencil 1, −4, 6, −4, 1 in the interior, adjusted at the first and last two rows),
factor `A = L D Lᵀ` with `L` unit lower-triangular of bandwidth 2, then forward/backward substitute.
All in `Vec<f64>` of length n — no matrix.

`WhittakerEilers::smooth`: `lambda = bisect(1e-2, 1e9, sigma, 40, |l| weighted_rms(solve(times, w, l)))`
where `weighted_rms` uses only beats with weight ≥ 0.5, then `solve(times, weights, lambda)`. Work
on times minus their linear trend (fit a line first, smooth the residual, add the line back) so the
numbers stay small for 3-hour lists.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-beat-smoothing --release`
Expected: PASS (unit tests and the suite with the method in `CASES`).

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/beat-smoothing
git commit -m "feat(beat-smoothing): Whittaker–Eilers smoothing with suspect beats weighted down"
```
