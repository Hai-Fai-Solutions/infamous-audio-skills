# Task 10 — Device backend, output resampler, `NativeEngine` and health

> This is Task 10. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../../specs/2026-10-15-audio-engine-design.md).

### Task 10: Device backend, output resampler, the `NativeEngine` and health

**Files:**
- Create: `crates/adapters/engine/src/backend/{mod.rs,fake.rs,cpal_backend.rs}`,
  `src/output_resampler.rs`, `src/engine.rs`, `tests/device_smoke.rs`
- Create: `crates/application/src/health.rs`
- Modify: `crates/adapters/engine/{Cargo.toml,src/lib.rs,src/live.rs}`,
  `crates/application/{src/lib.rs,src/fakes.rs}`,
  `crates/adapters/logging/src/metrics.rs`, `.github/workflows/ci.yml`, root `Cargo.toml`

**Interfaces:**
- Consumes: Tasks 5–9.
- Produces (`infamous_adapter_engine`):
  - `AudioBackend` (`supported_rates`, `default_rate`, `open`, `close`), `DeviceRequest`,
    `OpenedDevice`, `BackendError`, `negotiate(project, supported, default) -> u32`,
    `FakeBackend` (`new(rates, default)`, `drive(frames) -> Vec<f32>`, `lose_device()`,
    `opened_requests()`), `CpalBackend::new()`.
  - `EngineConfig { buffer_frames, ring_seconds, reader_threads, device }` (`Default`),
    `EngineEvent::{DeviceLost, DeviceRecovered { sample_rate, resampling }, RecoveryFailed(String), UnderrunsIncreased(u64), XrunsIncreased(u64)}`,
    `NativeEngine::new(config, Arc<EffectRegistry>, Arc<dyn SourceOpener>, backend)` implementing
    `AudioEngine`, with `poll(&mut self) -> Vec<EngineEvent>`.
  - `infamous_application::report_engine_health(&dyn AudioEngine, &dyn Metrics)`;
    `OtelMetrics::record_engine` (gauges `audio.dsp_load`, `audio.xruns`, `audio.underruns`,
    `audio.buffer_frames`, `audio.sample_rate`, `audio.resampling`).

> **Heard position (spec §5):** `EngineHealth.position` reports *what is being heard* — the
> transport position minus the total latency (voice PDC + master + limiter) and the device
> buffer, clamped at zero. Implemented in `NativeEngine::health()` below.

> **Device recovery must not clobber the user's device choice.** The old plan set
> `self.config.device = None` after a lost/recovered device, losing the configured device name
> forever. Instead, recover into a temporary local flag (`recover_device: Option<String>`) and
> restore `config.device` afterwards.

- [x] **Step 1: Dependencies and CI**

Root `Cargo.toml`: `cpal = "0.16"` (pinned per the Global Constraints: 0.15's `Stream` is not
`Send`, 0.17 changed `SampleRate`; `cpal` on Linux needs the ALSA development headers). In
`crates/adapters/engine/Cargo.toml` add `cpal.workspace = true` and
`rubato.workspace = true` under `[dependencies]`.

In `.github/workflows/ci.yml`, in the `rust` job, directly after the `actions/checkout` step:

```yaml
      - name: Audio development headers (Linux)
        if: runner.os == 'Linux'
        run: sudo apt-get update && sudo apt-get install -y libasound2-dev
```

- [x] **Step 2: Write the failing tests**

`src/backend/mod.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiation_prefers_the_project_rate_then_48k_then_44k_then_the_default() {
        assert_eq!(negotiate(96_000, &[44_100, 48_000, 96_000], 48_000), 96_000);
        assert_eq!(negotiate(88_200, &[44_100, 48_000], 44_100), 48_000);
        assert_eq!(negotiate(88_200, &[44_100], 22_050), 44_100);
        assert_eq!(negotiate(88_200, &[32_000], 32_000), 32_000);
        assert_eq!(negotiate(88_200, &[], 16_000), 16_000);
    }
}
```

`src/output_resampler.rs` (tests only for now):

```rust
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
        let crossings = all[4_800..].windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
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
```

`src/engine.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemorySourceOpener;
    use crate::backend::FakeBackend;
    use crate::testing::*;
    use infamous_application::{AudioEngine, SourceOpener};
    use infamous_domain::{Channels, EffectKind, EffectSlot, SlotId};
    use infamous_units::FrameCount;

    fn engine(
        sources: Vec<(&str, Channels, Vec<f32>)>,
        backend: FakeBackend,
    ) -> NativeEngine<FakeBackend> {
        let opener: Arc<dyn SourceOpener> = Arc::new(opener(sources));
        NativeEngine::new(EngineConfig::default(), Arc::new(EffectRegistry::with_builtin()), opener, backend)
    }

    fn drive_until_sound(backend: &FakeBackend, frames: usize) -> Vec<f32> {
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = backend.drive(frames);
            out.iter().any(|v| *v != 0.0)
        }));
        out
    }

    fn one_stem(frames: u64) -> infamous_domain::GraphSpec {
        graph(vec![stem(1, "a", Channels::Mono, frames)])
    }

    #[test]
    fn plays_through_the_device_callback_at_the_project_rate() {
        let backend = FakeBackend::new(vec![44_100, 48_000], 48_000);
        let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 200_000])], backend.clone());
        e.load(&one_stem(200_000)).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        let more = backend.drive(256);
        assert!((more[2 * 255] - 0.2).abs() < 1e-6);
        let h = e.health();
        assert!(h.playing && !h.resampling);
        assert_eq!(h.sample_rate, RATE);
        assert_eq!(h.buffer_frames, 256);
        assert!(h.position.0 > 0);
    }

    #[test]
    fn rate_fallback_uses_the_resampler() {
        let mut spec = graph(vec![stem(1, "a", Channels::Mono, 200_000)]);
        spec.sample_rate = SampleRate(44_100);
        let tone: Vec<f32> = (0..200_000)
            .map(|n| 0.5 * (2.0 * std::f32::consts::PI * 1_000.0 * n as f32 / 44_100.0).sin())
            .collect();
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let o: Arc<dyn SourceOpener> = {
            let mut m = MemorySourceOpener::new();
            m.insert(infamous_domain::CacheKey("a".into()), Channels::Mono, SampleRate(44_100), tone);
            Arc::new(m)
        };
        let mut e = NativeEngine::new(EngineConfig::default(), Arc::new(EffectRegistry::with_builtin()), o, backend.clone());
        e.load(&spec).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 480);
        backend.drive(4_800);
        let mut left: Vec<f32> = Vec::new();
        for _ in 0..100 {
            left.extend(backend.drive(480).iter().step_by(2));
        }
        let crossings = left.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((997..=1_003).contains(&crossings), "crossings {crossings}");
        assert!(e.health().resampling);
        assert_eq!(backend.opened_requests()[0].sample_rate, 48_000);
    }

    #[test]
    fn device_loss_emits_an_event_and_recovers_on_the_default_device() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 400_000])], backend.clone());
        e.load(&one_stem(400_000)).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        backend.drive(2_560);
        let before = e.health().position.0;
        backend.lose_device();
        let events = e.poll();
        assert!(events.contains(&EngineEvent::DeviceLost), "{events:?}");
        assert!(events.iter().any(|ev| matches!(ev, EngineEvent::DeviceRecovered { .. })), "{events:?}");
        assert_eq!(backend.opened_requests().len(), 2);
        drive_until_sound(&backend, 256);
        assert!(e.health().position.0 >= before.saturating_sub(1_000));
    }

    #[test]
    fn a_failed_recovery_is_reported_not_panicked() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 50_000])], backend.clone());
        e.load(&one_stem(50_000)).unwrap();
        backend.refuse_next_open();
        backend.lose_device();
        let events = e.poll();
        assert!(events.contains(&EngineEvent::DeviceLost));
        assert!(events.iter().any(|ev| matches!(ev, EngineEvent::RecoveryFailed(_))), "{events:?}");
    }

    #[test]
    fn a_second_load_changes_the_running_graph_live() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.1; 400_000]), ("b", Channels::Mono, vec![0.2; 400_000])],
            backend.clone(),
        );
        let mut a = one_stem(400_000);
        e.load(&a).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);

        a.stems[0].insert_slots = vec![EffectSlot {
            id: SlotId(1),
            kind: EffectKind("gain".into()),
            bypassed: false,
            params: std::collections::BTreeMap::from([("db".to_owned(), -6.0206)]),
        }];
        a.stems.push(stem(2, "b", Channels::Mono, 400_000));
        e.load(&a).unwrap();
        // The new stem's stream must fill first; then 0.1 * 0.5 + 0.2.
        assert!(wait_until(|| {
            let out = backend.drive(256);
            (out[2 * 255] - 0.25).abs() < 1e-3
        }));
        // Removing it again returns to the first stem alone.
        let mut only_a = a.clone();
        only_a.stems.truncate(1);
        e.load(&only_a).unwrap();
        assert!(wait_until(|| (backend.drive(256)[2 * 255] - 0.05).abs() < 1e-3));
    }

    #[test]
    fn an_invalid_graph_is_rejected_and_playback_continues() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 200_000])], backend.clone());
        e.load(&one_stem(200_000)).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        let mut bad = one_stem(200_000);
        bad.stems[0].insert_slots = vec![EffectSlot {
            id: SlotId(9),
            kind: EffectKind("does-not-exist".into()),
            bypassed: false,
            params: std::collections::BTreeMap::new(),
        }];
        assert!(e.load(&bad).is_err());
        let out = backend.drive(256);
        assert!((out[2 * 255] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn transport_and_mix_commands_require_a_loaded_graph() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(vec![], backend);
        assert!(e.play().is_err());
        assert!(e.seek(FrameCount(10)).is_err());
        assert_eq!(e.health().position, FrameCount(0));
    }
}
```

`tests/device_smoke.rs`:

```rust
//! Opens the real default output device and plays a tone for a second. Ignored by default (CI
//! machines have no sound card): run with `cargo test -p infamous-adapter-engine -- --ignored`.

use std::sync::Arc;
use std::time::Duration;

use infamous_adapter_engine::{CpalBackend, EffectRegistry, EngineConfig, MemorySourceOpener, NativeEngine};
use infamous_application::{AudioEngine, SourceOpener};
use infamous_domain::{BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap};
use infamous_units::{FrameCount, SampleRate};

#[test]
#[ignore = "needs a sound card"]
fn plays_a_tone_on_the_default_device() {
    let rate = SampleRate(48_000);
    let tone: Vec<f32> = (0..96_000)
        .map(|n| 0.1 * (2.0 * std::f32::consts::PI * 440.0 * n as f32 / 48_000.0).sin())
        .collect();
    let mut opener = MemorySourceOpener::new();
    opener.insert(CacheKey("tone".into()), Channels::Mono, rate, tone);
    let opener: Arc<dyn SourceOpener> = Arc::new(opener);
    let mut spec = GraphSpec::new(rate);
    spec.stems.push(StemSpec {
        id: StemId(1),
        name: "tone".into(),
        source: CacheKey("tone".into()),
        channels: Channels::Mono,
        frames: FrameCount(96_000),
        output: BusId::Master,
        mix: StemMix::default(),
        input_slots: vec![],
        insert_slots: vec![],
        time_map: TimeMap::identity(),
    });
    let mut engine = NativeEngine::new(
        EngineConfig::default(),
        Arc::new(EffectRegistry::with_builtin()),
        opener,
        CpalBackend::new(),
    );
    engine.load(&spec).unwrap();
    engine.play().unwrap();
    std::thread::sleep(Duration::from_millis(1_200));
    let health = engine.health();
    eprintln!("{health:?}");
    assert!(health.position.0 > 40_000, "position {}", health.position.0);
    assert!(health.dsp_load < 0.5, "dsp load {}", health.dsp_load);
}
```

`crates/application/src/health.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeEngine, RecordingMetrics};

    #[test]
    fn the_engine_health_reaches_the_metrics_port() {
        let engine = FakeEngine::new();
        let metrics = RecordingMetrics::default();
        report_engine_health(&engine, &metrics);
        let records = metrics.engine_records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0], engine.health());
    }
}
```

In `crates/adapters/logging/src/metrics.rs` add this test to the existing tests module:

```rust
    #[test]
    fn engine_health_is_recorded_as_gauges() {
        use infamous_application::EngineHealth;
        use infamous_units::{FrameCount, SampleRate};
        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_reader(PeriodicReader::builder(exporter.clone()).build())
            .build();
        let metrics = OtelMetrics::new(provider.meter("test"));
        metrics.record_engine(&EngineHealth {
            dsp_load: 0.25,
            xruns: 2,
            underruns: 1,
            sample_rate: SampleRate(48_000),
            buffer_frames: 256,
            resampling: true,
            playing: true,
            position: FrameCount(10),
        });
        provider.force_flush().unwrap();
        let names: Vec<String> = exporter
            .get_finished_metrics()
            .unwrap()
            .iter()
            .flat_map(|rm| rm.scope_metrics())
            .flat_map(|sm| sm.metrics())
            .map(|m| m.name().to_owned())
            .collect();
        for expected in ["audio.dsp_load", "audio.xruns", "audio.underruns", "audio.resampling"] {
            assert!(names.contains(&expected.to_owned()), "{expected} missing in {names:?}");
        }
    }
```

(add `infamous-units.workspace = true` to `crates/adapters/logging/Cargo.toml`.)

- [x] **Step 3: Run to verify failure**

Run: `cargo test --workspace --all-features`
Expected: FAIL to compile.

- [x] **Step 4: Implement the application part**

`crates/application/src/health.rs` (above its test):

```rust
//! Samples the engine's health for the metrics port.

use crate::engine_ports::AudioEngine;
use crate::ports::Metrics;

/// Reports one health snapshot; composition roots call this periodically (about once a second).
pub fn report_engine_health(engine: &dyn AudioEngine, metrics: &dyn Metrics) {
    metrics.record_engine(&engine.health());
}
```

`lib.rs`: add `mod health;` and `pub use health::report_engine_health;`.

`fakes.rs`: change `RecordingMetrics` to also hold
`engine: Rc<RefCell<Vec<EngineHealth>>>` (derive `Default` still works), implement
`fn record_engine(&self, health: &EngineHealth) { self.engine.borrow_mut().push(*health); }` in its
`Metrics` impl, and add `pub fn engine_records(&self) -> Vec<EngineHealth>`.

`crates/adapters/logging/src/metrics.rs` (extend the existing implementation):

```rust
use opentelemetry::metrics::Gauge;
use infamous_application::EngineHealth;

pub struct OtelMetrics {
    count: Counter<u64>,
    duration: Histogram<f64>,
    dsp_load: Gauge<f64>,
    xruns: Gauge<u64>,
    underruns: Gauge<u64>,
    buffer_frames: Gauge<u64>,
    sample_rate: Gauge<u64>,
    resampling: Gauge<u64>,
}
```

In `OtelMetrics::new` build the extra instruments with `meter.f64_gauge("audio.dsp_load")`,
`meter.u64_gauge("audio.xruns")`, `"audio.underruns"`, `"audio.buffer_frames"`,
`"audio.sample_rate"`, `"audio.resampling"` (`.build()`), and implement

```rust
    fn record_engine(&self, health: &EngineHealth) {
        self.dsp_load.record(f64::from(health.dsp_load), &[]);
        self.xruns.record(health.xruns, &[]);
        self.underruns.record(health.underruns, &[]);
        self.buffer_frames.record(u64::from(health.buffer_frames), &[]);
        self.sample_rate.record(u64::from(health.sample_rate.0), &[]);
        self.resampling.record(u64::from(health.resampling), &[]);
    }
```

in the `Metrics` impl.

- [x] **Step 5: Implement the backends**

`src/backend/mod.rs` (above its test):

```rust
//! The audio device behind a trait, so the engine is testable without a sound card.

use std::sync::Arc;

mod cpal_backend;
mod fake;

pub use cpal_backend::CpalBackend;
pub use fake::FakeBackend;

/// What the engine asks of the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRequest {
    /// Device name; `None` is the system default.
    pub device: Option<String>,
    /// Sample rate to open at.
    pub sample_rate: u32,
    /// Buffer size in frames.
    pub buffer_frames: u32,
}

/// The device as opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedDevice {
    /// Device name.
    pub name: String,
    /// Actual sample rate.
    pub sample_rate: u32,
    /// Actual buffer size in frames (the requested one when the device does not say).
    pub buffer_frames: u32,
}

/// Why the device could not be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackendError {
    /// There is no output device.
    #[error("no output device available")]
    NoDevice,
    /// The device refused or failed.
    #[error("{0}")]
    Failed(String),
}

/// Fills interleaved stereo `f32` output; runs on the device's real-time thread.
pub type AudioCallback = Box<dyn FnMut(&mut [f32]) + Send>;
/// Called (from any thread) when the stream fails, for example when the device disappears.
pub type ErrorCallback = Arc<dyn Fn(String) + Send + Sync>;

/// An audio output device.
pub trait AudioBackend: Send {
    /// Sample rates the device supports for stereo `f32` output.
    fn supported_rates(&self, device: Option<&str>) -> Result<Vec<u32>, BackendError>;
    /// The device's preferred sample rate.
    fn default_rate(&self, device: Option<&str>) -> Result<u32, BackendError>;
    /// Opens the device and starts calling `callback`.
    fn open(
        &mut self,
        request: &DeviceRequest,
        callback: AudioCallback,
        on_error: ErrorCallback,
    ) -> Result<OpenedDevice, BackendError>;
    /// Stops the stream.
    fn close(&mut self);
}

/// The rate to open at: the project rate, else 48 kHz, else 44.1 kHz, else the device default.
pub fn negotiate(project: u32, supported: &[u32], default: u32) -> u32 {
    [project, 48_000, 44_100].into_iter().find(|rate| supported.contains(rate)).unwrap_or(default)
}
```

`src/backend/fake.rs`:

```rust
//! A device that is driven by the test.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{AudioBackend, AudioCallback, BackendError, DeviceRequest, ErrorCallback, OpenedDevice};

struct State {
    rates: Vec<u32>,
    default_rate: u32,
    callback: Option<AudioCallback>,
    on_error: Option<ErrorCallback>,
    opened: Vec<DeviceRequest>,
    refuse_next: bool,
}

/// A fake output device; clones share state.
#[derive(Clone)]
pub struct FakeBackend {
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeBackend {
    /// A device supporting `rates`, preferring `default_rate`.
    pub fn new(rates: Vec<u32>, default_rate: u32) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                rates,
                default_rate,
                callback: None,
                on_error: None,
                opened: Vec::new(),
                refuse_next: false,
            })),
        }
    }

    /// Runs the audio callback once for `frames` frames and returns the interleaved output.
    pub fn drive(&self, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0_f32; frames * 2];
        // The callback is taken out so that the state lock is not held while it runs.
        let callback = lock(&self.state).callback.take();
        if let Some(mut callback) = callback {
            callback(&mut out);
            lock(&self.state).callback = Some(callback);
        }
        out
    }

    /// Simulates the device disappearing: the error callback fires and the stream stops.
    pub fn lose_device(&self) {
        let (callback, on_error) = {
            let mut state = lock(&self.state);
            (state.callback.take(), state.on_error.clone())
        };
        drop(callback);
        if let Some(on_error) = on_error {
            on_error("device disconnected".to_owned());
        }
    }

    /// The next `open` fails.
    pub fn refuse_next_open(&self) {
        lock(&self.state).refuse_next = true;
    }

    /// Every request the engine has opened the device with.
    pub fn opened_requests(&self) -> Vec<DeviceRequest> {
        lock(&self.state).opened.clone()
    }
}

impl AudioBackend for FakeBackend {
    fn supported_rates(&self, _device: Option<&str>) -> Result<Vec<u32>, BackendError> {
        Ok(lock(&self.state).rates.clone())
    }

    fn default_rate(&self, _device: Option<&str>) -> Result<u32, BackendError> {
        Ok(lock(&self.state).default_rate)
    }

    fn open(
        &mut self,
        request: &DeviceRequest,
        callback: AudioCallback,
        on_error: ErrorCallback,
    ) -> Result<OpenedDevice, BackendError> {
        let mut state = lock(&self.state);
        if state.refuse_next {
            state.refuse_next = false;
            return Err(BackendError::Failed("the device refused to open".into()));
        }
        state.opened.push(request.clone());
        state.callback = Some(callback);
        state.on_error = Some(on_error);
        Ok(OpenedDevice {
            name: "fake".into(),
            sample_rate: request.sample_rate,
            buffer_frames: request.buffer_frames,
        })
    }

    fn close(&mut self) {
        lock(&self.state).callback = None;
    }
}
```

`src/backend/cpal_backend.rs` (touches the `cpal` API; adjust names per the pinned version):

```rust
//! The real device through cpal: CoreAudio on macOS, ALSA (and PipeWire's ALSA layer) on Linux.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::{AudioBackend, AudioCallback, BackendError, DeviceRequest, ErrorCallback, OpenedDevice};

const CANDIDATE_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// The default audio host of the platform.
pub struct CpalBackend {
    stream: Option<cpal::Stream>,
}

impl CpalBackend {
    /// A backend with no open stream.
    pub fn new() -> Self {
        Self { stream: None }
    }
}

impl Default for CpalBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn failed(error: impl std::fmt::Display) -> BackendError {
    BackendError::Failed(error.to_string())
}

fn pick_device(name: Option<&str>) -> Result<cpal::Device, BackendError> {
    let host = cpal::default_host();
    match name {
        None => host.default_output_device().ok_or(BackendError::NoDevice),
        Some(wanted) => host
            .output_devices()
            .map_err(failed)?
            .find(|d| d.name().is_ok_and(|n| n == wanted))
            .ok_or(BackendError::NoDevice),
    }
}

impl AudioBackend for CpalBackend {
    fn supported_rates(&self, device: Option<&str>) -> Result<Vec<u32>, BackendError> {
        let device = pick_device(device)?;
        let mut rates = Vec::new();
        for config in device.supported_output_configs().map_err(failed)? {
            if config.channels() != 2 || config.sample_format() != cpal::SampleFormat::F32 {
                continue;
            }
            for rate in CANDIDATE_RATES {
                let in_range = config.min_sample_rate().0 <= rate && rate <= config.max_sample_rate().0;
                if in_range && !rates.contains(&rate) {
                    rates.push(rate);
                }
            }
        }
        Ok(rates)
    }

    fn default_rate(&self, device: Option<&str>) -> Result<u32, BackendError> {
        let device = pick_device(device)?;
        Ok(device.default_output_config().map_err(failed)?.sample_rate().0)
    }

    fn open(
        &mut self,
        request: &DeviceRequest,
        mut callback: AudioCallback,
        on_error: ErrorCallback,
    ) -> Result<OpenedDevice, BackendError> {
        let device = pick_device(request.device.as_deref())?;
        let name = device.name().unwrap_or_else(|_| "unknown".to_owned());
        let range = device
            .supported_output_configs()
            .map_err(failed)?
            .find(|c| {
                c.channels() == 2
                    && c.sample_format() == cpal::SampleFormat::F32
                    && (c.min_sample_rate().0..=c.max_sample_rate().0).contains(&request.sample_rate)
            })
            .ok_or_else(|| {
                BackendError::Failed(format!(
                    "the device does not support stereo f32 output at {} Hz",
                    request.sample_rate
                ))
            })?;
        // Use a fixed buffer size only where the device states a range for it.
        let (buffer_size, buffer_frames) = match range.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } => {
                let frames = request.buffer_frames.clamp(*min, *max);
                (cpal::BufferSize::Fixed(frames), frames)
            }
            cpal::SupportedBufferSize::Unknown => (cpal::BufferSize::Default, request.buffer_frames),
        };
        let config = cpal::StreamConfig {
            channels: 2,
            sample_rate: cpal::SampleRate(request.sample_rate),
            buffer_size,
        };
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _| callback(data),
                move |error| on_error(error.to_string()),
                None,
            )
            .map_err(failed)?;
        stream.play().map_err(failed)?;
        self.stream = Some(stream);
        Ok(OpenedDevice { name, sample_rate: request.sample_rate, buffer_frames })
    }

    fn close(&mut self) {
        self.stream = None;
    }
}
```

`src/output_resampler.rs` (above its test; touches the `rubato` API — uses the high-quality sinc
resampler `SincFixedIn`):

```rust
//! Converts the project-rate mix to the device rate inside the device callback.

use std::collections::VecDeque;

use rubato::{Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction};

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
    pub fn new(project_rate: u32, device_rate: u32, max_device_block: usize) -> Result<Self, String> {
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
            let produced = match self.inner.process_into_buffer(&self.input, &mut self.output, None) {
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
```

`src/engine.rs` (above its test):

```rust
//! The engine facade: owns the device, the prefetcher and the running graph.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use infamous_application::{AudioEngine, EngineHealth, PortError, SourceOpener};
use infamous_domain::{GraphSpec, LoopRegion, StemId, StemMix, StemSpec};
use infamous_units::{FrameCount, SampleRate};
use rtrb::Consumer;

use crate::backend::{AudioBackend, AudioCallback, DeviceRequest, OpenedDevice, negotiate};
use crate::chain::ChainRuntime;
use crate::compile::{CompileContext, stem_chain};
use crate::input::StemInput;
use crate::live::{LiveCore, Message, MessageProducer, Shared, build_live, message_ring, record_load};
use crate::output_resampler::OutputResampler;
use crate::prefetch::{Prefetcher, open_stream};
use crate::registry::EffectRegistry;
use crate::retire::{Retired, Retirer};
use crate::ring::queue;
use crate::voice::Voice;

const MAX_BLOCK: usize = 4_096;
const RAMP_FRAMES: u32 = 240;
const MAX_DEVICE_BLOCK: usize = 8_192;

/// Engine settings.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineConfig {
    /// Device buffer size in frames.
    pub buffer_frames: u32,
    /// Seconds of audio each stem's ring holds.
    pub ring_seconds: f32,
    /// Reader threads.
    pub reader_threads: usize,
    /// Device name; `None` is the system default.
    pub device: Option<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self { buffer_frames: 256, ring_seconds: 2.0, reader_threads: 2, device: None }
    }
}

/// Things the composition root may want to log or show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
    /// The device failed or disappeared.
    DeviceLost,
    /// Playback continues on a (possibly different) device.
    DeviceRecovered {
        /// Rate of the new device stream.
        sample_rate: u32,
        /// Whether the output resampler is in use.
        resampling: bool,
    },
    /// No device could be opened again.
    RecoveryFailed(String),
    /// Reader underruns since the last poll.
    UnderrunsIncreased(u64),
    /// Callbacks over budget since the last poll.
    XrunsIncreased(u64),
}

/// Transport state carried over when the output stream is rebuilt: position, playing, loop.
type Resume = (u64, bool, Option<(u64, u64)>);

struct Running {
    spec: GraphSpec,
    messages: MessageProducer,
    retired: Consumer<Retired>,
    shared: Arc<Shared>,
    device: OpenedDevice,
    resampling: bool,
    lost: Arc<AtomicBool>,
    pdc: HashMap<StemId, u32>,
    loop_region: Option<(u64, u64)>,
    seen_underruns: u64,
    seen_xruns: u64,
    last_warn: Instant,
}

/// The real-time engine behind the `AudioEngine` port.
pub struct NativeEngine<B: AudioBackend> {
    config: EngineConfig,
    registry: Arc<EffectRegistry>,
    opener: Arc<dyn SourceOpener>,
    backend: B,
    prefetcher: Prefetcher,
    running: Option<Running>,
}

fn port(e: impl std::fmt::Display) -> PortError {
    PortError(e.to_string())
}

impl<B: AudioBackend> NativeEngine<B> {
    /// An engine with nothing loaded.
    pub fn new(
        config: EngineConfig,
        registry: Arc<EffectRegistry>,
        opener: Arc<dyn SourceOpener>,
        backend: B,
    ) -> Self {
        let prefetcher = Prefetcher::new(config.reader_threads);
        Self { config, registry, opener, backend, prefetcher, running: None }
    }

    fn ring_frames(&self, rate: SampleRate) -> usize {
        (f64::from(self.config.ring_seconds) * f64::from(rate.0)).round().max(4_096.0) as usize
    }

    fn running_mut(&mut self) -> Result<&mut Running, PortError> {
        self.running.as_mut().ok_or_else(|| PortError("no graph is loaded".into()))
    }

    fn send(&mut self, message: Message) -> Result<(), PortError> {
        self.running_mut()?
            .messages
            .push(message)
            .map_err(|_| PortError("the engine is busy; try again".into()))
    }

    fn callback(
        mut live: LiveCore,
        shared: Arc<Shared>,
        project_rate: u32,
        device_rate: u32,
    ) -> Result<AudioCallback, PortError> {
        let per_frame = Duration::from_secs_f64(1.0 / f64::from(device_rate));
        if project_rate == device_rate {
            return Ok(Box::new(move |out: &mut [f32]| {
                let frames = out.len() / 2;
                let started = Instant::now();
                live.process(out, frames);
                record_load(&shared, started.elapsed(), per_frame * frames as u32);
            }));
        }
        let mut resampler = OutputResampler::new(project_rate, device_rate, MAX_DEVICE_BLOCK).map_err(port)?;
        Ok(Box::new(move |out: &mut [f32]| {
            let frames = out.len() / 2;
            let started = Instant::now();
            resampler.fill(out, &mut |buf, n| live.process(buf, n));
            record_load(&shared, started.elapsed(), per_frame * frames as u32);
        }))
    }

    /// Builds the graph, opens the device and starts the callback.
    fn start(&mut self, spec: &GraphSpec, resume: Option<Resume>) -> Result<(), PortError> {
        spec.validate().map_err(port)?;
        let device_name = self.config.device.clone();
        let rates = self.backend.supported_rates(device_name.as_deref()).map_err(port)?;
        let default = self.backend.default_rate(device_name.as_deref()).map_err(port)?;
        let device_rate = negotiate(spec.sample_rate.0, &rates, default);

        let (messages, message_rx) = message_ring(256);
        let (retire_tx, retired) = queue::<Retired>(256);
        let shared = Arc::new(Shared::default());
        let ring = self.ring_frames(spec.sample_rate);
        let live = build_live(spec, &self.registry, &self.opener, &self.prefetcher, ring, message_rx, Arc::clone(&shared))
            .map_err(port)?
            .with_retirer(Retirer::new(retire_tx));
        let callback = Self::callback(live, Arc::clone(&shared), spec.sample_rate.0, device_rate)?;
        let pdc = pdc_of(spec, &self.registry)?;
        // Only now, with the new graph built, stop the old stream: an invalid graph or an unknown
        // effect leaves playback untouched.
        self.backend.close();

        let lost = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&lost);
        let on_error: crate::backend::ErrorCallback = Arc::new(move |_| flag.store(true, Ordering::Relaxed));
        let request = DeviceRequest {
            device: device_name,
            sample_rate: device_rate,
            buffer_frames: self.config.buffer_frames,
        };
        let device = self.backend.open(&request, callback, on_error).map_err(port)?;

        let mut running = Running {
            spec: spec.clone(),
            messages,
            retired,
            shared,
            device: device.clone(),
            resampling: device_rate != spec.sample_rate.0,
            lost,
            pdc,
            loop_region: None,
            seen_underruns: 0,
            seen_xruns: 0,
            last_warn: Instant::now(),
        };
        if let Some((position, playing, region)) = resume {
            running.loop_region = region;
            let _ = running.messages.push(Message::SetLoop(region));
            let _ = running.messages.push(Message::Seek(position));
            if playing {
                let _ = running.messages.push(Message::Play);
            }
        }
        self.running = Some(running);
        Ok(())
    }

    fn open_input(&self, stem: &StemSpec, rate: SampleRate) -> Result<Box<dyn StemInput>, PortError> {
        let reader = self.opener.open(&stem.source).map_err(port)?;
        if reader.info().channels != stem.channels {
            return Err(PortError(format!("stem {:?}: the source does not have the stem's channel layout", stem.id)));
        }
        Ok(Box::new(open_stream(&self.prefetcher, reader, self.ring_frames(rate))))
    }

    /// Applies the difference between the running graph and `spec` live.
    fn apply_diff(&mut self, spec: &GraphSpec) -> Result<(), PortError> {
        let registry = Arc::clone(&self.registry);
        let ctx = CompileContext { registry: &registry, max_block: MAX_BLOCK, ramp_frames: RAMP_FRAMES };
        let rate = spec.sample_rate;
        let running = self.running.as_ref().ok_or_else(|| PortError("no graph is loaded".into()))?;
        let old = running.spec.clone();
        let old_pdc = running.pdc.clone();

        let mut chains = Vec::with_capacity(spec.stems.len());
        for stem in &spec.stems {
            chains.push(stem_chain(stem, &ctx, rate).map_err(port)?);
        }
        let longest = chains.iter().map(ChainRuntime::latency).max().unwrap_or(0);
        let any_solo = spec.any_solo();

        let mut messages: Vec<Message> = Vec::new();
        let mut new_pdc = HashMap::new();
        for (stem, mut chain) in spec.stems.iter().zip(chains) {
            let pdc = longest - chain.latency();
            new_pdc.insert(stem.id, pdc);
            match old.stem(stem.id) {
                None => {
                    chain.set_pdc(pdc);
                    let input = self.open_input(stem, rate)?;
                    let voice = Voice::new(stem, stem.mix.audible(any_solo), input, chain, spec.mono_pan_compensation, MAX_BLOCK, RAMP_FRAMES).with_fade_in();
                    messages.push(Message::AddStem { voice: Box::new(voice), mix: stem.mix });
                }
                Some(previous) => {
                    let source_changed = previous.source != stem.source
                        || previous.frames != stem.frames
                        || previous.channels != stem.channels;
                    if source_changed && previous.channels != stem.channels {
                        // A different layout cannot be crossfaded: replace the whole stem.
                        chain.set_pdc(pdc);
                        let input = self.open_input(stem, rate)?;
                        messages.push(Message::RemoveStem(stem.id));
                        let voice = Voice::new(stem, stem.mix.audible(any_solo), input, chain, spec.mono_pan_compensation, MAX_BLOCK, RAMP_FRAMES).with_fade_in();
                        messages.push(Message::AddStem { voice: Box::new(voice), mix: stem.mix });
                        continue;
                    }
                    if source_changed {
                        let input = self.open_input(stem, rate)?;
                        messages.push(Message::ReplaceSource { stem: stem.id, input, length: stem.frames.0 });
                    }
                    let slots_changed = previous.input_slots != stem.input_slots || previous.insert_slots != stem.insert_slots;
                    if slots_changed || old_pdc.get(&stem.id) != Some(&pdc) {
                        chain.set_pdc(pdc);
                        messages.push(Message::ReplaceChain { stem: stem.id, chain: Box::new(chain) });
                    }
                    if previous.mix != stem.mix || old.any_solo() != any_solo {
                        messages.push(Message::SetMix { stem: stem.id, mix: stem.mix });
                    }
                }
            }
        }
        for previous in &old.stems {
            if spec.stem(previous.id).is_none() {
                messages.push(Message::RemoveStem(previous.id));
            }
        }
        if old.master.slots != spec.master.slots {
            let slots: Vec<&infamous_domain::EffectSlot> = spec.master.slots.iter().collect();
            let chain = ChainRuntime::build(&slots, 2, &registry, rate).map_err(port)?;
            messages.push(Message::ReplaceMaster(Box::new(chain)));
        }
        if old.master.safety_limiter != spec.master.safety_limiter {
            messages.push(Message::SetSafetyLimiter(spec.master.safety_limiter));
        }
        if old.mono_pan_compensation != spec.mono_pan_compensation {
            messages.push(Message::SetCompensation(spec.mono_pan_compensation));
        }

        let running = self.running_mut()?;
        if running.messages.slots() < messages.len() {
            return Err(PortError("the engine is busy; try again".into()));
        }
        for message in messages {
            let _ = running.messages.push(message);
        }
        running.spec = spec.clone();
        running.pdc = new_pdc;
        Ok(())
    }

    /// Housekeeping: drops retired objects, reports counters and recovers from a lost device.
    pub fn poll(&mut self) -> Vec<EngineEvent> {
        let mut events = Vec::new();
        let mut recover = None;
        if let Some(running) = self.running.as_mut() {
            while running.retired.pop().is_ok() {}
            let underruns = running.shared.underruns.load(Ordering::Relaxed);
            if underruns > running.seen_underruns {
                events.push(EngineEvent::UnderrunsIncreased(underruns - running.seen_underruns));
                running.seen_underruns = underruns;
            }
            let xruns = running.shared.xruns.load(Ordering::Relaxed);
            if xruns > running.seen_xruns {
                events.push(EngineEvent::XrunsIncreased(xruns - running.seen_xruns));
                running.seen_xruns = xruns;
            }
            if running.lost.load(Ordering::Relaxed) {
                events.push(EngineEvent::DeviceLost);
                recover = Some((
                    running.shared.position.load(Ordering::Relaxed),
                    running.shared.playing.load(Ordering::Relaxed),
                    running.loop_region,
                    running.spec.clone(),
                ));
            }
        }
        // Spec §5: at most one underrun/xrun warning per second; the events are returned every poll.
        let warn_now = self.running.as_mut().is_some_and(|r| {
            let due = r.last_warn.elapsed() >= Duration::from_secs(1);
            if due {
                r.last_warn = Instant::now();
            }
            due
        });
        for event in &events {
            match event {
                EngineEvent::UnderrunsIncreased(n) if warn_now => tracing::warn!(count = *n, "audio underruns"),
                EngineEvent::XrunsIncreased(n) if warn_now => tracing::warn!(count = *n, "audio callbacks over budget"),
                EngineEvent::DeviceLost => tracing::warn!("audio device lost"),
                _ => {}
            }
        }
        if let Some((position, playing, region, spec)) = recover {
            // Recover into a temporary flag so the user's configured device name is not lost.
            let recover_device = self.config.device.clone();
            self.config.device = None;
            self.running = None;
            match self.start(&spec, Some((position, playing, region))) {
                Ok(()) => {
                    self.config.device = recover_device;
                    let (sample_rate, resampling) = self
                        .running
                        .as_ref()
                        .map_or((0, false), |r| (r.device.sample_rate, r.resampling));
                    tracing::info!(sample_rate, resampling, "audio device recovered");
                    events.push(EngineEvent::DeviceRecovered { sample_rate, resampling });
                }
                Err(e) => {
                    self.config.device = recover_device;
                    tracing::error!(error = %e, "audio device recovery failed");
                    events.push(EngineEvent::RecoveryFailed(e.0));
                }
            }
        }
        events
    }
}

fn pdc_of(spec: &GraphSpec, registry: &EffectRegistry) -> Result<HashMap<StemId, u32>, PortError> {
    let ctx = CompileContext { registry, max_block: MAX_BLOCK, ramp_frames: RAMP_FRAMES };
    let mut latencies = Vec::new();
    for stem in &spec.stems {
        let chain = stem_chain(stem, &ctx, spec.sample_rate).map_err(port)?;
        latencies.push((stem.id, chain.latency()));
    }
    let longest = latencies.iter().map(|(_, l)| *l).max().unwrap_or(0);
    Ok(latencies.into_iter().map(|(id, l)| (id, longest - l)).collect())
}

impl<B: AudioBackend> AudioEngine for NativeEngine<B> {
    fn load(&mut self, spec: &GraphSpec) -> Result<(), PortError> {
        spec.validate().map_err(port)?;
        match &self.running {
            Some(running) if running.spec.sample_rate == spec.sample_rate => self.apply_diff(spec),
            _ => {
                let resume = self.running.as_ref().map(|r| {
                    (
                        r.shared.position.load(Ordering::Relaxed),
                        r.shared.playing.load(Ordering::Relaxed),
                        r.loop_region,
                    )
                });
                self.start(spec, resume)
            }
        }
    }

    fn set_mix(&mut self, stem: StemId, mix: &StemMix) -> Result<(), PortError> {
        let running = self.running_mut()?;
        let entry = running
            .spec
            .stems
            .iter_mut()
            .find(|s| s.id == stem)
            .ok_or_else(|| PortError(format!("unknown stem {stem:?}")))?;
        entry.mix = *mix;
        self.send(Message::SetMix { stem, mix: *mix })
    }

    fn set_safety_limiter(&mut self, enabled: bool) -> Result<(), PortError> {
        self.running_mut()?.spec.master.safety_limiter = enabled;
        self.send(Message::SetSafetyLimiter(enabled))
    }

    fn play(&mut self) -> Result<(), PortError> {
        self.send(Message::Play)
    }

    fn pause(&mut self) -> Result<(), PortError> {
        self.send(Message::Pause)
    }

    fn seek(&mut self, position: FrameCount) -> Result<(), PortError> {
        self.send(Message::Seek(position.0))
    }

    fn set_loop(&mut self, region: Option<LoopRegion>) -> Result<(), PortError> {
        let pair = region.map(|r| (r.start().0, r.end().0));
        self.running_mut()?.loop_region = pair;
        self.send(Message::SetLoop(pair))
    }

    fn health(&self) -> EngineHealth {
        match &self.running {
            Some(r) => {
                let transport = r.shared.position.load(Ordering::Relaxed);
                let latency = r.shared.latency.load(Ordering::Relaxed);
                let heard = transport.saturating_sub(latency + u64::from(r.device.buffer_frames));
                EngineHealth {
                    dsp_load: f32::from_bits(r.shared.dsp_load_bits.load(Ordering::Relaxed)),
                    xruns: r.shared.xruns.load(Ordering::Relaxed),
                    underruns: r.shared.underruns.load(Ordering::Relaxed),
                    sample_rate: r.spec.sample_rate,
                    buffer_frames: r.device.buffer_frames,
                    resampling: r.resampling,
                    playing: r.shared.playing.load(Ordering::Relaxed),
                    position: FrameCount(heard),
                }
            }
            None => EngineHealth {
                dsp_load: 0.0,
                xruns: 0,
                underruns: 0,
                sample_rate: SampleRate(0),
                buffer_frames: self.config.buffer_frames,
                resampling: false,
                playing: false,
                position: FrameCount(0),
            },
        }
    }
}
```

In `live.rs`: add `pub leaked: AtomicU64` to `Shared`, publish
`self.shared.leaked.store(self.retirer.leaked, Ordering::Relaxed)` in `LiveCore::publish`, and add
`pub latency: AtomicU64` to `Shared`, set in `build_live` right after the core is built:
`shared.latency.store(u64::from(core.latency()), Ordering::Relaxed);`. In
`NativeEngine::poll` log `tracing::error!` when `shared.leaked` is non-zero (this is what reads
`Retirer::leaked`).

Also fix the `EngineHealth::position` doc comment in `crates/application/src/engine_ports.rs`:
change `/// Position being heard.` to `/// Position being heard (transport position minus latency and device buffer).`

`src/lib.rs`: add `mod backend; mod engine; mod output_resampler;` and
`pub use backend::{AudioBackend, BackendError, CpalBackend, DeviceRequest, FakeBackend, OpenedDevice, negotiate};`
`pub use engine::{EngineConfig, EngineEvent, NativeEngine};`, and **delete** the
`#![allow(dead_code)]` line and its comment; fix every `dead_code` warning that appears by
deleting the unused item (do not re-add the allowance).

- [x] **Step 6: Run to verify they pass**

Run: `cargo test --workspace --all-features`
Expected: PASS (the `device_smoke` test is `#[ignore]`d).

- [x] **Step 7: Run the smoke test on this machine**

Run: `cargo test -p infamous-adapter-engine --test device_smoke -- --ignored --nocapture`
Expected: PASS, and a printed `EngineHealth` with `xruns: 0`. Report the output. Skip with a note
in the report when no sound device is present (the test reports `NoDevice`).

- [x] **Step 8: Lint, licence check and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check && cargo deny check`
Expected: clean (stop and report a licence that is not allowed).

```bash
git add Cargo.toml Cargo.lock .github crates
git commit -m "feat(engine): add device backend, output resampler, NativeEngine and engine health"
```
