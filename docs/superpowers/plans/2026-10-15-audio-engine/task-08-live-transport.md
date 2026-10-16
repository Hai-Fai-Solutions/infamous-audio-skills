# Task 8 — Streams, prefetch readers and the live transport (play, pause, seek, loop)

> This is Task 8. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../../specs/2026-10-15-audio-engine-design.md).

### Task 8: Streams, prefetch readers and the live transport (play, pause, seek, loop)

**Files:**
- Create: `crates/adapters/engine/src/ring.rs`, `prefetch.rs`, `transport.rs`, `live.rs`
- Modify: `crates/adapters/engine/src/lib.rs`, `src/testing.rs`

**Interfaces:**
- Consumes: Task 7 (`StemInput`, `Voice`, `RealtimeCore`, `compile`, `MemorySourceOpener`).
- Produces (crate-internal unless noted):
  - `ring::{FrameProducer, FrameConsumer, frame_ring(capacity) -> (FrameProducer, FrameConsumer),
    queue::<T>(capacity), read_into, discard}` — thin wrappers over `rtrb` (API isolation);
    `live::message_ring(capacity)` is the `Message` queue built on `queue`.
  - `Prefetcher::new(threads: usize)`; `open_stream(&Prefetcher, Box<dyn SourceReader>, ring_frames: usize) -> StreamInput`
    (implements `StemInput`).
  - `Transport` (position/loop/phase state machine, see Step 3) and `advance(position, frames, loop, length) -> u64`.
  - `Shared` telemetry: `position: AtomicU64`, `playing: AtomicBool`, `underruns: AtomicU64`,
    `xruns: AtomicU64`, `dsp_load_bits: AtomicU32`.
  - `LiveCore::new(core: RealtimeCore, messages: MessageConsumer, shared: Arc<Shared>, length: u64, fade_frames: u32)`,
    `process(&mut self, out: &mut [f32], frames: usize)` (any `frames`, chunked internally),
    `Message::{Play, Pause, Seek(u64), SetLoop(Option<(u64, u64)>)}`.

- [x] **Step 1: Test helpers and the failing tests**

Append to `src/testing.rs`:

```rust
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
        Ok(Box::new(SlowReader { inner: self.inner.open(key)?, delay: self.delay }))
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
```

`src/transport.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advance_wraps_exactly_at_the_loop_end() {
        let region = Some((1_000, 3_000));
        assert_eq!(advance(2_998, 5, region, 10_000), 1_003);
        assert_eq!(advance(1_000, 2_000, region, 10_000), 1_000);
        assert_eq!(advance(1_000, 4_500, region, 10_000), 1_500);
    }

    #[test]
    fn advance_ignores_a_loop_that_is_already_behind() {
        assert_eq!(advance(5_000, 100, Some((1_000, 3_000)), 10_000), 5_100);
    }

    #[test]
    fn advance_stops_at_the_end_without_a_loop() {
        assert_eq!(advance(9_990, 100, None, 10_000), 10_000);
        assert_eq!(advance(10_000, 100, None, 10_000), 10_000);
    }
}
```

`src/live.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;
    use infamous_domain::Channels;

    /// A live core over memory sources; blocks are 256 frames.
    struct Rig {
        core: LiveCore,
        messages: MessageProducer,
        shared: Arc<Shared>,
        _prefetcher: Prefetcher,
    }

    fn rig(stems: Vec<(&str, Channels, Vec<f32>)>, configure: impl FnOnce(&mut infamous_domain::GraphSpec)) -> Rig {
        rig_with(stems, configure, None, 16_384)
    }

    fn rig_with(
        stems: Vec<(&str, Channels, Vec<f32>)>,
        configure: impl FnOnce(&mut infamous_domain::GraphSpec),
        delay: Option<Duration>,
        ring_frames: usize,
    ) -> Rig {
        let mut specs = Vec::new();
        for (i, (key, channels, data)) in stems.iter().enumerate() {
            specs.push(stem(i as u32 + 1, key, *channels, (data.len() / channels.count()) as u64));
        }
        let mut spec = graph(specs);
        configure(&mut spec);
        let memory = opener(stems);
        let opener: Arc<dyn SourceOpener> = match delay {
            Some(delay) => Arc::new(SlowOpener { inner: memory, delay }),
            None => Arc::new(memory),
        };
        let prefetcher = Prefetcher::new(2);
        let registry = EffectRegistry::with_builtin();
        let ctx = CompileContext { registry: &registry, max_block: 512, ramp_frames: 240 };
        let voices = build_voices(&spec, &ctx, &mut |s| {
            let reader = opener.open(&s.source).map_err(|e| crate::CompileError::Source { stem: s.id, message: e.0 })?;
            Ok(Box::new(open_stream(&prefetcher, reader, ring_frames)))
        })
        .unwrap();
        let master = build_master(&spec, &ctx, true).unwrap();
        let core = RealtimeCore::new(voices, master, 512);
        let (producer, consumer) = message_ring(64);
        let shared = Arc::new(Shared::default());
        let length = spec.length().0;
        let core = LiveCore::new(core, consumer, Arc::clone(&shared), length, 240);
        Rig { core, messages: producer, shared, _prefetcher: prefetcher }
    }

    impl Rig {
        fn send(&mut self, m: Message) {
            assert!(self.messages.push(m).is_ok());
        }

        /// Renders `blocks` blocks of 256 frames and returns the interleaved output.
        fn run(&mut self, blocks: usize) -> Vec<f32> {
            let mut all = Vec::new();
            let mut out = vec![0.0_f32; 512];
            for _ in 0..blocks {
                self.core.process(&mut out, 256);
                all.extend_from_slice(&out);
            }
            all
        }

        fn left(out: &[f32]) -> Vec<f32> {
            out.iter().step_by(2).copied().collect()
        }
    }

    fn quiet_ramp(frames: usize) -> Vec<f32> {
        // Values below the limiter ceiling so the safety limiter stays out of the way.
        ramp_signal(frames).into_iter().map(|v| v * 0.5).collect()
    }

    #[test]
    fn playing_reproduces_the_source_after_the_latency() {
        let src = quiet_ramp(300_000);
        let mut r = rig(vec![("a", Channels::Mono, src)], |_| {});
        r.send(Message::Play);
        // Wait for the streams to fill and the fade-in to finish.
        let out = {
            let mut collected = Vec::new();
            assert!(wait_until(|| {
                collected = r.run(40);
                Rig::left(&collected).iter().any(|v| *v != 0.0)
            }));
            let mut more = r.run(40);
            collected.append(&mut more);
            collected
        };
        let left = Rig::left(&out);
        // After the 5 ms fade-in, consecutive samples are consecutive source frames.
        let tail = &left[left.len() - 2_000..];
        for pair in tail.windows(2) {
            assert!((pair[1] - pair[0] - 0.5e-6).abs() < 1e-8, "{} -> {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn seek_lands_on_the_requested_frame() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(300_000))], |_| {});
        r.send(Message::Seek(50_000));
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(20);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        let more = r.run(20);
        let left = Rig::left(&more);
        // Sample-exact: the frame heard 1 000 frames before the transport position is that
        // position minus 1 000 minus the safety limiter's latency (1 ms look-ahead + true-peak).
        let position = r.shared.position.load(Ordering::Relaxed);
        let latency = 48 + infamous_dsp::TRUE_PEAK_LATENCY as u64 - 1;
        let frame = (left[left.len() - 1_000] / 0.5e-6).round() as u64;
        assert!(position > 50_000, "position {position}");
        assert_eq!(frame, position - 1_000 - latency, "played frame {frame}, position {position}");
    }

    #[test]
    fn the_loop_wraps_without_a_gap() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(10_000))], |_| {});
        r.send(Message::SetLoop(Some((1_000, 3_000))));
        r.send(Message::Seek(1_000));
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(30);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        let out = r.run(80);
        let left = Rig::left(&out);
        let mut wraps = 0;
        for pair in left[500..].windows(2) {
            let step = pair[1] - pair[0];
            if (step - 0.5e-6).abs() < 1e-8 {
                continue;
            }
            // The only other allowed step is the jump from frame 2999 back to 1000.
            assert!((pair[0] - 2_999.0 * 0.5e-6).abs() < 1e-7, "unexpected jump {} -> {}", pair[0], pair[1]);
            assert!((pair[1] - 1_000.0 * 0.5e-6).abs() < 1e-7, "unexpected jump {} -> {}", pair[0], pair[1]);
            wraps += 1;
        }
        assert!(wraps >= 3, "wraps {wraps}");
    }

    #[test]
    fn seek_beyond_the_end_clamps_and_stops() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(10_000))], |_| {});
        r.send(Message::Play);
        r.run(10);
        r.send(Message::Seek(1_000_000));
        // The stream must acknowledge the restart (a reader thread) before the transport stops.
        assert!(wait_until(|| {
            r.run(1);
            !r.shared.playing.load(Ordering::Relaxed)
        }));
        let out = r.run(60);
        assert_eq!(r.shared.position.load(Ordering::Relaxed), 10_000);
        assert!(!r.shared.playing.load(Ordering::Relaxed));
        assert!(Rig::left(&out)[out.len() / 2 - 512..].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn short_stem_plays_silence_after_its_end() {
        let mut r = rig(
            vec![("s", Channels::Mono, vec![0.2; 1_000]), ("l", Channels::Mono, vec![0.1; 20_000])],
            |_| {},
        );
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(10);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        let more = Rig::left(&r.run(30));
        // Once the short stem has ended only the long one (0.1) remains.
        let tail = &more[more.len() - 512..];
        assert!(tail.iter().all(|v| (*v - 0.1).abs() < 1e-6), "{:?}", &tail[..4]);
    }

    #[test]
    fn pausing_stops_consuming_and_resuming_continues_in_place() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(300_000))], |_| {});
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(10);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        r.run(20);
        r.send(Message::Pause);
        r.run(10); // fade-out
        let paused_at = r.shared.position.load(Ordering::Relaxed);
        let silent = r.run(10);
        assert!(silent.iter().all(|v| *v == 0.0));
        assert_eq!(r.shared.position.load(Ordering::Relaxed), paused_at);
        r.send(Message::Play);
        let resumed = Rig::left(&r.run(30));
        let tail = &resumed[resumed.len() - 256..];
        let frame = (tail[0] / 0.5e-6).round() as u64;
        assert!(frame >= paused_at, "resumed at {frame}, paused at {paused_at}");
    }

    #[test]
    fn a_slow_source_is_counted_as_underruns_and_playback_continues() {
        let mut r = rig_with(
            vec![("a", Channels::Mono, quiet_ramp(200_000))],
            |_| {},
            Some(Duration::from_millis(20)),
            1_024,
        );
        r.send(Message::Play);
        let out = {
            let mut all = Vec::new();
            for _ in 0..80 {
                all.extend(r.run(1));
                std::thread::sleep(Duration::from_millis(3));
            }
            all
        };
        assert!(out.iter().all(|v| v.is_finite()));
        assert!(r.shared.underruns.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn live_processing_never_allocates() {
        use assert_no_alloc::assert_no_alloc;
        let mut r = rig(vec![("a", Channels::Stereo, vec![0.1; 40_000])], |_| {});
        r.send(Message::Play);
        let mut out = vec![0.0_f32; 512];
        assert!(wait_until(|| {
            r.core.process(&mut out, 256);
            out.iter().any(|v| *v != 0.0)
        }));
        r.send(Message::Seek(2_000));
        assert_no_alloc(|| {
            for _ in 0..30 {
                r.core.process(&mut out, 256);
            }
        });
    }
}
```

(The test binary's single global allocator is declared in `src/testing.rs` since Task 7.)

- [x] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile (`LiveCore`, `Prefetcher`, … not found).

- [x] **Step 3: Implement**

`src/lib.rs`: add `mod live; mod prefetch; mod ring; mod transport;`.
Root `Cargo.toml` needs no change.

`src/ring.rs` (all `rtrb` calls live here):

```rust
//! Lock-free single-producer single-consumer queues (thin wrappers around `rtrb`).

use rtrb::{Consumer, Producer, RingBuffer};

/// Producing side of a sample ring.
pub(crate) type FrameProducer = Producer<f32>;
/// Consuming side of a sample ring.
pub(crate) type FrameConsumer = Consumer<f32>;

/// A ring of `capacity` samples.
pub(crate) fn frame_ring(capacity: usize) -> (FrameProducer, FrameConsumer) {
    RingBuffer::new(capacity)
}

/// A queue of `capacity` messages.
pub(crate) fn queue<T>(capacity: usize) -> (Producer<T>, Consumer<T>) {
    RingBuffer::new(capacity)
}

/// Copies `n` readable samples into `out` and consumes them; returns how many were copied.
pub(crate) fn read_into(consumer: &mut FrameConsumer, out: &mut [f32]) -> usize {
    let n = out.len().min(consumer.slots());
    if n == 0 {
        return 0;
    }
    match consumer.read_chunk(n) {
        Ok(chunk) => {
            let (first, second) = chunk.as_slices();
            out[..first.len()].copy_from_slice(first);
            out[first.len()..first.len() + second.len()].copy_from_slice(second);
            chunk.commit_all();
            n
        }
        Err(_) => 0,
    }
}

/// Discards up to `n` readable samples; returns how many were discarded.
pub(crate) fn discard(consumer: &mut FrameConsumer, n: usize) -> usize {
    let n = n.min(consumer.slots());
    if n == 0 {
        return 0;
    }
    match consumer.read_chunk(n) {
        Ok(chunk) => {
            chunk.commit_all();
            n
        }
        Err(_) => 0,
    }
}
```

`src/prefetch.rs`:

```rust
//! Worker threads that keep one ring buffer per stem filled, and the consumer side of a stream.
//!
//! Seeking works with a generation counter: the consumer asks the reader to restart and then
//! discards exactly the samples that were pushed before the reader acknowledged the restart
//! (`boundary - popped`), so no stale audio can leak into the new position.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use infamous_application::SourceReader;
use infamous_units::FrameCount;
use rtrb::{Consumer, Producer};

use crate::input::{StemInput, run_length, wrap};
use crate::ring::{FrameConsumer, FrameProducer, discard, frame_ring, queue, read_into};

const READ_CHUNK_FRAMES: usize = 4_096;
const COMMAND_QUEUE: usize = 8;

enum ReaderCommand {
    Restart { generation: u32, start: u64, loop_region: Option<(u64, u64)> },
}

#[derive(Default)]
struct StreamShared {
    ack_generation: AtomicU32,
    boundary: AtomicU64,
    end_generation: AtomicU32,
    closed: AtomicBool,
}

struct ReaderJob {
    reader: Box<dyn SourceReader>,
    producer: FrameProducer,
    commands: Consumer<ReaderCommand>,
    shared: Arc<StreamShared>,
    channels: usize,
    position: u64,
    loop_region: Option<(u64, u64)>,
    generation: u32,
    pushed_total: u64,
    scratch: Vec<f32>,
    at_end: bool,
}

impl ReaderJob {
    fn handle_commands(&mut self) {
        while let Ok(command) = self.commands.pop() {
            let ReaderCommand::Restart { generation, start, loop_region } = command;
            self.position = start;
            self.loop_region = loop_region.filter(|(_, end)| start < *end);
            self.generation = generation;
            self.at_end = false;
            self.shared.boundary.store(self.pushed_total, Ordering::Release);
            self.shared.ack_generation.store(generation, Ordering::Release);
        }
    }

    /// Fills the ring as far as possible; returns whether anything was pushed.
    fn service(&mut self) -> bool {
        self.handle_commands();
        if self.at_end {
            return false;
        }
        let ch = self.channels;
        let want = (self.producer.slots() / ch).min(READ_CHUNK_FRAMES);
        if want == 0 {
            return false;
        }
        self.scratch.resize(want * ch, 0.0);
        let mut frames = 0;
        while frames < want {
            let limit = run_length(self.position, self.loop_region, want - frames);
            let slice = &mut self.scratch[frames * ch..(frames + limit) * ch];
            let read = self.reader.read(FrameCount(self.position), slice).unwrap_or(0);
            frames += read;
            self.position += read as u64;
            if read < limit {
                self.at_end = true;
                self.shared.end_generation.store(self.generation, Ordering::Release);
                break;
            }
            self.position = wrap(self.position, self.loop_region);
        }
        for sample in &self.scratch[..frames * ch] {
            if self.producer.push(*sample).is_err() {
                break;
            }
        }
        self.pushed_total += (frames * ch) as u64;
        frames > 0
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type JobList = Arc<Mutex<Vec<ReaderJob>>>;

/// A small pool of reader threads.
pub(crate) struct Prefetcher {
    workers: Vec<JobList>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Prefetcher {
    pub fn new(thread_count: usize) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let mut workers = Vec::new();
        let mut threads = Vec::new();
        for _ in 0..thread_count.max(1) {
            let jobs: JobList = Arc::default();
            let (list, flag) = (Arc::clone(&jobs), Arc::clone(&stop));
            threads.push(std::thread::spawn(move || worker(&list, &flag)));
            workers.push(jobs);
        }
        Self { workers, stop, threads }
    }

    fn add(&self, job: ReaderJob) {
        if let Some(least) = self.workers.iter().min_by_key(|w| locked(w).len()) {
            locked(least).push(job);
        }
    }
}

fn worker(jobs: &JobList, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        let mut did_work = false;
        {
            let mut list = locked(jobs);
            list.retain(|job| !job.shared.closed.load(Ordering::Relaxed));
            for job in list.iter_mut() {
                did_work |= job.service();
            }
        }
        if !did_work {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Prefetcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
    }
}

/// The consumer side of one stem's ring; implements [`StemInput`].
pub(crate) struct StreamInput {
    consumer: FrameConsumer,
    commands: Producer<ReaderCommand>,
    shared: Arc<StreamShared>,
    channels: usize,
    generation: u32,
    popped_total: u64,
    syncing: bool,
    unsent: Option<ReaderCommand>,
    skip_debt: u64,
    capacity_samples: usize,
}

/// Creates a stream over `reader`, positioned at frame 0, with a ring of `ring_frames`.
pub(crate) fn open_stream(prefetcher: &Prefetcher, reader: Box<dyn SourceReader>, ring_frames: usize) -> StreamInput {
    let channels = reader.info().channels.count();
    let capacity_samples = ring_frames.max(READ_CHUNK_FRAMES / 4) * channels;
    let (producer, consumer) = frame_ring(capacity_samples);
    let (command_producer, command_consumer) = queue::<ReaderCommand>(COMMAND_QUEUE);
    let shared = Arc::new(StreamShared::default());
    prefetcher.add(ReaderJob {
        reader,
        producer,
        commands: command_consumer,
        shared: Arc::clone(&shared),
        channels,
        position: 0,
        loop_region: None,
        generation: 0,
        pushed_total: 0,
        scratch: Vec::new(),
        at_end: false,
    });
    let mut stream = StreamInput {
        consumer,
        commands: command_producer,
        shared,
        channels,
        generation: 0,
        popped_total: 0,
        syncing: false,
        unsent: None,
        skip_debt: 0,
        capacity_samples,
    };
    stream.restart(0, None);
    stream
}

impl Drop for StreamInput {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
    }
}

impl StreamInput {
    fn flush_command(&mut self) {
        if let Some(command) = self.unsent.take()
            && let Err(rtrb::PushError::Full(command)) = self.commands.push(command)
        {
            self.unsent = Some(command);
        }
    }

    /// Completes a pending restart once the reader acknowledged it; true when streaming.
    fn sync(&mut self) -> bool {
        self.flush_command();
        if !self.syncing {
            return true;
        }
        if self.unsent.is_some() || self.shared.ack_generation.load(Ordering::Acquire) != self.generation {
            return false;
        }
        let boundary = self.shared.boundary.load(Ordering::Acquire);
        let stale = boundary.saturating_sub(self.popped_total) as usize;
        let dropped = discard(&mut self.consumer, stale);
        self.popped_total += dropped as u64;
        self.syncing = false;
        true
    }
}

impl StemInput for StreamInput {
    fn channels(&self) -> usize {
        self.channels
    }

    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        if !self.sync() {
            // Pulled while the restart is pending (a stem added during playback): the transport
            // moves on, so these frames are skipped once the stream delivers, keeping it aligned.
            self.skip_debt += (frames * self.channels) as u64;
            return 0;
        }
        if self.skip_debt > 0 {
            let dropped = discard(&mut self.consumer, self.skip_debt as usize);
            self.popped_total += dropped as u64;
            self.skip_debt -= dropped as u64;
            if self.skip_debt > 0 {
                self.skip_debt += (frames * self.channels) as u64;
                return 0;
            }
        }
        let ch = self.channels;
        let take = (frames * ch).min(self.consumer.slots()) / ch * ch;
        let read = read_into(&mut self.consumer, &mut out[..take]);
        self.popped_total += read as u64;
        let delivered = read / ch;
        if delivered < frames {
            // Stay aligned in time: frames that arrive late are dropped when they show up.
            self.skip_debt += ((frames - delivered) * ch) as u64;
        }
        delivered
    }

    fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>) {
        self.generation = self.generation.wrapping_add(1);
        self.skip_debt = 0;
        self.syncing = true;
        self.unsent = Some(ReaderCommand::Restart { generation: self.generation, start, loop_region });
        self.flush_command();
    }

    fn ready(&mut self, min_frames: usize) -> bool {
        if !self.sync() {
            return false;
        }
        let needed = (min_frames * self.channels).min(self.capacity_samples / 2);
        self.consumer.slots() >= needed
            || self.shared.end_generation.load(Ordering::Acquire) == self.generation
    }
}
```

`src/transport.rs` (above its tests):

```rust
//! Transport state on the audio thread: position, loop, fades and phases.

use crate::input::wrap;

/// Position after playing `frames` frames from `position`.
pub(crate) fn advance(position: u64, frames: u64, loop_region: Option<(u64, u64)>, length: u64) -> u64 {
    let mut position = position;
    let mut remaining = frames;
    while remaining > 0 {
        match loop_region {
            Some((_, end)) if position < end => {
                let step = (end - position).min(remaining);
                position += step;
                remaining -= step;
                position = wrap(position, loop_region);
            }
            _ => {
                position = position.saturating_add(remaining);
                remaining = 0;
            }
        }
    }
    if loop_region.is_none() { position.min(length) } else { position }
}

/// What the transport will do once its fade-out has finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum After {
    /// Stop producing sound.
    Pause,
    /// Reposition, then keep playing once the streams are ready.
    Seek(u64),
    /// Reposition and stay paused (a pause arrived during the fade).
    SeekPaused(u64),
}

/// Phase of the transport state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Silent; streams keep their data.
    Paused,
    /// Producing sound.
    Running,
    /// Fading out before `After`.
    FadeOut(After),
    /// Playing was requested but streams are not ready yet; silent.
    Syncing,
}
```

`src/live.rs` (above its tests):

```rust
//! The live core: messages, transport and telemetry around the mixing core.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use infamous_application::SourceOpener;
use infamous_dsp::Ramp;
use rtrb::{Consumer, Producer};

use crate::compile::{CompileContext, build_master, build_voices};
use crate::core::RealtimeCore;
use crate::prefetch::{Prefetcher, open_stream};
use crate::registry::EffectRegistry;
use crate::ring::queue;
use crate::transport::{After, Phase, advance};

/// Frames a stream must have buffered before playback (re)starts.
const MIN_FILL_FRAMES: usize = 2_048;
/// Largest block the mixing core accepts.
const MAX_BLOCK: usize = 4_096;

/// Control messages from the main thread to the audio thread.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Message {
    Play,
    Pause,
    Seek(u64),
    SetLoop(Option<(u64, u64)>),
}

pub(crate) type MessageProducer = Producer<Message>;
pub(crate) type MessageConsumer = Consumer<Message>;

/// A queue for control messages.
pub(crate) fn message_ring(capacity: usize) -> (MessageProducer, MessageConsumer) {
    queue(capacity)
}

/// Values the audio thread publishes for the rest of the program.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    pub position: AtomicU64,
    pub playing: AtomicBool,
    pub underruns: AtomicU64,
    pub xruns: AtomicU64,
    pub dsp_load_bits: AtomicU32,
}

/// Mixing core plus transport; `process` is the device callback body.
pub(crate) struct LiveCore {
    core: RealtimeCore,
    messages: MessageConsumer,
    shared: Arc<Shared>,
    length: u64,
    position: u64,
    loop_region: Option<(u64, u64)>,
    phase: Phase,
    gain: Ramp,
    fade_frames: u32,
}

impl LiveCore {
    pub fn new(
        core: RealtimeCore,
        messages: MessageConsumer,
        shared: Arc<Shared>,
        length: u64,
        fade_frames: u32,
    ) -> Self {
        Self {
            core,
            messages,
            shared,
            length,
            position: 0,
            loop_region: None,
            phase: Phase::Paused,
            gain: Ramp::new(0.0),
            fade_frames,
        }
    }

    fn publish(&self) {
        self.shared.position.store(self.position, Ordering::Relaxed);
        self.shared.playing.store(self.phase != Phase::Paused, Ordering::Relaxed);
    }

    fn restart_voices(&mut self, start: u64) {
        let region = self.loop_region.filter(|(_, end)| start < *end);
        for voice in &mut self.core.voices {
            voice.restart(start, region);
        }
    }

    fn all_ready(&mut self) -> bool {
        self.core.voices.iter_mut().all(|v| v.ready(MIN_FILL_FRAMES))
    }

    fn begin_playing(&mut self) {
        if self.all_ready() {
            self.phase = Phase::Running;
            self.gain.set_target(1.0, self.fade_frames);
        } else {
            self.phase = Phase::Syncing;
        }
    }

    fn apply(&mut self, message: Message) {
        match message {
            Message::Play => {
                if self.phase == Phase::Paused {
                    self.begin_playing();
                }
            }
            Message::Pause => match self.phase {
                Phase::Running => {
                    self.phase = Phase::FadeOut(After::Pause);
                    self.gain.set_target(0.0, self.fade_frames);
                }
                Phase::FadeOut(After::Seek(target)) => {
                    self.phase = Phase::FadeOut(After::SeekPaused(target));
                }
                Phase::Syncing => self.phase = Phase::Paused,
                _ => {}
            },
            Message::Seek(target) => {
                let target = target.min(self.length);
                match self.phase {
                    Phase::Running | Phase::FadeOut(_) => {
                        let after = if matches!(self.phase, Phase::FadeOut(After::Pause | After::SeekPaused(_))) {
                            After::SeekPaused(target)
                        } else {
                            After::Seek(target)
                        };
                        self.phase = Phase::FadeOut(after);
                        self.gain.set_target(0.0, self.fade_frames);
                    }
                    Phase::Paused | Phase::Syncing => {
                        self.position = target;
                        self.restart_voices(target);
                    }
                }
            }
            Message::SetLoop(region) => {
                self.loop_region = region;
                // Streams must wrap in the right place: restart at the current position.
                self.apply(Message::Seek(self.position));
            }
        }
    }

    /// Fills `out` (interleaved stereo, at least `frames * 2` samples).
    pub fn process(&mut self, out: &mut [f32], frames: usize) {
        while let Ok(message) = self.messages.pop() {
            self.apply(message);
        }
        let mut done = 0;
        while done < frames {
            let chunk = (frames - done).min(MAX_BLOCK);
            self.process_chunk(&mut out[done * 2..(done + chunk) * 2], chunk);
            done += chunk;
        }
        self.publish();
    }

    fn process_chunk(&mut self, out: &mut [f32], frames: usize) {
        match self.phase {
            Phase::Paused => out[..frames * 2].fill(0.0),
            Phase::Syncing => {
                out[..frames * 2].fill(0.0);
                if self.all_ready() {
                    self.phase = Phase::Running;
                    self.gain.set_target(1.0, self.fade_frames);
                }
            }
            Phase::Running | Phase::FadeOut(_) => {
                self.core.process_block(out, frames);
                let mut underrun = false;
                for voice in &self.core.voices {
                    if voice.last_delivered < frames && self.position < voice.length {
                        underrun = true;
                    }
                }
                if underrun {
                    self.shared.underruns.fetch_add(1, Ordering::Relaxed);
                }
                for i in 0..frames {
                    let g = self.gain.next();
                    out[2 * i] *= g;
                    out[2 * i + 1] *= g;
                }
                self.position = advance(self.position, frames as u64, self.loop_region, self.length);
                if self.loop_region.is_none() && self.position >= self.length {
                    self.phase = Phase::Paused;
                    self.position = self.length;
                    return;
                }
                if let Phase::FadeOut(after) = self.phase
                    && self.gain.is_idle()
                {
                    match after {
                        After::Pause => self.phase = Phase::Paused,
                        After::Seek(target) => {
                            self.position = target;
                            self.restart_voices(target);
                            self.begin_playing();
                        }
                        After::SeekPaused(target) => {
                            self.position = target;
                            self.restart_voices(target);
                            self.phase = Phase::Paused;
                        }
                    }
                }
            }
        }
    }
}

/// Everything the live tests need to build a core from a graph and an opener.
pub(crate) fn build_live(
    spec: &infamous_domain::GraphSpec,
    registry: &EffectRegistry,
    opener: &Arc<dyn SourceOpener>,
    prefetcher: &Prefetcher,
    ring_frames: usize,
    messages: MessageConsumer,
    shared: Arc<Shared>,
) -> Result<LiveCore, crate::CompileError> {
    let ctx = CompileContext { registry, max_block: MAX_BLOCK, ramp_frames: 240 };
    let voices = build_voices(spec, &ctx, &mut |stem| {
        let reader = opener
            .open(&stem.source)
            .map_err(|e| crate::CompileError::Source { stem: stem.id, message: e.0 })?;
        if reader.info().channels != stem.channels {
            return Err(crate::CompileError::Source {
                stem: stem.id,
                message: "the source does not have the stem's channel layout".to_owned(),
            });
        }
        Ok(Box::new(open_stream(prefetcher, reader, ring_frames)))
    })?;
    let master = build_master(spec, &ctx, true)?;
    let core = RealtimeCore::new(voices, master, ctx.max_block);
    Ok(LiveCore::new(core, messages, shared, spec.length().0, 240))
}

/// Telemetry snapshot of the DSP load for a measured callback.
pub(crate) fn record_load(shared: &Shared, elapsed: Duration, budget: Duration) {
    let load = if budget.is_zero() { 0.0 } else { elapsed.as_secs_f32() / budget.as_secs_f32() };
    shared.dsp_load_bits.store(load.to_bits(), Ordering::Relaxed);
    if load > 1.0 {
        shared.xruns.fetch_add(1, Ordering::Relaxed);
    }
}
```

The `record_load` helper is wired by the device backend in Task 10.

- [x] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS. These tests use real threads and a two-second wait budget; on a heavily loaded
machine re-run once before investigating. A failure of `the_loop_wraps_without_a_gap` that shows
an unexpected jump means the reader and the transport disagree on the wrap position (check
`run_length`/`wrap` use in `ReaderJob::service`).

- [x] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/adapters/engine Cargo.lock
git commit -m "feat(engine): add stream prefetch and the live transport with gapless loop and seek"
```
