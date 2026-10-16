//! A transparent look-ahead true-peak limiter used as the master safety stage.
//!
//! Per frame: the true-peak estimate gives the gain `needed` to stay under the ceiling; a sliding
//! minimum over the look-ahead window and a moving average over the same window turn that into a
//! smooth attack that is provably ≤ `needed` for every sample; a one-pole release slews the gain
//! back up. The audio is delayed by the same look-ahead, so the gain meets the audio it was
//! computed for. Disabling ramps the gain reduction away but keeps the delay constant.

use infamous_units::{Db, SampleRate};

use crate::delay::DelayLine;
use crate::ramp::Ramp;
use crate::true_peak::{TRUE_PEAK_LATENCY, TruePeakDetector};

const ENABLE_RAMP_MS: f32 = 5.0;

/// Look-ahead true-peak limiter for up to two linked channels.
#[derive(Debug, Clone)]
pub struct TruePeakLimiter {
    channels: usize,
    ceiling: f32,
    look: usize,
    release_coef: f32,
    detector: TruePeakDetector,
    audio: Vec<DelayLine>,
    needed: Vec<f32>,
    needed_pos: usize,
    mins: Vec<f32>,
    mins_pos: usize,
    mins_sum: f64,
    gain_prev: f32,
    depth: Ramp,
    ramp_frames: u32,
}

impl TruePeakLimiter {
    /// A limiter with the given ceiling, look-ahead and release time.
    pub fn new(
        rate: SampleRate,
        channels: usize,
        ceiling: Db,
        lookahead_ms: f32,
        release_ms: f32,
    ) -> Self {
        let sr = rate.0 as f32;
        let look = ((lookahead_ms * sr / 1_000.0).round() as usize).max(1);
        let release_frames = (release_ms * sr / 1_000.0).max(1.0);
        Self {
            channels: channels.clamp(1, 2),
            ceiling: ceiling.to_linear(),
            look,
            release_coef: 1.0 - (-1.0 / release_frames).exp(),
            detector: TruePeakDetector::new(channels.clamp(1, 2)),
            audio: (0..channels.clamp(1, 2))
                .map(|_| DelayLine::new(look + TRUE_PEAK_LATENCY - 1))
                .collect(),
            needed: vec![1.0; look],
            needed_pos: 0,
            mins: vec![1.0; look],
            mins_pos: 0,
            mins_sum: look as f64,
            gain_prev: 1.0,
            depth: Ramp::new(1.0),
            ramp_frames: (ENABLE_RAMP_MS * sr / 1_000.0).round() as u32,
        }
    }

    /// Delay in frames that the limiter adds (constant, also when disabled).
    pub fn latency(&self) -> u32 {
        (self.look + TRUE_PEAK_LATENCY - 1) as u32
    }

    /// Ramps the gain reduction in (true) or out (false) over about 5 ms.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.depth
            .set_target(if enabled { 1.0 } else { 0.0 }, self.ramp_frames);
    }

    /// Clears all internal state.
    pub fn reset(&mut self) {
        self.detector.reset();
        for line in &mut self.audio {
            line.reset();
        }
        self.needed.fill(1.0);
        self.mins.fill(1.0);
        self.mins_sum = self.look as f64;
        self.gain_prev = 1.0;
    }

    /// Limits a block in place (channel slices have equal length).
    #[allow(clippy::needless_range_loop)] // frame-major loop over planar channels
    pub fn process(&mut self, channels: &mut [&mut [f32]]) {
        let frames = channels.first().map_or(0, |c| c.len());
        let n = self.channels.min(channels.len());
        for i in 0..frames {
            let mut frame = [0.0_f32; 2];
            for c in 0..n {
                frame[c] = channels[c][i];
            }
            let estimate = self.detector.push(&frame[..n]);
            let need = if estimate > self.ceiling {
                self.ceiling / estimate
            } else {
                1.0
            };
            self.needed[self.needed_pos] = need;
            self.needed_pos = (self.needed_pos + 1) % self.look;
            let minimum = self.needed.iter().copied().fold(1.0_f32, f32::min);

            self.mins_sum += f64::from(minimum) - f64::from(self.mins[self.mins_pos]);
            self.mins[self.mins_pos] = minimum;
            self.mins_pos = (self.mins_pos + 1) % self.look;
            let average = (self.mins_sum / self.look as f64) as f32;

            let released = self.gain_prev + (1.0 - self.gain_prev) * self.release_coef;
            let gain = average.min(released).min(1.0);
            self.gain_prev = gain;

            let effective = 1.0 + self.depth.next() * (gain - 1.0);
            for c in 0..n {
                channels[c][i] = self.audio[c].process_sample(channels[c][i]) * effective;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::true_peak::true_peak;

    fn noise(frames: usize, amp: f32, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..frames)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
            })
            .collect()
    }

    fn run(limiter: &mut TruePeakLimiter, l: &mut [f32], r: &mut [f32]) {
        limiter.process(&mut [l, r]);
    }

    #[test]
    fn output_never_exceeds_the_ceiling() {
        let mut l = noise(24_000, 3.0, 12345);
        let mut r = noise(24_000, 3.0, 54321);
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        run(&mut lim, &mut l, &mut r);
        let ceiling = Db(-1.0).to_linear();
        // Skip the initial latency; allow 0.2 dB for gain variation between samples.
        let skip = lim.latency() as usize;
        let tp = true_peak(&[&l[skip..], &r[skip..]]);
        assert!(tp <= ceiling * 1.023, "true peak {tp} above {ceiling}");
    }

    #[test]
    fn quiet_signals_pass_unchanged_but_delayed() {
        let input = noise(2_000, 0.1, 7);
        let (mut l, mut r) = (input.clone(), input.clone());
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        let d = lim.latency() as usize;
        run(&mut lim, &mut l, &mut r);
        assert_eq!(&l[d..], &input[..input.len() - d]);
        assert_eq!(l, r);
    }

    #[test]
    fn disabled_limiter_only_delays() {
        let input = noise(4_000, 3.0, 99);
        let (mut l, mut r) = (input.clone(), input.clone());
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        lim.set_enabled(false);
        let d = lim.latency() as usize;
        // The enable ramp (5 ms = 240 frames) must finish before the comparison window.
        run(&mut lim, &mut l, &mut r);
        let from = d + 1_000;
        assert_eq!(&l[from..], &input[from - d..input.len() - d]);
    }

    #[test]
    fn silence_stays_silent() {
        let (mut l, mut r) = (vec![0.0_f32; 1_000], vec![0.0_f32; 1_000]);
        let mut lim = TruePeakLimiter::new(SampleRate(44_100), 2, Db(-1.0), 1.0, 100.0);
        run(&mut lim, &mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = noise(3_000, 2.0, 4242);
        let render = |block: usize| {
            let mut out = input.clone();
            let mut lim = TruePeakLimiter::new(SampleRate(48_000), 1, Db(-3.0), 1.0, 50.0);
            for chunk in out.chunks_mut(block) {
                lim.process(&mut [chunk]);
            }
            out
        };
        assert_eq!(render(64), render(1_000));
        assert_eq!(render(64), render(3_000));
    }
}
