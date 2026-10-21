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
    Restart {
        generation: u32,
        start: u64,
        loop_region: Option<(u64, u64)>,
    },
}

#[derive(Default)]
struct StreamShared {
    ack_generation: AtomicU32,
    boundary: AtomicU64,
    end_generation: AtomicU32,
    read_errors: AtomicU64,
    /// A read failed and the reader is idle until the next restart.
    failed: AtomicBool,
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
            let ReaderCommand::Restart {
                generation,
                start,
                loop_region,
            } = command;
            self.position = start;
            self.loop_region = loop_region.filter(|(_, end)| start < *end);
            self.generation = generation;
            self.at_end = false;
            self.shared.failed.store(false, Ordering::Release);
            self.shared
                .boundary
                .store(self.pushed_total, Ordering::Release);
            self.shared
                .ack_generation
                .store(generation, Ordering::Release);
        }
    }

    /// A failed read: counts it and stops reading until the next restart, so the stem stays
    /// silent. The stream is settled by the caller, so that waiting for it to fill does not
    /// hang.
    fn fail(&mut self) {
        self.shared.read_errors.fetch_add(1, Ordering::Relaxed);
        self.at_end = true;
        self.shared.failed.store(true, Ordering::Release);
    }

    /// Publishes the end of the source to the consumer. It must be called once the frames
    /// of the source are in the ring: the consumer reads the publication as "the source is
    /// done, do not wait for a full ring", so publishing it earlier would let the consumer
    /// start playing an empty ring and count an underrun that never happened.
    fn publish_end(&self) {
        self.shared
            .end_generation
            .store(self.generation, Ordering::Release);
    }

    /// Fills the ring as far as possible; returns whether anything was pushed. With a loop
    /// that reaches past the source, the frames past the source end are pushed as silence.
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
        let mut ended = false;
        while frames < want {
            let limit = run_length(self.position, self.loop_region, want - frames);
            let slice = &mut self.scratch[frames * ch..(frames + limit) * ch];
            let Ok(read) = self.reader.read(FrameCount(self.position), slice) else {
                self.fail();
                ended = true;
                break;
            };
            if read < limit && self.loop_region.is_none() {
                // Without a loop a short read is the end of the stream.
                frames += read;
                self.position += read as u64;
                self.at_end = true;
                ended = true;
                break;
            }
            if read < limit {
                // The loop reaches past the source: [source end, loop end) plays as silence.
                self.scratch[(frames + read) * ch..(frames + limit) * ch].fill(0.0);
            }
            // The padded frames are pushed and counted like read frames: they occupy the
            // ring and the boundary accounting on restart must cover them too.
            frames += limit;
            self.position += limit as u64;
            self.position = wrap(self.position, self.loop_region);
        }
        for sample in &self.scratch[..frames * ch] {
            if self.producer.push(*sample).is_err() {
                break;
            }
        }
        self.pushed_total += (frames * ch) as u64;
        if ended {
            // The end of the source is published only now, after its frames are in the ring.
            self.publish_end();
        }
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
        Self {
            workers,
            stop,
            threads,
        }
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
pub(crate) fn open_stream(
    prefetcher: &Prefetcher,
    reader: Box<dyn SourceReader>,
    ring_frames: usize,
) -> StreamInput {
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
        if self.unsent.is_some()
            || self.shared.ack_generation.load(Ordering::Acquire) != self.generation
        {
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

    fn has_failed(&self) -> bool {
        self.shared.failed.load(Ordering::Acquire)
    }

    fn take_read_errors(&mut self) -> u64 {
        self.shared.read_errors.swap(0, Ordering::Relaxed)
    }

    fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>) {
        self.generation = self.generation.wrapping_add(1);
        self.skip_debt = 0;
        self.syncing = true;
        self.unsent = Some(ReaderCommand::Restart {
            generation: self.generation,
            start,
            loop_region,
        });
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
