//! The live core: messages, transport and telemetry around the mixing core.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use infamous_application::SourceOpener;
use infamous_domain::{MAX_STEMS, SlotId, StemId, StemMix};
use infamous_dsp::Ramp;
use rtrb::{Consumer, Producer};

use crate::chain::{ChainRuntime, Compensation};
use crate::compile::{CompileContext, build_master, build_voices};
use crate::core::RealtimeCore;
use crate::effect_control::{ControlSink, SlotControls};
use crate::input::StemInput;
use crate::meters::Meters;
use crate::prefetch::{Prefetcher, open_stream};
use crate::registry::EffectRegistry;
use crate::retire::{Retired, Retirer};
use crate::ring::queue;
use crate::transport::{After, Phase, advance};
use crate::voice::Voice;

/// Frames a stream must have buffered before playback (re)starts.
const MIN_FILL_FRAMES: usize = 2_048;
/// Largest block the mixing core accepts.
const MAX_BLOCK: usize = 4_096;
/// Frames between a source swap request and the crossfade (the new stream fills meanwhile).
const SWAP_HORIZON: u64 = 4_800;

/// Control messages from the main thread to the audio thread.
pub(crate) enum Message {
    Play,
    Pause,
    Seek(u64),
    SetLoop(Option<(u64, u64)>),
    SetMix {
        stem: StemId,
        mix: StemMix,
    },
    SetCompensation(bool),
    SetSafetyLimiter(bool),
    ReplaceChain {
        stem: StemId,
        chain: Box<ChainRuntime>,
    },
    SetPdc {
        stem: StemId,
        compensation: Compensation,
    },
    ReplaceMaster(Box<ChainRuntime>),
    ReplaceSource {
        stem: StemId,
        input: Box<dyn StemInput>,
        length: u64,
    },
    AddStem {
        voice: Box<Voice>,
        mix: StemMix,
    },
    RemoveStem(StemId),
}

pub(crate) type MessageProducer = Producer<Message>;
pub(crate) type MessageConsumer = Consumer<Message>;

/// A queue for control messages.
pub(crate) fn message_ring(capacity: usize) -> (MessageProducer, MessageConsumer) {
    queue(capacity)
}

/// Values the audio thread publishes for the rest of the program.
#[derive(Debug)]
pub(crate) struct Shared {
    pub position: AtomicU64,
    pub playing: AtomicBool,
    pub underruns: AtomicU64,
    /// Source reads that failed (the stem is silent from then on).
    pub read_errors: AtomicU64,
    pub xruns: AtomicU64,
    pub dsp_load_bits: AtomicU32,
    pub leaked: AtomicU64,
    pub latency: AtomicU64,
    /// Failed plugin `process` calls; the engine's own count is mirrored here, so a
    /// telemetry handle reports the same number as `NativeEngine::health`.
    pub plugin_failures: AtomicU64,
    /// The rate of the running project, in frames per second.
    pub sample_rate: AtomicU32,
    /// The device buffer size in frames.
    pub buffer_frames: AtomicU32,
    /// Whether the output resampler is in use.
    pub resampling: AtomicBool,
    /// The peak levels of the stems and of the master.
    pub meters: Meters,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            position: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            underruns: AtomicU64::new(0),
            read_errors: AtomicU64::new(0),
            xruns: AtomicU64::new(0),
            dsp_load_bits: AtomicU32::new(0),
            leaked: AtomicU64::new(0),
            latency: AtomicU64::new(0),
            plugin_failures: AtomicU64::new(0),
            sample_rate: AtomicU32::new(0),
            buffer_frames: AtomicU32::new(0),
            resampling: AtomicBool::new(false),
            // The meters are preallocated here, on the main thread: the audio thread only
            // writes into them.
            meters: Meters::new(),
        }
    }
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
    mixes: Vec<(StemId, StemMix)>,
    retirer: Retirer,
}

impl LiveCore {
    /// The effect latency of every stem, without latency compensation.
    pub fn effect_latencies(&self) -> HashMap<StemId, u32> {
        self.core.effect_latencies().collect()
    }

    pub fn new(
        mut core: RealtimeCore,
        messages: MessageConsumer,
        shared: Arc<Shared>,
        fade_frames: u32,
    ) -> Self {
        core.voices.reserve(MAX_STEMS);
        let mut live = Self {
            core,
            messages,
            shared,
            length: 0,
            position: 0,
            loop_region: None,
            phase: Phase::Paused,
            gain: Ramp::new(0.0),
            fade_frames,
            mixes: Vec::with_capacity(MAX_STEMS),
            retirer: Retirer::none(),
        };
        live.sync_length();
        live
    }

    /// Initial mixer state of every stem (needed to resolve solo/mute for all stems).
    #[must_use]
    pub fn with_mixes(mut self, mixes: Vec<(StemId, StemMix)>) -> Self {
        self.mixes.extend(mixes);
        self
    }

    /// Hands replaced objects to the main thread through `retirer` (default: dropped in place).
    #[must_use]
    pub fn with_retirer(mut self, retirer: Retirer) -> Self {
        self.retirer = retirer;
        self
    }

    fn publish(&self) {
        self.shared.position.store(self.position, Ordering::Relaxed);
        self.shared
            .playing
            .store(self.phase != Phase::Paused, Ordering::Relaxed);
        self.shared
            .leaked
            .store(self.retirer.leaked, Ordering::Relaxed);
        // Live chain swaps can change the core's latency; publish it every block so the
        // heard position stays honest (spec §5, review decision 2). Arithmetic only.
        self.shared
            .latency
            .store(u64::from(self.core.latency()), Ordering::Relaxed);
    }

    /// Re-derives the project length from the stems, so it cannot drift from them; a stem
    /// that is being removed no longer counts.
    fn sync_length(&mut self) {
        self.length = self
            .core
            .voices
            .iter()
            .filter(|v| !v.is_removing())
            .map(|v| v.length)
            .max()
            .unwrap_or(0);
        if self.loop_region.is_none() {
            self.position = self.position.min(self.length);
        }
    }

    fn restart_voices(&mut self, start: u64) {
        self.aim_voices(start, Voice::restart);
    }

    /// Re-points every voice at the current position for a changed loop region. Unlike a
    /// seek it leaves the transport, the fades and the effect state alone (E13).
    fn reaim_voices(&mut self) {
        self.aim_voices(self.position, Voice::reaim);
    }

    fn aim_voices(&mut self, start: u64, aim: fn(&mut Voice, u64, Option<(u64, u64)>)) {
        let region = self.loop_region.filter(|(_, end)| start < *end);
        let switch_pos = advance(start, SWAP_HORIZON, self.loop_region, self.length);
        for voice in &mut self.core.voices {
            voice.rebase_pending_swap(start, switch_pos, SWAP_HORIZON, region);
            aim(voice, start, region);
        }
    }

    fn all_ready(&mut self) -> bool {
        self.core
            .voices
            .iter_mut()
            .all(|v| v.ready(MIN_FILL_FRAMES))
    }

    fn can_play_from(&self, position: u64) -> bool {
        self.loop_region.is_some() || position < self.length
    }

    fn begin_playing(&mut self) {
        if self.all_ready() {
            self.phase = Phase::Running;
            self.gain.set_target(1.0, self.fade_frames);
        } else {
            self.phase = Phase::Syncing;
        }
    }

    fn apply_mixes(&mut self) {
        let any_solo = self.mixes.iter().any(|(_, m)| m.solo);
        for voice in &mut self.core.voices {
            if voice.is_removing() {
                continue;
            }
            if let Some((_, mix)) = self.mixes.iter().find(|(id, _)| *id == voice.id) {
                voice.set_mix(mix, mix.audible(any_solo));
            }
        }
    }

    fn set_stem_mix(&mut self, stem: StemId, mix: StemMix) {
        match self.mixes.iter_mut().find(|(id, _)| *id == stem) {
            Some(entry) => entry.1 = mix,
            None => {
                if self.mixes.len() < self.mixes.capacity() {
                    self.mixes.push((stem, mix));
                }
            }
        }
        self.apply_mixes();
    }

    /// Frames until the nearest pending source swap becomes due (at least 1).
    fn next_swap_distance(&self) -> usize {
        self.core
            .voices
            .iter()
            .filter_map(|v| v.swap_countdown())
            .min()
            .map_or(usize::MAX, |d| d.max(1) as usize)
    }

    fn apply(&mut self, message: Message) {
        self.apply_message(message);
        self.sync_length();
    }

    fn apply_message(&mut self, message: Message) {
        match message {
            Message::Play => match self.phase {
                // At (or past) the project end without a loop there is nothing to play:
                // `advance` would stop again on the very next block.
                Phase::Paused if self.can_play_from(self.position) => self.begin_playing(),
                Phase::FadeOut(After::Pause) => {
                    // Still audible: fade back in from where the fade-out got to.
                    self.phase = Phase::Running;
                    self.gain.set_target(1.0, self.fade_frames);
                }
                Phase::FadeOut(After::SeekPaused(target)) if self.can_play_from(target) => {
                    self.phase = Phase::FadeOut(After::Seek(target));
                }
                _ => {}
            },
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
                        // A pause that is already pending stays pending.
                        let after = if matches!(
                            self.phase,
                            Phase::FadeOut(After::Pause | After::SeekPaused(_))
                        ) {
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
                if region != self.loop_region {
                    self.loop_region = region;
                    // Streams must wrap in the right place. A pending seek keeps its target:
                    // it re-aims the voices itself with the new region when its fade ends.
                    self.reaim_voices();
                }
            }
            Message::SetMix { stem, mix } => self.set_stem_mix(stem, mix),
            Message::SetCompensation(on) => {
                for voice in &mut self.core.voices {
                    voice.set_compensation(on);
                }
            }
            Message::SetSafetyLimiter(enabled) => self.core.master.set_safety_limiter(enabled),
            Message::ReplaceChain { stem, chain } => {
                match self.core.voices.iter_mut().find(|v| v.id == stem) {
                    Some(voice) => voice.replace_chain(chain, self.fade_frames, &mut self.retirer),
                    None => self.retirer.retire(Retired::Chain(chain)),
                }
            }
            Message::SetPdc { stem, compensation } => {
                match self.core.voices.iter_mut().find(|v| v.id == stem) {
                    Some(voice) => voice.set_pdc(compensation, &mut self.retirer),
                    None => self.retirer.retire(Retired::Compensation(compensation)),
                }
            }
            Message::ReplaceMaster(chain) => {
                self.core
                    .master
                    .replace_chain(chain, self.fade_frames, &mut self.retirer);
            }
            Message::ReplaceSource {
                stem,
                input,
                length,
            } => {
                let playing = matches!(self.phase, Phase::Running | Phase::FadeOut(_));
                let position = self.position;
                let region = self.loop_region;
                let switch_pos = advance(position, SWAP_HORIZON, region, self.length);
                match self.core.voices.iter_mut().find(|v| v.id == stem) {
                    Some(voice) => {
                        // The voice retires a mismatching input and keeps its source.
                        let swapped = if playing {
                            voice.begin_source_swap(
                                input,
                                length,
                                switch_pos,
                                region,
                                SWAP_HORIZON,
                                &mut self.retirer,
                            )
                        } else {
                            voice.replace_source_now(
                                input,
                                length,
                                position,
                                region,
                                &mut self.retirer,
                            )
                        };
                        // `NativeEngine` replaces the whole stem when the layout changes, so a
                        // mismatch here is a bug in the caller; the audio thread cannot report it.
                        // The assertion compares the values, and its message is built only in the
                        // failing branch: the audio thread must not allocate, not even in a debug
                        // build (B7). The mismatch it names is two numbers, so naming it does not
                        // allocate either.
                        debug_assert!(swapped.is_ok(), "source replaced: {swapped:?}");
                    }
                    None => self.retirer.retire(Retired::Input(input)),
                }
            }
            Message::AddStem { mut voice, mix } => {
                if self.core.voices.len() < self.core.voices.capacity() {
                    let region = self.loop_region.filter(|(_, e)| self.position < *e);
                    voice.restart(self.position, region);
                    let id = voice.id;
                    self.core.voices.push(voice);
                    self.set_stem_mix(id, mix);
                } else {
                    self.retirer.retire(Retired::Voice(voice));
                }
            }
            Message::RemoveStem(stem) => {
                if let Some(i) = self
                    .core
                    .voices
                    .iter()
                    .position(|v| v.id == stem && !v.is_removing())
                {
                    // The stem stops counting for solo/mute at once, even while it fades out.
                    self.mixes.retain(|(id, _)| *id != stem);
                    self.core.voices[i].mark_removed();
                    if matches!(self.phase, Phase::Paused | Phase::Syncing) {
                        // Nothing is audible, so there is no fade-out to wait for.
                        self.drop_removing_voices();
                    }
                    self.apply_mixes();
                }
            }
        }
    }

    /// Retires every voice for which `doomed` holds.
    fn drop_voices_where(&mut self, doomed: fn(&Voice) -> bool) {
        let mut i = 0;
        while i < self.core.voices.len() {
            if doomed(&self.core.voices[i]) {
                let voice = self.core.voices.swap_remove(i);
                self.retirer.retire(Retired::Voice(voice));
            } else {
                i += 1;
            }
        }
    }

    /// Retires the voices that are being removed, without waiting for their fade-out.
    fn drop_removing_voices(&mut self) {
        self.drop_voices_where(Voice::is_removing);
    }

    /// Frames a stem of `length` should supply in a block of `frames` starting at the current
    /// position: inside a loop its stream always delivers (silence past the source end),
    /// otherwise the stem simply ends.
    fn frames_due(&self, length: u64, frames: usize) -> usize {
        let looping = self.loop_region.is_some_and(|(_, end)| self.position < end);
        if looping {
            frames
        } else {
            length.saturating_sub(self.position).min(frames as u64) as usize
        }
    }

    /// Fills `out` (interleaved stereo, at least `frames * 2` samples).
    pub fn process(&mut self, out: &mut [f32], frames: usize) {
        while let Ok(message) = self.messages.pop() {
            self.apply(message);
        }
        let mut done = 0;
        while done < frames {
            let chunk = (frames - done)
                .min(MAX_BLOCK)
                .min(self.next_swap_distance());
            self.process_chunk(&mut out[done * 2..(done + chunk) * 2], chunk);
            done += chunk;
        }
        self.publish();
    }

    fn process_chunk(&mut self, out: &mut [f32], frames: usize) {
        // The paused and syncing arms below produce silence without ever calling
        // `core.process_block`, so the effects' `process` never drains their parameter
        // queues. The parameter flush is the audio-thread call that delivers changes to an
        // active plugin outside `process`: without it a change made while stopped would be
        // reported as current, silently never arrive, and be lost by the next
        // `state.save` (review finding H-1).
        if matches!(self.phase, Phase::Paused | Phase::Syncing) {
            self.core.flush_params();
        }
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
                for voice in &mut self.core.voices {
                    if voice.swap_due() {
                        if voice.swap_ready(MIN_FILL_FRAMES) {
                            voice.start_swap_fade(self.fade_frames);
                        } else {
                            let again =
                                advance(self.position, SWAP_HORIZON, self.loop_region, self.length);
                            voice.postpone_swap(again, SWAP_HORIZON);
                        }
                    }
                    // A stem added while playing starts its level ramp on the first block
                    // its stream can actually deliver, so it never enters at full level.
                    voice.begin_fade_in_when_ready(MIN_FILL_FRAMES);
                }
                self.core.process_block(out, frames, &mut self.retirer);
                // The peaks are published into preallocated cells: relaxed atomic maxima, no
                // allocation and no lock on the audio thread.
                for (slot, voice) in self.core.voices.iter_mut().enumerate() {
                    self.shared
                        .meters
                        .publish_stem(slot, voice.id, voice.take_block_peak());
                }
                let read_errors = self.core.take_read_errors();
                if read_errors > 0 {
                    self.shared
                        .read_errors
                        .fetch_add(read_errors, Ordering::Relaxed);
                }
                for voice in &mut self.core.voices {
                    voice.consume_swap_time(frames as u64);
                }
                // A source swap that just finished may have changed a stem's length.
                self.sync_length();
                self.drop_voices_where(Voice::is_removed);
                let underrun = self.core.voices.iter().any(|voice| {
                    !voice.has_failed()
                        && voice.last_delivered < self.frames_due(voice.length, frames)
                });
                if underrun {
                    self.shared.underruns.fetch_add(1, Ordering::Relaxed);
                }
                for i in 0..frames {
                    let g = self.gain.next();
                    out[2 * i] *= g;
                    out[2 * i + 1] *= g;
                }
                // The master peak is the level that leaves the device, after the limiter and
                // the fade.
                let (mut l, mut r) = (0.0_f32, 0.0_f32);
                for i in 0..frames {
                    l = l.max(out[2 * i].abs());
                    r = r.max(out[2 * i + 1].abs());
                }
                self.shared.meters.publish_master((l, r));
                self.position =
                    advance(self.position, frames as u64, self.loop_region, self.length);
                // The pending `After` action runs before the end-of-project check so a seek
                // (or pause) whose fade-out completes at the very end still executes instead
                // of being dropped by the stop. Every variant is safe with the check after it:
                // falling off the end and a completed pause both land in `Paused`, and a seek
                // repositions first (so the check sees the clamped target, not the old spot).
                if let Phase::FadeOut(after) = self.phase
                    && self.gain.is_idle()
                {
                    match after {
                        After::Pause => self.phase = Phase::Paused,
                        After::Seek(target) => {
                            // The project may have shrunk since the seek was requested.
                            let target = target.min(self.length);
                            self.position = target;
                            self.restart_voices(target);
                            self.begin_playing();
                        }
                        After::SeekPaused(target) => {
                            let target = target.min(self.length);
                            self.position = target;
                            self.restart_voices(target);
                            self.phase = Phase::Paused;
                        }
                    }
                }
                if self.loop_region.is_none() && self.position >= self.length {
                    self.position = self.length;
                    // A removal that is still fading out finishes first (no click).
                    if !self.core.voices.iter().any(|v| v.is_removing()) {
                        self.phase = Phase::Paused;
                    }
                }
                if matches!(self.phase, Phase::Paused | Phase::Syncing) {
                    // Nothing is audible, so a pending removal has no fade-out left to wait for.
                    self.drop_removing_voices();
                }
            }
        }
    }
}

/// Builds a core from a graph and an opener; the controls of plugin effects are dropped.
#[cfg(test)]
pub(crate) fn build_live(
    spec: &infamous_domain::GraphSpec,
    registry: &EffectRegistry,
    opener: &Arc<dyn SourceOpener>,
    prefetcher: &Prefetcher,
    ring_frames: usize,
    messages: MessageConsumer,
    shared: Arc<Shared>,
) -> Result<LiveCore, crate::CompileError> {
    build_live_with_controls(
        spec,
        registry,
        opener,
        prefetcher,
        ring_frames,
        messages,
        shared,
    )
    .map(|(core, _controls)| core)
}

/// Like `build_live`, and also returns the main-thread controls of the plugin effects.
pub(crate) fn build_live_with_controls(
    spec: &infamous_domain::GraphSpec,
    registry: &EffectRegistry,
    opener: &Arc<dyn SourceOpener>,
    prefetcher: &Prefetcher,
    ring_frames: usize,
    messages: MessageConsumer,
    shared: Arc<Shared>,
) -> Result<(LiveCore, HashMap<SlotId, SlotControls>), crate::CompileError> {
    let ctx = CompileContext {
        registry,
        max_block: MAX_BLOCK,
        ramp_frames: 240,
        controls: ControlSink::default(),
    };
    let voices = build_voices(spec, &ctx, &mut |stem| {
        let reader = opener
            .open(&stem.source)
            .map_err(|e| crate::CompileError::Source {
                stem: stem.id,
                message: e.0,
            })?;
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
    shared
        .latency
        .store(u64::from(core.latency()), Ordering::Relaxed);
    let live = LiveCore::new(core, messages, shared, 240)
        .with_mixes(spec.stems.iter().map(|s| (s.id, s.mix)).collect());
    Ok((live, ctx.controls.take()))
}

/// Telemetry snapshot of the DSP load for a measured callback.
pub(crate) fn record_load(shared: &Shared, elapsed: Duration, budget: Duration) {
    let load = if budget.is_zero() {
        0.0
    } else {
        elapsed.as_secs_f32() / budget.as_secs_f32()
    };
    shared
        .dsp_load_bits
        .store(load.to_bits(), Ordering::Relaxed);
    if load > 1.0 {
        shared.xruns.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemorySourceOpener;
    use crate::testing::*;
    use infamous_domain::Channels;

    /// A live core over memory sources; blocks are 256 frames.
    struct Rig {
        core: LiveCore,
        messages: MessageProducer,
        shared: Arc<Shared>,
        _prefetcher: Prefetcher,
    }

    fn rig(
        stems: Vec<(&str, Channels, Vec<f32>)>,
        configure: impl FnOnce(&mut infamous_domain::GraphSpec),
    ) -> Rig {
        rig_with(stems, configure, |memory| Arc::new(memory), 16_384)
    }

    fn rig_with(
        stems: Vec<(&str, Channels, Vec<f32>)>,
        configure: impl FnOnce(&mut infamous_domain::GraphSpec),
        wrap: impl FnOnce(MemorySourceOpener) -> Arc<dyn SourceOpener>,
        ring_frames: usize,
    ) -> Rig {
        let mut specs = Vec::new();
        for (i, (key, channels, data)) in stems.iter().enumerate() {
            specs.push(stem(
                i as u32 + 1,
                key,
                *channels,
                (data.len() / channels.count()) as u64,
            ));
        }
        let mut spec = graph(specs);
        configure(&mut spec);
        let memory = opener(stems);
        let opener = wrap(memory);
        let prefetcher = Prefetcher::new(2);
        let registry = EffectRegistry::with_builtin();
        let ctx = CompileContext {
            registry: &registry,
            max_block: 512,
            ramp_frames: 240,
            controls: ControlSink::default(),
        };
        let voices = build_voices(&spec, &ctx, &mut |s| {
            let reader = opener
                .open(&s.source)
                .map_err(|e| crate::CompileError::Source {
                    stem: s.id,
                    message: e.0,
                })?;
            Ok(Box::new(open_stream(&prefetcher, reader, ring_frames)))
        })
        .unwrap();
        let master = build_master(&spec, &ctx, true).unwrap();
        let core = RealtimeCore::new(voices, master, 512);
        let (producer, consumer) = message_ring(64);
        let shared = Arc::new(Shared::default());
        let core = LiveCore::new(core, consumer, Arc::clone(&shared), 240);
        Rig {
            core,
            messages: producer,
            shared,
            _prefetcher: prefetcher,
        }
    }

    impl Rig {
        fn send(&mut self, m: Message) {
            assert!(self.messages.push(m).is_ok());
        }

        /// Renders `blocks` blocks of 256 frames and returns the interleaved output.
        fn run(&mut self, blocks: usize) -> Vec<f32> {
            self.run_blocks(blocks, 256)
        }

        /// Renders `blocks` blocks of `frames` frames and returns the interleaved output.
        fn run_blocks(&mut self, blocks: usize, frames: usize) -> Vec<f32> {
            let mut all = Vec::new();
            let mut out = vec![0.0_f32; frames * 2];
            for _ in 0..blocks {
                self.core.process(&mut out, frames);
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
            assert!(
                (pair[1] - pair[0] - 0.5e-6).abs() < 1e-8,
                "{} -> {}",
                pair[0],
                pair[1]
            );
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
        assert_eq!(
            frame,
            position - 1_000 - latency,
            "played frame {frame}, position {position}"
        );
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
            assert!(
                (pair[0] - 2_999.0 * 0.5e-6).abs() < 1e-7,
                "unexpected jump {} -> {}",
                pair[0],
                pair[1]
            );
            assert!(
                (pair[1] - 1_000.0 * 0.5e-6).abs() < 1e-7,
                "unexpected jump {} -> {}",
                pair[0],
                pair[1]
            );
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
        assert!(
            Rig::left(&out)[out.len() / 2 - 512..]
                .iter()
                .all(|v| *v == 0.0)
        );
    }

    #[test]
    fn short_stem_plays_silence_after_its_end() {
        let mut r = rig(
            vec![
                ("s", Channels::Mono, vec![0.2; 1_000]),
                ("l", Channels::Mono, vec![0.1; 20_000]),
            ],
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
        assert!(
            tail.iter().all(|v| (*v - 0.1).abs() < 1e-6),
            "{:?}",
            &tail[..4]
        );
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
        assert!(
            frame >= paused_at,
            "resumed at {frame}, paused at {paused_at}"
        );
    }

    #[test]
    fn a_slow_source_is_counted_as_underruns_and_playback_continues() {
        let mut r = rig_with(
            vec![("a", Channels::Mono, quiet_ramp(200_000))],
            |_| {},
            |inner| {
                Arc::new(SlowOpener {
                    inner,
                    delay: Duration::from_millis(20),
                })
            },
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

    #[test]
    fn loop_past_the_source_plays_silence_then_resumes() {
        // The loop end reaches past the source: [10_000, 15_000) has no frames, so it must
        // play as silence — and only for the missing frames: after the wrap at 15_000 the
        // stem must be audible again.
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(10_000))], |_| {});
        r.send(Message::SetLoop(Some((1_000, 15_000))));
        r.send(Message::Seek(1_000));
        r.send(Message::Play);
        // Source frame to output frame delay of the safety limiter (1 ms look-ahead + the
        // true-peak stage), the same value the seek test asserts against.
        let latency = 48 + infamous_dsp::TRUE_PEAK_LATENCY as u64;
        let mut played = false;
        let mut silent_gap = false;
        let mut resumed = false;
        let observed = wait_until(|| {
            for _ in 0..40 {
                let out = r.run(1);
                let position = r.shared.position.load(Ordering::Relaxed);
                let non_zero = Rig::left(&out).iter().any(|v| *v != 0.0);
                if non_zero && !played && position > 1_000 && position < 10_000 {
                    played = true;
                }
                if position >= 10_256 + latency && position < 15_000 {
                    // This block maps entirely (with the limiter's latency) into the gap:
                    // all of the missing frames must be silence, and no more than those.
                    assert!(
                        !non_zero,
                        "sound inside the loop gap at position {position}"
                    );
                    silent_gap = true;
                }
                if silent_gap && non_zero && position > 1_000 && position < 10_000 {
                    resumed = true;
                }
            }
            played && silent_gap && resumed
        });
        assert!(
            observed,
            "played {played}, silent_gap {silent_gap}, resumed {resumed}"
        );
    }

    #[test]
    fn a_seek_near_the_project_end_still_repositions() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(10_000))], |_| {});
        r.send(Message::Play);
        // Run to the last block below the project end — the next block would advance the
        // position to `length`.
        let reached = wait_until(|| {
            r.run(1);
            let position = r.shared.position.load(Ordering::Relaxed);
            r.shared.playing.load(Ordering::Relaxed) && (9_900..10_000).contains(&position)
        });
        assert!(reached, "never reached the end of the project");
        r.send(Message::Seek(500));
        // The seek must reposition the transport instead of leaving it stopped at the end.
        let moved = wait_until(|| {
            r.run(1);
            r.shared.position.load(Ordering::Relaxed) < 5_000
        });
        assert!(
            moved,
            "position stuck at {}",
            r.shared.position.load(Ordering::Relaxed)
        );
        // …and playback resumes producing output.
        let audible = wait_until(|| Rig::left(&r.run(1)).iter().any(|v| *v != 0.0));
        assert!(audible, "no output after the seek");
    }

    /// A rig whose transport is forced into `phase` (the fade states with a fade in progress).
    fn rig_in(phase: Phase) -> Rig {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(300_000))], |_| {});
        r.core.phase = phase;
        if matches!(phase, Phase::Running | Phase::FadeOut(_)) {
            r.core.gain = Ramp::new(1.0);
        }
        if matches!(phase, Phase::FadeOut(_)) {
            r.core.gain.set_target(0.0, 240);
        }
        r
    }

    fn after_message(phase: Phase, message: Message) -> Phase {
        let mut r = rig_in(phase);
        r.core.apply(message);
        r.core.phase
    }

    #[test]
    fn every_transport_state_and_message_combine_correctly() {
        use After::{Pause as P, Seek as S, SeekPaused as SP};
        use Phase::{FadeOut, Paused, Running, Syncing};
        let fade = FadeOut;
        // (state, Play, Pause, Seek(500))
        let table = [
            (Syncing, Syncing, Paused, Syncing),
            (Running, Running, fade(P), fade(S(500))),
            (fade(P), Running, fade(P), fade(SP(500))),
            (fade(S(9)), fade(S(9)), fade(SP(9)), fade(S(500))),
            (fade(SP(9)), fade(S(9)), fade(SP(9)), fade(SP(500))),
        ];
        for (state, play, pause, seek) in table {
            assert_eq!(
                after_message(state, Message::Play),
                play,
                "{state:?} + Play"
            );
            assert_eq!(
                after_message(state, Message::Pause),
                pause,
                "{state:?} + Pause"
            );
            assert_eq!(
                after_message(state, Message::Seek(500)),
                seek,
                "{state:?} + Seek"
            );
        }
        // From `Paused`, Play starts (or waits for the streams) and the others stay paused.
        assert!(matches!(
            after_message(Paused, Message::Play),
            Running | Syncing
        ));
        assert_eq!(after_message(Paused, Message::Pause), Paused);
        assert_eq!(after_message(Paused, Message::Seek(500)), Paused);
    }

    #[test]
    fn play_during_a_pause_fade_resumes() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(300_000))], |_| {});
        r.send(Message::Play);
        assert!(wait_until(|| {
            Rig::left(&r.run(4)).iter().any(|v| *v != 0.0)
        }));
        r.run(10);
        r.send(Message::Pause);
        r.send(Message::Play);
        r.run(10);
        assert!(r.shared.playing.load(Ordering::Relaxed));
        let tail = Rig::left(&r.run(2));
        assert!(tail.iter().any(|v| *v != 0.0), "playback did not resume");
    }

    #[test]
    fn pause_seek_play_in_one_batch_ends_playing_at_the_seek_target() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(300_000))], |_| {});
        r.send(Message::Play);
        assert!(wait_until(|| {
            Rig::left(&r.run(4)).iter().any(|v| *v != 0.0)
        }));
        r.run(10);
        r.send(Message::Pause);
        r.send(Message::Seek(100_000));
        r.send(Message::Play);
        let reached = wait_until(|| {
            r.run(1);
            r.shared.position.load(Ordering::Relaxed) > 100_000
        });
        assert!(reached, "never resumed at the seek target");
        assert!(r.shared.playing.load(Ordering::Relaxed));
    }

    #[test]
    fn removing_a_soloed_stem_while_paused_unmutes_the_rest() {
        let mut r = rig(
            vec![
                ("a", Channels::Mono, vec![0.1; 20_000]),
                ("b", Channels::Mono, vec![0.2; 20_000]),
            ],
            |_| {},
        );
        let solo = StemMix {
            solo: true,
            ..StemMix::default()
        };
        r.send(Message::SetMix {
            stem: StemId(2),
            mix: solo,
        });
        r.send(Message::RemoveStem(StemId(2)));
        r.run(1);
        // The removed stem's solo must not outlive the removal (nothing is playing to finish it).
        assert!(r.core.mixes.iter().all(|(id, _)| *id != StemId(2)));
        r.send(Message::Play);
        assert!(wait_until(|| {
            Rig::left(&r.run(4)).iter().any(|v| *v != 0.0)
        }));
        let tail = Rig::left(&r.run(20));
        assert!((tail[tail.len() - 1] - 0.1).abs() < 1e-4);
    }

    #[test]
    fn removed_stems_release_voice_capacity_while_paused() {
        let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 20_000])], |_| {});
        r.send(Message::RemoveStem(StemId(1)));
        r.run(1);
        assert!(r.core.core.voices.is_empty());
    }

    #[test]
    fn re_adding_a_removed_id_replaces_the_old_voice() {
        for start_playing in [false, true] {
            let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000])], |_| {});
            if start_playing {
                r.send(Message::Play);
                assert!(wait_until(|| {
                    Rig::left(&r.run(4)).iter().any(|v| *v != 0.0)
                }));
            }
            let registry = EffectRegistry::with_builtin();
            r.send(Message::RemoveStem(StemId(1)));
            r.send(added_stem(&registry, 1, "b", vec![0.3; 200_000]));
            if !start_playing {
                // Nothing is audible, so the old voice must be gone at once, not coexist.
                r.run(1);
                assert_eq!(r.core.core.voices.len(), 1);
            }
            r.send(Message::Play);
            assert!(wait_until(|| {
                r.run(4);
                r.core.core.voices.len() == 1
            }));
            let tail = Rig::left(&r.run(30));
            assert!(
                (tail[tail.len() - 1] - 0.3).abs() < 1e-4,
                "{}",
                tail[tail.len() - 1]
            );
        }
    }

    fn playing_rig(frames: usize) -> Rig {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(frames))], |_| {});
        r.send(Message::Play);
        assert!(wait_until(|| {
            Rig::left(&r.run(4)).iter().any(|v| *v != 0.0)
        }));
        r
    }

    #[test]
    fn set_loop_does_not_discard_a_pending_seek() {
        let mut r = playing_rig(300_000);
        r.send(Message::Seek(100_000));
        r.send(Message::SetLoop(Some((1_000, 3_000))));
        let reached = wait_until(|| {
            r.run(1);
            r.shared.position.load(Ordering::Relaxed) >= 100_000
        });
        assert!(reached, "the seek target was lost");
    }

    #[test]
    fn set_loop_while_playing_keeps_position_continuous() {
        let mut r = playing_rig(300_000);
        r.run(4);
        let before = r.shared.position.load(Ordering::Relaxed);
        r.send(Message::SetLoop(Some((250_000, 260_000))));
        r.run(1);
        assert_eq!(r.shared.position.load(Ordering::Relaxed), before + 256);
        r.run(1);
        assert_eq!(r.shared.position.load(Ordering::Relaxed), before + 512);
        assert!(r.shared.playing.load(Ordering::Relaxed));
    }

    #[test]
    fn set_loop_keeps_effect_tails() {
        let mut r = rig(vec![("a", Channels::Mono, vec![0.4; 300_000])], |spec| {
            spec.stems[0]
                .insert_slots
                .push(infamous_domain::EffectSlot {
                    id: infamous_domain::SlotId(1),
                    kind: infamous_domain::EffectKind("lowpass".into()),
                    bypassed: false,
                    state: None,
                    params: std::collections::BTreeMap::from([("hz".to_owned(), 5.0)]),
                });
        });
        r.send(Message::Play);
        assert!(wait_until(|| {
            Rig::left(&r.run(4)).iter().any(|v| *v != 0.0)
        }));
        let settled = Rig::left(&r.run(20));
        let before = settled[settled.len() - 1];
        assert!(before > 0.05, "filter never charged: {before}");
        r.send(Message::SetLoop(Some((250_000, 260_000))));
        let after = Rig::left(&r.run(4));
        let last = after[after.len() - 1];
        assert!(last > before * 0.9, "tail reset: {before} -> {last}");
    }

    #[test]
    fn a_stem_ending_mid_block_is_not_an_underrun() {
        let mut r = rig(
            vec![
                ("a", Channels::Mono, quiet_ramp(1_000)),
                ("b", Channels::Mono, quiet_ramp(20_000)),
            ],
            |_| {},
        );
        r.send(Message::Play);
        assert!(wait_until(|| {
            Rig::left(&r.run(1)).iter().any(|v| *v != 0.0)
        }));
        r.run(10);
        assert!(r.shared.position.load(Ordering::Relaxed) > 2_000);
        assert_eq!(r.shared.underruns.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_failing_source_read_is_counted_and_the_stem_stays_silent() {
        let mut r = rig_with(
            vec![("a", Channels::Mono, quiet_ramp(20_000))],
            |_| {},
            |inner| {
                Arc::new(FailingOpener {
                    inner,
                    fail_from: 2_000,
                })
            },
            16_384,
        );
        r.send(Message::Play);
        assert!(wait_until(|| {
            r.run(1);
            r.shared.read_errors.load(Ordering::Relaxed) > 0
        }));
        r.run(40); // the frames read before the failure drain out
        let out = r.run(10);
        assert!(out.iter().all(|v| v.is_finite()));
        assert!(Rig::left(&out).iter().all(|v| *v == 0.0));
    }

    #[test]
    fn removing_the_longest_stem_fades_out_without_a_click_and_leaves_no_voice() {
        let mut r = rig(
            vec![
                ("short", Channels::Mono, vec![0.2; 3_000]),
                ("long", Channels::Mono, vec![0.1; 200_000]),
            ],
            |_| {},
        );
        r.send(Message::Play);
        assert!(wait_until(|| {
            Rig::left(&r.run_blocks(4, 64)).iter().any(|v| *v != 0.0)
        }));
        // Only the long stem is left sounding; removing it shortens the project below the
        // position, which ends the transport while the removal fade is still running.
        r.run(20);
        r.send(Message::RemoveStem(StemId(2)));
        let left = Rig::left(&r.run_blocks(20, 64));
        // The fade slopes by 4e-4 per frame. Only the master chain's look-ahead tail (a few
        // hundredths) is cut when the transport stops, as at any end of the project; cutting
        // the fade itself short would jump by the stem's whole level (0.1).
        for pair in left.windows(2) {
            assert!(
                (pair[1] - pair[0]).abs() < 0.03,
                "{} -> {}",
                pair[0],
                pair[1]
            );
        }
        assert!(
            r.core.core.voices.len() == 1,
            "a removed voice is left over"
        );
        assert!(r.core.core.voices.iter().all(|v| !v.is_removing()));
    }

    #[test]
    fn a_completed_pause_fade_does_not_leave_a_pending_removal_behind() {
        let mut r = rig(
            vec![
                ("a", Channels::Mono, vec![0.1; 200_000]),
                ("b", Channels::Mono, vec![0.1; 200_000]),
            ],
            |_| {},
        );
        r.send(Message::Play);
        assert!(wait_until(|| {
            Rig::left(&r.run_blocks(4, 64)).iter().any(|v| *v != 0.0)
        }));
        r.run(20);
        r.send(Message::Pause);
        r.run_blocks(1, 64);
        // The removal fade starts after the pause fade did, so the pause completes first.
        r.send(Message::RemoveStem(StemId(2)));
        r.run_blocks(10, 64);
        assert_eq!(r.core.phase, Phase::Paused);
        assert_eq!(r.core.core.voices.len(), 1, "the removed voice is a zombie");
    }

    #[test]
    fn a_failed_read_is_not_also_an_underrun_on_every_later_block() {
        let mut r = rig_with(
            vec![("a", Channels::Mono, quiet_ramp(20_000))],
            |_| {},
            |inner| {
                Arc::new(FailingOpener {
                    inner,
                    fail_from: 2_000,
                })
            },
            16_384,
        );
        r.send(Message::Play);
        assert!(wait_until(|| {
            r.run(1);
            r.shared.read_errors.load(Ordering::Relaxed) > 0
        }));
        r.run(60); // the buffered frames drain and the stem runs dry
        assert_eq!(r.shared.read_errors.load(Ordering::Relaxed), 1);
        assert_eq!(r.shared.underruns.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn frames_due_follows_the_stem_end_and_the_loop() {
        let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 20_000])], |_| {});
        let core = &mut r.core;
        core.position = 1_000;
        // No loop: the stem simply ends.
        assert_eq!(core.frames_due(5_000, 256), 256);
        assert_eq!(core.frames_due(1_100, 256), 100);
        assert_eq!(core.frames_due(900, 256), 0);
        // Inside a loop the stream always delivers, silence past the source end included.
        core.loop_region = Some((500, 2_000));
        assert_eq!(core.frames_due(1_100, 256), 256);
        assert_eq!(core.frames_due(0, 256), 256);
        // A loop that is already behind the position does not count.
        core.loop_region = Some((100, 800));
        assert_eq!(core.frames_due(1_100, 256), 100);
    }

    #[test]
    fn a_starved_reader_is_exactly_one_underrun() {
        let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 1_024])], |_| {});
        // The stem claims 76 frames more than its source delivers: the block after the
        // source's end is short exactly once, then the project ends.
        r.core.core.voices[0].length = 1_100;
        r.core.sync_length();
        r.send(Message::Play);
        assert!(wait_until(|| {
            r.run(1);
            r.shared.position.load(Ordering::Relaxed) > 0
                && !r.shared.playing.load(Ordering::Relaxed)
        }));
        assert_eq!(r.shared.underruns.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_pending_seek_is_clamped_to_the_project_length_when_it_runs() {
        let mut r = rig(
            vec![
                ("short", Channels::Mono, vec![0.2; 10_000]),
                ("long", Channels::Mono, vec![0.1; 300_000]),
            ],
            |_| {},
        );
        r.send(Message::Play);
        assert!(wait_until(|| {
            Rig::left(&r.run(4)).iter().any(|v| *v != 0.0)
        }));
        // A loop switches the end-of-project check off, so only the seek itself can clamp.
        r.send(Message::SetLoop(Some((1_000, 3_000))));
        r.send(Message::Pause);
        r.send(Message::Seek(250_000));
        // The project shrinks below the pending seek target before its fade ends.
        r.send(Message::RemoveStem(StemId(2)));
        assert!(wait_until(|| {
            r.run(1);
            r.core.phase == Phase::Paused
        }));
        assert_eq!(r.shared.position.load(Ordering::Relaxed), 10_000);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "source replaced")]
    fn replacing_a_source_with_another_layout_is_a_caller_bug() {
        let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 1_000])], |_| {});
        let stereo = opener(vec![("b", Channels::Stereo, vec![0.1; 2_000])])
            .open(&infamous_domain::CacheKey("b".into()))
            .unwrap();
        r.send(Message::ReplaceSource {
            stem: StemId(1),
            input: Box::new(crate::input::DirectInput::new(stereo)),
            length: 1_000,
        });
        r.run(1);
    }
}
