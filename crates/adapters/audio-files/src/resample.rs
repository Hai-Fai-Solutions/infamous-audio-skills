//! Offline sample-rate conversion with rubato's high-quality sinc resampler (`SincFixedIn`).

use infamous_application::{PortError, Resampler, ResamplerFactory};
use infamous_domain::Channels;
use infamous_units::SampleRate;
use rubato::{
    Resampler as _, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

const CHUNK_FRAMES: usize = 1_024;

/// High-quality offline settings (long sinc, Blackman-Harris window).
fn sinc_parameters() -> SincInterpolationParameters {
    SincInterpolationParameters {
        sinc_len: 256,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Linear,
        oversampling_factor: 256,
        window: WindowFunction::BlackmanHarris2,
    }
}

/// Creates rubato-based converters.
#[derive(Debug, Clone, Copy, Default)]
pub struct RubatoFactory;

struct RubatoResampler {
    inner: SincFixedIn<f32>,
    channels: usize,
    pending: Vec<Vec<f32>>,
    ratio: f64,
    frames_in: u64,
    frames_out: u64,
}

fn error(e: impl std::fmt::Display) -> PortError {
    PortError(format!("resampling failed: {e}"))
}

impl ResamplerFactory for RubatoFactory {
    fn create(
        &self,
        from: SampleRate,
        to: SampleRate,
        channels: Channels,
    ) -> Result<Box<dyn Resampler>, PortError> {
        let ratio = f64::from(to.0) / f64::from(from.0);
        let inner = SincFixedIn::<f32>::new(
            ratio,
            1.0,
            sinc_parameters(),
            CHUNK_FRAMES,
            channels.count(),
        )
        .map_err(error)?;
        // No leading frames are skipped: `SincFixedIn`'s first output frame already lines up with
        // the first input frame (an impulse at input frame n comes out at n · ratio). Its
        // `output_delay()` (half the sinc length) must not be skipped, or the start is cut off.
        Ok(Box::new(RubatoResampler {
            inner,
            channels: channels.count(),
            pending: vec![Vec::new(); channels.count()],
            ratio,
            frames_in: 0,
            frames_out: 0,
        }))
    }

    fn version(&self) -> u32 {
        1
    }
}

impl RubatoResampler {
    fn run_chunks(&mut self, out: &mut Vec<f32>) -> Result<(), PortError> {
        loop {
            let need = self.inner.input_frames_next();
            if self.pending[0].len() < need {
                return Ok(());
            }
            let chunk: Vec<Vec<f32>> = self
                .pending
                .iter_mut()
                .map(|p| p.drain(..need).collect())
                .collect();
            let produced = self.inner.process(&chunk, None).map_err(error)?;
            self.emit(&produced, out);
        }
    }

    fn emit(&mut self, planar: &[Vec<f32>], out: &mut Vec<f32>) {
        let frames = planar.first().map_or(0, Vec::len);
        for i in 0..frames {
            for channel in planar {
                out.push(channel[i]);
            }
            self.frames_out += 1;
        }
    }
}

impl Resampler for RubatoResampler {
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), PortError> {
        for frame in input.chunks_exact(self.channels) {
            for (c, sample) in frame.iter().enumerate() {
                self.pending[c].push(*sample);
            }
        }
        self.frames_in += (input.len() / self.channels) as u64;
        self.run_chunks(out)
    }

    fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), PortError> {
        let expected = (self.frames_in as f64 * self.ratio).round() as u64;
        // Zero-pad: feed silent chunks until every real frame has come out of the filter.
        while self.frames_out < expected {
            let need = self.inner.input_frames_next();
            for p in &mut self.pending {
                p.resize(need.max(p.len()), 0.0);
            }
            self.run_chunks(out)?;
        }
        let extra = (self.frames_out - expected) as usize;
        out.truncate(out.len() - extra * self.channels);
        self.frames_out = expected;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| (2.0 * std::f32::consts::PI * freq * n as f32 / rate as f32).sin() * 0.8)
            .collect()
    }

    fn convert(input: &[f32], from: u32, to: u32, channels: Channels, block: usize) -> Vec<f32> {
        let mut r = RubatoFactory
            .create(SampleRate(from), SampleRate(to), channels)
            .unwrap();
        let mut out = Vec::new();
        for chunk in input.chunks(block * channels.count()) {
            r.process(chunk, &mut out).unwrap();
        }
        r.finish(&mut out).unwrap();
        out
    }

    #[test]
    fn length_follows_the_rate_ratio_exactly() {
        let out = convert(
            &sine(440.0, 44_100, 44_100),
            44_100,
            48_000,
            Channels::Mono,
            1_000,
        );
        assert_eq!(out.len(), 48_000);
        let out = convert(
            &sine(440.0, 96_000, 9_600),
            96_000,
            48_000,
            Channels::Mono,
            777,
        );
        assert_eq!(out.len(), 4_800);
    }

    #[test]
    fn frequency_and_level_are_preserved() {
        let out = convert(
            &sine(1_000.0, 44_100, 44_100),
            44_100,
            48_000,
            Channels::Mono,
            4_096,
        );
        let crossings = out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((999..=1_001).contains(&crossings), "crossings {crossings}");
        let peak = out[4_000..44_000]
            .iter()
            .fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.8).abs() < 0.02, "peak {peak}");
    }

    #[test]
    fn stereo_channels_stay_separate() {
        let left = sine(300.0, 44_100, 22_050);
        let mut interleaved = Vec::new();
        for l in &left {
            interleaved.push(*l);
            interleaved.push(0.0);
        }
        let out = convert(&interleaved, 44_100, 48_000, Channels::Stereo, 2_048);
        assert_eq!(out.len(), 2 * 24_000);
        let right_peak = out
            .iter()
            .skip(1)
            .step_by(2)
            .fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(right_peak < 1e-4, "right peak {right_peak}");
    }

    #[test]
    fn block_size_of_the_input_does_not_change_the_result() {
        let input = sine(500.0, 44_100, 20_000);
        let a = convert(&input, 44_100, 48_000, Channels::Mono, 512);
        let b = convert(&input, 44_100, 48_000, Channels::Mono, 7_001);
        assert_eq!(a.len(), b.len());
        let max_diff = a
            .iter()
            .zip(&b)
            .fold(0.0_f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(max_diff < 1e-4, "max diff {max_diff}");
    }
}
