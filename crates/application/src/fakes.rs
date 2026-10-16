//! In-memory port fakes for tests (feature `fakes`). Clones share state, so a test can keep
//! one clone for assertions and hand another to the application.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::diagnostics::{LogQuery, LogQueryResult, LogRecord, LogSettings};
use crate::engine_ports::{AudioEngine, EngineHealth, OfflineRenderer, RenderRequest, RenderSink};
use crate::ports::{Clock, LogControl, LogStore, Metrics, Outcome, PortError};
use crate::render_mix::{OutputFile, OutputFileFactory, OutputFormat};
use crate::source_ports::{
    AudioDecoder, CacheWriter, CancelToken, ContentHash, DecodeStream, DecodedInfo, Resampler,
    ResamplerFactory, SourceCache, SourceInfo,
};
use infamous_domain::{CacheKey, Channels, GraphSpec, LoopRegion, StemId, StemMix};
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
}

/// `AudioEngine` that records its calls; clones share state.
#[derive(Debug, Clone)]
pub struct FakeEngine {
    calls: Rc<RefCell<Vec<EngineCall>>>,
    failure: Rc<RefCell<Option<String>>>,
    health: Rc<RefCell<EngineHealth>>,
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
                sample_rate: SampleRate(48_000),
                buffer_frames: 256,
                resampling: false,
                playing: false,
                position: FrameCount(0),
            })),
        }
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
        self.record(EngineCall::Load(spec.clone()))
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
    fn health(&self) -> EngineHealth {
        *self.health.borrow()
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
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
}

impl FakeRenderer {
    /// A renderer producing `interleaved_stereo`.
    pub fn new(interleaved_stereo: Vec<f32>) -> Self {
        Self {
            samples: Arc::new(interleaved_stereo),
            renders: Arc::new(AtomicUsize::new(0)),
        }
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
