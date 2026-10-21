//! The audio-thread half of a hosted plugin.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use clack_extensions::params::PluginParams;
use clack_host::events::event_types::ParamValueEvent;
use clack_host::events::io::{OutputEventBuffer, TryPushError};
use clack_host::prelude::*;
use infamous_dsp::{AudioEffect, ChannelSupport};
use rtrb::Consumer;

use super::host::{Flags, Host};
use super::{EVENT_CAPACITY, MAX_CHANNELS, MAX_FRAMES, ParamChange};

/// What the host does with a plugin's output events: count them, never store them.
///
/// The host's only use of the output side is noticing that the plugin emitted *something*
/// during a block (`state_dirty`); the contents are never read. Storing them is what
/// allocates: clack's [`EventBuffer`] is `Vec`-backed, so a plugin emitting one event more
/// than the reserved [`EVENT_CAPACITY`] in one block — reachable with `MAX_FRAMES` samples,
/// and unbounded for a hostile plugin — grows it on the audio thread, as does a single
/// oversized event header. This counter cannot allocate no matter what a plugin sends: no
/// buffer, no growth. Events are accepted without being kept, which is exactly the
/// behaviour of the old buffer: it was cleared every block and its contents never read.
#[derive(Default)]
pub(super) struct OutputEventCounter {
    /// Output events received since the last [`Self::clear`], saturating at `u32::MAX`.
    count: u32,
}

impl OutputEventCounter {
    /// Forgets the events of the previous block.
    pub fn clear(&mut self) {
        self.count = 0;
    }

    /// True while no output event has arrived in this block.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

impl OutputEventBuffer for OutputEventCounter {
    fn try_push(&mut self, _event: &UnknownEvent) -> Result<(), TryPushError> {
        // No storage means no capacity to run out of: accept every event (as the old
        // Vec-backed buffer did), count it, and never touch the event's bytes — a hostile
        // plugin controls their size, and copying them is what would force a reallocation.
        self.count = self.count.saturating_add(1);
        Ok(())
    }
}

/// Runs a CLAP plugin as an [`AudioEffect`].
///
/// Everything `process` touches is allocated in [`ClapEffect::new`]: a copy of the input (CLAP
/// wants separate input and output buffers), the port descriptors and the event buffers. When
/// the plugin reports an error, the block passes through unchanged and the failure is counted
/// for the main thread to report.
pub(super) struct ClapEffect {
    processor: PluginAudioProcessor<Host>,
    /// The plugin's parameter extension; needed for the flush outside `process` (H-1).
    params: Option<PluginParams>,
    changes: Consumer<ParamChange>,
    flags: Arc<Flags>,
    support: ChannelSupport,
    channels: usize,
    latency: u32,
    input: Vec<Vec<f32>>,
    ports_in: AudioPorts,
    ports_out: AudioPorts,
    events_in: EventBuffer,
    events_out: OutputEventCounter,
    steady_time: u64,
    /// Dropped with the effect; the control watches it to know when it may go.
    _alive: Arc<()>,
}

impl ClapEffect {
    pub fn new(
        mut processor: StoppedPluginAudioProcessor<Host>,
        changes: Consumer<ParamChange>,
        flags: Arc<Flags>,
        support: ChannelSupport,
        channels: usize,
        latency: u32,
        alive: Arc<()>,
    ) -> Self {
        // `plugin_handle` exists on the stopped processor and derefs to the shared handle
        // that can look up extensions.
        let params = processor.plugin_handle().get_extension();
        Self {
            processor: processor.into(),
            params,
            changes,
            flags,
            support,
            channels,
            latency,
            input: vec![vec![0.0; MAX_FRAMES]; channels],
            ports_in: AudioPorts::with_capacity(MAX_CHANNELS, 1),
            ports_out: AudioPorts::with_capacity(MAX_CHANNELS, 1),
            events_in: EventBuffer::with_capacity(EVENT_CAPACITY),
            events_out: OutputEventCounter::default(),
            steady_time: 0,
            _alive: alive,
        }
    }

    /// Whether a flush has to run now: host changes are waiting, or the plugin asked for one.
    /// The request is consumed either way, so it is answered exactly once. Atomics only.
    fn flush_wanted(waiting: bool, flags: &Flags) -> bool {
        let asked = flags.flush.swap(false, Ordering::AcqRel);
        waiting || asked
    }

    /// Moves waiting parameter changes into the event buffer; `true` when there is at least
    /// one. Shared by `process` and [`ClapEffect::flush_params`]; `drain` keeps the capacity
    /// check before the pop (the M-1 race: a change may only leave the queue once the block
    /// that carries it is guaranteed to run) and counts changes whose id can never become an
    /// event. Takes the three fields like `drain`, because `run` holds a borrow of the
    /// processor while it is called.
    fn take_changes(
        changes: &mut Consumer<ParamChange>,
        events: &mut EventBuffer,
        flags: &Flags,
    ) -> bool {
        Self::drain(changes, events, flags);
        !events.is_empty()
    }

    /// Moves waiting parameter changes into the plugin's input buffer, in order.
    ///
    /// The capacity check comes before the pop: a change only leaves the queue once it
    /// is certain to be delivered in this block. What does not fit stays queued for the
    /// next block (D7: a full queue is an error to the caller, never a silent drop).
    /// A change whose id `ClapId::from_raw` rejects (`u32::MAX` = `CLAP_INVALID_ID`)
    /// can never become an event; it is counted so `poll` can report it instead of
    /// dropping it without a trace.
    fn drain(changes: &mut Consumer<ParamChange>, events: &mut EventBuffer, flags: &Flags) {
        while (events.len() as usize) < EVENT_CAPACITY {
            let Ok(change) = changes.pop() else {
                break;
            };
            match ClapId::from_raw(change.id) {
                Some(id) => events.push(&ParamValueEvent::new(
                    0,
                    id,
                    Pckn::match_all(),
                    change.value,
                )),
                None => {
                    flags.dropped_changes.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    /// Hands the block to the plugin; `false` when the plugin failed.
    fn run(&mut self, channels: &mut [&mut [f32]], frames: usize) -> bool {
        self.events_in.clear();
        self.events_out.clear();
        // Starting comes first: a change may only leave the queue once the block it is
        // delivered in is guaranteed to run, otherwise a failed start would discard it.
        let Ok(started) = self.processor.ensure_processing_started() else {
            return false;
        };
        Self::take_changes(&mut self.changes, &mut self.events_in, &self.flags);
        let input = self.ports_in.with_input_buffers([AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_input_only(
                self.input
                    .iter_mut()
                    .map(|c| InputChannel::variable(&mut c[..frames])),
            ),
        }]);
        let mut output = self.ports_out.with_output_buffers([AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_output_only(
                channels.iter_mut().map(|c| &mut c[..frames]),
            ),
        }]);
        let steady = Some(self.steady_time);
        self.steady_time += frames as u64;
        let ok = started
            .process(
                &input,
                &mut output,
                &InputEvents::from_buffer(&self.events_in),
                &mut OutputEvents::from_buffer(&mut self.events_out),
                steady,
                None,
            )
            .is_ok();
        if ok {
            self.flags.flush.store(false, Ordering::Relaxed);
        }
        ok
    }
}

/// How a block can break the contract between the engine and a hosted plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockViolation {
    /// More frames than the buffers prepared in [`ClapEffect::new`].
    TooManyFrames,
    /// A channel count the plugin instance was not built for.
    ChannelMismatch,
}

impl BlockViolation {
    /// The name of the violation.
    ///
    /// A static string: the assertion that names the violation sits on the audio
    /// thread, and the audio thread must not allocate — not even to report a bug
    /// it found (B7). The name is therefore built only in the failing branch, and
    /// building it costs nothing.
    fn message(self) -> &'static str {
        match self {
            Self::TooManyFrames => {
                "the engine must never hand a hosted plugin more frames than it prepared"
            }
            Self::ChannelMismatch => "a hosted plugin is built for a fixed channel layout",
        }
    }
}

/// What is wrong with a block of `frames` frames and `channels` channels for an instance built
/// for `expected` channels, if anything. An empty block is fine (the caller skips it).
fn block_violation(frames: usize, channels: usize, expected: usize) -> Option<BlockViolation> {
    if frames > MAX_FRAMES {
        Some(BlockViolation::TooManyFrames)
    } else if channels != expected {
        Some(BlockViolation::ChannelMismatch)
    } else {
        None
    }
}

impl AudioEffect for ClapEffect {
    fn channel_support(&self) -> ChannelSupport {
        self.support
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn reset(&mut self) {
        self.processor.reset();
    }

    fn process(&mut self, channels: &mut [&mut [f32]]) {
        let frames = channels.first().map_or(0, |c| c.len());
        if frames == 0 {
            return;
        }
        let violation = block_violation(frames, channels.len(), self.channels);
        // Debug builds stop where the bug can be seen. Release builds pass the block through
        // untouched (never a truncated block) and count the violation, so a splitting bug in the
        // engine is reported as a plugin failure instead of a plugin that quietly stopped (M2).
        // The message names the violation only in the failing branch, and it names it with a
        // static string: the audio thread must not allocate, not even in a debug build (B7).
        debug_assert!(
            violation.is_none(),
            "{}",
            violation.map_or("", BlockViolation::message)
        );
        if violation.is_some() {
            self.flags.failures.fetch_add(1, Ordering::Relaxed);
            return;
        }
        for (copy, channel) in self.input.iter_mut().zip(channels.iter()) {
            copy[..frames].copy_from_slice(&channel[..frames]);
        }
        if self.run(channels, frames) {
            if !self.events_out.is_empty() {
                self.flags.state_dirty.store(true, Ordering::Release);
            }
        } else {
            for (channel, copy) in channels.iter_mut().zip(&self.input) {
                channel[..frames].copy_from_slice(&copy[..frames]);
            }
            self.flags.failures.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Delivers queued parameter changes while the engine runs no audio through the plugin.
    ///
    /// This is CLAP's parameter flush on the audio thread, the documented way an active
    /// plugin that is not inside `process` receives changes; the main-thread flush is
    /// unreachable because the host keeps every plugin activated (see the task-19 note on
    /// the two halves of the extension).
    fn flush_params(&mut self) {
        // Checked before anything is popped: without the extension the changes could never
        // be delivered, and dropping them here would be the silent loss this path prevents.
        let Some(params) = self.params else {
            return;
        };
        self.events_in.clear();
        self.events_out.clear();
        let waiting = Self::take_changes(&mut self.changes, &mut self.events_in, &self.flags);
        if !Self::flush_wanted(waiting, &self.flags) {
            return;
        }
        let mut handle = self.processor.plugin_handle();
        params.flush_active(
            &mut handle,
            &InputEvents::from_buffer(&self.events_in),
            &mut OutputEvents::from_buffer(&mut self.events_out),
        );
        // A plugin may answer the flush with changes of its own, exactly as in `process`.
        if !self.events_out.is_empty() {
            self.flags.state_dirty.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::CHANGE_QUEUE;
    use super::*;

    /// The block contract as data: what the debug assertion rejects and what release counts.
    #[test]
    fn the_block_contract_names_both_violations() {
        assert_eq!(block_violation(128, 2, 2), None);
        assert_eq!(
            block_violation(MAX_FRAMES, 1, 1),
            None,
            "the limit itself is allowed"
        );
        assert_eq!(
            block_violation(MAX_FRAMES + 1, 2, 2),
            Some(BlockViolation::TooManyFrames)
        );
        assert_eq!(
            block_violation(128, 1, 2),
            Some(BlockViolation::ChannelMismatch)
        );
        assert!(
            BlockViolation::TooManyFrames
                .message()
                .contains("the engine must never hand a hosted plugin more")
        );
        assert!(
            BlockViolation::ChannelMismatch
                .message()
                .contains("a hosted plugin is built for a fixed channel layout")
        );
    }

    /// The debug assertion that guards the block contract sits on the audio thread, so
    /// naming the violation must not allocate: the name is a static string, and it is
    /// built only in the failing branch (B7).
    #[test]
    fn naming_the_violation_allocates_nothing() {
        use assert_no_alloc::assert_no_alloc;

        assert_no_alloc(|| {
            let too_many: &'static str = BlockViolation::TooManyFrames.message();
            let mismatch: &'static str = BlockViolation::ChannelMismatch.message();
            assert!(too_many.contains("more"));
            assert!(mismatch.contains("channel layout"));
        });
    }

    /// The flush decision: queued host changes flush as before; a plugin's own request flushes
    /// even with nothing queued, and is consumed so it flushes once.
    #[test]
    fn a_flush_runs_for_waiting_changes_or_for_the_plugins_own_request() {
        let flags = Flags::default();
        assert!(!ClapEffect::flush_wanted(false, &flags), "nothing to do");
        assert!(
            ClapEffect::flush_wanted(true, &flags),
            "queued host changes"
        );

        flags.flush.store(true, Ordering::Release);
        assert!(ClapEffect::flush_wanted(false, &flags), "the plugin asked");
        assert!(
            !ClapEffect::flush_wanted(false, &flags),
            "a request is answered once"
        );

        // A request is consumed even when host changes are waiting at the same time.
        flags.flush.store(true, Ordering::Release);
        assert!(ClapEffect::flush_wanted(true, &flags));
        assert!(!flags.flush.load(Ordering::Acquire));
    }

    /// The race of M-1 in unit form: the main thread pushed a change while the audio
    /// thread was draining, so the buffer is already full when the queue hands out the
    /// next change. The change must stay queued for the next block — popping it and
    /// breaking would discard something the caller was already told `Ok`.
    #[test]
    fn a_change_that_does_not_fit_is_left_in_the_queue() {
        let (mut producer, mut consumer) = rtrb::RingBuffer::new(CHANGE_QUEUE);
        let mut events = EventBuffer::with_capacity(EVENT_CAPACITY);
        let id = ClapId::from_raw(1).expect("1 is a valid CLAP id");
        for _ in 0..EVENT_CAPACITY {
            events.push(&ParamValueEvent::new(0, id, Pckn::match_all(), 0.0));
        }
        assert_eq!(events.len() as usize, EVENT_CAPACITY);
        producer
            .push(ParamChange { id: 1, value: 0.5 })
            .expect("the queue has room");

        ClapEffect::drain(&mut consumer, &mut events, &Flags::default());

        assert_eq!(
            consumer.slots(),
            1,
            "the change did not fit and must wait for the next block"
        );
        assert_eq!(events.len() as usize, EVENT_CAPACITY);
    }

    /// The normal path still delivers every waiting change, oldest first.
    #[test]
    fn drain_delivers_every_change_that_fits_in_order() {
        let (mut producer, mut consumer) = rtrb::RingBuffer::new(CHANGE_QUEUE);
        let mut events = EventBuffer::with_capacity(EVENT_CAPACITY);
        for n in 0..3 {
            producer
                .push(ParamChange {
                    id: 7,
                    value: f64::from(n),
                })
                .expect("the queue has room");
        }

        ClapEffect::drain(&mut consumer, &mut events, &Flags::default());

        assert!(consumer.is_empty());
        assert_eq!(events.len(), 3);
    }

    /// A change whose id clack's `ClapId::from_raw` rejects (`u32::MAX` =
    /// `CLAP_INVALID_ID`) can never become an event — but it must not vanish without a
    /// trace either: the drop is counted so `poll` can surface it (D7).
    #[test]
    fn a_change_with_an_invalid_clap_id_is_counted_not_silently_dropped() {
        let (mut producer, mut consumer) = rtrb::RingBuffer::new(CHANGE_QUEUE);
        let mut events = EventBuffer::with_capacity(EVENT_CAPACITY);
        let flags = Flags::default();
        producer
            .push(ParamChange {
                id: u32::MAX,
                value: 0.5,
            })
            .expect("the queue has room");

        ClapEffect::drain(&mut consumer, &mut events, &flags);

        assert!(
            events.is_empty(),
            "an invalid change must not reach the plugin"
        );
        assert!(consumer.is_empty(), "the change must leave the queue");
        assert_eq!(
            flags.dropped_changes.load(Ordering::Relaxed),
            1,
            "the dropped change must be counted for poll to report"
        );
    }

    /// The output side counts events instead of storing them, so even a hostile flood —
    /// far beyond `EVENT_CAPACITY` — cannot allocate on the audio thread.
    #[test]
    fn output_events_are_counted_not_stored_so_a_flood_never_allocates() {
        use assert_no_alloc::assert_no_alloc;

        let mut sink = OutputEventCounter::default();
        let id = ClapId::from_raw(1).expect("1 is a valid CLAP id");
        let event = ParamValueEvent::new(0, id, Pckn::match_all(), 0.5);
        assert!(sink.is_empty());

        assert_no_alloc(|| {
            for _ in 0..(EVENT_CAPACITY * 4) {
                sink.try_push(event.as_ref())
                    .expect("the host accepts events");
            }
        });

        assert_eq!(sink.count, (EVENT_CAPACITY * 4) as u32);
        assert!(!sink.is_empty());
        sink.clear();
        assert!(sink.is_empty());
        assert_eq!(sink.count, 0);
    }
}
