# Task 11 — Export with loudness finalising, WAV output and stress benchmark

> This is Task 11. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../../specs/2026-10-15-audio-engine-design.md).

### Task 11: Export with loudness finalising, WAV output, the stress benchmark and docs

**Files:**
- Create: `crates/application/src/render_mix.rs`, `crates/adapters/audio-files/src/wav.rs`,
  `crates/adapters/engine/benches/stress.rs`, `apps/cli/tests/export_golden.rs`
- Modify: `crates/application/src/{fakes.rs,lib.rs}`, `crates/adapters/audio-files/src/lib.rs`,
  `crates/adapters/engine/Cargo.toml`, `apps/cli/Cargo.toml`, `ARCHITECTURE.md`

**Interfaces:**
- Consumes: `OfflineRenderer`/`RenderSink` (Task 5), `OfflineEngine` (Task 7),
  `finalize_gain`, `LoudnessMeter`, `TruePeakMeter` (Task 3).
- Produces (`infamous_application`):
  - `OutputFormat::{Float32, Pcm24}`;
    `trait OutputFile: Send { fn write(&mut self, &[f32]) -> Result<(), PortError>; fn finish(self: Box<Self>) -> Result<(), PortError>; }`;
    `trait OutputFileFactory { fn create(&self, path: &Path, rate: SampleRate, format: OutputFormat) -> Result<Box<dyn OutputFile>, PortError>; }`.
  - `RenderMix::new(&dyn OfflineRenderer, &dyn OutputFileFactory)`,
    `run(&self, &RenderMixRequest<'_>, &CancelToken, &mut dyn FnMut(RenderPhase, FrameCount)) -> Result<RenderOutcome, RenderError>`;
    `RenderMixRequest { spec, start, end, path, format, mode: FinalizeMode, target_lufs: f64, ceiling_db: f64, block_frames: u32 }`;
    `RenderPhase::{Measure, Write}`;
    `RenderOutcome { frames, integrated_lufs: Option<f64>, true_peak_db: f64, gain_db: f64 }`;
    `RenderError::{Port(PortError), Cancelled}`.
  - Fakes: `FakeRenderer::new(interleaved_stereo)` (`renders()`), `FakeOutputFactory`
    (`samples()`, `finished()`, `format()`).
  - `infamous_adapter_audio_files::WavFileFactory`.

- [x] **Step 1: Write the failing tests for the use case**

`crates/application/src/render_mix.rs` (tests only for now):

```rust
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

    fn request<'a>(spec: &'a GraphSpec, mode: FinalizeMode, target: f64, ceiling: f64) -> RenderMixRequest<'a> {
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
        }
    }

    fn run(samples: Vec<f32>, mode: FinalizeMode, target: f64, ceiling: f64) -> (RenderOutcome, Vec<f32>, FakeRenderer, FakeOutputFactory) {
        let spec = GraphSpec::new(SampleRate(48_000));
        let renderer = FakeRenderer::new(samples);
        let files = FakeOutputFactory::default();
        let outcome = RenderMix::new(&renderer, &files)
            .run(&request(&spec, mode, target, ceiling), &CancelToken::new(), &mut |_, _| {})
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
        let (outcome, written, renderer, files) =
            run(stereo_sine(0.1, 96_000), FinalizeMode::Loudness, -23.0, -1.0);
        assert!((outcome.gain_db + 3.0).abs() < 0.2, "gain {}", outcome.gain_db);
        assert!((peak(&written) - 0.1 * Db(outcome.gain_db as f32).to_linear()).abs() < 1e-3);
        assert_eq!(renderer.renders(), 2);
        assert!(files.finished());
        assert!(outcome.integrated_lufs.is_some());
    }

    #[test]
    fn the_ceiling_limits_a_loudness_boost() {
        // A -6 LUFS tone asked for 0 LUFS would peak at 0 dBFS; the ceiling holds it at -1 dBFS.
        let (outcome, written, _, _) = run(stereo_sine(0.5, 96_000), FinalizeMode::Loudness, 0.0, -1.0);
        let peak_db = 20.0 * f64::from(peak(&written)).log10();
        assert!(peak_db <= -1.0 + 0.1, "peak {peak_db} dBFS, gain {}", outcome.gain_db);
        assert!(peak_db > -1.5, "peak {peak_db}");
    }

    #[test]
    fn peak_mode_only_attenuates() {
        let (outcome, written, _, _) = run(stereo_sine(1.5, 96_000), FinalizeMode::Peak, -23.0, -1.0);
        assert!(outcome.gain_db < 0.0);
        assert!((peak(&written) - 0.891).abs() < 0.02, "peak {}", peak(&written));
        let (quiet, written, _, _) = run(stereo_sine(0.05, 96_000), FinalizeMode::Peak, -23.0, -1.0);
        assert_eq!(quiet.gain_db, 0.0);
        assert!((peak(&written) - 0.05).abs() < 1e-6);
    }

    #[test]
    fn silent_mix_finalises_to_silence() {
        let (outcome, written, _, files) = run(vec![0.0; 2 * 48_000], FinalizeMode::Loudness, -23.0, -1.0);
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
}
```

- [x] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-application render_mix`
Expected: FAIL to compile.

- [x] **Step 3: Implement the use case and the fakes**

`render_mix.rs` (above the tests):

```rust
//! Exports a mix: one measuring pass, then a writing pass with the finalise gain.
//!
//! Rendering is deterministic, so the two passes see identical audio; this avoids holding the
//! whole mix in memory. The gain is a single static factor, as in v0.11.0's `finalize_mix_bus`.

use std::path::Path;

use infamous_domain::GraphSpec;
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
            meter.push_planar(&[&self.left, &self.right]).map_err(PortError)?;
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
        };
        let map = |e: PortError| if cancel.is_cancelled() { RenderError::Cancelled } else { RenderError::Port(e) };

        let mut meters = MeterSink {
            loudness: match request.mode {
                FinalizeMode::Loudness => Some(LoudnessMeter::new(rate, 2).map_err(PortError)?),
                FinalizeMode::Peak => None,
            },
            peak: TruePeakMeter::new(2),
            left: Vec::new(),
            right: Vec::new(),
        };
        self.renderer
            .render(&render, &mut meters, cancel, &mut |done| progress(RenderPhase::Measure, done))
            .map_err(map)?;
        let lufs = meters.loudness.as_ref().and_then(LoudnessMeter::integrated);
        let peak = f64::from(meters.peak.finish());
        let gain = finalize_gain(request.mode, lufs, peak, request.target_lufs, request.ceiling_db);

        let mut file = self.files.create(request.path, rate, request.format)?;
        let mut sink = GainSink { file: file.as_mut(), gain: gain as f32, scratch: Vec::new() };
        let frames = self
            .renderer
            .render(&render, &mut sink, cancel, &mut |done| progress(RenderPhase::Write, done))
            .map_err(map)?;
        file.finish()?;
        Ok(RenderOutcome {
            frames,
            integrated_lufs: lufs,
            true_peak_db: if peak > 0.0 { 20.0 * peak.log10() } else { -120.0 },
            gain_db: 20.0 * gain.log10(),
        })
    }
}
```

`lib.rs`: `mod render_mix;` and
`pub use render_mix::{OutputFile, OutputFileFactory, OutputFormat, RenderError, RenderMix, RenderMixRequest, RenderOutcome, RenderPhase};`
`pub use infamous_dsp::FinalizeMode;` is not re-exported (callers use `infamous_dsp`).

Fakes appended to `fakes.rs`:

```rust
/// A renderer that "renders" a fixed interleaved stereo buffer; clones share the counter.
#[derive(Debug, Clone)]
pub struct FakeRenderer {
    samples: Arc<Vec<f32>>,
    renders: Arc<AtomicUsize>,
}

impl FakeRenderer {
    /// A renderer producing `interleaved_stereo`.
    pub fn new(interleaved_stereo: Vec<f32>) -> Self {
        Self { samples: Arc::new(interleaved_stereo), renders: Arc::new(AtomicUsize::new(0)) }
    }

    /// How many renders were started.
    pub fn renders(&self) -> usize {
        self.renders.load(Ordering::Relaxed)
    }
}

impl OfflineRenderer for FakeRenderer {
    fn render(
        &self,
        request: &RenderRequest<'_>,
        sink: &mut dyn RenderSink,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(FrameCount),
    ) -> Result<FrameCount, PortError> {
        self.renders.fetch_add(1, Ordering::Relaxed);
        let block = request.block_frames.max(1) as usize * 2;
        let mut written = 0_u64;
        for chunk in self.samples.chunks(block) {
            if cancel.is_cancelled() {
                return Err(PortError("render cancelled".into()));
            }
            sink.write(chunk)?;
            written += (chunk.len() / 2) as u64;
            progress(FrameCount(written));
        }
        Ok(FrameCount(written))
    }
}

#[derive(Debug, Default)]
struct Captured {
    samples: Vec<f32>,
    finished: bool,
    format: Option<OutputFormat>,
}

/// An output factory that captures what is written; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakeOutputFactory {
    captured: Arc<Mutex<Captured>>,
}

impl FakeOutputFactory {
    /// Everything written so far.
    pub fn samples(&self) -> Vec<f32> {
        locked(&self.captured).samples.clone()
    }

    /// Whether `finish` was called.
    pub fn finished(&self) -> bool {
        locked(&self.captured).finished
    }

    /// The requested format.
    pub fn format(&self) -> Option<OutputFormat> {
        locked(&self.captured).format
    }
}

struct FakeOutputFile {
    captured: Arc<Mutex<Captured>>,
}

impl OutputFile for FakeOutputFile {
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError> {
        locked(&self.captured).samples.extend_from_slice(interleaved_stereo);
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<(), PortError> {
        locked(&self.captured).finished = true;
        Ok(())
    }
}

impl OutputFileFactory for FakeOutputFactory {
    fn create(
        &self,
        _path: &Path,
        _rate: SampleRate,
        format: OutputFormat,
    ) -> Result<Box<dyn OutputFile>, PortError> {
        let mut captured = locked(&self.captured);
        captured.samples.clear();
        captured.finished = false;
        captured.format = Some(format);
        Ok(Box::new(FakeOutputFile { captured: Arc::clone(&self.captured) }))
    }
}
```

(imports for the fakes: `crate::engine_ports::{OfflineRenderer, RenderRequest, RenderSink}`,
`crate::render_mix::{OutputFile, OutputFileFactory, OutputFormat}`,
`crate::source_ports::CancelToken`.)

- [x] **Step 4: Run to verify the use-case tests pass**

Run: `cargo test -p infamous-application`
Expected: PASS.

- [x] **Step 5: WAV output — failing tests, then implementation**

`crates/adapters/audio-files/src/wav.rs` (tests first):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_files_round_trip_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix.wav");
        let mut file = WavFileFactory.create(&path, SampleRate(48_000), OutputFormat::Float32).unwrap();
        let samples = [0.0_f32, 0.5, -0.25, 1.0, -1.0, 0.123];
        file.write(&samples).unwrap();
        file.finish().unwrap();
        let mut reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().channels, 2);
        assert_eq!(reader.spec().sample_rate, 48_000);
        let back: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
        assert_eq!(back, samples);
        assert!(!dir.path().join("mix.wav.part").exists());
    }

    #[test]
    fn pcm24_files_scale_and_clamp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix24.wav");
        let mut file = WavFileFactory.create(&path, SampleRate(44_100), OutputFormat::Pcm24).unwrap();
        file.write(&[0.5, -0.5, 2.0, -2.0]).unwrap();
        file.finish().unwrap();
        let mut reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().bits_per_sample, 24);
        let back: Vec<i32> = reader.samples::<i32>().map(Result::unwrap).collect();
        assert_eq!(back, vec![4_194_304, -4_194_304, 8_388_607, -8_388_607]);
    }

    #[test]
    fn an_unfinished_file_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gone.wav");
        {
            let mut file = WavFileFactory.create(&path, SampleRate(48_000), OutputFormat::Float32).unwrap();
            file.write(&[0.1, 0.1]).unwrap();
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
```

Implementation above the tests:

```rust
//! WAV output through hound: 32-bit float or 24-bit PCM, written to a temporary name and renamed.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use hound::{SampleFormat, WavSpec, WavWriter};
use infamous_application::{OutputFile, OutputFileFactory, OutputFormat, PortError};
use infamous_units::SampleRate;

/// Creates stereo WAV files.
#[derive(Debug, Clone, Copy, Default)]
pub struct WavFileFactory;

struct WavFile {
    writer: Option<WavWriter<BufWriter<File>>>,
    temp: PathBuf,
    target: PathBuf,
    format: OutputFormat,
}

fn error(context: &str, e: impl std::fmt::Display) -> PortError {
    PortError(format!("{context}: {e}"))
}

impl OutputFileFactory for WavFileFactory {
    fn create(
        &self,
        path: &Path,
        rate: SampleRate,
        format: OutputFormat,
    ) -> Result<Box<dyn OutputFile>, PortError> {
        let temp = PathBuf::from(format!("{}.part", path.display()));
        let spec = match format {
            OutputFormat::Float32 => WavSpec {
                channels: 2,
                sample_rate: rate.0,
                bits_per_sample: 32,
                sample_format: SampleFormat::Float,
            },
            OutputFormat::Pcm24 => WavSpec {
                channels: 2,
                sample_rate: rate.0,
                bits_per_sample: 24,
                sample_format: SampleFormat::Int,
            },
        };
        let writer = WavWriter::create(&temp, spec).map_err(|e| error("cannot create the WAV file", e))?;
        Ok(Box::new(WavFile { writer: Some(writer), temp, target: path.to_path_buf(), format }))
    }
}

impl OutputFile for WavFile {
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError> {
        let writer = self.writer.as_mut().ok_or_else(|| PortError("the file is already finished".into()))?;
        for sample in interleaved_stereo {
            let result = match self.format {
                OutputFormat::Float32 => writer.write_sample(*sample),
                OutputFormat::Pcm24 => {
                    writer.write_sample((sample.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32)
                }
            };
            result.map_err(|e| error("cannot write the WAV file", e))?;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<(), PortError> {
        if let Some(writer) = self.writer.take() {
            writer.finalize().map_err(|e| error("cannot finish the WAV file", e))?;
            fs::rename(&self.temp, &self.target).map_err(|e| error("cannot publish the WAV file", e))?;
        }
        Ok(())
    }
}

impl Drop for WavFile {
    fn drop(&mut self) {
        if self.writer.is_some() {
            self.writer = None;
            let _ = fs::remove_file(&self.temp);
        }
    }
}
```

`lib.rs`: add `mod wav;` and `pub use wav::WavFileFactory;`. Add `hound.workspace = true` to
`[dependencies]` of `crates/adapters/audio-files/Cargo.toml` (it was a dev-dependency before; keep
one entry under `[dependencies]` and remove the dev-dependency line).

Run: `cargo test -p infamous-adapter-audio-files`
Expected: PASS.

- [x] **Step 6: End-to-end golden test of the export**

`apps/cli/Cargo.toml`: add under `[dev-dependencies]`:
`infamous-adapter-engine.workspace = true`, `infamous-adapter-audio-files.workspace = true`,
`infamous-domain.workspace = true`, `infamous-dsp.workspace = true`,
`infamous-units.workspace = true`, `hound.workspace = true` (`infamous-application`,
`serde_json` and `tempfile` are already there). The CLI is a composition root, so these edges
are allowed.

`apps/cli/tests/export_golden.rs`:

```rust
//! Export finalising against the v0.11.0 references (`{case}_final.wav`).

// The helpers below are not `#[test]` functions, so `clippy.toml` does not exempt their `unwrap`.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;

use infamous_adapter_audio_files::WavFileFactory;
use infamous_adapter_engine::{EffectRegistry, MemorySourceOpener, OfflineEngine};
use infamous_application::{CancelToken, OutputFormat, RenderMix, RenderMixRequest};
use infamous_domain::{BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap};
use infamous_dsp::{FinalizeMode, true_peak};
use infamous_units::{FrameCount, SampleRate};

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../crates/adapters/engine/tests/golden")
}

fn read_wav(path: &std::path::Path) -> (u16, Vec<f32>) {
    let mut reader = hound::WavReader::open(path).unwrap();
    let channels = reader.spec().channels;
    (channels, reader.samples::<f32>().map(Result::unwrap).collect())
}

fn export_case(case: &str) {
    let meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(golden_dir().join("cases.json")).unwrap()).unwrap();
    let case_meta = &meta[case];
    let rate = SampleRate(case_meta["rate"].as_u64().unwrap() as u32);
    let mut spec = GraphSpec::new(rate);
    spec.mono_pan_compensation = case_meta["compensate"].as_bool().unwrap();
    let mut opener = MemorySourceOpener::new();
    for (k, stem) in case_meta["stems"].as_array().unwrap().iter().enumerate() {
        let (channels, samples) = read_wav(&golden_dir().join(format!("{case}_stem{k}.wav")));
        let layout = Channels::from_count(usize::from(channels)).unwrap();
        let key = CacheKey(format!("{case}-{k}"));
        let frames = (samples.len() / layout.count()) as u64;
        opener.insert(key.clone(), layout, rate, samples);
        spec.stems.push(StemSpec {
            id: StemId(k as u32),
            name: format!("stem {k}"),
            source: key,
            channels: layout,
            frames: FrameCount(frames),
            output: BusId::Master,
            mix: StemMix { pan: stem["pan"].as_f64().unwrap() as f32, ..StemMix::default() },
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        });
    }
    let mode = match case_meta["mode"].as_str().unwrap() {
        "loudness" => FinalizeMode::Loudness,
        _ => FinalizeMode::Peak,
    };
    let ceiling = case_meta["ceiling_db"].as_f64().unwrap();
    let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(opener));
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("mix.wav");
    let request = RenderMixRequest {
        spec: &spec,
        start: FrameCount(0),
        end: spec.length(),
        path: &out,
        format: OutputFormat::Float32,
        mode,
        target_lufs: case_meta["target_lufs"].as_f64().unwrap(),
        ceiling_db: ceiling,
        block_frames: 512,
    };
    let outcome = RenderMix::new(&engine, &WavFileFactory)
        .run(&request, &CancelToken::new(), &mut |_, _| {})
        .unwrap();

    let (_, rendered) = read_wav(&out);
    let (_, expected) = read_wav(&golden_dir().join(format!("{case}_final.wav")));
    assert_eq!(rendered.len(), expected.len(), "{case}: length");
    let max_diff = rendered.iter().zip(&expected).fold(0.0_f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(max_diff < 3e-3, "{case}: max difference {max_diff} (gain {} dB)", outcome.gain_db);

    let (l, r): (Vec<f32>, Vec<f32>) = rendered.as_chunks::<2>().0.iter().map(|f| (f[0], f[1])).unzip();
    let peak_db = 20.0 * f64::from(true_peak(&[&l, &r])).log10();
    assert!(peak_db <= ceiling + 0.05, "{case}: true peak {peak_db} dBFS above {ceiling}");
}

#[test]
fn peak_mode_matches_v0_11_0() {
    export_case("mono_pan");
    export_case("stereo_balance");
}

#[test]
fn loudness_mode_matches_v0_11_0() {
    export_case("loudness");
    export_case("loudness_clamped");
}
```

Run: `cargo test -p infamous-cli --test export_golden`
Expected: PASS. A failure whose difference is a constant factor between rendered and expected
means the loudness measurement disagrees: print `outcome.integrated_lufs` and compare with the
Python value from the capture (`finalize_mix_bus` on `{case}_mix.wav`); report, do not widen the
tolerance.

- [x] **Step 7: The stress benchmark**

`crates/adapters/engine/Cargo.toml`:

```toml
[[bench]]
name = "stress"
harness = false
```

`crates/adapters/engine/benches/stress.rs`:

```rust
//! Stress run (reports only): 24 stereo stems with three effects each, a master effect and the
//! safety limiter, played through the fake device with a 128-frame buffer at 48 kHz in real time.
//!
//! Target (engine spec section 6): p99 callback time at most 50 % of the 2.67 ms budget and no
//! xruns in 60 s. Set `STRESS_SECONDS` to shorten the run.

// A bench is not test code for `clippy.toml`: it reports on stdout and stops on setup failures.
#![allow(clippy::expect_used, clippy::print_stdout)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use infamous_adapter_engine::{EffectRegistry, EngineConfig, FakeBackend, MemorySourceOpener, NativeEngine};
use infamous_application::{AudioEngine, SourceOpener};
use infamous_domain::{
    BusId, CacheKey, Channels, EffectKind, EffectSlot, GraphSpec, LoopRegion, SlotId, StemId, StemMix,
    StemSpec, TimeMap,
};
use infamous_units::{FrameCount, SampleRate};

const RATE: u32 = 48_000;
const BUFFER: usize = 128;
const STEMS: u32 = 24;
const LOOP_FRAMES: u64 = 10 * RATE as u64;

fn slot(id: u32, kind: &str, params: &[(&str, f32)]) -> EffectSlot {
    EffectSlot {
        id: SlotId(id),
        kind: EffectKind(kind.to_owned()),
        bypassed: false,
        params: params.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect::<BTreeMap<_, _>>(),
    }
}

fn main() {
    let seconds: u64 = std::env::var("STRESS_SECONDS").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    let mut opener = MemorySourceOpener::new();
    let mut spec = GraphSpec::new(SampleRate(RATE));
    for i in 0..STEMS {
        let key = CacheKey(format!("stem-{i}"));
        let data: Vec<f32> = (0..LOOP_FRAMES as usize * 2)
            .map(|n| 0.05 * ((n as f32 * 0.001 * (1.0 + i as f32 * 0.05)).sin()))
            .collect();
        opener.insert(key.clone(), Channels::Stereo, SampleRate(RATE), data);
        spec.stems.push(StemSpec {
            id: StemId(i),
            name: format!("stem {i}"),
            source: key,
            channels: Channels::Stereo,
            frames: FrameCount(LOOP_FRAMES),
            output: BusId::Master,
            mix: StemMix { pan: (i as f32 / STEMS as f32) * 2.0 - 1.0, ..StemMix::default() },
            input_slots: vec![slot(i * 10, "gain", &[("db", -1.0)])],
            insert_slots: vec![
                slot(i * 10 + 1, "lowpass", &[("hz", 8_000.0), ("q", 0.7)]),
                slot(i * 10 + 2, "gain", &[("db", -2.0)]),
            ],
            time_map: TimeMap::identity(),
        });
    }
    spec.master.slots = vec![slot(10_000, "lowpass", &[("hz", 16_000.0), ("q", 0.7)])];

    let backend = FakeBackend::new(vec![RATE], RATE);
    let opener: Arc<dyn SourceOpener> = Arc::new(opener);
    let config = EngineConfig { buffer_frames: BUFFER as u32, ..EngineConfig::default() };
    let mut engine = NativeEngine::new(config, Arc::new(EffectRegistry::with_builtin()), opener, backend.clone());
    engine.load(&spec).expect("load");
    engine.set_loop(LoopRegion::new(FrameCount(0), FrameCount(LOOP_FRAMES)).ok()).expect("loop");
    engine.play().expect("play");

    let warmup = Instant::now();
    while backend.drive(BUFFER).iter().all(|v| *v == 0.0) {
        assert!(warmup.elapsed() < Duration::from_secs(10), "the engine never produced sound");
        std::thread::sleep(Duration::from_millis(5));
    }

    let budget = Duration::from_secs_f64(BUFFER as f64 / f64::from(RATE));
    let callbacks = seconds * u64::from(RATE) / BUFFER as u64;
    let mut times = Vec::with_capacity(callbacks as usize);
    let mut deadline = Instant::now();
    for _ in 0..callbacks {
        let started = Instant::now();
        let out = backend.drive(BUFFER);
        times.push(started.elapsed());
        assert_eq!(out.len(), BUFFER * 2);
        deadline += budget;
        if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    times.sort();
    let at = |q: f64| times[((times.len() as f64 * q) as usize).min(times.len() - 1)];
    let health = engine.health();
    println!("stems: {STEMS}, effects per stem: 3, buffer: {BUFFER} frames at {RATE} Hz, duration: {seconds} s");
    println!("budget: {:?}", budget);
    println!("callback p50: {:?}  p99: {:?}  max: {:?}", at(0.5), at(0.99), times[times.len() - 1]);
    println!("p99 load: {:.1} % of the budget (target <= 50 %)", at(0.99).as_secs_f64() / budget.as_secs_f64() * 100.0);
    println!("xruns: {}  underruns: {}", health.xruns, health.underruns);
}
```

Run: `STRESS_SECONDS=5 cargo bench -p infamous-adapter-engine`
Expected: prints the report (no assertion on the numbers). Run it with the default 60 s once on
this machine and put the output in the task report.

- [x] **Step 8: Documentation**

Append to `ARCHITECTURE.md`:

````markdown
## Audio engine

```
source → warp → trim → input slots (≤3) → insert slots (≤8) → fader → pan → master bus
master bus → master chain (≤8) → safety limiter (switchable) → output resampler (if needed) → device
```

| Crate | Content |
|---|---|
| `units` | `Db`, `Hz`, `Seconds`, `FrameCount`, `SampleRate` |
| `dsp` | ramps, pan law, crossfade, delay, `AudioEffect`, true-peak limiter, loudness |
| `domain` | `GraphSpec`, `StemSpec`, `StemMix`, `EffectSlot`, `LoopRegion`, `TimeMap` |
| `application` | `AudioEngine` and source ports, engine commands, `PrepareSource`, `RenderMix` |
| `adapters/audio-files` | symphonia decode, rubato resample, f32 cache, WAV output |
| `adapters/engine` | real-time core, prefetch readers, transport, device backend, `NativeEngine` |

Real-time rules: nothing in the audio callback allocates, locks, logs or does I/O; control data
moves through lock-free queues, retired objects are freed on the main thread. Playback and export
share one graph; output is identical for every block size (tested for 64 to 4096 frames). Export finalises with
one static gain (`mix_render_mode`), as v0.11.0 did, and runs without the safety limiter.

Checks: `mise run rs-check`; stress run: `mise run rs-bench`; real device:
`cargo test -p infamous-adapter-engine --test device_smoke -- --ignored`.
````

- [x] **Step 9: Full verification and commit**

Run: `mise run rs-check`
Expected: exit 0 (fmt, clippy, tests, audiofx tests, arch-check, deny).

```bash
git add -A
git commit -m "feat(export): add RenderMix with loudness finalising, WAV output, golden export test and stress benchmark"
```

---

## Not in this plan (by design)

- CLAP hosting and the first plugin: sub-project 2 (`AudioEffect` is the seam).
- The stretcher and tempo maps behind the reserved warp stage: sub-project 6.
- Group buses (`BusId` only has `Master`), recording, MIDI, sidechains.
- Project persistence, undo and `SettingsRepository`: sub-project 4. The job runner that wraps
  `PrepareSource` and `RenderMix`: sub-project 4.
- A `play` or `render` CLI command: the engine is verified by tests, the smoke test and the stress
  run only (engine spec E1).
- Exporting an all-mono centre-panned mix as a mono file (v0.11.0 did; the engine master is always
  stereo and the export writes stereo; see the golden fixtures README).
- Runtime changes of the limiter ceiling (set at build), 16-bit export and dither, automatic load
  shedding, Windows.
- Audio-thread events: counters in `Shared` are polled by `NativeEngine::poll` and logged there
  (the engine spec's "event queue drained by a logger thread" is realised as polled counters; the
  audio thread still never logs).
