//! Compressor settings, their ranges and the makeup-gain helper.

use infamous_units::{Db, Milliseconds};

/// Lowest threshold.
pub const THRESHOLD_MIN: Db = Db(-60.0);
/// Highest threshold.
pub const THRESHOLD_MAX: Db = Db(0.0);
/// Ratio range, `n:1`.
pub const RATIO_RANGE: (f32, f32) = (1.0, 20.0);
/// Attack time range.
pub const ATTACK_RANGE: (Milliseconds, Milliseconds) = (Milliseconds(0.1), Milliseconds(100.0));
/// Release time range.
pub const RELEASE_RANGE: (Milliseconds, Milliseconds) = (Milliseconds(10.0), Milliseconds(1000.0));
/// Makeup gain range.
pub const MAKEUP_RANGE: (Db, Db) = (Db(0.0), Db(24.0));
/// Wet range in percent.
pub const WET_RANGE: (f32, f32) = (0.0, 100.0);

/// Compressor settings; the documented ranges are enforced by [`CompressorSettings::clamped`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompressorSettings {
    /// Level above which compression starts.
    pub threshold: Db,
    /// Compression ratio, `n:1`.
    pub ratio: f32,
    /// Envelope attack time.
    pub attack: Milliseconds,
    /// Envelope release time.
    pub release: Milliseconds,
    /// Gain applied to the compressed signal.
    pub makeup: Db,
    /// Share of the compressed signal in the output: 0 is dry, 100 is fully compressed.
    pub wet_pct: f32,
}

impl Default for CompressorSettings {
    fn default() -> Self {
        Self {
            threshold: Db(-24.0),
            ratio: 2.0,
            attack: Milliseconds(10.0),
            release: Milliseconds(100.0),
            makeup: Db(0.0),
            wet_pct: 0.0,
        }
    }
}

/// `value` limited to `[low, high]`; NaN becomes `fallback`.
fn fit(value: f32, fallback: f32, low: f32, high: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(low, high)
    }
}

impl CompressorSettings {
    /// The same settings with every value moved into its range; NaN becomes the default.
    pub fn clamped(self) -> Self {
        let d = Self::default();
        Self {
            threshold: Db(fit(
                self.threshold.0,
                d.threshold.0,
                THRESHOLD_MIN.0,
                THRESHOLD_MAX.0,
            )),
            ratio: fit(self.ratio, d.ratio, RATIO_RANGE.0, RATIO_RANGE.1),
            attack: Milliseconds(fit(
                self.attack.0,
                d.attack.0,
                ATTACK_RANGE.0.0,
                ATTACK_RANGE.1.0,
            )),
            release: Milliseconds(fit(
                self.release.0,
                d.release.0,
                RELEASE_RANGE.0.0,
                RELEASE_RANGE.1.0,
            )),
            makeup: Db(fit(
                self.makeup.0,
                d.makeup.0,
                MAKEUP_RANGE.0.0,
                MAKEUP_RANGE.1.0,
            )),
            wet_pct: fit(self.wet_pct, d.wet_pct, WET_RANGE.0, WET_RANGE.1),
        }
    }
}

/// Makeup gain that keeps the level roughly constant for `ratio`: `20·log10(ratio / (ratio − 1))`.
/// A ratio of 1 or less needs none.
pub fn auto_makeup(ratio: f32) -> Db {
    if ratio <= 1.0 {
        return Db(0.0);
    }
    Db(20.0 * (ratio / (ratio - 1.0)).log10())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_inside_their_ranges() {
        let d = CompressorSettings::default();
        assert_eq!(d.clamped(), d);
    }

    #[test]
    fn out_of_range_and_nan_settings_are_clamped() {
        let wild = CompressorSettings {
            threshold: Db(f32::NAN),
            ratio: 99.0,
            attack: Milliseconds(-1.0),
            release: Milliseconds(1e9),
            makeup: Db(100.0),
            wet_pct: 250.0,
        }
        .clamped();
        assert_eq!(wild.threshold, Db(-24.0));
        assert_eq!(wild.ratio, 20.0);
        assert_eq!(wild.attack, Milliseconds(0.1));
        assert_eq!(wild.release, Milliseconds(1000.0));
        assert_eq!(wild.makeup, Db(24.0));
        assert_eq!(wild.wet_pct, 100.0);
    }

    #[test]
    fn auto_makeup_matches_the_documented_values() {
        assert!((auto_makeup(4.0).0 - 2.4988).abs() < 0.01);
        assert!((auto_makeup(2.0).0 - 6.0206).abs() < 0.01);
        assert_eq!(auto_makeup(1.0), Db(0.0));
        assert_eq!(auto_makeup(0.5), Db(0.0));
    }
}
