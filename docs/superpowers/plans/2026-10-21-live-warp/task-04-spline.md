# Task 4 — `beat-smoothing`: Spline (`splinefit`)

> Task 4 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) and section 2.1 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 2, 3 · **Can run in parallel with:** 5, 10, 15 · **Shared files:** **B**

The default method (L4): FITPACK's smoothing spline through the pure-Rust `splinefit`, with the
v0.11.0 rule — RMS residual ≤ σ (`UnivariateSpline(k=3, s=n·σ²)` bounds the sum of squared residuals
by `n·σ²`, the same thing). Accepted against Task 2's goldens.

**Files:**
- Create: `crates/beat-smoothing/src/spline.rs`
- Modify: `crates/beat-smoothing/src/lib.rs` (`mod spline;`, the `Method::Spline` arm), `Cargo.toml` (`splinefit = "=<version from the inventory>"`), root `Cargo.toml` (workspace dep)
- Modify: `crates/beat-smoothing/tests/suite.rs` (move `Method::Spline` from `PENDING` to `CASES` with `(Method::Spline, 0.010, false)`)
- Create: `crates/beat-smoothing/tests/spline_goldens.rs`

**Interfaces:** `spline::Spline` implementing `BeatSmoother`.

- [ ] **Step 1: Write the failing tests**

`tests/spline_goldens.rs`:

```rust
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use infamous_beat_smoothing::{Method, smooth};

#[test]
fn the_spline_matches_v0_11_0() {
    let mut checked = 0;
    for name in ["click_120", "drums_100", "ramp_100_130", "rehearsal", "synthetic_drift", "synthetic_slips"] {
        let Some((times, golden)) = golden(name) else { continue };
        let out = smooth(Method::Spline, &times, &vec![1.0; times.len()], 0.012).unwrap();
        let err = max_abs(&out, &golden);
        assert!(err <= 0.003, "{name}: {err} s from v0.11.0's curve");
        checked += 1;
    }
    assert!(checked >= 2, "the synthetic goldens are always there");
}

#[test]
fn the_residual_respects_the_jitter_bound() {
    let (_, noisy) = drift(5);
    let out = smooth(Method::Spline, &noisy, &vec![1.0; noisy.len()], 0.012).unwrap();
    assert!(infamous_beat_smoothing::rms(&out, &noisy) <= 0.012 + 1e-9);
}
```

(Tolerance 3 ms: FITPACK chooses knots; the same algorithm on the same input should agree far more
closely. If it does not, check that `x` is the beat **index** as `f64` (0, 1, 2 …) and `y` the times,
as `smooth_beats` did — `np.arange(len(times))`.)

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p infamous-beat-smoothing --release --test spline_goldens`
Expected: FAIL — `Method::Spline` is still the identity (errors of ~30 ms).

- [ ] **Step 3: Implement**

```rust
//! FITPACK smoothing spline through `splinefit` — the v0.11.0 curve (`UnivariateSpline`, k = 3).

use splinefit::CubicSplineFit;

use crate::{BeatSmoother, SmoothError};

/// The cubic smoothing spline of beat time over beat index, RMS residual ≤ σ.
pub struct Spline;

impl BeatSmoother for Spline {
    fn smooth(&self, times: &[f64], _weights: &[f64], sigma: f64) -> Result<Vec<f64>, SmoothError> {
        let index: Vec<f64> = (0..times.len()).map(|i| i as f64).collect();
        let spline = CubicSplineFit::new(index.clone(), times.to_vec())
            .smoothing_spline(sigma)
            .map_err(|e| SmoothError::Failed(e.to_string()))?;
        splinefit::evaluate::evaluate(&spline, &index).map_err(|e| SmoothError::Failed(e.to_string()))
    }
}
```

Adjust the three calls to the exact API the inventory recorded (constructor argument types,
whether `smoothing_spline` and `evaluate` return `Result`). Weights are ignored (v0.11.0 used none).
Add the attribution line the crate asks for ("FITPACK by Paul Dierckx") to the module doc.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-beat-smoothing --release`
Expected: PASS (the suite now includes the spline).

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add Cargo.toml Cargo.lock crates/beat-smoothing
git commit -m "feat(beat-smoothing): the FITPACK smoothing spline, matching v0.11.0's beat curve"
```
