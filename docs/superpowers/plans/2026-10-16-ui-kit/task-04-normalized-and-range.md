# Task 4 — `Normalized` and `ValueRange`

> This is Task 4 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 4: `Normalized` and `ValueRange`

**Files:**
- Create: `crates/ui-kit/src/value/mod.rs`, `crates/ui-kit/src/value/normalized.rs`, `crates/ui-kit/src/value/range.rs`
- Modify: `crates/ui-kit/src/lib.rs`

**Interfaces:**
- Consumes: nothing.
- Produces (all in `infamous_ui_kit::value`, no Vizia):

```rust
pub struct Normalized(/* f32 in 0..=1 */);        // Debug, Clone, Copy, PartialEq, PartialOrd, Default
impl Normalized {
    pub const MIN: Self;  pub const MAX: Self;
    pub fn new(value: f32) -> Self;                // clamps; NaN -> 0
    pub fn get(self) -> f32;
    pub fn offset(self, delta: f32) -> Self;       // moved and clamped
}
pub enum Scale { Linear, Logarithmic, Power(f32) }
pub enum RangeError { Bounds, LogNeedsPositiveMin, Exponent }   // thiserror
pub struct ValueRange { /* min, max, scale */ }    // Debug, Clone, Copy, PartialEq
impl ValueRange {
    pub const UNIT: Self;                          // 0..=1 linear
    pub fn new(min: f32, max: f32, scale: Scale) -> Result<Self, RangeError>;
    pub fn linear(min: f32, max: f32) -> Result<Self, RangeError>;
    pub fn min(&self) -> f32;  pub fn max(&self) -> f32;  pub fn scale(&self) -> Scale;
    pub fn is_bipolar(&self) -> bool;
    pub fn to_normalized(&self, plain: f32) -> Normalized;   // clamps plain into the range
    pub fn to_plain(&self, position: Normalized) -> f32;
}
```

Maths: linear `min + n*(max-min)`; logarithmic `min * (max/min)^n`; power
`min + (max-min) * n^p`. dB parameters use `Linear` over the dB range.

- [ ] **Step 1: Write the failing tests**

`crates/ui-kit/src/value/mod.rs`:

```rust
//! Pure value types: positions, ranges, steps and text.

mod normalized;
mod range;

pub use normalized::Normalized;
pub use range::{RangeError, Scale, ValueRange};
```

Add `pub mod value;` to `crates/ui-kit/src/lib.rs` (after the crate docs).

`crates/ui-kit/src/value/normalized.rs` (tests only for now):

```rust
//! A parameter position in the closed interval `0..=1`.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn construction_clamps_into_the_unit_interval() {
        assert_eq!(Normalized::new(-0.5).get(), 0.0);
        assert_eq!(Normalized::new(1.5).get(), 1.0);
        assert_eq!(Normalized::new(0.25).get(), 0.25);
    }

    #[test]
    fn nan_and_infinities_are_handled() {
        assert_eq!(Normalized::new(f32::NAN).get(), 0.0);
        assert_eq!(Normalized::new(f32::INFINITY).get(), 1.0);
        assert_eq!(Normalized::new(f32::NEG_INFINITY).get(), 0.0);
    }

    #[test]
    fn offset_moves_and_clamps() {
        assert_eq!(Normalized::new(0.5).offset(0.25).get(), 0.75);
        assert_eq!(Normalized::new(0.9).offset(0.5), Normalized::MAX);
        assert_eq!(Normalized::new(0.1).offset(-0.5), Normalized::MIN);
    }
}
```

`crates/ui-kit/src/value/range.rs` (tests only for now):

```rust
//! Conversion between plain parameter values and normalised positions.

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32, tolerance: f32) {
        assert!(
            (a - b).abs() <= tolerance,
            "{a} is not within {tolerance} of {b}"
        );
    }

    #[test]
    fn linear_maps_the_ends_and_the_middle() {
        let range = ValueRange::linear(-60.0, 0.0).unwrap();
        assert_eq!(range.to_normalized(-60.0).get(), 0.0);
        assert_eq!(range.to_normalized(0.0).get(), 1.0);
        close(range.to_normalized(-30.0).get(), 0.5, 1e-6);
        close(range.to_plain(Normalized::new(0.25)), -45.0, 1e-4);
    }

    #[test]
    fn logarithmic_midpoint_is_the_geometric_mean() {
        let range = ValueRange::new(20.0, 20_000.0, Scale::Logarithmic).unwrap();
        close(range.to_plain(Normalized::new(0.5)), 632.455, 0.01);
        close(range.to_normalized(632.455).get(), 0.5, 1e-4);
    }

    #[test]
    fn power_scale_gives_low_values_more_room() {
        let range = ValueRange::new(0.0, 100.0, Scale::Power(2.0)).unwrap();
        close(range.to_plain(Normalized::new(0.5)), 25.0, 1e-4);
        close(range.to_normalized(25.0).get(), 0.5, 1e-5);
    }

    #[test]
    fn out_of_range_plain_values_clamp() {
        let range = ValueRange::linear(0.0, 10.0).unwrap();
        assert_eq!(range.to_normalized(-5.0).get(), 0.0);
        assert_eq!(range.to_normalized(50.0).get(), 1.0);
        assert_eq!(range.to_normalized(f32::NAN).get(), 0.0);
    }

    #[test]
    fn round_trip_is_stable_for_every_scale() {
        let ranges = [
            ValueRange::linear(-24.0, 24.0).unwrap(),
            ValueRange::new(0.1, 100.0, Scale::Logarithmic).unwrap(),
            ValueRange::new(0.0, 1.0, Scale::Power(3.0)).unwrap(),
        ];
        for range in ranges {
            let mut previous = f32::NEG_INFINITY;
            for i in 0..=100 {
                let n = Normalized::new(i as f32 / 100.0);
                let plain = range.to_plain(n);
                assert!(plain >= previous, "mapping must be monotonic");
                previous = plain;
                close(range.to_normalized(plain).get(), n.get(), 1e-4);
            }
        }
    }

    #[test]
    fn invalid_ranges_are_rejected() {
        assert_eq!(ValueRange::linear(1.0, 1.0), Err(RangeError::Bounds));
        assert_eq!(ValueRange::linear(2.0, 1.0), Err(RangeError::Bounds));
        assert_eq!(ValueRange::linear(f32::NAN, 1.0), Err(RangeError::Bounds));
        assert_eq!(
            ValueRange::new(0.0, 10.0, Scale::Logarithmic),
            Err(RangeError::LogNeedsPositiveMin)
        );
        assert_eq!(
            ValueRange::new(0.0, 10.0, Scale::Power(0.0)),
            Err(RangeError::Exponent)
        );
    }

    #[test]
    fn bipolar_ranges_are_detected() {
        assert!(ValueRange::linear(-12.0, 12.0).unwrap().is_bipolar());
        assert!(!ValueRange::linear(0.0, 12.0).unwrap().is_bipolar());
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --no-default-features value::`
Expected: FAIL to compile: ``cannot find type `Normalized` in this scope`` / ``unresolved import
`normalized::Normalized``` and the same for `ValueRange`, `Scale`, `RangeError`.

- [ ] **Step 3: Implement `Normalized`**

Replace everything above `#[cfg(test)]` in `normalized.rs` with (the tests stay as they are):

```rust
//! A parameter position in the closed interval `0..=1`.

/// A position in `[0, 1]`. Construction clamps; `NaN` becomes `0`.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Normalized(f32);

impl Normalized {
    /// The lowest position.
    pub const MIN: Self = Self(0.0);
    /// The highest position.
    pub const MAX: Self = Self(1.0);

    /// Clamps `value` into `[0, 1]`; `NaN` becomes `0`.
    pub fn new(value: f32) -> Self {
        if value.is_nan() {
            Self(0.0)
        } else {
            Self(value.clamp(0.0, 1.0))
        }
    }

    /// The position as a plain `f32` in `[0, 1]`.
    pub fn get(self) -> f32 {
        self.0
    }

    /// This position moved by `delta`, clamped.
    pub fn offset(self, delta: f32) -> Self {
        Self::new(self.0 + delta)
    }
}
```

- [ ] **Step 4: Implement `ValueRange`**

Replace everything above `#[cfg(test)]` in `range.rs` with:

```rust
//! Conversion between plain parameter values and normalised positions.

use super::Normalized;

/// How plain values are distributed over the normalised interval.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    /// Equal plain distance per normalised distance. Use it for dB values too.
    Linear,
    /// Equal ratio per normalised distance (frequency, time). Needs `min > 0`.
    Logarithmic,
    /// `plain = min + (max - min) * normalised^p`; `p > 1` gives more room to low values.
    Power(f32),
}

/// A range that cannot be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RangeError {
    /// `min` and `max` must be finite and `min < max`.
    #[error("range bounds must be finite and min < max")]
    Bounds,
    /// A logarithmic range needs a positive minimum.
    #[error("a logarithmic range needs min > 0")]
    LogNeedsPositiveMin,
    /// A power exponent must be finite and greater than zero.
    #[error("a power exponent must be finite and > 0")]
    Exponent,
}

/// The plain-value interval of a parameter and its scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueRange {
    min: f32,
    max: f32,
    scale: Scale,
}

impl ValueRange {
    /// The range `0..=1` on a linear scale, used by toggles.
    pub const UNIT: Self = Self {
        min: 0.0,
        max: 1.0,
        scale: Scale::Linear,
    };

    /// Builds a range, validating the bounds and the scale.
    pub fn new(min: f32, max: f32, scale: Scale) -> Result<Self, RangeError> {
        if !(min.is_finite() && max.is_finite() && min < max) {
            return Err(RangeError::Bounds);
        }
        match scale {
            Scale::Logarithmic if min <= 0.0 => return Err(RangeError::LogNeedsPositiveMin),
            Scale::Power(p) if !(p.is_finite() && p > 0.0) => return Err(RangeError::Exponent),
            _ => {}
        }
        Ok(Self { min, max, scale })
    }

    /// A linear range.
    pub fn linear(min: f32, max: f32) -> Result<Self, RangeError> {
        Self::new(min, max, Scale::Linear)
    }

    /// The lowest plain value.
    pub fn min(&self) -> f32 {
        self.min
    }

    /// The highest plain value.
    pub fn max(&self) -> f32 {
        self.max
    }

    /// The scale.
    pub fn scale(&self) -> Scale {
        self.scale
    }

    /// True when the range spans zero, so a display may draw from the centre.
    pub fn is_bipolar(&self) -> bool {
        self.min < 0.0 && self.max > 0.0
    }

    /// The normalised position of `plain` (clamped into the range).
    pub fn to_normalized(&self, plain: f32) -> Normalized {
        let plain = plain.clamp(self.min, self.max);
        let linear = (plain - self.min) / (self.max - self.min);
        let position = match self.scale {
            Scale::Linear => linear,
            Scale::Logarithmic => (plain / self.min).ln() / (self.max / self.min).ln(),
            Scale::Power(p) => linear.powf(1.0 / p),
        };
        Normalized::new(position)
    }

    /// The plain value at a normalised position.
    pub fn to_plain(&self, position: Normalized) -> f32 {
        let n = position.get();
        match self.scale {
            Scale::Linear => self.min + n * (self.max - self.min),
            Scale::Logarithmic => self.min * (self.max / self.min).powf(n),
            Scale::Power(p) => self.min + (self.max - self.min) * n.powf(p),
        }
    }
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit --no-default-features value::`
Expected: PASS, 10 tests (3 in `normalized`, 7 in `range`).

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
cargo clippy -p infamous-ui-kit --no-default-features --all-targets -- -D warnings
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add Normalized and ValueRange with linear, log and power scales"
```

**Expected output:** `rs-check` green; one commit.
