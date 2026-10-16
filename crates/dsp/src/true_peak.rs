//! True-peak (inter-sample peak) measurement with 4× oversampling.
//!
//! The interpolation filter is the Kaiser-windowed sinc (β = 5, 81 taps) that `scipy`'s
//! `resample_poly(x, 4, 1)` uses, so results agree with the v0.11.0 reference.

use std::f64::consts::PI;

const UP: usize = 4;
const HALF: usize = 40;
const TAPS: usize = 2 * HALF + 1;
const PHASE_TAPS: usize = TAPS.div_ceil(UP);

/// Frames between a pushed frame and the instant the detector's estimate refers to.
pub const TRUE_PEAK_LATENCY: usize = HALF / UP;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..64 {
        term *= q / (f64::from(k) * f64::from(k));
        sum += term;
        if term < 1e-18 * sum {
            break;
        }
    }
    sum
}

fn design() -> [[f32; PHASE_TAPS]; UP] {
    let beta = 5.0;
    let norm = bessel_i0(beta);
    let mut h = [0.0_f64; TAPS];
    for (n, tap) in h.iter_mut().enumerate() {
        let m = n as f64 - HALF as f64;
        let sinc = if m == 0.0 {
            1.0
        } else {
            (PI * m / UP as f64).sin() / (PI * m / UP as f64)
        };
        let r = m / HALF as f64;
        *tap = sinc * bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / norm;
    }
    let scale = UP as f64 / h.iter().sum::<f64>();
    let mut phases = [[0.0_f32; PHASE_TAPS]; UP];
    for (p, phase) in phases.iter_mut().enumerate() {
        for (k, tap) in phase.iter_mut().enumerate() {
            let index = UP * k + p;
            if index < TAPS {
                *tap = (h[index] * scale) as f32;
            }
        }
    }
    phases
}

/// Streaming 4× oversampled peak detector for up to a few channels.
#[derive(Debug, Clone)]
pub struct TruePeakDetector {
    phases: [[f32; PHASE_TAPS]; UP],
    history: Vec<[f32; PHASE_TAPS]>,
}

impl TruePeakDetector {
    /// A detector for `channels` channels, history cleared.
    pub fn new(channels: usize) -> Self {
        Self {
            phases: design(),
            history: vec![[0.0; PHASE_TAPS]; channels],
        }
    }

    /// Fills the history with `frame` (edge padding, as `padtype="edge"` does).
    pub fn prime(&mut self, frame: &[f32]) {
        for (hist, sample) in self.history.iter_mut().zip(frame) {
            *hist = [*sample; PHASE_TAPS];
        }
    }

    /// Clears the history to silence.
    pub fn reset(&mut self) {
        self.history.fill([0.0; PHASE_TAPS]);
    }

    /// Pushes one frame; returns the largest absolute oversampled value in the interval that
    /// starts [`TRUE_PEAK_LATENCY`] frames before the pushed frame.
    pub fn push(&mut self, frame: &[f32]) -> f32 {
        let mut peak = 0.0_f32;
        for (hist, sample) in self.history.iter_mut().zip(frame) {
            hist.rotate_right(1);
            hist[0] = *sample;
            for phase in &self.phases {
                let y: f32 = phase.iter().zip(hist.iter()).map(|(h, x)| h * x).sum();
                peak = peak.max(y.abs());
            }
        }
        peak
    }
}

/// Accumulates the true peak of a whole signal delivered in planar blocks.
#[derive(Debug, Clone)]
pub struct TruePeakMeter {
    detector: TruePeakDetector,
    peak: f32,
    last: Vec<f32>,
    started: bool,
}

impl TruePeakMeter {
    /// A meter for `channels` channels.
    pub fn new(channels: usize) -> Self {
        Self {
            detector: TruePeakDetector::new(channels),
            peak: 0.0,
            last: vec![0.0; channels],
            started: false,
        }
    }

    /// Adds a planar block (one slice per channel, equal lengths).
    pub fn push_planar(&mut self, channels: &[&[f32]]) {
        let frames = channels.first().map_or(0, |c| c.len());
        for i in 0..frames {
            for (c, channel) in channels.iter().enumerate() {
                self.last[c] = channel[i];
            }
            if !self.started {
                self.detector.prime(&self.last);
                self.started = true;
            }
            self.peak = self.peak.max(self.detector.push(&self.last));
        }
    }

    /// Flushes the filter tail and returns the linear true peak.
    pub fn finish(&mut self) -> f32 {
        if self.started {
            for _ in 0..TRUE_PEAK_LATENCY {
                self.peak = self.peak.max(self.detector.push(&self.last));
            }
        }
        self.peak
    }
}

/// Linear true peak of planar channels (0.0 for empty input).
pub fn true_peak(channels: &[&[f32]]) -> f32 {
    let mut meter = TruePeakMeter::new(channels.len());
    meter.push_planar(channels);
    meter.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq_over_rate: f64, phase: f64, amp: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| {
                (amp * (2.0 * std::f64::consts::PI * freq_over_rate * n as f64 + phase).sin())
                    as f32
            })
            .collect()
    }

    #[test]
    fn inter_sample_peak_is_found() {
        // fs/4 with a pi/4 phase: every sample is +-0.7071 but the waveform peaks at 1.0.
        let x = sine(0.25, std::f64::consts::FRAC_PI_4, 1.0, 4_800);
        let sample_peak = x.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!((sample_peak - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3);
        let tp = true_peak(&[&x]);
        // The waveform peaks at 1.0; the edge padding adds a start transient. scipy's
        // `resample_poly(x, 4, 1, padtype="edge")` (the v0.11.0 reference) gives 1.0433 as well.
        assert!((tp - 1.0433).abs() < 1e-3, "true peak {tp}");
    }

    #[test]
    fn silence_has_no_peak() {
        let x = vec![0.0_f32; 1_000];
        assert_eq!(true_peak(&[&x, &x]), 0.0);
    }

    #[test]
    fn meter_matches_the_one_shot_helper_across_blocks() {
        let x = sine(0.031, 0.3, 0.8, 3_000);
        let mut m = TruePeakMeter::new(1);
        m.push_planar(&[&x[..1_234]]);
        m.push_planar(&[&x[1_234..]]);
        assert!((m.finish() - true_peak(&[&x])).abs() < 1e-6);
    }
}
