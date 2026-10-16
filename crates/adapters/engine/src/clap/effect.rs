//! The audio-thread half of a hosted plugin.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use clack_host::events::event_types::ParamValueEvent;
use clack_host::prelude::*;
use infamous_dsp::{AudioEffect, ChannelSupport};
use rtrb::Consumer;

use super::host::{Flags, Host};
use super::{EVENT_CAPACITY, MAX_CHANNELS, MAX_FRAMES, ParamChange};

/// Runs a CLAP plugin as an [`AudioEffect`].
///
/// Everything `process` touches is allocated in [`ClapEffect::new`]: a copy of the input (CLAP
/// wants separate input and output buffers), the port descriptors and the event buffers. When
/// the plugin reports an error, the block passes through unchanged and the failure is counted
/// for the main thread to report.
pub(super) struct ClapEffect {
    processor: PluginAudioProcessor<Host>,
    changes: Consumer<ParamChange>,
    flags: Arc<Flags>,
    support: ChannelSupport,
    channels: usize,
    latency: u32,
    input: Vec<Vec<f32>>,
    ports_in: AudioPorts,
    ports_out: AudioPorts,
    events_in: EventBuffer,
    events_out: EventBuffer,
    steady_time: u64,
    /// Dropped with the effect; the control watches it to know when it may go.
    _alive: Arc<()>,
}

impl ClapEffect {
    pub fn new(
        processor: StoppedPluginAudioProcessor<Host>,
        changes: Consumer<ParamChange>,
        flags: Arc<Flags>,
        support: ChannelSupport,
        channels: usize,
        latency: u32,
        alive: Arc<()>,
    ) -> Self {
        Self {
            processor: processor.into(),
            changes,
            flags,
            support,
            channels,
            latency,
            input: vec![vec![0.0; MAX_FRAMES]; channels],
            ports_in: AudioPorts::with_capacity(MAX_CHANNELS, 1),
            ports_out: AudioPorts::with_capacity(MAX_CHANNELS, 1),
            events_in: EventBuffer::with_capacity(EVENT_CAPACITY),
            events_out: EventBuffer::with_capacity(EVENT_CAPACITY),
            steady_time: 0,
            _alive: alive,
        }
    }

    /// Hands the block to the plugin; `false` when the plugin failed.
    fn run(&mut self, channels: &mut [&mut [f32]], frames: usize) -> bool {
        self.events_in.clear();
        self.events_out.clear();
        while let Ok(change) = self.changes.pop() {
            if self.events_in.len() as usize >= EVENT_CAPACITY {
                break;
            }
            if let Some(id) = ClapId::from_raw(change.id) {
                self.events_in.push(&ParamValueEvent::new(
                    0,
                    id,
                    Pckn::match_all(),
                    change.value,
                ));
            }
        }
        let Ok(started) = self.processor.ensure_processing_started() else {
            return false;
        };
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
        started
            .process(
                &input,
                &mut output,
                &InputEvents::from_buffer(&self.events_in),
                &mut OutputEvents::from_buffer(&mut self.events_out),
                steady,
                None,
            )
            .is_ok()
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
        let frames = channels.first().map_or(0, |c| c.len()).min(MAX_FRAMES);
        if frames == 0 || channels.len() != self.channels {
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
}
