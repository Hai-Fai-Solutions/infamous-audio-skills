# Task 7 — `beat-smoothing`: Savitzky–Golay

> Task 7 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 3 · **Can run in parallel with:** 6, 11, 16 · **Shared files:** **B**

A local **quadratic** least-squares fit over an odd window, written ourselves (spec section 4):
in the interior a fixed convolution with the Savitzky–Golay coefficients; at the edges SciPy's
`mode="interp"` — a quadratic fitted to the first (last) `w` beats and evaluated at each of the first
(last) `w/2` positions. The window is `best_odd_window(times, σ, 65, …)`. Not robust to slips (it is
listed `false` in the suite).

**Files:**
- Create: `crates/beat-smoothing/src/savgol.rs`
- Modify: `src/lib.rs`, `tests/suite.rs` (`(Method::SavitzkyGolay, 0.010, false)`)

**Interfaces:** `savgol::SavitzkyGolay`; `pub(crate) fn coefficients(window: usize) -> Vec<f64>`; `pub(crate) fn filter(y: &[f64], window: usize) -> Vec<f64>`.

- [ ] **Step 1: Write the failing tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_five_point_coefficients_are_the_textbook_ones() {
        let c = coefficients(5);
        let expect = [-3.0, 12.0, 17.0, 12.0, -3.0].map(|v| v / 35.0);
        assert!(c.iter().zip(expect).all(|(a, b)| (a - b).abs() < 1e-12), "{c:?}");
    }

    #[test]
    fn a_parabola_passes_unchanged_including_the_edges() {
        let y: Vec<f64> = (0..30).map(|i| 0.01 * (i * i) as f64 + 0.5 * i as f64).collect();
        let z = filter(&y, 7);
        assert!(y.iter().zip(&z).all(|(a, b)| (a - b).abs() < 1e-9));
    }

    #[test]
    fn a_window_longer_than_the_list_is_cut_to_an_odd_length_that_fits() {
        let y = vec![0.0, 1.0, 2.1, 2.9, 4.2];
        assert_eq!(filter(&y, 9).len(), 5);
    }
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-beat-smoothing savgol`; FAIL to compile.

- [ ] **Step 3: Implement**

`coefficients(w)`: for `h = w / 2`, the quadratic smoothing weights
`c_k = (3(3h² + 3h − 1) − 15k²) / ((2h − 1)(2h + 1)(2h + 3))` for `k = −h…h` (the closed form for
order 2, derivative 0 — the five-point case gives the textbook `[−3, 12, 17, 12, −3] / 35`).
`filter`: interior by convolution; edges by a least-squares quadratic over the first/last `w` points
(normal equations of a 3×3 system, solved directly); a window above `n` is reduced to the largest
odd `≤ n`; below 3 → the identity.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-beat-smoothing --release`; PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/beat-smoothing
git commit -m "feat(beat-smoothing): Savitzky–Golay quadratic smoothing with SciPy's interp edges"
```
