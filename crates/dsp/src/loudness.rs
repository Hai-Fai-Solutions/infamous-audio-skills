//! Integrated loudness (ITU-R BS.1770-4 / EBU R128) and the export finalise gain.

use ebur128::{EbuR128, Mode};
use infamous_units::SampleRate;

/// Streaming integrated-loudness meter.
pub struct LoudnessMeter {
    inner: EbuR128,
}

impl LoudnessMeter {
    /// A meter for `channels` channels at `rate`.
    pub fn new(rate: SampleRate, channels: u32) -> Result<Self, String> {
        EbuR128::new(channels, rate.0, Mode::I)
            .map(|inner| Self { inner })
            .map_err(|e| e.to_string())
    }

    /// Adds a planar block.
    pub fn push_planar(&mut self, channels: &[&[f32]]) -> Result<(), String> {
        self.inner
            .add_frames_planar_f32(channels)
            .map_err(|e| e.to_string())
    }

    /// Gated integrated loudness in LUFS, or `None` when nothing is loud enough to measure.
    pub fn integrated(&self) -> Option<f64> {
        self.inner.loudness_global().ok().filter(|v| v.is_finite())
    }
}

/// How an export is finalised (setting `mix_render_mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalizeMode {
    /// Gain to the loudness target, then down-only to the true-peak ceiling.
    Loudness,
    /// Down-only to the true-peak ceiling.
    Peak,
    /// No gain at all: the stems of one export keep their relative levels.
    Unity,
}

/// The single static gain that finalises a mix, as v0.11.0's `finalize_mix_bus` did.
///
/// `true_peak` is the linear true peak of the un-gained mix; `ceiling_db` the true-peak ceiling.
pub fn finalize_gain(
    mode: FinalizeMode,
    lufs: Option<f64>,
    true_peak: f64,
    target_lufs: f64,
    ceiling_db: f64,
) -> f64 {
    if mode == FinalizeMode::Unity {
        return 1.0;
    }
    let mut gain = 1.0;
    if mode == FinalizeMode::Loudness
        && let Some(measured) = lufs
    {
        gain = 10.0_f64.powf((target_lufs - measured) / 20.0);
    }
    let peak = true_peak * gain;
    if peak > 0.0 {
        let peak_db = 20.0 * peak.log10();
        if peak_db > ceiling_db {
            gain *= 10.0_f64.powf((ceiling_db - peak_db) / 20.0);
        }
    }
    gain
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| amp * (2.0 * std::f32::consts::PI * 997.0 * n as f32 / 48_000.0).sin())
            .collect()
    }

    #[test]
    fn a_stereo_tone_measures_close_to_its_level() {
        let x = tone(0.1, 96_000);
        let mut m = LoudnessMeter::new(SampleRate(48_000), 2).unwrap();
        m.push_planar(&[&x, &x]).unwrap();
        let lufs = m.integrated().unwrap();
        assert!((lufs + 20.0).abs() < 0.15, "lufs {lufs}");
    }

    #[test]
    fn digital_silence_has_no_loudness() {
        let x = vec![0.0_f32; 96_000];
        let mut m = LoudnessMeter::new(SampleRate(48_000), 2).unwrap();
        m.push_planar(&[&x, &x]).unwrap();
        assert_eq!(m.integrated(), None);
    }

    #[test]
    fn loudness_mode_gains_to_the_target() {
        let g = finalize_gain(FinalizeMode::Loudness, Some(-30.0), 0.01, -23.0, -1.0);
        assert!((g - 10.0_f64.powf(7.0 / 20.0)).abs() < 1e-9);
    }

    #[test]
    fn the_ceiling_clamps_after_the_loudness_gain() {
        // +7 dB would put a 0.8 peak (-1.94 dBFS) at +5.06 dBFS; the ceiling pulls it back.
        let g = finalize_gain(FinalizeMode::Loudness, Some(-30.0), 0.8, -23.0, -1.0);
        let final_peak_db = 20.0 * (0.8 * g).log10();
        assert!((final_peak_db + 1.0).abs() < 1e-9);
    }

    #[test]
    fn peak_mode_never_boosts() {
        assert_eq!(
            finalize_gain(FinalizeMode::Peak, Some(-40.0), 0.1, -23.0, -1.0),
            1.0
        );
        let g = finalize_gain(FinalizeMode::Peak, None, 2.0, -23.0, -1.0);
        assert!((20.0 * (2.0 * g).log10() + 1.0).abs() < 1e-9);
    }

    #[test]
    fn unmeasurable_loudness_skips_the_gain_step_only() {
        assert_eq!(
            finalize_gain(FinalizeMode::Loudness, None, 0.5, -23.0, -1.0),
            1.0
        );
        assert_eq!(
            finalize_gain(FinalizeMode::Loudness, None, 0.0, -23.0, -1.0),
            1.0
        );
    }

    #[test]
    fn unity_never_changes_the_level() {
        for (lufs, peak) in [(Some(-30.0), 0.1), (Some(-3.0), 4.0), (None, 0.0)] {
            assert_eq!(
                finalize_gain(FinalizeMode::Unity, lufs, peak, -14.0, -1.0),
                1.0
            );
        }
    }
}
