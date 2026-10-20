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

    /// This position moved by `delta`, clamped. A non-finite `delta` moves nothing.
    pub fn offset(self, delta: f32) -> Self {
        if !delta.is_finite() {
            return self;
        }
        Self::new(self.0 + delta)
    }
}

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

    #[test]
    fn offset_ignores_a_non_finite_delta() {
        assert_eq!(Normalized::new(0.4).offset(f32::NAN).get(), 0.4);
        assert_eq!(Normalized::new(0.4).offset(f32::INFINITY).get(), 0.4);
        assert_eq!(Normalized::new(0.4).offset(f32::NEG_INFINITY).get(), 0.4);
    }
}
