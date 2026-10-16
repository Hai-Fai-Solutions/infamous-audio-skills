//! A VCA feed-forward compressor, level-compatible with infamous-audio v0.11.0.
//!
//! The gain computer reproduces the v0.11.0 curve ("curve V1") exactly, including its soft knee
//! that is computed on the linear envelope instead of in dB. Keep it that way: the golden tests
//! compare against v0.11.0 output. A corrected curve would be a new, versioned option.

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

/// Width of the soft knee on each side of the threshold (linear amplitude, as in v0.11.0).
const KNEE_WIDTH: f32 = 3.0;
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
    threshold_lin: f32,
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
            threshold_lin: 10.0_f32.powf(s.threshold.0 / 20.0),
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
        self.threshold_lin = 10.0_f32.powf(s.threshold.0 / 20.0);
        self.makeup
            .set_target(10.0_f32.powf(s.makeup.0 / 20.0), frames);
        self.wet.set_target(s.wet_pct / 100.0, frames);
        self.settings = s;
    }

    /// Linear gain for an envelope value (the v0.11.0 curve).
    fn gain(&self, envelope: f32) -> f32 {
        let ratio = self.settings.ratio;
        let threshold = self.threshold_lin;
        let exponent = if envelope >= threshold + KNEE_WIDTH {
            let db_above = 20.0 * (envelope / threshold).log10();
            ((db_above / ratio) - db_above) / 20.0
        } else if envelope >= threshold - KNEE_WIDTH {
            let t = (envelope - (threshold - KNEE_WIDTH)) / (2.0 * KNEE_WIDTH);
            let db_full = if envelope >= threshold {
                let db_above = 20.0 * (envelope / threshold).log10();
                (db_above / ratio) - db_above
            } else {
                0.0
            };
            t * db_full / 20.0
        } else {
            0.0
        };
        10.0_f32.powf(exponent)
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

    /// The v0.11.0 algorithm, verbatim apart from the range asserts.
    fn legacy(samples: &[f32], p: &CompressorSettings, sample_rate: u32) -> Vec<f32> {
        fn coef(time_ms: f32, sample_rate: u32) -> f32 {
            let rc = (time_ms / 1000.0) * sample_rate as f32;
            if rc <= 0.0 { 0.0 } else { (-1.0 / rc).exp() }
        }
        let attack_coef = coef(p.attack.0, sample_rate);
        let release_coef = coef(p.release.0, sample_rate);
        let threshold_lin = 10.0_f32.powf(p.threshold.0 / 20.0);
        let knee_width = 3.0;
        let wet = p.wet_pct / 100.0;
        let dry = 1.0 - wet;
        let mut envelope = 0.0_f32;
        let mut output = Vec::with_capacity(samples.len());
        for &sample in samples {
            let abs = sample.abs();
            let target = if abs > envelope {
                attack_coef
            } else {
                release_coef
            };
            envelope = envelope * target + abs * (1.0 - target);
            let gain_db = if envelope >= threshold_lin + knee_width {
                let db_above = 20.0 * (envelope / threshold_lin).log10();
                let reduced = db_above / p.ratio;
                (reduced - db_above) / 20.0
            } else if envelope >= threshold_lin - knee_width {
                let t = (envelope - (threshold_lin - knee_width)) / (2.0 * knee_width);
                let db_full = if envelope >= threshold_lin {
                    let db_above = 20.0 * (envelope / threshold_lin).log10();
                    (db_above / p.ratio) - db_above
                } else {
                    0.0
                };
                t * db_full / 20.0
            } else {
                0.0
            };
            let gain_lin = 10.0_f32.powf(gain_db);
            let compressed = sample * gain_lin;
            let makeup = 10.0_f32.powf(p.makeup.0 / 20.0);
            let compressed = compressed * makeup;
            output.push(dry * sample + wet * compressed);
        }
        output
    }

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

    #[test]
    fn mono_output_is_bit_identical_to_v0_11_0() {
        let input = noise(48_000, 7);
        let expected = legacy(&input, &settings(), 48_000);
        let mut actual = input;
        Compressor::new(SampleRate(48_000), settings()).process_mono(&mut actual);
        assert_eq!(actual, expected);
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
