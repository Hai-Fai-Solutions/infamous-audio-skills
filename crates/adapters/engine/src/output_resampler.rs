//! Converts the project-rate mix to the device rate inside the device callback.

use std::collections::VecDeque;

use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

const CHUNK_FRAMES: usize = 256;

/// A shorter sinc than the offline resampler: this one runs inside the device callback.
fn sinc_parameters() -> SincInterpolationParameters {
    SincInterpolationParameters {
        sinc_len: 128,
        f_cutoff: 0.925,
        interpolation: SincInterpolationType::Linear,
        oversampling_factor: 128,
        window: WindowFunction::BlackmanHarris2,
    }
}

/// A fixed-ratio stereo resampler with a FIFO that absorbs any device block size.
pub(crate) struct OutputResampler {
    inner: SincFixedIn<f32>,
    input: [Vec<f32>; 2],
    output: [Vec<f32>; 2],
    chunk: Vec<f32>,
    fifo: VecDeque<f32>,
}

impl OutputResampler {
    pub fn new(
        project_rate: u32,
        device_rate: u32,
        max_device_block: usize,
    ) -> Result<Self, String> {
        let ratio = f64::from(device_rate) / f64::from(project_rate);
        let inner = SincFixedIn::<f32>::new(ratio, 1.0, sinc_parameters(), CHUNK_FRAMES, 2)
            .map_err(|e| e.to_string())?;
        let out_max = inner.output_frames_max();
        Ok(Self {
            inner,
            input: [vec![0.0; CHUNK_FRAMES], vec![0.0; CHUNK_FRAMES]],
            output: [vec![0.0; out_max], vec![0.0; out_max]],
            chunk: vec![0.0; CHUNK_FRAMES * 2],
            fifo: VecDeque::with_capacity((max_device_block + out_max) * 2 * 2),
        })
    }

    /// Fills `out` (interleaved stereo) pulling project-rate chunks from `render` as needed.
    pub fn fill(&mut self, out: &mut [f32], render: &mut dyn FnMut(&mut [f32], usize)) {
        while self.fifo.len() < out.len() {
            render(&mut self.chunk, CHUNK_FRAMES);
            for i in 0..CHUNK_FRAMES {
                self.input[0][i] = self.chunk[2 * i];
                self.input[1][i] = self.chunk[2 * i + 1];
            }
            let produced = match self
                .inner
                .process_into_buffer(&self.input, &mut self.output, None)
            {
                Ok((_, produced)) => produced,
                Err(_) => 0,
            };
            for i in 0..produced {
                self.fifo.push_back(self.output[0][i]);
                self.fifo.push_back(self.output[1][i]);
            }
            if produced == 0 {
                // Never spin: a failing resampler produces silence.
                out.fill(0.0);
                return;
            }
        }
        for slot in out.iter_mut() {
            *slot = self.fifo.pop_front().unwrap_or(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_a_sine_between_rates_in_device_sized_blocks() {
        let mut r = OutputResampler::new(44_100, 48_000, 4_096).unwrap();
        let mut phase = 0.0_f32;
        let mut render = |buf: &mut [f32], frames: usize| {
            for i in 0..frames {
                let v = 0.5 * phase.sin();
                phase += 2.0 * std::f32::consts::PI * 1_000.0 / 44_100.0;
                buf[2 * i] = v;
                buf[2 * i + 1] = v;
            }
        };
        let mut all: Vec<f32> = Vec::new();
        let mut out = vec![0.0_f32; 2 * 480];
        for _ in 0..100 {
            r.fill(&mut out, &mut render);
            all.extend(out.iter().step_by(2));
        }
        assert_eq!(all.len(), 48_000);
        let crossings = all[4_800..]
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        // 43 200 frames at 48 kHz = 0.9 s of a 1 kHz tone.
        assert!((897..=903).contains(&crossings), "crossings {crossings}");
        let peak = all[4_800..].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.5).abs() < 0.02, "peak {peak}");
    }

    #[test]
    fn odd_device_block_sizes_are_fine() {
        let mut r = OutputResampler::new(48_000, 44_100, 4_096).unwrap();
        let mut render = |buf: &mut [f32], frames: usize| buf[..frames * 2].fill(0.25);
        let mut total = 0;
        for size in [1, 7, 333, 1_024, 5] {
            let mut out = vec![0.0_f32; size * 2];
            r.fill(&mut out, &mut render);
            total += size;
            assert!(out.iter().all(|v| v.is_finite()));
        }
        assert_eq!(total, 1_370);
    }
}
