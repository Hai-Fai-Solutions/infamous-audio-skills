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
    /// The span (max - min) or the logarithmic ratio (max / min) is not finite.
    #[error("range span is not finite")]
    Span,
    /// A power exponent must be finite and in the usable range.
    #[error("a power exponent must be finite and between 1e-3 and 1e3")]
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
        if !(max - min).is_finite() {
            return Err(RangeError::Span);
        }
        match scale {
            Scale::Logarithmic => {
                if min <= 0.0 {
                    return Err(RangeError::LogNeedsPositiveMin);
                }
                if !(max / min).is_finite() {
                    return Err(RangeError::Span);
                }
            }
            Scale::Power(p) if !(p.is_finite() && (1e-3..=1e3).contains(&p)) => {
                return Err(RangeError::Exponent);
            }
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

    #[test]
    fn a_span_that_overflows_is_rejected() {
        assert_eq!(ValueRange::linear(-3e38, 3e38), Err(RangeError::Span));
    }

    #[test]
    fn a_log_ratio_that_overflows_is_rejected() {
        assert_eq!(
            ValueRange::new(1e-38, 3e38, Scale::Logarithmic),
            Err(RangeError::Span)
        );
    }

    #[test]
    fn an_extreme_power_exponent_is_rejected() {
        for e in [1e-30, 1e30, f32::NAN, f32::INFINITY] {
            assert_eq!(
                ValueRange::new(0.0, 1.0, Scale::Power(e)),
                Err(RangeError::Exponent)
            );
        }
    }

    #[test]
    fn a_sane_power_round_trips() {
        for range in [
            ValueRange::new(0.0, 1.0, Scale::Power(0.5)).unwrap(),
            ValueRange::new(0.0, 1.0, Scale::Power(3.0)).unwrap(),
        ] {
            for i in 0..=10 {
                let n = Normalized::new(i as f32 / 10.0);
                close(range.to_normalized(range.to_plain(n)).get(), n.get(), 1e-4);
            }
        }
    }
}
