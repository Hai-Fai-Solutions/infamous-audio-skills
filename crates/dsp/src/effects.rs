//! Small built-in effects: a gain and a low-pass filter (used by tests and the stress benchmark).

use infamous_units::{Db, Hz, SampleRate};

use crate::effect::{AudioEffect, ChannelSupport};

/// A fixed gain.
#[derive(Debug, Clone)]
pub struct GainEffect {
    gain: f32,
}

impl GainEffect {
    /// A gain of `level`.
    pub fn new(level: Db) -> Self {
        Self {
            gain: level.to_linear(),
        }
    }
}

impl AudioEffect for GainEffect {
    fn channel_support(&self) -> ChannelSupport {
        ChannelSupport::Either
    }

    fn reset(&mut self) {}

    fn process(&mut self, channels: &mut [&mut [f32]]) {
        for channel in channels.iter_mut() {
            for sample in channel.iter_mut() {
                *sample *= self.gain;
            }
        }
    }
}

/// A second-order low-pass filter (RBJ cookbook), up to two channels.
#[derive(Debug, Clone)]
pub struct LowPass {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: [f32; 2],
    z2: [f32; 2],
}

impl LowPass {
    /// A low-pass at `cutoff` with quality `q`.
    pub fn new(cutoff: Hz, q: f32, rate: SampleRate) -> Self {
        let w0 = 2.0 * std::f32::consts::PI * cutoff.0 / rate.0 as f32;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 - cos) / 2.0 / a0,
            b1: (1.0 - cos) / a0,
            b2: (1.0 - cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            z1: [0.0; 2],
            z2: [0.0; 2],
        }
    }
}

impl AudioEffect for LowPass {
    fn channel_support(&self) -> ChannelSupport {
        ChannelSupport::Either
    }

    fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }

    fn process(&mut self, channels: &mut [&mut [f32]]) {
        for (c, channel) in channels.iter_mut().enumerate().take(2) {
            for sample in channel.iter_mut() {
                let x = *sample;
                let y = self.b0 * x + self.z1[c];
                self.z1[c] = self.b1 * x - self.a1 * y + self.z2[c];
                self.z2[c] = self.b2 * x - self.a2 * y;
                *sample = y;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_scales_every_channel() {
        let mut g = GainEffect::new(Db(-6.0206));
        let (mut a, mut b) = (vec![1.0_f32; 4], vec![-1.0_f32; 4]);
        g.process(&mut [&mut a[..], &mut b[..]]);
        assert!((a[0] - 0.5).abs() < 1e-3 && (b[0] + 0.5).abs() < 1e-3);
        assert_eq!(g.channel_support(), ChannelSupport::Either);
    }

    #[test]
    fn lowpass_passes_dc_and_removes_high_frequencies() {
        let mut lp = LowPass::new(Hz(1_000.0), 0.707, SampleRate(48_000));
        let mut dc = vec![1.0_f32; 4_800];
        lp.process(&mut [&mut dc[..]]);
        assert!((dc[4_799] - 1.0).abs() < 1e-3);

        let mut lp = LowPass::new(Hz(1_000.0), 0.707, SampleRate(48_000));
        let mut hf: Vec<f32> = (0..4_800)
            .map(|n| (2.0 * std::f32::consts::PI * 12_000.0 * n as f32 / 48_000.0).sin())
            .collect();
        lp.process(&mut [&mut hf[..]]);
        let peak = hf[2_400..].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(peak < 0.02, "peak {peak}");
    }

    #[test]
    fn lowpass_state_survives_block_boundaries() {
        let input: Vec<f32> = (0..256)
            .map(|n| ((n * 37) % 17) as f32 / 17.0 - 0.5)
            .collect();
        let mut whole = input.clone();
        LowPass::new(Hz(2_000.0), 0.9, SampleRate(44_100)).process(&mut [&mut whole[..]]);
        let mut split = input;
        let mut lp = LowPass::new(Hz(2_000.0), 0.9, SampleRate(44_100));
        let (a, b) = split.split_at_mut(100);
        lp.process(&mut [a]);
        lp.process(&mut [b]);
        assert_eq!(whole, split);
    }
}
