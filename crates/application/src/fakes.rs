//! In-memory port fakes for tests (feature `fakes`). Clones share state, so a test can keep
//! one clone for assertions and hand another to the application.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::diagnostics::{LogQuery, LogQueryResult, LogRecord, LogSettings};
use crate::engine_ports::{AudioEngine, EngineHealth};
use crate::ports::{Clock, LogControl, LogStore, Metrics, Outcome, PortError};
use infamous_domain::{GraphSpec, LoopRegion, StemId, StemMix};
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
}

impl RecordingMetrics {
    /// Calls so far.
    pub fn calls(&self) -> Vec<CommandMetric> {
        self.calls.borrow().clone()
    }
}

impl Metrics for RecordingMetrics {
    fn record_command(&self, kind: &'static str, outcome: Outcome, duration: Duration) {
        self.calls.borrow_mut().push((kind, outcome, duration));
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
