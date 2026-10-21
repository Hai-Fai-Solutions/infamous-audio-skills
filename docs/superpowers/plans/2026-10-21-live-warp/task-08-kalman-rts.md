# Task 8 — `beat-smoothing`: Kalman / RTS

> Task 8 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 3 · **Can run in parallel with:** 12 · **Shared files:** **B**

A constant-tempo state-space model, filtered forward and smoothed backward (Rauch–Tung–Striebel),
written ourselves (spec section 4):

- State `x = (t, p)` — beat time and beat period; transition `t' = t + p`, `p' = p`:
  `F = [[1, 1], [0, 1]]`.
- Process noise `Q = diag(q_t, q_p)` with `q_p = (0.005 · p̂)²` (the tempo may change by 0.5 % of the
  period per beat) and `q_t = 0`, `p̂` the median interval.
- Measurement `z = t + v`, `H = [1, 0]`, `R = σ² / w` (the caller's weight raises a suspect beat's
  noise).
- **Gating:** an innovation larger than 3·sqrt(S) is treated as missing (the update is skipped for
  that beat), so a slip does not pull the track; the smoother still produces a value there.
- Initialise `t₀ = z₀`, `p₀ = p̂`, covariance `diag(σ², (0.1 p̂)²)`.
- Output: the smoothed `t` of every beat.

All 2×2 algebra written out by hand (no matrix crate); O(n).

**Files:**
- Create: `crates/beat-smoothing/src/kalman.rs`
- Modify: `src/lib.rs`, `tests/suite.rs` (`(Method::Kalman, 0.010, true)`)

- [ ] **Step 1: Write the failing tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::BeatSmoother;

    #[test]
    fn a_perfect_metronome_is_returned_exactly() {
        let y: Vec<f64> = (0..40).map(|i| 0.25 + 0.5 * i as f64).collect();
        let z = Kalman.smooth(&y, &vec![1.0; 40], 0.012).unwrap();
        assert!(y.iter().zip(&z).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn a_gated_slip_does_not_move_its_neighbours() {
        let mut y: Vec<f64> = (0..60).map(|i| 0.5 * i as f64).collect();
        y[30] += 0.15;
        let z = Kalman.smooth(&y, &vec![1.0; 60], 0.01).unwrap();
        assert!((z[29] - 14.5).abs() < 0.005 && (z[31] - 15.5).abs() < 0.005);
        assert!((z[30] - 15.0).abs() < 0.02, "the slipped beat is put back on the track: {}", z[30]);
    }

    #[test]
    fn a_tempo_change_is_followed() {
        let mut y = vec![0.0_f64];
        for i in 1..120 {
            let p = if i < 60 { 0.5 } else { 0.48 };
            y.push(y[i - 1] + p);
        }
        let z = Kalman.smooth(&y, &vec![1.0; 120], 0.005).unwrap();
        assert!((z[110] - y[110]).abs() < 0.01);
    }
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-beat-smoothing kalman`; FAIL to compile.

- [ ] **Step 3: Implement** the forward filter (predict, gate, update; keep the predicted and
filtered means and covariances) and the RTS backward pass
(`C = P_f F' P_pred⁻¹`, `x_s = x_f + C (x_s,next − x_pred,next)`); 2×2 inverses by the closed
formula with a guard against a singular determinant (fall back to the filtered value).

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-beat-smoothing --release`; PASS, including
the suite (the method is now in `CASES`, `PENDING` is empty — delete it and its check, keeping
`every_method_is_either_tested_or_pending` as `every_method_is_tested`).

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/beat-smoothing
git commit -m "feat(beat-smoothing): a constant-tempo Kalman filter with an RTS smoother and slip gating"
```
