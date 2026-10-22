//! In-memory port fakes for tests (feature `fakes`). Clones share state, so a test can keep
//! one clone for assertions and hand another to the application.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::diagnostics::{LogQuery, LogQueryResult, LogRecord, LogSettings};
use crate::engine_ports::{
    AudioEngine, EffectParam, EngineHealth, LoadedEffect, OfflineRenderer, RenderRequest,
    RenderSink,
};
use crate::job_ports::{
    ExportJob, ImportRequest, ImportedStem, JobContext, JobEvent, JobFailure, JobId, JobKind,
    JobRunner, JobSpec, MixExporter, StemImporter,
};
use crate::legacy_ports::{LegacyPlan, LegacyScanner};
use crate::peak_ports::PeakStore;
use crate::plugin_ports::{
    LocateError, PluginCatalog, PluginInfo, PluginLocation, PluginLocator, PluginStatus,
};
use crate::ports::{Clock, LogControl, LogStore, Metrics, Outcome, PortError};
use crate::prepare_source::{PrepareError, PreparedSource};
use crate::render_mix::{OutputFile, OutputFileFactory, OutputFormat, RenderError, RenderOutcome};
use crate::settings_ports::SettingsRepository;
use crate::source_ports::{
    AudioDecoder, CacheWriter, CancelToken, ContentHash, DecodeStream, DecodedInfo, Resampler,
    ResamplerFactory, SourceCache, SourceInfo,
};
use crate::storage_ports::{
    CacheLocation, OpenMode, OpenedProject, ProjectRepository, StorageError,
};
use crate::telemetry_ports::{EngineNotice, EngineTelemetry, Peak, TelemetrySnapshot};
use infamous_domain::{
    AppSettings, CacheKey, Channels, EffectState, GraphSpec, LoopRegion, PluginId, Project, SlotId,
    StemId, StemMix,
};
use infamous_dsp::{PeakBuilder, PeakPyramid};
use infamous_units::{FrameCount, SampleRate};

/// `LogControl` that stores settings in memory and records every successful apply.
#[derive(Debug, Clone)]
pub struct FakeLogControl {
    current: Rc<RefCell<LogSettings>>,
    applied: Rc<RefCell<Vec<LogSettings>>>,
    fail_with: Rc<RefCell<Option<String>>>,
}

impl FakeLogControl {
    /// Starts with `settings` active.
    pub fn new(settings: LogSettings) -> Self {
        Self {
            current: Rc::new(RefCell::new(settings)),
            applied: Rc::new(RefCell::new(Vec::new())),
            fail_with: Rc::new(RefCell::new(None)),
        }
    }

    /// Makes every later `apply` fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *self.fail_with.borrow_mut() = Some(message.to_owned());
    }

    /// Every settings value applied so far.
    pub fn applied(&self) -> Vec<LogSettings> {
        self.applied.borrow().clone()
    }
}

impl LogControl for FakeLogControl {
    fn current(&self) -> LogSettings {
        self.current.borrow().clone()
    }

    fn apply(&self, settings: &LogSettings) -> Result<(), PortError> {
        if let Some(message) = self.fail_with.borrow().clone() {
            return Err(PortError(message));
        }
        *self.current.borrow_mut() = settings.clone();
        self.applied.borrow_mut().push(settings.clone());
        Ok(())
    }
}

/// `LogStore` over an in-memory list; records the directory it was asked to read.
#[derive(Debug, Clone, Default)]
pub struct FakeLogStore {
    records: Rc<Vec<LogRecord>>,
    queried_directories: Rc<RefCell<Vec<PathBuf>>>,
}

impl FakeLogStore {
    /// Store holding `records`, oldest first.
    pub fn with_records(records: Vec<LogRecord>) -> Self {
        Self {
            records: Rc::new(records),
            queried_directories: Rc::default(),
        }
    }

    /// Directories passed to `query`, in call order.
    pub fn queried_directories(&self) -> Vec<PathBuf> {
        self.queried_directories.borrow().clone()
    }
}

impl LogStore for FakeLogStore {
    fn query(&self, directory: &Path, query: &LogQuery) -> Result<LogQueryResult, PortError> {
        self.queried_directories
            .borrow_mut()
            .push(directory.to_path_buf());
        let matching: Vec<LogRecord> = self
            .records
            .iter()
            .filter(|r| query.matches(r))
            .cloned()
            .collect();
        let truncated = matching.len() > query.limit;
        let records = matching[matching.len().saturating_sub(query.limit)..].to_vec();
        Ok(LogQueryResult {
            records,
            skipped_lines: 0,
            truncated,
        })
    }
}

/// One `Metrics::record_command` call.
pub type CommandMetric = (&'static str, Outcome, Duration);

/// `Metrics` that remembers every call.
#[derive(Debug, Clone, Default)]
pub struct RecordingMetrics {
    calls: Rc<RefCell<Vec<CommandMetric>>>,
    engine: Rc<RefCell<Vec<EngineHealth>>>,
}

impl RecordingMetrics {
    /// Calls so far.
    pub fn calls(&self) -> Vec<CommandMetric> {
        self.calls.borrow().clone()
    }

    /// Health snapshots recorded so far.
    pub fn engine_records(&self) -> Vec<EngineHealth> {
        self.engine.borrow().clone()
    }
}

impl Metrics for RecordingMetrics {
    fn record_command(&self, kind: &'static str, outcome: Outcome, duration: Duration) {
        self.calls.borrow_mut().push((kind, outcome, duration));
    }

    fn record_engine(&self, health: &EngineHealth) {
        self.engine.borrow_mut().push(*health);
    }
}

/// `Clock` that only moves when told to.
#[derive(Debug, Clone)]
pub struct FakeClock {
    base: Instant,
    offset: Rc<Cell<Duration>>,
}

impl FakeClock {
    /// Clock frozen at the current instant.
    pub fn new() -> Self {
        Self {
            base: Instant::now(),
            offset: Rc::new(Cell::new(Duration::ZERO)),
        }
    }

    /// Moves the clock forward.
    pub fn advance(&self, by: Duration) {
        self.offset.set(self.offset.get() + by);
    }
}

impl Default for FakeClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.base + self.offset.get()
    }
}

/// One call received by [`FakeEngine`].
#[derive(Debug, Clone, PartialEq)]
pub enum EngineCall {
    /// `load`
    Load(GraphSpec),
    /// `forget_graph`
    ForgetGraph,
    /// `set_mix`
    SetMix(StemId, StemMix),
    /// `set_safety_limiter`
    SetSafetyLimiter(bool),
    /// `play`
    Play,
    /// `pause`
    Pause,
    /// `seek`
    Seek(FrameCount),
    /// `set_loop`
    SetLoop(Option<LoopRegion>),
    /// `set_effect_param`
    SetEffectParam {
        /// The slot.
        slot: SlotId,
        /// The parameter id.
        param: u32,
        /// The value asked for.
        value: f64,
    },
}

/// `AudioEngine` that records its calls; clones share state.
///
/// The fake models a running engine: it answers about a plugin effect only for the slots the
/// loaded graph really holds. A slot that was never loaded, or whose plugin has gone, is
/// unknown to it — the app must then keep what the project holds.
#[derive(Debug, Clone)]
pub struct FakeEngine {
    calls: Rc<RefCell<Vec<EngineCall>>>,
    failure: Rc<RefCell<Option<String>>>,
    health: Rc<RefCell<EngineHealth>>,
    effect_params: Rc<RefCell<HashMap<SlotId, Vec<EffectParam>>>>,
    effect_states: Rc<RefCell<HashMap<SlotId, Vec<u8>>>>,
    loaded: Rc<RefCell<Vec<LoadedEffect>>>,
    loaded_plugins: Rc<RefCell<HashSet<SlotId>>>,
    reported_params: Rc<RefCell<HashMap<(SlotId, u32), f64>>>,
    notices: Rc<RefCell<Vec<EngineNotice>>>,
}

impl FakeEngine {
    /// An engine that accepts everything and reports idle health.
    pub fn new() -> Self {
        Self {
            calls: Rc::default(),
            failure: Rc::default(),
            health: Rc::new(RefCell::new(EngineHealth {
                dsp_load: 0.0,
                xruns: 0,
                underruns: 0,
                read_errors: 0,
                plugin_failures: 0,
                sample_rate: SampleRate(48_000),
                buffer_frames: 256,
                resampling: false,
                playing: false,
                position: FrameCount(0),
            })),
            effect_params: Rc::default(),
            effect_states: Rc::default(),
            loaded: Rc::default(),
            loaded_plugins: Rc::default(),
            reported_params: Rc::default(),
            notices: Rc::default(),
        }
    }

    /// Makes `slot` look like a plugin effect with these parameters.
    pub fn with_effect_params(self, slot: SlotId, params: Vec<EffectParam>) -> Self {
        self.effect_params.borrow_mut().insert(slot, params);
        self
    }

    /// Makes `slot` save `state`.
    pub fn with_effect_state(self, slot: SlotId, state: Vec<u8>) -> Self {
        self.set_effect_state(slot, state);
        self
    }

    /// Makes `slot` save `state` from now on: the plugin wrote it.
    ///
    /// The engine only hands the state out for a slot it really loaded, so a state that was
    /// written before the slot was loaded is only seen after the next `load`.
    pub fn set_effect_state(&self, slot: SlotId, state: Vec<u8>) {
        self.effect_states.borrow_mut().insert(slot, state);
    }

    /// Makes the engine forget `slot`: it cannot answer for it any more, as if the plugin
    /// had disappeared. The state the project holds is then the only one left.
    pub fn forget_effect(&self, slot: SlotId) {
        self.effect_states.borrow_mut().remove(&slot);
        self.loaded_plugins.borrow_mut().remove(&slot);
    }

    /// Makes the plugin in `slot` answer `value` for `param` the next time it is asked, and
    /// to really hold that value afterwards: a plugin that reports something else.
    pub fn report_effect_param_once(&self, slot: SlotId, param: u32, value: f64) {
        self.reported_params
            .borrow_mut()
            .insert((slot, param), value);
    }

    /// Replaces the list of loaded effects.
    pub fn set_loaded_effects(&self, effects: Vec<LoadedEffect>) {
        *self.loaded.borrow_mut() = effects;
    }

    /// Calls received so far.
    pub fn calls(&self) -> Vec<EngineCall> {
        self.calls.borrow().clone()
    }

    /// Makes every later call fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *self.failure.borrow_mut() = Some(message.to_owned());
    }

    /// Stops failing.
    pub fn clear_failure(&self) {
        *self.failure.borrow_mut() = None;
    }

    /// Replaces the reported health.
    pub fn set_health(&self, health: EngineHealth) {
        *self.health.borrow_mut() = health;
    }

    /// Reports `notice` as if the engine had seen it since the last poll.
    pub fn push_notice(&self, notice: EngineNotice) {
        self.notices.borrow_mut().push(notice);
    }

    fn record(&self, call: EngineCall) -> Result<(), PortError> {
        if let Some(message) = self.failure.borrow().clone() {
            return Err(PortError(message));
        }
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

impl Default for FakeEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine for FakeEngine {
    fn load(&mut self, spec: &GraphSpec) -> Result<(), PortError> {
        self.record(EngineCall::Load(spec.clone()))?;
        // The engine runs the plugin effects of the graph it just took.
        *self.loaded_plugins.borrow_mut() = spec
            .slots()
            .filter(|s| s.kind.plugin_id().is_some())
            .map(|s| s.id)
            .collect();
        Ok(())
    }
    fn forget_graph(&mut self) -> Result<(), PortError> {
        self.record(EngineCall::ForgetGraph)?;
        // The running graph is gone: the engine runs no plugin effect any more.
        self.loaded_plugins.borrow_mut().clear();
        Ok(())
    }
    fn set_mix(&mut self, stem: StemId, mix: &StemMix) -> Result<(), PortError> {
        self.record(EngineCall::SetMix(stem, *mix))
    }
    fn set_safety_limiter(&mut self, enabled: bool) -> Result<(), PortError> {
        self.record(EngineCall::SetSafetyLimiter(enabled))
    }
    fn play(&mut self) -> Result<(), PortError> {
        self.record(EngineCall::Play)
    }
    fn pause(&mut self) -> Result<(), PortError> {
        self.record(EngineCall::Pause)
    }
    fn seek(&mut self, position: FrameCount) -> Result<(), PortError> {
        self.record(EngineCall::Seek(position))
    }
    fn set_loop(&mut self, region: Option<LoopRegion>) -> Result<(), PortError> {
        self.record(EngineCall::SetLoop(region))
    }
    fn effect_params(&mut self, slot: SlotId) -> Result<Vec<EffectParam>, PortError> {
        if !self.loaded_plugins.borrow().contains(&slot) {
            return Err(PortError(format!("slot {} has no running plugin", slot.0)));
        }
        self.effect_params
            .borrow()
            .get(&slot)
            .cloned()
            .ok_or_else(|| PortError(format!("slot {} has no plugin effect", slot.0)))
    }
    fn set_effect_param(
        &mut self,
        slot: SlotId,
        param: u32,
        value: f64,
    ) -> Result<EffectParam, PortError> {
        self.record(EngineCall::SetEffectParam { slot, param, value })?;
        let mut all = self.effect_params.borrow_mut();
        let known = all
            .get_mut(&slot)
            .and_then(|params| params.iter_mut().find(|p| p.id == param))
            .ok_or_else(|| PortError(format!("slot {} has no parameter {param}", slot.0)))?;
        // A plugin that reports a value of its own answers with that one.
        let answer = self
            .reported_params
            .borrow_mut()
            .remove(&(slot, param))
            .unwrap_or_else(|| value.clamp(known.min, known.max));
        known.value = answer;
        known.text = answer.to_string();
        Ok(known.clone())
    }
    fn effect_state(&mut self, slot: SlotId) -> Result<EffectState, PortError> {
        if !self.loaded_plugins.borrow().contains(&slot) {
            return Err(PortError(format!("slot {} has no running plugin", slot.0)));
        }
        self.effect_states
            .borrow()
            .get(&slot)
            .map(|bytes| EffectState::new(bytes.clone()))
            .ok_or_else(|| PortError(format!("slot {} has no plugin effect", slot.0)))
    }
    fn loaded_effects(&mut self) -> Vec<LoadedEffect> {
        self.loaded.borrow().clone()
    }
    fn health(&self) -> EngineHealth {
        *self.health.borrow()
    }
    fn poll_notices(&mut self) -> Vec<EngineNotice> {
        std::mem::take(&mut self.notices.borrow_mut())
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `EngineTelemetry` that returns what a test set; clones share state.
#[derive(Debug, Clone)]
pub struct FakeTelemetry {
    snapshot: Arc<Mutex<TelemetrySnapshot>>,
}

impl FakeTelemetry {
    /// Idle telemetry: no load, silence.
    pub fn new() -> Self {
        let health = FakeEngine::new().health();
        Self {
            snapshot: Arc::new(Mutex::new(TelemetrySnapshot {
                health,
                master: Peak::default(),
                stems: Vec::new(),
            })),
        }
    }

    /// What the next `snapshot` returns.
    pub fn set(&self, snapshot: TelemetrySnapshot) {
        *locked(&self.snapshot) = snapshot;
    }
}

impl Default for FakeTelemetry {
    fn default() -> Self {
        Self::new()
    }
}

impl EngineTelemetry for FakeTelemetry {
    fn snapshot(&self) -> TelemetrySnapshot {
        locked(&self.snapshot).clone()
    }
}

/// Decoder over in-memory samples; clones share the `opens` counter.
#[derive(Debug, Clone)]
pub struct FakeDecoder {
    info: DecodedInfo,
    samples: Arc<Vec<f32>>,
    chunk_samples: usize,
    opens: Arc<AtomicUsize>,
}

impl FakeDecoder {
    /// Decodes `samples` (interleaved) in chunks of 4096 frames.
    pub fn new(rate: SampleRate, channels: Channels, samples: Vec<f32>) -> Self {
        Self {
            info: DecodedInfo {
                sample_rate: rate,
                channels,
            },
            samples: Arc::new(samples),
            chunk_samples: 4096 * channels.count(),
            opens: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Chunk size in frames.
    #[must_use]
    pub fn with_chunk_frames(mut self, frames: usize) -> Self {
        self.chunk_samples = frames.max(1) * self.info.channels.count();
        self
    }

    /// How many times `open` was called.
    pub fn opens(&self) -> usize {
        self.opens.load(Ordering::Relaxed)
    }
}

struct FakeStream {
    info: DecodedInfo,
    samples: Arc<Vec<f32>>,
    position: usize,
    chunk_samples: usize,
}

impl DecodeStream for FakeStream {
    fn info(&self) -> DecodedInfo {
        self.info
    }

    fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, PortError> {
        if self.position >= self.samples.len() {
            return Ok(false);
        }
        let end = (self.position + self.chunk_samples).min(self.samples.len());
        out.extend_from_slice(&self.samples[self.position..end]);
        self.position = end;
        Ok(true)
    }
}

impl AudioDecoder for FakeDecoder {
    fn open(&self, _path: &Path) -> Result<Box<dyn DecodeStream>, PortError> {
        self.opens.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(FakeStream {
            info: self.info,
            samples: Arc::clone(&self.samples),
            position: 0,
            chunk_samples: self.chunk_samples,
        }))
    }

    fn version(&self) -> u32 {
        1
    }
}

/// Resampler that repeats each frame `to / from` times (integer factors only).
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeResamplerFactory;

struct FakeResampler {
    channels: usize,
    factor: usize,
}

impl Resampler for FakeResampler {
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), PortError> {
        for frame in input.chunks_exact(self.channels) {
            for _ in 0..self.factor {
                out.extend_from_slice(frame);
            }
        }
        Ok(())
    }

    fn finish(&mut self, _out: &mut Vec<f32>) -> Result<(), PortError> {
        Ok(())
    }
}

impl ResamplerFactory for FakeResamplerFactory {
    fn create(
        &self,
        from: SampleRate,
        to: SampleRate,
        channels: Channels,
    ) -> Result<Box<dyn Resampler>, PortError> {
        if !to.0.is_multiple_of(from.0) {
            return Err(PortError("fake resampler needs an integer factor".into()));
        }
        Ok(Box::new(FakeResampler {
            channels: channels.count(),
            factor: (to.0 / from.0) as usize,
        }))
    }

    fn version(&self) -> u32 {
        1
    }
}

type Entries = Arc<Mutex<HashMap<String, (SourceInfo, Vec<f32>)>>>;

/// In-memory source cache; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakeSourceCache {
    entries: Entries,
    begins: Arc<AtomicUsize>,
}

impl FakeSourceCache {
    /// Number of committed entries.
    pub fn entry_count(&self) -> usize {
        locked(&self.entries).len()
    }

    /// Samples of an entry.
    pub fn samples(&self, key: &CacheKey) -> Option<Vec<f32>> {
        locked(&self.entries).get(&key.0).map(|(_, s)| s.clone())
    }

    /// How many entries were begun.
    pub fn begins(&self) -> usize {
        self.begins.load(Ordering::Relaxed)
    }
}

struct FakeCacheWriter {
    entries: Entries,
    key: String,
    info: SourceInfo,
    data: Vec<f32>,
}

impl CacheWriter for FakeCacheWriter {
    fn write(&mut self, interleaved: &[f32]) -> Result<(), PortError> {
        self.data.extend_from_slice(interleaved);
        Ok(())
    }

    fn commit(self: Box<Self>) -> Result<SourceInfo, PortError> {
        let channels = self.info.channels.count();
        let info = SourceInfo {
            frames: FrameCount((self.data.len() / channels) as u64),
            ..self.info
        };
        locked(&self.entries).insert(self.key.clone(), (info, self.data.clone()));
        Ok(info)
    }
}

impl SourceCache for FakeSourceCache {
    fn fingerprint(&self, path: &Path) -> Result<ContentHash, PortError> {
        Ok(ContentHash(
            path.file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        ))
    }

    fn lookup(&self, key: &CacheKey) -> Result<Option<SourceInfo>, PortError> {
        Ok(locked(&self.entries).get(&key.0).map(|(info, _)| *info))
    }

    fn begin(
        &self,
        key: &CacheKey,
        channels: Channels,
        rate: SampleRate,
    ) -> Result<Box<dyn CacheWriter>, PortError> {
        self.begins.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(FakeCacheWriter {
            entries: Arc::clone(&self.entries),
            key: key.0.clone(),
            info: SourceInfo {
                frames: FrameCount(0),
                channels,
                sample_rate: rate,
            },
            data: Vec::new(),
        }))
    }
}

/// A renderer that "renders" a fixed interleaved stereo buffer; clones share the counter.
#[derive(Debug, Clone)]
pub struct FakeRenderer {
    samples: Arc<Vec<f32>>,
    renders: Arc<AtomicUsize>,
    loops: Arc<Mutex<Vec<Option<LoopRegion>>>>,
}

impl FakeRenderer {
    /// A renderer producing `interleaved_stereo`.
    pub fn new(interleaved_stereo: Vec<f32>) -> Self {
        Self {
            samples: Arc::new(interleaved_stereo),
            renders: Arc::new(AtomicUsize::new(0)),
            loops: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// How many renders were started.
    pub fn renders(&self) -> usize {
        self.renders.load(Ordering::Relaxed)
    }

    /// The loop of every render, in order.
    pub fn loops(&self) -> Vec<Option<LoopRegion>> {
        locked(&self.loops).clone()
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
        locked(&self.loops).push(request.loop_region);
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
        locked(&self.captured)
            .samples
            .extend_from_slice(interleaved_stereo);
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
        Ok(Box::new(FakeOutputFile {
            captured: Arc::clone(&self.captured),
        }))
    }
}

/// What a [`FakeProjectRepository`] was asked to do.
#[derive(Debug, Clone, PartialEq)]
pub enum RepositoryCall {
    /// `create` under this parent.
    Create(PathBuf),
    /// `open`.
    Open {
        /// The folder that was opened.
        path: PathBuf,
        /// How it was opened.
        mode: OpenMode,
        /// Whether the autosave copy was asked for.
        recover: bool,
    },
    /// `save`.
    Save,
    /// `autosave`.
    Autosave,
    /// `discard_autosave`.
    DiscardAutosave,
    /// `close`.
    Close,
    /// `remove_audio`.
    RemoveAudio {
        /// The folder of the project the file belongs to.
        root: PathBuf,
        /// The name of the file, relative to that folder.
        relative: String,
    },
}

/// `ProjectRepository` that remembers its calls; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakeProjectRepository {
    calls: Rc<RefCell<Vec<RepositoryCall>>>,
    saved: Rc<RefCell<Option<Project>>>,
    autosaved: Rc<RefCell<Option<Project>>>,
    to_open: Rc<RefCell<Option<OpenedProject>>>,
    failure: Rc<RefCell<Option<StorageError>>>,
    cache_dirs: Rc<RefCell<Vec<PathBuf>>>,
    /// Whether the open project may be written.
    read_only: Rc<Cell<bool>>,
    /// The export file names a test marked as taken.
    taken: Rc<RefCell<BTreeSet<String>>>,
}

impl FakeProjectRepository {
    /// A repository that accepts everything.
    pub fn new() -> Self {
        Self::default()
    }

    /// The next `open` returns this.
    pub fn will_open(&self, opened: OpenedProject) {
        *self.to_open.borrow_mut() = Some(opened);
    }

    /// Every later call fails with `error` until `clear_failure`.
    pub fn fail_with(&self, error: StorageError) {
        *self.failure.borrow_mut() = Some(error);
    }

    /// Stops failing.
    pub fn clear_failure(&self) {
        *self.failure.borrow_mut() = None;
    }

    /// Calls so far.
    pub fn calls(&self) -> Vec<RepositoryCall> {
        self.calls.borrow().clone()
    }

    /// The cache folders the repository was asked for.
    ///
    /// A reader writes nothing: it must not ask for the cache folder of the project.
    pub fn cache_dir_calls(&self) -> Vec<PathBuf> {
        self.cache_dirs.borrow().clone()
    }

    /// The project of the last successful `save`.
    pub fn last_saved(&self) -> Option<Project> {
        self.saved.borrow().clone()
    }

    /// The project of the last successful `autosave`.
    pub fn last_autosaved(&self) -> Option<Project> {
        self.autosaved.borrow().clone()
    }

    /// Marks the export file name `file_name` (for example `song.wav`) as taken.
    ///
    /// [`export_path`] hands out the next free name instead of that one, like the real
    /// repository does for a file that is already in the exports folder.
    ///
    /// [`export_path`]: ProjectRepository::export_path
    pub fn take_export(&self, file_name: &str) {
        self.taken.borrow_mut().insert(file_name.to_owned());
    }

    fn record(&self, call: RepositoryCall) -> Result<(), StorageError> {
        self.calls.borrow_mut().push(call);
        match self.failure.borrow().clone() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl ProjectRepository for FakeProjectRepository {
    fn create(&self, parent: &Path, project: &Project) -> Result<PathBuf, StorageError> {
        self.record(RepositoryCall::Create(parent.to_path_buf()))?;
        Ok(parent.join(project.name().folder_name()))
    }

    fn open(
        &self,
        path: &Path,
        mode: OpenMode,
        recover: bool,
    ) -> Result<OpenedProject, StorageError> {
        self.record(RepositoryCall::Open {
            path: path.to_path_buf(),
            mode,
            recover,
        })?;
        self.read_only.set(matches!(mode, OpenMode::ReadOnly));
        self.to_open
            .borrow()
            .clone()
            .ok_or_else(|| StorageError::NotFound {
                path: path.to_path_buf(),
            })
    }

    fn save(&self, project: &Project) -> Result<(), StorageError> {
        self.record(RepositoryCall::Save)?;
        *self.saved.borrow_mut() = Some(project.clone());
        Ok(())
    }

    fn autosave(&self, project: &Project) -> Result<(), StorageError> {
        self.record(RepositoryCall::Autosave)?;
        *self.autosaved.borrow_mut() = Some(project.clone());
        Ok(())
    }

    fn discard_autosave(&self) -> Result<(), StorageError> {
        if self.read_only.get() {
            // A reader writes nothing: it may not remove the autosave of the project.
            return Err(StorageError::Io {
                path: PathBuf::new(),
                reason: "the project is open read-only".into(),
            });
        }
        self.record(RepositoryCall::DiscardAutosave)
    }

    fn close(&self) {
        self.calls.borrow_mut().push(RepositoryCall::Close);
    }

    fn audio_dir(&self) -> Result<PathBuf, StorageError> {
        match self.failure.borrow().clone() {
            Some(error) => Err(error),
            None => Ok(PathBuf::from("/fake/project/audio")),
        }
    }

    fn cache_dir(&self) -> Result<PathBuf, StorageError> {
        let directory = PathBuf::from("/fake/project/cache");
        self.cache_dirs.borrow_mut().push(directory.clone());
        match self.failure.borrow().clone() {
            Some(error) => Err(error),
            None => Ok(directory),
        }
    }

    fn resolve_audio(&self, relative: &str) -> Result<PathBuf, StorageError> {
        Ok(PathBuf::from("/fake/project").join(relative))
    }

    fn remove_audio(&self, root: &Path, relative: &str) -> Result<(), StorageError> {
        self.record(RepositoryCall::RemoveAudio {
            root: root.to_path_buf(),
            relative: relative.to_owned(),
        })
    }

    fn export_path(&self, stem: &str, extension: &str) -> Result<PathBuf, StorageError> {
        // Like the real repository: the name itself, then `-2`, `-3`, … over the names a
        // test marked taken. No file system, and nothing recorded in `calls` — but the
        // failure lever applies, so "the export folder is not writable" is testable
        // through this port (review focus 5).
        if let Some(error) = self.failure.borrow().clone() {
            return Err(error);
        }
        let taken = self.taken.borrow();
        for n in 1..1_000_u32 {
            let name = if n == 1 {
                format!("{stem}.{extension}")
            } else {
                format!("{stem}-{n}.{extension}")
            };
            if !taken.contains(&name) {
                return Ok(PathBuf::from("/project/exports").join(name));
            }
        }
        Err(StorageError::Io {
            path: PathBuf::from("/project/exports"),
            reason: format!("every name for {stem} is taken"),
        })
    }
}

#[cfg(test)]
mod export_path_tests {
    use super::*;

    /// A name the test marked taken is stepped over, and handing out a path is not a
    /// recorded call: it names no disk operation the test watches.
    #[test]
    fn a_taken_export_name_gets_a_number() {
        let repo = FakeProjectRepository::new();
        assert_eq!(
            repo.export_path("song", "wav").unwrap(),
            PathBuf::from("/project/exports/song.wav")
        );
        repo.take_export("song.wav");
        repo.take_export("song-2.wav");
        assert_eq!(
            repo.export_path("song", "wav").unwrap(),
            PathBuf::from("/project/exports/song-3.wav")
        );
        assert!(repo.calls().is_empty());
    }

    /// The failure lever applies to `export_path` as well: an export folder that cannot
    /// be written is refused at hand-out time (review focus 5). Still no recorded call.
    #[test]
    fn a_failing_repository_hands_out_no_export_path() {
        let repo = FakeProjectRepository::new();
        repo.fail_with(StorageError::Io {
            path: PathBuf::from("/project/exports"),
            reason: "permission denied".into(),
        });
        assert_eq!(
            repo.export_path("song", "wav"),
            Err(StorageError::Io {
                path: PathBuf::from("/project/exports"),
                reason: "permission denied".into(),
            })
        );
        assert!(repo.calls().is_empty());
    }
}

/// `CacheLocation` that remembers every directory it was pointed at; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakeCacheLocation {
    history: Arc<Mutex<Vec<Option<PathBuf>>>>,
}

impl FakeCacheLocation {
    /// A location that was never pointed anywhere.
    pub fn new() -> Self {
        Self::default()
    }

    /// The directory it points at now.
    pub fn current(&self) -> Option<PathBuf> {
        locked(&self.history).last().cloned().flatten()
    }

    /// Every directory it was pointed at, oldest first.
    pub fn history(&self) -> Vec<Option<PathBuf>> {
        locked(&self.history).clone()
    }
}

impl CacheLocation for FakeCacheLocation {
    fn use_directory(&self, directory: Option<PathBuf>) {
        locked(&self.history).push(directory);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::LogLevel;
    use std::collections::BTreeMap;

    #[test]
    fn fake_store_returns_newest_matches_up_to_limit() {
        let records = (0..5)
            .map(|i| LogRecord {
                timestamp_unix_ms: i,
                level: LogLevel::Info,
                target: "t".into(),
                message: format!("m{i}"),
                command_id: None,
                session_id: None,
                fields: BTreeMap::new(),
            })
            .collect();
        let store = FakeLogStore::with_records(records);
        let result = store
            .query(
                Path::new("/logs"),
                &LogQuery {
                    limit: 2,
                    ..LogQuery::recent()
                },
            )
            .unwrap();
        assert_eq!(
            result
                .records
                .iter()
                .map(|r| r.message.as_str())
                .collect::<Vec<_>>(),
            ["m3", "m4"]
        );
        assert!(result.truncated);
        assert_eq!(store.queried_directories(), vec![PathBuf::from("/logs")]);
    }
}

/// One call received by [`FakePluginCatalog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogCall {
    /// `rescan`
    Rescan,
    /// `install`
    Install(PluginId),
    /// `uninstall`
    Uninstall(PluginId),
    /// `set_enabled`
    SetEnabled(PluginId, bool),
}

/// `PluginCatalog` over an in-memory list; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakePluginCatalog {
    plugins: Arc<Mutex<Vec<PluginInfo>>>,
    calls: Arc<Mutex<Vec<CatalogCall>>>,
    failure: Arc<Mutex<Option<String>>>,
}

impl FakePluginCatalog {
    /// A catalog that lists `plugins`.
    pub fn with_plugins(plugins: Vec<PluginInfo>) -> Self {
        Self {
            plugins: Arc::new(Mutex::new(plugins)),
            ..Self::default()
        }
    }

    /// Calls received so far.
    pub fn calls(&self) -> Vec<CatalogCall> {
        locked(&self.calls).clone()
    }

    /// Makes every later call fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *locked(&self.failure) = Some(message.to_owned());
    }

    fn start(&self, call: CatalogCall) -> Result<(), PortError> {
        if let Some(message) = locked(&self.failure).clone() {
            return Err(PortError(message));
        }
        locked(&self.calls).push(call);
        Ok(())
    }

    fn change(
        &self,
        id: &PluginId,
        apply: impl FnOnce(&mut PluginInfo) -> Result<(), PortError>,
    ) -> Result<(), PortError> {
        let mut plugins = locked(&self.plugins);
        let plugin = plugins
            .iter_mut()
            .find(|p| &p.id == id)
            .ok_or_else(|| PortError(format!("unknown plugin {}", id.0)))?;
        apply(plugin)
    }
}

impl PluginLocator for FakePluginCatalog {
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
        let plugins = locked(&self.plugins);
        let plugin = plugins
            .iter()
            .find(|p| &p.id == id)
            .ok_or_else(|| LocateError::NotInstalled(id.clone()))?;
        match &plugin.status {
            PluginStatus::Enabled => Ok(PluginLocation {
                path: PathBuf::from(format!("/plugins/{}.clap", id.0)),
                version: plugin.version.clone(),
            }),
            PluginStatus::Available => Err(LocateError::NotInstalled(id.clone())),
            PluginStatus::Disabled => Err(LocateError::Disabled(id.clone())),
            PluginStatus::Broken { reason } => Err(LocateError::Unusable {
                id: id.clone(),
                reason: reason.clone(),
            }),
            PluginStatus::NeedsConfirmation => Err(LocateError::Unusable {
                id: id.clone(),
                reason: "was active during a crash".to_owned(),
            }),
        }
    }
}

impl PluginCatalog for FakePluginCatalog {
    fn list(&self) -> Vec<PluginInfo> {
        locked(&self.plugins).clone()
    }

    fn rescan(&self) -> Result<Vec<PluginInfo>, PortError> {
        self.start(CatalogCall::Rescan)?;
        Ok(self.list())
    }

    fn install(&self, id: &PluginId) -> Result<(), PortError> {
        self.start(CatalogCall::Install(id.clone()))?;
        self.change(id, |p| {
            if p.status != PluginStatus::Available {
                return Err(PortError(format!("{} is not available", id.0)));
            }
            p.status = PluginStatus::Disabled;
            Ok(())
        })
    }

    fn uninstall(&self, id: &PluginId) -> Result<(), PortError> {
        self.start(CatalogCall::Uninstall(id.clone()))?;
        self.change(id, |p| {
            p.status = PluginStatus::Available;
            Ok(())
        })
    }

    fn set_enabled(&self, id: &PluginId, enabled: bool) -> Result<(), PortError> {
        self.start(CatalogCall::SetEnabled(id.clone(), enabled))?;
        self.change(id, |p| {
            p.status = if enabled {
                PluginStatus::Enabled
            } else {
                PluginStatus::Disabled
            };
            Ok(())
        })
    }
}

#[cfg(test)]
mod plugin_catalog_tests {
    use super::*;
    use crate::plugin_ports::PluginOrigin;

    fn info(id: &str, status: PluginStatus) -> PluginInfo {
        PluginInfo {
            id: PluginId(id.to_owned()),
            name: id.to_owned(),
            vendor: "v".into(),
            version: "1.0".into(),
            description: None,
            features: vec![],
            origin: PluginOrigin::FirstParty,
            status,
            update_available: None,
        }
    }

    #[test]
    fn only_enabled_plugins_can_be_located() {
        let catalog = FakePluginCatalog::with_plugins(vec![
            info("on", PluginStatus::Enabled),
            info("off", PluginStatus::Disabled),
            info("new", PluginStatus::Available),
        ]);
        assert!(catalog.locate(&PluginId("on".into())).is_ok());
        assert_eq!(
            catalog.locate(&PluginId("off".into())),
            Err(LocateError::Disabled(PluginId("off".into())))
        );
        assert_eq!(
            catalog.locate(&PluginId("new".into())),
            Err(LocateError::NotInstalled(PluginId("new".into())))
        );
        assert_eq!(
            catalog.locate(&PluginId("missing".into())),
            Err(LocateError::NotInstalled(PluginId("missing".into())))
        );
    }

    #[test]
    fn install_enable_and_uninstall_walk_the_life_cycle() {
        let catalog = FakePluginCatalog::with_plugins(vec![info("p", PluginStatus::Available)]);
        let id = PluginId("p".into());
        catalog.install(&id).unwrap();
        assert_eq!(catalog.list()[0].status, PluginStatus::Disabled);
        catalog.set_enabled(&id, true).unwrap();
        assert_eq!(catalog.list()[0].status, PluginStatus::Enabled);
        catalog.uninstall(&id).unwrap();
        assert_eq!(catalog.list()[0].status, PluginStatus::Available);
        assert_eq!(catalog.calls().len(), 3);
    }

    #[test]
    fn failures_are_reported_and_not_recorded() {
        let catalog = FakePluginCatalog::default();
        catalog.fail_with("disk full");
        assert_eq!(
            catalog.rescan().unwrap_err(),
            PortError("disk full".to_owned())
        );
        assert!(catalog.calls().is_empty());
    }
}

/// `SettingsRepository` that keeps every saved value; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakeSettingsRepository {
    saved: Rc<RefCell<Vec<AppSettings>>>,
    failure: Rc<RefCell<Option<String>>>,
}

impl FakeSettingsRepository {
    /// A repository that accepts everything.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every value saved so far, oldest first.
    pub fn saved(&self) -> Vec<AppSettings> {
        self.saved.borrow().clone()
    }

    /// Later saves fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *self.failure.borrow_mut() = Some(message.to_owned());
    }

    /// Stops failing.
    pub fn clear_failure(&self) {
        *self.failure.borrow_mut() = None;
    }
}

impl SettingsRepository for FakeSettingsRepository {
    fn save(&self, settings: &AppSettings) -> Result<(), PortError> {
        if let Some(message) = self.failure.borrow().clone() {
            return Err(PortError(message));
        }
        self.saved.borrow_mut().push(settings.clone());
        Ok(())
    }
}

/// `JobRunner` that runs nothing until a test says so; clones share state.
#[derive(Clone, Default)]
pub struct FakeJobRunner {
    next: Rc<RefCell<u64>>,
    pending: Rc<RefCell<Vec<(JobId, JobSpec)>>>,
    events: Rc<RefCell<Vec<JobEvent>>>,
    cancelled: Rc<RefCell<Vec<JobId>>>,
}

impl FakeJobRunner {
    /// A runner with nothing queued.
    pub fn new() -> Self {
        Self::default()
    }

    /// Labels of the jobs waiting to run, oldest first.
    pub fn pending_labels(&self) -> Vec<String> {
        self.pending
            .borrow()
            .iter()
            .map(|(_, s)| s.label.clone())
            .collect()
    }

    /// Kinds of the jobs waiting to run.
    pub fn pending_kinds(&self) -> Vec<JobKind> {
        self.pending.borrow().iter().map(|(_, s)| s.kind).collect()
    }

    /// Jobs `cancel` was called for.
    pub fn cancelled(&self) -> Vec<JobId> {
        self.cancelled.borrow().clone()
    }

    /// Runs the oldest waiting job on this thread and returns its terminal event
    /// (`Finished` or `Failed`); `None` when nothing waits.
    pub fn run_next(&self) -> Option<JobEvent> {
        let (id, spec) = {
            let mut pending = self.pending.borrow_mut();
            if pending.is_empty() {
                return None;
            }
            pending.remove(0)
        };
        let ctx = JobContext::new(CancelToken::new(), |_| {});
        Some(match (spec.run)(&ctx) {
            Ok(output) => JobEvent::Finished { id, output },
            Err(JobFailure(message)) => JobEvent::Failed { id, message },
        })
    }

    /// Queues an event for the next `poll`.
    pub fn emit(&self, event: JobEvent) {
        self.events.borrow_mut().push(event);
    }
}

impl JobRunner for FakeJobRunner {
    fn submit(&self, spec: JobSpec) -> JobId {
        let mut next = self.next.borrow_mut();
        *next += 1;
        let id = JobId(*next);
        self.pending.borrow_mut().push((id, spec));
        id
    }

    fn cancel(&self, id: JobId) {
        self.cancelled.borrow_mut().push(id);
    }

    fn poll(&self) -> Vec<JobEvent> {
        std::mem::take(&mut *self.events.borrow_mut())
    }
}

/// `StemImporter` over canned results; clones share state.
#[derive(Clone, Default)]
pub struct FakeStemImporter {
    imported: Arc<Mutex<Vec<PathBuf>>>,
    failing: Arc<Mutex<Option<String>>>,
    /// File name → cache key, for the files a test maps onto one cache entry.
    shared_keys: Arc<Mutex<HashMap<String, CacheKey>>>,
}

impl FakeStemImporter {
    /// An importer that succeeds, naming the stem after the file.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every import and prepare fails with `message`.
    pub fn fail_with(&self, message: &str) {
        *locked(&self.failing) = Some(message.to_owned());
    }

    /// Stops failing.
    pub fn clear_failure(&self) {
        *locked(&self.failing) = None;
    }

    /// Prepares `file_name` under `key` instead of `key-<file_name>`, so two files can
    /// share one cache entry — the "two stems, one file" case, with different names.
    pub fn key_for(&self, file_name: &str, key: &str) {
        locked(&self.shared_keys).insert(file_name.to_owned(), CacheKey(key.to_owned()));
    }

    /// Source paths imported so far.
    pub fn imported(&self) -> Vec<PathBuf> {
        locked(&self.imported).clone()
    }

    /// The prepared source the fake produces for any file: 1000 stereo frames.
    pub fn prepared(name: &str) -> PreparedSource {
        PreparedSource {
            key: CacheKey(format!("key-{name}")),
            info: SourceInfo {
                frames: FrameCount(1_000),
                channels: Channels::Stereo,
                sample_rate: SampleRate(48_000),
            },
            from_cache: false,
        }
    }

    /// The prepared source of `name`: [`prepared`], with the key the test mapped it to.
    ///
    /// [`prepared`]: FakeStemImporter::prepared
    fn prepared_for(&self, name: &str) -> PreparedSource {
        let mut prepared = Self::prepared(name);
        if let Some(key) = locked(&self.shared_keys).get(name) {
            prepared.key = key.clone();
        }
        prepared
    }
}

impl StemImporter for FakeStemImporter {
    fn import(
        &self,
        request: &ImportRequest,
        _cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<ImportedStem, PrepareError> {
        if let Some(message) = locked(&self.failing).clone() {
            return Err(PrepareError::Port(PortError(message)));
        }
        progress(0.5);
        locked(&self.imported).push(request.source.clone());
        let name = request
            .source
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("stem")
            .to_owned();
        Ok(ImportedStem {
            audio_file: format!("audio/{name}.wav"),
            content_hash: format!("hash-{name}"),
            prepared: self.prepared_for(&name),
            display_name: name,
        })
    }

    fn prepare(
        &self,
        audio_file: &Path,
        _cache_dir: &Path,
        _rate: SampleRate,
        _cancel: &CancelToken,
        _progress: &mut dyn FnMut(f32),
    ) -> Result<PreparedSource, PrepareError> {
        if let Some(message) = locked(&self.failing).clone() {
            return Err(PrepareError::Port(PortError(message)));
        }
        let name = audio_file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("stem");
        Ok(self.prepared_for(name))
    }
}

/// `MixExporter` that records the jobs it was given; clones share state.
#[derive(Clone, Default)]
pub struct FakeMixExporter {
    jobs: Arc<Mutex<Vec<ExportJob>>>,
    failing: Arc<Mutex<Option<String>>>,
    /// The 1-based call number that fails, when set.
    fail_on: Arc<Mutex<Option<usize>>>,
    /// How many exports were attempted, counting the failing ones.
    calls: Arc<AtomicUsize>,
    /// The files `discard` was asked to remove.
    discarded: Arc<Mutex<Vec<PathBuf>>>,
}

impl FakeMixExporter {
    /// An exporter that succeeds.
    pub fn new() -> Self {
        Self::default()
    }

    /// Jobs exported so far; the n-th export counted from 1.
    pub fn jobs(&self) -> Vec<ExportJob> {
        locked(&self.jobs).clone()
    }

    /// Every export fails with `message`.
    pub fn fail_with(&self, message: &str) {
        *locked(&self.failing) = Some(message.to_owned());
    }

    /// The n-th export (counting from 1) fails; the others succeed. The failing export
    /// is not recorded in `jobs`: it was never written.
    pub fn fail_on_call(&self, n: usize) {
        *locked(&self.fail_on) = Some(n);
    }

    /// The files `discard` was asked to remove, in order.
    pub fn discarded(&self) -> Vec<PathBuf> {
        locked(&self.discarded).clone()
    }
}

impl MixExporter for FakeMixExporter {
    fn export(
        &self,
        job: &ExportJob,
        _cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<RenderOutcome, RenderError> {
        let n = self.calls.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(message) = locked(&self.failing).clone() {
            return Err(RenderError::Port(PortError(message)));
        }
        if *locked(&self.fail_on) == Some(n) {
            return Err(RenderError::Port(PortError(format!(
                "fake export call {n} failed"
            ))));
        }
        progress(1.0);
        locked(&self.jobs).push(job.clone());
        Ok(RenderOutcome {
            frames: job.end,
            integrated_lufs: Some(-23.0),
            true_peak_db: -1.0,
            gain_db: 0.0,
        })
    }

    fn discard(&self, path: &Path) {
        locked(&self.discarded).push(path.to_path_buf());
    }
}

/// `PeakStore` handing out a fixed pyramid; clones share state.
#[derive(Clone, Default)]
pub struct FakePeakStore {
    requested: Arc<Mutex<Vec<CacheKey>>>,
    failing: Arc<Mutex<Option<String>>>,
}

impl FakePeakStore {
    /// A store that succeeds.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every request fails with `message`.
    pub fn fail_with(&self, message: &str) {
        *locked(&self.failing) = Some(message.to_owned());
    }

    /// The keys asked for so far.
    pub fn requested(&self) -> Vec<CacheKey> {
        locked(&self.requested).clone()
    }
}

impl PeakStore for FakePeakStore {
    fn peaks(
        &self,
        _cache_dir: &Path,
        key: &CacheKey,
        _cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PeakPyramid, PortError> {
        locked(&self.requested).push(key.clone());
        if let Some(message) = locked(&self.failing).clone() {
            return Err(PortError(message));
        }
        progress(1.0);
        let mut builder = PeakBuilder::new(1);
        builder.push(&[0.5; 1_000]);
        Ok(builder.finish())
    }
}

/// `LegacyScanner` returning a canned plan; clones share state.
#[derive(Clone)]
pub struct FakeLegacyScanner {
    plan: LegacyPlan,
    failing: Rc<RefCell<Option<String>>>,
    scanned: Rc<RefCell<Vec<PathBuf>>>,
}

impl FakeLegacyScanner {
    /// A scanner that returns `plan` for any folder.
    pub fn new(plan: LegacyPlan) -> Self {
        Self {
            plan,
            failing: Rc::default(),
            scanned: Rc::default(),
        }
    }

    /// Later scans fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *self.failing.borrow_mut() = Some(message.to_owned());
    }

    /// Folders scanned so far.
    pub fn scanned(&self) -> Vec<PathBuf> {
        self.scanned.borrow().clone()
    }
}

impl LegacyScanner for FakeLegacyScanner {
    fn scan(&self, source: &Path) -> Result<LegacyPlan, PortError> {
        if let Some(message) = self.failing.borrow().clone() {
            return Err(PortError(message));
        }
        self.scanned.borrow_mut().push(source.to_path_buf());
        Ok(self.plan.clone())
    }
}
