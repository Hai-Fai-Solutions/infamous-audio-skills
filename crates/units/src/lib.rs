//! Unit newtypes shared by every layer: decibels, frequencies, time and frame counts.
//!
//! Mixing up dB and linear gain or samples and seconds is the classic audio bug; these types make
//! it a compile error. No dependency on any other crate of this workspace.

/// A level in decibels (power ratio of 20·log10 for amplitudes).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Db(pub f32);

impl Db {
    /// 0 dB, unity gain.
    pub const ZERO: Self = Self(0.0);
    /// Level used for "no signal" when converting from a zero amplitude.
    pub const FLOOR: Self = Self(-120.0);

    /// Linear amplitude factor of this level.
    pub fn to_linear(self) -> f32 {
        10.0_f32.powf(self.0 / 20.0)
    }

    /// Level of a linear amplitude factor; zero or negative maps to [`Db::FLOOR`].
    pub fn from_linear(gain: f32) -> Self {
        if gain <= 0.0 {
            return Self::FLOOR;
        }
        Self((20.0 * gain.log10()).max(Self::FLOOR.0))
    }
}

/// A frequency in hertz.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Hz(pub f32);

/// A duration in milliseconds (attack and release times).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Milliseconds(pub f32);

impl Milliseconds {
    /// This duration in seconds.
    pub fn to_seconds(self) -> Seconds {
        Seconds(f64::from(self.0) / 1000.0)
    }
}

/// A duration or position in seconds.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Seconds(pub f64);

/// A number of audio frames (one sample per channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct FrameCount(pub u64);

impl FrameCount {
    /// This many frames as seconds at `rate`.
    pub fn to_seconds(self, rate: SampleRate) -> Seconds {
        Seconds(self.0 as f64 / f64::from(rate.0))
    }

    /// Difference that stops at zero.
    pub fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }

    /// The smaller of two counts.
    pub fn min(self, other: Self) -> Self {
        Self(self.0.min(other.0))
    }
}

/// A sample rate in hertz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SampleRate(pub u32);

impl SampleRate {
    /// Whole frames in `duration`, rounded to nearest.
    pub fn frames_in(self, duration: Seconds) -> FrameCount {
        FrameCount((duration.0 * f64::from(self.0)).round().max(0.0) as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_round_trips_through_linear_gain() {
        assert!((Db(0.0).to_linear() - 1.0).abs() < 1e-6);
        assert!((Db(-6.0206).to_linear() - 0.5).abs() < 1e-4);
        assert!((Db::from_linear(2.0).0 - 6.0206).abs() < 1e-3);
        assert_eq!(Db::from_linear(0.0), Db(-120.0));
    }

    #[test]
    fn seconds_and_frames_convert_at_a_rate() {
        let rate = SampleRate(48_000);
        assert_eq!(rate.frames_in(Seconds(0.5)), FrameCount(24_000));
        assert!((FrameCount(48_000).to_seconds(rate).0 - 1.0).abs() < 1e-12);
    }

    #[test]
    fn milliseconds_convert_to_seconds() {
        assert!((Milliseconds(250.0).to_seconds().0 - 0.25).abs() < 1e-12);
    }

    #[test]
    fn frame_counts_saturate() {
        assert_eq!(FrameCount(3).saturating_sub(FrameCount(5)), FrameCount(0));
        assert_eq!(FrameCount(3).min(FrameCount(5)), FrameCount(3));
    }
}
