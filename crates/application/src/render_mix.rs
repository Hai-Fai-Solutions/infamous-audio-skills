//! Exports a mix: one measuring pass, then a writing pass with the finalise gain.
//!
//! Rendering is deterministic, so the two passes see identical audio; this avoids holding the
//! whole mix in memory. The gain is a single static factor, as in v0.11.0's `finalize_mix_bus`.

use std::path::Path;

use infamous_domain::{GraphSpec, LoopRegion};
use infamous_dsp::{FinalizeMode, LoudnessMeter, TruePeakMeter, finalize_gain};
use infamous_units::{FrameCount, SampleRate};

use crate::engine_ports::{OfflineRenderer, RenderRequest, RenderSink};
use crate::ports::PortError;
use crate::source_ports::CancelToken;

/// Sample format of the exported file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    /// 32-bit float WAV.
    Float32,
    /// 24-bit PCM WAV (no dither).
    Pcm24,
}

/// A file being written; dropping it without `finish` leaves no file behind.
pub trait OutputFile: Send {
    /// Appends interleaved stereo samples.
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError>;
    /// Completes the file atomically.
    fn finish(self: Box<Self>) -> Result<(), PortError>;
}

/// Creates output files.
pub trait OutputFileFactory {
    /// Starts a stereo file at `path`.
    fn create(
        &self,
        path: &Path,
        rate: SampleRate,
        format: OutputFormat,
    ) -> Result<Box<dyn OutputFile>, PortError>;
}

/// What to export.
#[derive(Debug, Clone, Copy)]
pub struct RenderMixRequest<'a> {
    /// The graph to render.
    pub spec: &'a GraphSpec,
    /// First frame (inclusive).
    pub start: FrameCount,
    /// End frame (exclusive).
    pub end: FrameCount,
    /// Destination file.
    pub path: &'a Path,
    /// File format.
    pub format: OutputFormat,
    /// `mix_render_mode`.
    pub mode: FinalizeMode,
    /// Loudness target in LUFS (loudness mode).
    pub target_lufs: f64,
    /// True-peak ceiling in dBFS.
    pub ceiling_db: f64,
    /// Processing block size.
    pub block_frames: u32,
    /// Loop the voices over this region; `None` plays straight through.
    pub loop_region: Option<LoopRegion>,
}

/// Which pass is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderPhase {
    /// Measuring loudness and peak.
    Measure,
    /// Writing the file.
    Write,
}

/// What the export did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderOutcome {
    /// Frames written.
    pub frames: FrameCount,
    /// Integrated loudness of the un-gained mix, when measurable.
    pub integrated_lufs: Option<f64>,
    /// True peak of the un-gained mix in dBFS (−120 for silence).
    pub true_peak_db: f64,
    /// The applied static gain in dB.
    pub gain_db: f64,
}

/// Why an export failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenderError {
    /// A port failed.
    #[error("{0}")]
    Port(#[from] PortError),
    /// The export was cancelled; no file was written.
    #[error("the export was cancelled")]
    Cancelled,
}

struct MeterSink {
    loudness: Option<LoudnessMeter>,
    peak: TruePeakMeter,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl RenderSink for MeterSink {
    fn write(&mut self, block: &[f32]) -> Result<(), PortError> {
        self.left.clear();
        self.right.clear();
        for frame in block.as_chunks::<2>().0 {
            self.left.push(frame[0]);
            self.right.push(frame[1]);
        }
        if let Some(meter) = self.loudness.as_mut() {
            meter
                .push_planar(&[&self.left, &self.right])
                .map_err(PortError)?;
        }
        self.peak.push_planar(&[&self.left, &self.right]);
        Ok(())
    }
}

struct GainSink<'a> {
    file: &'a mut dyn OutputFile,
    gain: f32,
    scratch: Vec<f32>,
}

impl RenderSink for GainSink<'_> {
    fn write(&mut self, block: &[f32]) -> Result<(), PortError> {
        self.scratch.clear();
        self.scratch.extend(block.iter().map(|s| s * self.gain));
        self.file.write(&self.scratch)
    }
}

/// The export use case.
pub struct RenderMix<'a> {
    renderer: &'a dyn OfflineRenderer,
    files: &'a dyn OutputFileFactory,
}

impl<'a> RenderMix<'a> {
    /// A use case over the given ports.
    pub fn new(renderer: &'a dyn OfflineRenderer, files: &'a dyn OutputFileFactory) -> Self {
        Self { renderer, files }
    }

    /// Renders, finalises and writes the mix.
    pub fn run(
        &self,
        request: &RenderMixRequest<'_>,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(RenderPhase, FrameCount),
    ) -> Result<RenderOutcome, RenderError> {
        let rate = request.spec.sample_rate;
        let render = RenderRequest {
            spec: request.spec,
            start: request.start,
            end: request.end,
            block_frames: request.block_frames,
            loop_region: request.loop_region,
        };
        let map = |e: PortError| {
            if cancel.is_cancelled() {
                RenderError::Cancelled
            } else {
                RenderError::Port(e)
            }
        };

        let mut meters = MeterSink {
            loudness: match request.mode {
                FinalizeMode::Loudness => Some(LoudnessMeter::new(rate, 2).map_err(PortError)?),
                FinalizeMode::Peak | FinalizeMode::Unity => None,
            },
            peak: TruePeakMeter::new(2),
            left: Vec::new(),
            right: Vec::new(),
        };
        self.renderer
            .render(&render, &mut meters, cancel, &mut |done| {
                progress(RenderPhase::Measure, done)
            })
            .map_err(map)?;
        let lufs = meters.loudness.as_ref().and_then(LoudnessMeter::integrated);
        let peak = f64::from(meters.peak.finish());
        let gain = finalize_gain(
            request.mode,
            lufs,
            peak,
            request.target_lufs,
            request.ceiling_db,
        );

        let mut file = self.files.create(request.path, rate, request.format)?;
        let mut sink = GainSink {
            file: file.as_mut(),
            gain: gain as f32,
            scratch: Vec::new(),
        };
        let frames = self
            .renderer
            .render(&render, &mut sink, cancel, &mut |done| {
                progress(RenderPhase::Write, done)
            })
            .map_err(map)?;
        file.finish()?;
        Ok(RenderOutcome {
            frames,
            integrated_lufs: lufs,
            true_peak_db: if peak > 0.0 {
                20.0 * peak.log10()
            } else {
                -120.0
            },
            gain_db: 20.0 * gain.log10(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeOutputFactory, FakeRenderer};
    use infamous_units::{Db, SampleRate};
    use std::path::PathBuf;

    fn stereo_sine(amp: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|n| {
                let v = amp * (2.0 * std::f32::consts::PI * 997.0 * n as f32 / 48_000.0).sin();
                [v, v]
            })
            .collect()
    }

    fn request<'a>(
        spec: &'a GraphSpec,
        mode: FinalizeMode,
        target: f64,
        ceiling: f64,
    ) -> RenderMixRequest<'a> {
        RenderMixRequest {
            spec,
            start: FrameCount(0),
            end: FrameCount(96_000),
            path: Box::leak(Box::new(PathBuf::from("/out/mix.wav"))),
            format: OutputFormat::Float32,
            mode,
            target_lufs: target,
            ceiling_db: ceiling,
            block_frames: 4_096,
            loop_region: None,
        }
    }

    fn run(
        samples: Vec<f32>,
        mode: FinalizeMode,
        target: f64,
        ceiling: f64,
    ) -> (RenderOutcome, Vec<f32>, FakeRenderer, FakeOutputFactory) {
        let spec = GraphSpec::new(SampleRate(48_000));
        let renderer = FakeRenderer::new(samples);
        let files = FakeOutputFactory::default();
        let outcome = RenderMix::new(&renderer, &files)
            .run(
                &request(&spec, mode, target, ceiling),
                &CancelToken::new(),
                &mut |_, _| {},
            )
            .unwrap();
        let written = files.samples();
        (outcome, written, renderer, files)
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0_f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn loudness_mode_writes_the_mix_at_the_target() {
        // A -20 LUFS tone brought to -23 LUFS: about -3 dB.
        let (outcome, written, renderer, files) = run(
            stereo_sine(0.1, 96_000),
            FinalizeMode::Loudness,
            -23.0,
            -1.0,
        );
        assert!(
            (outcome.gain_db + 3.0).abs() < 0.2,
            "gain {}",
            outcome.gain_db
        );
        assert!((peak(&written) - 0.1 * Db(outcome.gain_db as f32).to_linear()).abs() < 1e-3);
        assert_eq!(renderer.renders(), 2);
        assert!(files.finished());
        assert!(outcome.integrated_lufs.is_some());
    }

    #[test]
    fn the_ceiling_limits_a_loudness_boost() {
        // A -6 LUFS tone asked for 0 LUFS would peak at 0 dBFS; the ceiling holds it at -1 dBFS.
        let (outcome, written, _, _) =
            run(stereo_sine(0.5, 96_000), FinalizeMode::Loudness, 0.0, -1.0);
        let peak_db = 20.0 * f64::from(peak(&written)).log10();
        assert!(
            peak_db <= -1.0 + 0.1,
            "peak {peak_db} dBFS, gain {}",
            outcome.gain_db
        );
        assert!(peak_db > -1.5, "peak {peak_db}");
    }

    #[test]
    fn peak_mode_only_attenuates() {
        let (outcome, written, _, _) =
            run(stereo_sine(1.5, 96_000), FinalizeMode::Peak, -23.0, -1.0);
        assert!(outcome.gain_db < 0.0);
        assert!(
            (peak(&written) - 0.891).abs() < 0.02,
            "peak {}",
            peak(&written)
        );
        let (quiet, written, _, _) =
            run(stereo_sine(0.05, 96_000), FinalizeMode::Peak, -23.0, -1.0);
        assert_eq!(quiet.gain_db, 0.0);
        assert!((peak(&written) - 0.05).abs() < 1e-6);
    }

    #[test]
    fn silent_mix_finalises_to_silence() {
        let (outcome, written, _, files) =
            run(vec![0.0; 2 * 48_000], FinalizeMode::Loudness, -23.0, -1.0);
        assert_eq!(outcome.integrated_lufs, None);
        assert_eq!(outcome.gain_db, 0.0);
        assert!(written.iter().all(|v| *v == 0.0 && !v.is_nan()));
        assert!(files.finished());
    }

    #[test]
    fn cancelling_leaves_an_unfinished_file() {
        let spec = GraphSpec::new(SampleRate(48_000));
        let renderer = FakeRenderer::new(stereo_sine(0.1, 96_000));
        let files = FakeOutputFactory::default();
        let cancel = CancelToken::new();
        let c2 = cancel.clone();
        let result = RenderMix::new(&renderer, &files).run(
            &request(&spec, FinalizeMode::Peak, -23.0, -1.0),
            &cancel,
            &mut |phase, _| {
                if phase == RenderPhase::Write {
                    c2.cancel();
                }
            },
        );
        assert_eq!(result, Err(RenderError::Cancelled));
        assert!(!files.finished());
    }

    #[test]
    fn both_passes_render_with_the_requested_loop() {
        let renderer = FakeRenderer::new(vec![0.1; 2 * 64]);
        let files = FakeOutputFactory::default();
        let spec = GraphSpec::new(SampleRate(48_000));
        let looped = LoopRegion::new(FrameCount(0), FrameCount(16)).unwrap();
        let request = RenderMixRequest {
            spec: &spec,
            start: FrameCount(0),
            end: FrameCount(64),
            path: Path::new("/out/a.wav"),
            format: OutputFormat::Float32,
            mode: FinalizeMode::Unity,
            target_lufs: -14.0,
            ceiling_db: -1.0,
            block_frames: 32,
            loop_region: Some(looped),
        };
        RenderMix::new(&renderer, &files)
            .run(&request, &CancelToken::new(), &mut |_, _| {})
            .unwrap();
        assert_eq!(renderer.loops(), vec![Some(looped), Some(looped)]);
    }
}
