# Task 5 — `Steps`

> This is Task 5 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 5: `Steps`

**Files:**
- Create: `crates/ui-kit/src/value/steps.rs`
- Modify: `crates/ui-kit/src/value/mod.rs`

**Interfaces:**
- Consumes: `Normalized` (Task 4).
- Produces:

```rust
pub enum StepsError { TooFew, NotAscending }                  // thiserror
pub struct Steps { /* Vec<f32>, strictly ascending, finite, at least two */ }   // Debug, Clone, PartialEq
impl Steps {
    pub fn new(values: impl Into<Vec<f32>>) -> Result<Self, StepsError>;
    pub fn len(&self) -> usize;               // >= 2
    pub fn is_empty(&self) -> bool;           // always false (clippy len_without_is_empty)
    pub fn values(&self) -> &[f32];
    pub fn value(&self, index: usize) -> f32;             // index clamped to the last step
    pub fn nearest(&self, plain: f32) -> usize;           // ties go to the lower step; plain clamps into [first, last] first
    pub fn position(&self, index: usize) -> Normalized;   // index / (len - 1): even on the dial (decision U12), NOT range.to_normalized(value(index))
    pub fn step_by(&self, index: usize, delta: i32) -> usize;   // add-then-clamp to 0..len
}
```

- [ ] **Step 1: Write the failing tests**

In `value/mod.rs` add `mod steps;` after `mod range;` and `pub use steps::{Steps, StepsError};` after
the `range` re-export. Create `crates/ui-kit/src/value/steps.rs` with the tests only:

```rust
//! A discrete list of plain values, such as gain-reduction steps of 1, 3, 7 and 10 dB.

#[cfg(test)]
mod tests {
    use super::*;

    fn gain_reduction() -> Steps {
        Steps::new([1.0, 3.0, 7.0, 10.0]).unwrap()
    }

    #[test]
    fn positions_are_even_whatever_the_values_are() {
        let steps = gain_reduction();
        let positions: Vec<f32> = (0..4).map(|i| steps.position(i).get()).collect();
        assert_eq!(positions, vec![0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]);
    }

    #[test]
    fn nearest_snaps_and_breaks_ties_downwards() {
        let steps = gain_reduction();
        assert_eq!(steps.nearest(0.0), 0);
        assert_eq!(steps.nearest(2.0), 0);
        assert_eq!(steps.nearest(2.1), 1);
        assert_eq!(steps.nearest(8.4), 2);
        assert_eq!(steps.nearest(99.0), 3);
    }

    #[test]
    fn nearest_clamps_plain_before_the_scan() {
        let steps = gain_reduction();
        assert_eq!(steps.nearest(1e10), 3);
        assert_eq!(steps.nearest(-1e10), 0);
        assert_eq!(steps.nearest(f32::INFINITY), 3);
        assert_eq!(steps.nearest(f32::NEG_INFINITY), 0);
        assert_eq!(steps.nearest(f32::NAN), 0);
    }

    #[test]
    fn step_by_clamps_at_both_ends() {
        let steps = gain_reduction();
        assert_eq!(steps.step_by(1, 1), 2);
        assert_eq!(steps.step_by(3, 1), 3);
        assert_eq!(steps.step_by(0, -1), 0);
        assert_eq!(steps.step_by(0, 100), 3);
    }

    #[test]
    fn value_clamps_the_index() {
        let steps = gain_reduction();
        assert_eq!(steps.value(2), 7.0);
        assert_eq!(steps.value(40), 10.0);
    }

    #[test]
    fn invalid_lists_are_rejected() {
        assert_eq!(Steps::new([1.0]), Err(StepsError::TooFew));
        assert_eq!(Steps::new([2.0, 2.0]), Err(StepsError::NotAscending));
        assert_eq!(Steps::new([3.0, 1.0]), Err(StepsError::NotAscending));
        assert_eq!(Steps::new([1.0, f32::NAN]), Err(StepsError::NotAscending));
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --no-default-features value::steps`
Expected: FAIL to compile: ``cannot find type `Steps` in this scope``.

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `steps.rs` with:

```rust
//! A discrete list of plain values, such as gain-reduction steps of 1, 3, 7 and 10 dB.

use super::Normalized;

/// A step list that cannot be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StepsError {
    /// At least two steps are needed.
    #[error("a step list needs at least two values")]
    TooFew,
    /// Values must be finite and strictly ascending.
    #[error("step values must be finite and strictly ascending")]
    NotAscending,
}

/// Strictly ascending plain values. Step `i` sits at `i / (len - 1)` of the dial sweep,
/// whatever the plain values are (decision U12).
#[derive(Debug, Clone, PartialEq)]
pub struct Steps {
    values: Vec<f32>,
}

impl Steps {
    /// Validates and stores the values.
    pub fn new(values: impl Into<Vec<f32>>) -> Result<Self, StepsError> {
        let values = values.into();
        if values.len() < 2 {
            return Err(StepsError::TooFew);
        }
        let ascending =
            values.iter().all(|v| v.is_finite()) && values.windows(2).all(|w| w[0] < w[1]);
        if !ascending {
            return Err(StepsError::NotAscending);
        }
        Ok(Self { values })
    }

    /// Number of steps (at least two).
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Always false; a step list has at least two values.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// All plain values in order.
    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// The plain value of step `index`, clamped to the last step.
    pub fn value(&self, index: usize) -> f32 {
        self.values[index.min(self.values.len() - 1)]
    }

    /// The index of the step closest to `plain`; a tie goes to the lower step.
    /// `plain` clamps into `[first, last]` before the scan, so non-finite and
    /// out-of-range values snap to an end step (`NaN` behaves like the minimum).
    pub fn nearest(&self, plain: f32) -> usize {
        let min = self.values[0];
        let max = self.values[self.values.len() - 1];
        let plain = if plain.is_nan() {
            min
        } else {
            plain.clamp(min, max)
        };
        let mut best = 0;
        let mut best_distance = f32::INFINITY;
        for (index, value) in self.values.iter().enumerate() {
            let distance = (value - plain).abs();
            if distance < best_distance {
                best = index;
                best_distance = distance;
            }
        }
        best
    }

    /// The even position of step `index` on the dial sweep: the index-space
    /// position of decision U12, NOT `range.to_normalized(value(index))` — for
    /// the value-based position use [`super::ValueRange::to_normalized`].
    pub fn position(&self, index: usize) -> Normalized {
        Normalized::new(index.min(self.values.len() - 1) as f32 / (self.values.len() - 1) as f32)
    }

    /// Moves `delta` steps from `index`, staying inside the list.
    /// Add-then-clamp: the delta is added to `index` first, and only the
    /// result is clamped into `0..len`.
    pub fn step_by(&self, index: usize, delta: i32) -> usize {
        let last = self.values.len() as i64 - 1;
        (index as i64 + i64::from(delta)).clamp(0, last) as usize
    }
}
```

- [ ] **Step 4: Run to verify success**

Run: `cargo test -p infamous-ui-kit --no-default-features value::`
Expected: PASS, 16 tests (the 10 from Task 4 and 6 new).

- [ ] **Step 5: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add Steps with nearest-step snapping and even dial positions"
```

**Expected output:** `rs-check` green; one commit.
