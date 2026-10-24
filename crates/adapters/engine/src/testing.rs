//! Helpers shared by the unit tests of this crate.

use std::sync::Arc;

use infamous_application::{CancelToken, OfflineRenderer, PortError, RenderRequest, RenderSink};
use infamous_domain::{BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap};
use infamous_units::{FrameCount, SampleRate};

use crate::{EffectRegistry, MemorySourceOpener, OfflineEngine};

/// One allocator for the whole unit-test binary: `assert_no_alloc` blocks (the real-time
/// tests) abort when they allocate; everywhere else it behaves like the system allocator.
/// Compiled out in release (`cargo bench`), where `assert_no_alloc` is a no-op anyway.
#[cfg(debug_assertions)]
#[global_allocator]
pub static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

pub const RATE: SampleRate = SampleRate(48_000);

pub fn stem(id: u32, key: &str, channels: Channels, frames: u64) -> StemSpec {
    StemSpec {
        id: StemId(id),
        name: format!("stem {id}"),
        source: CacheKey(key.to_owned()),
        channels,
        frames: FrameCount(frames),
        output: BusId::Master,
        mix: StemMix::default(),
        input_slots: vec![],
        insert_slots: vec![],
        time_map: TimeMap::identity(),
    }
}

pub fn graph(stems: Vec<StemSpec>) -> GraphSpec {
    let mut g = GraphSpec::new(RATE);
    g.stems = stems;
    g
}

pub fn sine(freq: f32, amp: f32, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|n| amp * (2.0 * std::f32::consts::PI * freq * n as f32 / RATE.0 as f32).sin())
        .collect()
}

/// `value(n) = n * 1e-6`: every frame is identifiable from its sample value.
pub fn ramp_signal(frames: usize) -> Vec<f32> {
    (0..frames).map(|n| n as f32 * 1e-6).collect()
}

pub fn opener(sources: Vec<(&str, Channels, Vec<f32>)>) -> MemorySourceOpener {
    let mut o = MemorySourceOpener::new();
    for (key, channels, data) in sources {
        o.insert(CacheKey(key.to_owned()), channels, RATE, data);
    }
    o
}

struct VecSink(Vec<f32>);

impl RenderSink for VecSink {
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError> {
        self.0.extend_from_slice(interleaved_stereo);
        Ok(())
    }
}

/// Renders the whole graph offline and returns interleaved stereo.
pub fn render_all(spec: &GraphSpec, opener: MemorySourceOpener, block: u32) -> Vec<f32> {
    let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(opener));
    let mut sink = VecSink(Vec::new());
    let request = RenderRequest {
        spec,
        start: FrameCount(0),
        end: spec.length(),
        block_frames: block,
        loop_region: None,
    };
    engine
        .render(&request, &mut sink, &CancelToken::new(), &mut |_| {})
        .unwrap();
    sink.0
}

use std::time::{Duration, Instant};

use infamous_application::{SourceInfo, SourceOpener, SourceReader};

/// Wraps an opener so that every read sleeps, to provoke underruns.
pub struct SlowOpener {
    pub inner: MemorySourceOpener,
    pub delay: Duration,
}

struct SlowReader {
    inner: Box<dyn SourceReader>,
    delay: Duration,
}

impl SourceReader for SlowReader {
    fn info(&self) -> SourceInfo {
        self.inner.info()
    }

    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError> {
        std::thread::sleep(self.delay);
        self.inner.read(start, out)
    }
}

impl SourceOpener for SlowOpener {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        Ok(Box::new(SlowReader {
            inner: self.inner.open(key)?,
            delay: self.delay,
        }))
    }
}

/// Wraps an opener so that every read starting at or after `fail_from` fails.
pub struct FailingOpener {
    pub inner: MemorySourceOpener,
    pub fail_from: u64,
}

struct FailingReader {
    inner: Box<dyn SourceReader>,
    fail_from: u64,
}

impl SourceReader for FailingReader {
    fn info(&self) -> SourceInfo {
        self.inner.info()
    }

    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError> {
        if start.0 >= self.fail_from {
            return Err(PortError("injected read failure".into()));
        }
        self.inner.read(start, out)
    }
}

impl SourceOpener for FailingOpener {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        Ok(Box::new(FailingReader {
            inner: self.inner.open(key)?,
            fail_from: self.fail_from,
        }))
    }
}

/// Polls `condition` for up to two seconds.
pub fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    false
}

/// An `AddStem` message for a mono stem that is not part of any rig's graph.
pub(crate) fn added_stem(
    registry: &EffectRegistry,
    id: u32,
    key: &str,
    data: Vec<f32>,
) -> crate::live::Message {
    let spec = stem(id, key, Channels::Mono, data.len() as u64);
    let reader = opener(vec![(key, Channels::Mono, data)])
        .open(&spec.source)
        .unwrap();
    let chain = crate::chain::ChainRuntime::build(&[], 1, registry, RATE).unwrap();
    let voice = crate::voice::Voice::new(
        &spec,
        true,
        Box::new(crate::input::DirectInput::new(reader)),
        chain,
        true,
        512,
        240,
    );
    crate::live::Message::AddStem {
        voice: Box::new(voice),
        mix: spec.mix,
    }
}
