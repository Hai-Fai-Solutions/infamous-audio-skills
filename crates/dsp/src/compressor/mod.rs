//! A VCA feed-forward compressor with a soft knee measured in dB.
//!
//! The gain computer is the standard static curve (Giannoulis, Massberg and Reiss, 2012): a 6 dB
//! knee centred on the threshold, linear in dB above it. The detector, the attack/release
//! smoothing and the factory presets are those of infamous-audio v0.11.0; its gain curve was not
//! kept, because it measured the knee in linear amplitude and so never reached the set ratio.

mod preset;
mod settings;

pub use preset::CompressorPreset;

pub use settings::{
    ATTACK_RANGE, CompressorSettings, MAKEUP_RANGE, RATIO_RANGE, RELEASE_RANGE, THRESHOLD_MAX,
    THRESHOLD_MIN, WET_RANGE, auto_makeup,
};

use infamous_units::{Milliseconds, SampleRate};

use crate::effect::{AudioEffect, ChannelSupport};
use crate::ramp::Ramp;

/// Width of the soft knee, centred on the threshold, in dB.
const KNEE_WIDTH_DB: f32 = 6.0;
/// Envelope values below this count as silence (-180 dB), so `log10` never sees zero.
const SILENCE: f32 = 1.0e-9;
/// Ramp time for the makeup gain and the wet amount.
const SMOOTHING_MS: f32 = 5.0;

/// Exponential smoothing coefficient for a time constant; 0 for a time of zero.
fn smoothing_coefficient(time: Milliseconds, rate: SampleRate) -> f32 {
    let rc = (time.0 / 1000.0) * rate.0 as f32;
    if rc <= 0.0 { 0.0 } else { (-1.0 / rc).exp() }
}

/// The compressor. One envelope follows the louder of the channels, so both get the same gain.
#[derive(Debug, Clone)]
pub struct Compressor {
    rate: SampleRate,
    settings: CompressorSettings,
    attack_coef: f32,
    release_coef: f32,
    makeup: Ramp,
    wet: Ramp,
    envelope: f32,
}

impl Compressor {
    /// A compressor at rest with `settings` already in force (no ramp).
    pub fn new(rate: SampleRate, settings: CompressorSettings) -> Self {
        let s = settings.clamped();
        Self {
            rate,
            settings: s,
            attack_coef: smoothing_coefficient(s.attack, rate),
            release_coef: smoothing_coefficient(s.release, rate),
            makeup: Ramp::new(10.0_f32.powf(s.makeup.0 / 20.0)),
            wet: Ramp::new(s.wet_pct / 100.0),
            envelope: 0.0,
        }
    }

    /// Settings currently in force (after clamping).
    pub fn settings(&self) -> CompressorSettings {
        self.settings
    }

    /// Changes the settings. Makeup and wet ramp over 5 ms; the rest takes effect at once.
    pub fn set_settings(&mut self, settings: CompressorSettings) {
        let s = settings.clamped();
        let frames = (SMOOTHING_MS / 1000.0 * self.rate.0 as f32) as u32;
        self.attack_coef = smoothing_coefficient(s.attack, self.rate);
        self.release_coef = smoothing_coefficient(s.release, self.rate);
        self.makeup
            .set_target(10.0_f32.powf(s.makeup.0 / 20.0), frames);
        self.wet.set_target(s.wet_pct / 100.0, frames);
        self.settings = s;
    }

    /// Gain reduction in dB (zero or negative) for a detector level of `level_db`.
    fn reduction_db(&self, level_db: f32) -> f32 {
        let slope = 1.0 / self.settings.ratio - 1.0;
        let over = level_db - self.settings.threshold.0;
        if 2.0 * over < -KNEE_WIDTH_DB {
            0.0
        } else if 2.0 * over.abs() <= KNEE_WIDTH_DB {
            let into_knee = over + KNEE_WIDTH_DB / 2.0;
            slope * into_knee * into_knee / (2.0 * KNEE_WIDTH_DB)
        } else {
            slope * over
        }
    }

    /// Linear gain for an envelope value.
    fn gain(&self, envelope: f32) -> f32 {
        let level_db = 20.0 * envelope.max(SILENCE).log10();
        let reduction = self.reduction_db(level_db);
        if reduction == 0.0 {
            1.0
        } else {
            10.0_f32.powf(reduction / 20.0)
        }
    }

    /// Updates the envelope with `level` and returns `(gain, makeup, wet)` for this frame.
    fn advance(&mut self, level: f32) -> (f32, f32, f32) {
        let coefficient = if level > self.envelope {
            self.attack_coef
        } else {
            self.release_coef
        };
        self.envelope = self.envelope * coefficient + level * (1.0 - coefficient);
        (
            self.gain(self.envelope),
            self.makeup.next(),
            self.wet.next(),
        )
    }

    /// Compresses one mono block in place.
    pub fn process_mono(&mut self, samples: &mut [f32]) {
        for sample in samples.iter_mut() {
            let (gain, makeup, wet) = self.advance(sample.abs());
            let dry = 1.0 - wet;
            let compressed = (*sample * gain) * makeup;
            *sample = dry * *sample + wet * compressed;
        }
    }

    /// Compresses a stereo block in place with a linked detector (`max(|L|, |R|)`).
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (gain, makeup, wet) = self.advance(l.abs().max(r.abs()));
            let dry = 1.0 - wet;
            *l = dry * *l + wet * ((*l * gain) * makeup);
            *r = dry * *r + wet * ((*r * gain) * makeup);
        }
    }
}

impl AudioEffect for Compressor {
    fn channel_support(&self) -> ChannelSupport {
        ChannelSupport::Either
    }

    fn reset(&mut self) {
        self.envelope = 0.0;
    }

    fn process(&mut self, channels: &mut [&mut [f32]]) {
        match channels {
            [mono] => self.process_mono(mono),
            [left, right, ..] => self.process_stereo(left, right),
            [] => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_units::Db;

    fn noise(len: usize, seed: u32) -> Vec<f32> {
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((state >> 8) as f32 / 8_388_608.0 - 1.0) * 0.9
            })
            .collect()
    }

    fn settings() -> CompressorSettings {
        CompressorSettings {
            threshold: Db(-20.0),
            ratio: 4.0,
            attack: Milliseconds(5.0),
            release: Milliseconds(100.0),
            makeup: Db(6.0),
            wet_pct: 100.0,
        }
    }

    /// A fast-attack compressor with no makeup, fully wet, for measuring the static curve.
    fn at(threshold_db: f32, ratio: f32) -> Compressor {
        Compressor::new(
            SampleRate(48_000),
            CompressorSettings {
                threshold: Db(threshold_db),
                ratio,
                attack: Milliseconds(0.1),
                release: Milliseconds(100.0),
                makeup: Db(0.0),
                wet_pct: 100.0,
            },
        )
    }

    #[test]
    fn the_curve_is_the_standard_db_soft_knee() {
        let c = at(-12.0, 4.0);
        // (level in dB, expected gain reduction in dB): below the knee, both edges, the
        // threshold itself, and well above the knee.
        for (level, expected) in [
            (-30.0, 0.0),
            (-15.0, 0.0),
            (-12.0, -0.5625),
            (-9.0, -2.25),
            (-6.0, -4.5),
            (0.0, -9.0),
        ] {
            let got = c.reduction_db(level);
            assert!(
                (got - expected).abs() < 1e-4,
                "{level} dB: got {got}, expected {expected}"
            );
        }
    }

    #[test]
    fn the_curve_is_continuous_through_both_knee_edges() {
        for ratio in [1.5_f32, 4.0, 20.0] {
            let c = at(-12.0, ratio);
            let mut previous = c.reduction_db(-40.0);
            let mut level = -39.99_f32;
            while level < 6.0 {
                let now = c.reduction_db(level);
                assert!(
                    (now - previous).abs() < 0.011,
                    "ratio {ratio}: jump {previous} -> {now} at {level} dB"
                );
                previous = now;
                level += 0.01;
            }
        }
    }

    #[test]
    fn a_louder_input_is_never_quieter_at_the_output() {
        let c = at(-18.0, 8.0);
        let mut last = f32::NEG_INFINITY;
        let mut level = -60.0_f32;
        while level <= 6.0 {
            let out = level + c.reduction_db(level);
            assert!(out >= last - 1e-5, "output fell at {level} dB");
            last = out;
            level += 0.05;
        }
    }

    #[test]
    fn a_ratio_of_one_never_reduces_gain() {
        let c = at(-20.0, 1.0);
        for level in [-60.0, -20.0, -10.0, 0.0, 6.0] {
            assert_eq!(c.reduction_db(level), 0.0, "{level} dB");
        }
    }

    #[test]
    fn a_zero_envelope_has_unity_gain() {
        let c = at(-60.0, 20.0);
        assert_eq!(c.gain(0.0), 1.0);
        assert!(c.gain(f32::MIN_POSITIVE).is_finite());
    }

    #[test]
    fn a_signal_above_the_knee_comes_out_one_ratio_th_over() {
        // 0.5 is about -6.02 dB, i.e. about 5.98 dB over a -12 dB threshold: past the knee
        // (+3 dB), so a 4:1 compressor leaves it about 1.49 dB over.
        let mut c = at(-12.0, 4.0);
        let mut block = vec![0.5_f32; 48_000];
        c.process_mono(&mut block);
        let in_over = 20.0 * 0.5_f32.log10() + 12.0;
        let out_over = 20.0 * block[47_999].log10() + 12.0;
        assert!(
            (out_over - in_over / 4.0).abs() < 0.01,
            "{out_over} dB over, expected {}",
            in_over / 4.0
        );
    }

    #[test]
    fn output_is_finite_and_bounded_for_threshold_and_ratio_extremes() {
        for threshold in [0.0_f32, -60.0] {
            for ratio in [1.0_f32, 20.0] {
                let mut out = noise(10_000, 13);
                at(threshold, ratio).process_mono(&mut out);
                assert!(
                    out.iter().all(|v| v.is_finite() && v.abs() <= 1.0),
                    "threshold {threshold}, ratio {ratio}"
                );
            }
        }
    }

    #[test]
    fn wet_zero_is_the_identity() {
        let input = noise(1_000, 3);
        let mut out = input.clone();
        let s = CompressorSettings {
            wet_pct: 0.0,
            ..settings()
        };
        Compressor::new(SampleRate(44_100), s).process_mono(&mut out);
        assert_eq!(out, input);
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = noise(5_000, 11);
        let mut whole = input.clone();
        Compressor::new(SampleRate(48_000), settings()).process_mono(&mut whole);
        for block in [1_usize, 64, 333, 4_096] {
            let mut split = input.clone();
            let mut c = Compressor::new(SampleRate(48_000), settings());
            for chunk in split.chunks_mut(block) {
                c.process_mono(chunk);
            }
            assert_eq!(split, whole, "block {block}");
        }
    }

    #[test]
    fn identical_stereo_channels_match_the_mono_result() {
        let input = noise(4_000, 5);
        let mut mono = input.clone();
        Compressor::new(SampleRate(48_000), settings()).process_mono(&mut mono);
        let (mut l, mut r) = (input.clone(), input);
        Compressor::new(SampleRate(48_000), settings()).process_stereo(&mut l, &mut r);
        assert_eq!(l, mono);
        assert_eq!(r, mono);
    }

    #[test]
    fn the_louder_channel_drives_both() {
        let mut quiet = vec![0.01_f32; 2_000];
        let mut loud = vec![0.9_f32; 2_000];
        Compressor::new(SampleRate(48_000), settings()).process_stereo(&mut quiet, &mut loud);
        let mut alone = vec![0.01_f32; 2_000];
        Compressor::new(SampleRate(48_000), settings()).process_mono(&mut alone);
        // Alone, the quiet signal is far below the threshold; next to the loud channel it is
        // turned down with it.
        assert!(quiet[1_999] < alone[1_999]);
    }

    #[test]
    fn output_is_finite_and_bounded_for_extreme_settings() {
        let extreme = CompressorSettings {
            threshold: Db(-60.0),
            ratio: 20.0,
            attack: Milliseconds(0.1),
            release: Milliseconds(10.0),
            makeup: Db(24.0),
            wet_pct: 100.0,
        };
        let mut out = noise(10_000, 9);
        Compressor::new(SampleRate(48_000), extreme).process_mono(&mut out);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 20.0));
    }

    #[test]
    fn silence_stays_silent_and_reset_clears_the_envelope() {
        let mut c = Compressor::new(SampleRate(48_000), settings());
        let mut loud = vec![0.9_f32; 4_800];
        c.process_mono(&mut loud);
        c.reset();
        let mut silence = vec![0.0_f32; 64];
        c.process_mono(&mut silence);
        assert!(silence.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn a_wet_change_ramps_instead_of_jumping() {
        let dry = CompressorSettings {
            wet_pct: 0.0,
            ..settings()
        };
        let mut c = Compressor::new(SampleRate(48_000), dry);
        c.set_settings(settings());
        let mut out = vec![0.5_f32; 480];
        c.process_mono(&mut out);
        assert!((out[1] - out[0]).abs() < 0.01, "first step too large");
    }

    #[test]
    fn works_through_the_effect_trait_for_mono_and_stereo() {
        let mut effect: Box<dyn AudioEffect> =
            Box::new(Compressor::new(SampleRate(48_000), settings()));
        assert_eq!(effect.channel_support(), ChannelSupport::Either);
        assert_eq!(effect.latency(), 0);
        let mut mono = vec![0.5_f32; 256];
        effect.process(&mut [&mut mono[..]]);
        let (mut l, mut r) = (vec![0.5_f32; 256], vec![0.5_f32; 256]);
        effect.reset();
        effect.process(&mut [&mut l[..], &mut r[..]]);
        assert_eq!(l, mono);
    }
}
