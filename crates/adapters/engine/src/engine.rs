//! The engine facade: owns the device, the prefetcher and the running graph.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use infamous_application::{
    AudioEngine, EffectParam, EngineHealth, EngineNotice, LoadedEffect, PortError, SourceOpener,
};
use infamous_domain::{
    EffectSlot, EffectState, GraphSpec, LoopRegion, SlotId, StemId, StemMix, StemSpec,
};
use infamous_units::{FrameCount, SampleRate};
use rtrb::Consumer;

use crate::backend::{AudioBackend, AudioCallback, DeviceRequest, OpenedDevice, negotiate};
use crate::chain::{ChainRuntime, Compensation};
use crate::compile::{CompileContext, stem_chain};
use crate::effect_control::{ControlEvent, ControlSink, SlotControls};
use crate::input::StemInput;
use crate::live::{
    LiveCore, Message, MessageProducer, Shared, build_live_with_controls, message_ring, record_load,
};
use crate::output_resampler::OutputResampler;
use crate::prefetch::{Prefetcher, open_stream};
use crate::registry::EffectRegistry;
use crate::retire::{Retired, Retirer};
use crate::ring::queue;
use crate::telemetry::{EngineTelemetryHandle, SharedCell};
use crate::voice::Voice;

const MAX_BLOCK: usize = 4_096;
const RAMP_FRAMES: u32 = 240;
const MAX_DEVICE_BLOCK: usize = 8_192;

/// Restart rebuilds one slot may ask for within [`RESTART_WINDOW`].
///
/// A legitimate latency change re-announces once — the re-announcement from `activate` is
/// absorbed in `factory::start` — so a healthy plugin never needs more than one rebuild
/// per change. The bound exists for the broken or hostile one that announces a new
/// latency from `process` on *every* block: without it, every poll would re-instantiate
/// the whole chain, crossfade, churn the graveyard and re-activate the plugin on the main
/// thread, forever (review finding M3).
///
/// A request the budget refuses is **deferred, not dropped**: it stays
/// [`RestartBudget::pending`] and is retried as soon as the window allows, so a
/// legitimate fourth change in one window (a dragged stepped lookahead knob) is applied
/// late rather than never (Review Focus 5, final review Fix 1).
const MAX_RESTART_REBUILDS: u32 = 3;

/// How long a slot's restart-rebuild budget lasts; afterwards a rebuild is allowed again,
/// so a plugin that flaps slowly still gets its latency changes through.
const RESTART_WINDOW: Duration = Duration::from_secs(10);

/// How many restart rebuilds a slot used in the current [`RESTART_WINDOW`].
struct RestartBudget {
    /// Rebuilds allowed and used since the window opened. Only a rebuild that was actually
    /// *delivered* keeps its charge: a refusal never charges, and an attempt that bails on
    /// the message ring refunds itself.
    rebuilt: u32,
    /// When the current window opened.
    window: Instant,
    /// Whether the refusal has already been warned about in this window.
    warned: bool,
    /// A restart request that was refused (or whose rebuild could not be delivered) and
    /// must be retried instead of lost: the control already consumed the request, so this
    /// bit is the only place it still exists until a poll picks it up again.
    pending: bool,
}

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
        Self {
            buffer_frames: 256,
            ring_seconds: 2.0,
            reader_threads: 2,
            device: None,
        }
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
    /// Source reads that failed since the last poll; the affected stems are silent.
    SourceReadErrors(u64),
    /// Callbacks over budget since the last poll.
    XrunsIncreased(u64),
    /// A plugin changed its own state, for example from its own editor. The engine saves it.
    PluginStateChanged {
        /// The slot whose plugin changed.
        slot: SlotId,
    },
    /// A plugin asked to be restarted, for example because its latency changed. The engine has
    /// rebuilt the effect and carried its state over.
    PluginRestarted {
        /// The slot that was rebuilt.
        slot: SlotId,
    },
    /// A plugin asked to be restarted but the rebuilt effect chain could not be compiled. The
    /// running chain stays as it was (so its latency compensation may be stale) and the request
    /// is not retried. Also sent when the rebuild succeeded but the resolver substituted a
    /// pass-through placeholder for the plugin (it can no longer be started, for example
    /// because it was disabled meanwhile): the new chain is running, as a pass-through.
    PluginRestartFailed {
        /// The slot that asked to be restarted.
        slot: SlotId,
        /// Why the chain could not be built, or why the plugin is now a placeholder.
        reason: String,
    },
    /// `process` failed `count` more times for this slot since the last poll. Audio passes
    /// through unchanged while a plugin fails.
    PluginProcessFailures {
        /// The slot whose plugin failed.
        slot: SlotId,
        /// Failures since the last poll.
        count: u64,
    },
}

/// Transport state carried over when the output stream is rebuilt: position, playing, loop, in
/// frames of the project rate.
type Resume = (u64, bool, Option<(u64, u64)>);

/// Whether a leaked-object count needs logging: only when it differs from the last logged count.
fn should_log_leaked(leaked: u64, last_logged: u64) -> bool {
    leaked != last_logged
}

/// `resume` re-expressed in frames of rate `to`, keeping the same time positions.
fn rescale_resume(resume: Resume, from: SampleRate, to: SampleRate) -> Resume {
    let rescale = |frames: u64| to.frames_in(FrameCount(frames).to_seconds(from)).0;
    let (position, playing, region) = resume;
    (
        rescale(position),
        playing,
        region.map(|(start, end)| {
            // A loop that is only a few frames long must not collapse into an empty one.
            let start = rescale(start);
            (start, rescale(end).max(start + 1))
        }),
    )
}

struct Running {
    spec: GraphSpec,
    messages: MessageProducer,
    retired: Consumer<Retired>,
    shared: Arc<Shared>,
    device: OpenedDevice,
    resampling: bool,
    lost: Arc<AtomicBool>,
    /// Effect latency of each stem's chain, the basis of the latency compensation.
    latencies: HashMap<StemId, u32>,
    loop_region: Option<(u64, u64)>,
    seen_underruns: u64,
    seen_read_errors: u64,
    seen_xruns: u64,
    /// Failed plugin `process` calls since this stream started, summed over `poll`s.
    plugin_failures: u64,
    /// The leaked count last written to the log, so a steady count is logged once.
    logged_leaked: u64,
    last_warn: Instant,
    // The controls come last on purpose: a plugin instance is destroyed by whichever of its two
    // halves is dropped last, and that must be a control on the main thread, so the controls are
    // dropped after the retire queue (and, because the stream is closed first, after the audio
    // callback) have released their effects.
    /// Main-thread controls of the plugin effects, by slot.
    controls: HashMap<SlotId, SlotControls>,
    /// Replaced controls, kept until the audio-side effect they belong to has been dropped.
    graveyard: Vec<SlotControls>,
    /// Restart-rebuild budget per slot, so a flapping plugin cannot rebuild forever (M3).
    restart_budget: HashMap<SlotId, RestartBudget>,
}

/// The real-time engine behind the `AudioEngine` port.
pub struct NativeEngine<B: AudioBackend> {
    config: EngineConfig,
    registry: Arc<EffectRegistry>,
    opener: Arc<dyn SourceOpener>,
    backend: B,
    prefetcher: Prefetcher,
    running: Option<Running>,
    /// Where the running stream's shared values live; the telemetry handle reads them.
    telemetry: SharedCell,
    /// The recovery of a lost device, waiting to be carried out.
    ///
    /// The recovery opens the device and builds the plugin instances again, which takes
    /// as long as the device needs — and that is far too long for the heartbeat of the
    /// app. The poll only *arms* the recovery; it is carried out by
    /// [`NativeEngine::recover_device`], which the app calls at a lower rate.
    pending_recovery: Option<Recovery>,
}

/// What the recovery of a lost device needs to start the engine again.
struct Recovery {
    /// Where the transport was.
    position: u64,
    /// Whether the transport was playing.
    playing: bool,
    /// The loop region of the transport.
    region: Option<(u64, u64)>,
    /// The caller's spec: the graph the engine was asked to run.
    baseline: GraphSpec,
    /// The spec with the values the plugin instances held.
    snapshot: GraphSpec,
}

fn port(e: impl std::fmt::Display) -> PortError {
    PortError(e.to_string())
}

/// Writes the *current* state of every plugin slot in `slots` into `spec`.
///
/// A plugin that saves its state contributes those bytes (and no parameter map); a plugin
/// that cannot — no CLAP `state` extension, or a failed save — contributes its current
/// parameter values instead, which creation re-applies (M4). A slot whose plugin is missing
/// (a placeholder, `available() == false`) is left exactly as the spec has it: the
/// placeholder already holds the saved state it was given, and there are no live values.
///
/// A change still waiting in a control's queue (made within the last audio block, never
/// delivered because the callback stopped) is not part of the snapshot.
fn carry_current_values(
    spec: &mut GraphSpec,
    controls: &mut HashMap<SlotId, SlotControls>,
    slots: &[SlotId],
) {
    for &slot_id in slots {
        let Some(slot_controls) = controls.get_mut(&slot_id) else {
            continue;
        };
        if !slot_controls.primary().available() {
            continue;
        }
        let (state, params) = match slot_controls.primary().save_state() {
            Ok(bytes) => (Some(EffectState::new(bytes)), BTreeMap::new()),
            Err(error) => {
                let values = slot_controls
                    .primary()
                    .params()
                    .into_iter()
                    .map(|p| (p.slot_key(), p.value as f32))
                    .collect();
                tracing::warn!(
                    slot = slot_id.0,
                    %error,
                    "the plugin could not save its state; its parameters carry over to the rebuild"
                );
                (None, values)
            }
        };
        let mut every = spec.master.slots.iter_mut().chain(
            spec.stems
                .iter_mut()
                .flat_map(|s| s.input_slots.iter_mut().chain(s.insert_slots.iter_mut())),
        );
        if let Some(entry) = every.find(|e| e.id == slot_id) {
            entry.state = state;
            entry.params = params;
        }
    }
}

/// Rebuilds the chains of the slots that asked for a restart, carrying their state over.
///
/// A plugin that raises `request_restart` (usually because its latency changed) has to be
/// re-created — that is how a new latency reaches the host — so every chain holding such a
/// slot is compiled again from the running spec with each of its plugin slots' *current*
/// state saved into it first; a slot whose plugin cannot be snapshotted (no `state`
/// extension, or a failed save) carries its current parameter values instead, which the
/// creation re-applies. The rebuilt chain gets its compensation from the recomputed
/// PDC, other stems are retimed when their compensation moved, and the new controls replace
/// the old ones the way `apply_diff` does it: the replaced controls wait in the graveyard
/// until their effects have been retired, so a plugin instance is only ever destroyed by a
/// main-thread control (the drop-order contract).
///
/// A slot that keeps asking is bounded to [`MAX_RESTART_REBUILDS`] rebuilds per
/// [`RESTART_WINDOW`], so a plugin announcing a new latency on every block cannot keep the
/// main thread rebuilding forever (review finding M3). The bound never loses a request:
/// a refused slot stays `pending` and joins the candidates of the following polls until
/// the window allows its rebuild, and an attempt that bails on the message ring refunds
/// its budget charge and stays `pending` too (Review Focus 5, final review Fix 1).
fn rebuild_restarted(
    running: &mut Running,
    registry: &EffectRegistry,
    restarts: &[SlotId],
    events: &mut Vec<EngineEvent>,
) {
    // Bound the rebuilds per slot (M3, see `MAX_RESTART_REBUILDS`): a plugin announcing a
    // new latency on every block must not rebuild the chain on every poll forever. Each
    // slot gets its budget of rebuilds per window; the first refusal in a window is
    // warned about, and one window's worth of changes always gets through. Deferred
    // requests from earlier refusals join the fresh ones here — this function is also
    // called for them alone, when a poll sees nothing new from any control.
    let now = Instant::now();
    let mut candidates: Vec<SlotId> = restarts.to_vec();
    for (&slot, budget) in &running.restart_budget {
        if budget.pending && !candidates.contains(&slot) {
            candidates.push(slot);
        }
    }
    let allowed: Vec<SlotId> = candidates
        .iter()
        .copied()
        .filter(|slot| {
            let budget = running
                .restart_budget
                .entry(*slot)
                .or_insert(RestartBudget {
                    rebuilt: 0,
                    window: now,
                    warned: false,
                    pending: false,
                });
            if now.duration_since(budget.window) >= RESTART_WINDOW {
                // A new window re-opens the budget. A pending request rides along: this
                // reset is exactly what it was waiting for.
                let pending = budget.pending;
                *budget = RestartBudget {
                    rebuilt: 0,
                    window: now,
                    warned: false,
                    pending,
                };
            }
            if budget.rebuilt >= MAX_RESTART_REBUILDS {
                if !budget.warned {
                    budget.warned = true;
                    tracing::warn!(
                        slot = slot.0,
                        "a plugin keeps asking to be restarted; its rebuilds are deferred \
                         until the restart window allows them again"
                    );
                }
                // Deferred, not dropped: the control consumed the request when it
                // reported it, so refusing it here without this bit would lose the
                // change until the plugin happens to announce again (Fix 1).
                budget.pending = true;
                return false;
            }
            budget.rebuilt += 1;
            budget.pending = false;
            true
        })
        .collect();
    if allowed.is_empty() {
        return;
    }
    let restarts = allowed.as_slice();
    // Which chains hold the restarted slots: `SlotId` is graph-wide unique, so each restart
    // names exactly one chain, and two restarted slots of one chain must not compile it twice.
    let mut stems: Vec<StemId> = Vec::new();
    let mut master = false;
    for &slot in restarts {
        if running.spec.master.slots.iter().any(|s| s.id == slot) {
            master = true;
        } else if let Some(stem) = running.spec.stems.iter().find(|stem| {
            stem.input_slots
                .iter()
                .chain(&stem.insert_slots)
                .any(|s| s.id == slot)
        }) && !stems.contains(&stem.id)
        {
            stems.push(stem.id);
        }
    }
    if stems.is_empty() && !master {
        return;
    }

    // Carry the current state of every plugin slot of those chains over: a chain rebuild
    // re-creates every instance of the chain, not just the one that asked for the restart.
    let mut spec = running.spec.clone();
    let mut chain_slots: Vec<SlotId> = Vec::new();
    if master {
        chain_slots.extend(running.spec.master.slots.iter().map(|s| s.id));
    }
    for &stem_id in &stems {
        if let Some(stem) = running.spec.stem(stem_id) {
            chain_slots.extend(
                stem.input_slots
                    .iter()
                    .chain(&stem.insert_slots)
                    .map(|s| s.id),
            );
        }
    }
    carry_current_values(&mut spec, &mut running.controls, &chain_slots);

    // Compile the chains — one build per chain, collecting the new controls as
    // `build_collecting` produces them. A failed build keeps the running chain in place;
    // its half-built controls drop with their context right here, on the main thread.
    // The controls are declared *before* the chains on purpose: locals drop in reverse
    // declaration order, so on any early return the freshly built effects are destroyed
    // before the controls that own the plugin's main half — never the other way round
    // (the drop-order contract, review finding M2).
    let mut collected: HashMap<SlotId, SlotControls> = HashMap::new();
    let mut built: Vec<(StemId, ChainRuntime)> = Vec::new();
    let mut master_chain: Option<Box<ChainRuntime>> = None;
    // Why a chain could not be rebuilt, by stem; the running chain stays in place.
    let mut failures: Vec<(StemId, String)> = Vec::new();
    let mut master_failure: Option<String> = None;
    for &stem_id in &stems {
        let Some(stem_spec) = spec.stem(stem_id) else {
            continue;
        };
        let ctx = CompileContext {
            registry,
            max_block: MAX_BLOCK,
            ramp_frames: RAMP_FRAMES,
            controls: ControlSink::default(),
        };
        let chain = match stem_chain(stem_spec, &ctx, spec.sample_rate) {
            Ok(chain) => chain,
            Err(error) => {
                tracing::warn!(
                    stem = stem_id.0,
                    %error,
                    "a plugin restart could not rebuild its chain; the running chain stays"
                );
                failures.push((stem_id, error.to_string()));
                continue;
            }
        };
        collected.extend(ctx.controls.take());
        built.push((stem_id, chain));
    }
    if master {
        let slots: Vec<&EffectSlot> = spec.master.slots.iter().collect();
        let ctx = CompileContext {
            registry,
            max_block: MAX_BLOCK,
            ramp_frames: RAMP_FRAMES,
            controls: ControlSink::default(),
        };
        match ChainRuntime::build_collecting(&slots, 2, registry, spec.sample_rate, &ctx.controls) {
            Ok(chain) => {
                collected.extend(ctx.controls.take());
                master_chain = Some(Box::new(chain));
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    "a plugin restart could not rebuild the master chain; the running chain stays"
                );
                master_failure = Some(error.to_string());
            }
        }
    }

    // Recompute the PDC: a rebuilt chain usually brings a new latency, and that moves every
    // other stem's compensation as well — a latency change must never be silently wrong
    // (Review Focus 5). The new latencies are kept aside until the rebuild is actually
    // delivered: on the bail path below nothing changes hands, so the stored map must go
    // on describing the chains that are still running — writing it early made the next
    // rebuild or `apply_diff` compute the PDC from a corrupted map (review finding M1).
    let old_pdc = compensation(&running.latencies);
    let mut messages: Vec<Message> = Vec::new();
    let mut latencies = running.latencies.clone();
    for (stem_id, chain) in &built {
        latencies.insert(*stem_id, chain.latency());
    }
    let new_pdc = compensation(&latencies);
    for (stem_id, chain) in &mut built {
        if let Some(frames) = new_pdc.get(stem_id) {
            chain.set_pdc(*frames);
        }
    }
    let rebuilt: Vec<StemId> = built.iter().map(|(id, _)| *id).collect();
    for (stem_id, chain) in built {
        messages.push(Message::ReplaceChain {
            stem: stem_id,
            chain: Box::new(chain),
        });
    }
    for (&stem_id, frames) in &new_pdc {
        if !rebuilt.contains(&stem_id) && old_pdc.get(&stem_id) != Some(frames) {
            messages.push(Message::SetPdc {
                stem: stem_id,
                compensation: Compensation::new(*frames),
            });
        }
    }
    let built_master = master_chain.is_some();
    if let Some(chain) = master_chain {
        messages.push(Message::ReplaceMaster(chain));
    }

    // Only hand the rebuild over when the message ring has room: a rebuild that cannot be
    // delivered must leave the graph and its controls exactly as they were.
    if messages.len() > running.messages.slots() {
        // The messages own the freshly built chains (and their audio halves); drop them
        // here, explicitly, before `collected` drops the controls on the way out: a plugin
        // instance may only be destroyed by its main-thread control once its audio half is
        // gone (the drop-order contract, review finding M2).
        drop(messages);
        // Nothing was delivered, so nothing was rebuilt: every slot charged above gets its
        // budget back and stays pending, so the attempt is retried instead of silently
        // eating the budget — three bails must not exhaust a healthy plugin's window
        // (Review Focus 5, final review Fix 1).
        for &slot in restarts {
            if let Some(budget) = running.restart_budget.get_mut(&slot) {
                budget.rebuilt = budget.rebuilt.saturating_sub(1);
                budget.pending = true;
            }
        }
        return;
    }
    for message in messages {
        let _ = running.messages.push(message);
    }
    // Every message was accepted, so the stored latencies may describe the new chains.
    running.latencies = latencies;
    // Swap in the new controls; the replaced ones wait in the graveyard until their effects
    // have been retired (drop-order contract).
    // A resolver may answer a plugin that can no longer start with a pass-through placeholder
    // instead of failing the build (its file was disabled meanwhile, say): the build succeeds
    // and the working plugin is silently gone. Note those slots (decision 8, review M3); a
    // slot that was a placeholder before the restart is not one of them.
    let mut placeholders: HashMap<SlotId, String> = HashMap::new();
    for (slot, mut controls) in collected {
        let now_unavailable = !controls.primary().available();
        if now_unavailable {
            placeholders.insert(slot, controls.primary().name());
        }
        if let Some(mut old) = running.controls.insert(slot, controls) {
            if now_unavailable && !old.primary().available() {
                placeholders.remove(&slot);
            }
            running.graveyard.push(old);
        }
    }
    // Report every restart: rebuilt, or why it could not be.
    for &slot in restarts {
        let in_master = spec.master.slots.iter().any(|s| s.id == slot);
        let in_built = (master && built_master && in_master)
            || rebuilt.iter().any(|stem_id| {
                spec.stem(*stem_id)
                    .is_some_and(|stem| stem_holds(stem, slot))
            });
        if in_built {
            if let Some(detail) = placeholders.get(&slot) {
                tracing::warn!(
                    slot = slot.0,
                    detail,
                    "a plugin restart left a pass-through placeholder; the plugin is gone"
                );
                events.push(EngineEvent::PluginRestartFailed {
                    slot,
                    reason: format!(
                        "the plugin could not be started again; it is now a pass-through ({detail})"
                    ),
                });
            } else {
                events.push(EngineEvent::PluginRestarted { slot });
            }
            continue;
        }
        let reason = master_failure.clone().filter(|_| in_master).or_else(|| {
            failures.iter().find_map(|(stem_id, reason)| {
                spec.stem(*stem_id)
                    .is_some_and(|stem| stem_holds(stem, slot))
                    .then(|| reason.clone())
            })
        });
        if let Some(reason) = reason {
            events.push(EngineEvent::PluginRestartFailed { slot, reason });
        }
    }
}

/// True when `slot` is one of the chain slots of `stem`.
fn stem_holds(stem: &StemSpec, slot: SlotId) -> bool {
    stem.input_slots
        .iter()
        .chain(&stem.insert_slots)
        .any(|s| s.id == slot)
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
        Self {
            config,
            registry,
            opener,
            backend,
            prefetcher,
            running: None,
            telemetry: SharedCell::default(),
            pending_recovery: None,
        }
    }

    /// A handle for the user interface; stays valid across restarts of the stream.
    pub fn telemetry(&self) -> EngineTelemetryHandle {
        EngineTelemetryHandle::new(Arc::clone(&self.telemetry), self.config.buffer_frames)
    }

    /// Points the telemetry handle at the running stream (or at nothing, when idle).
    fn set_telemetry(&mut self, shared: Option<Arc<Shared>>) {
        let mut cell = self
            .telemetry
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *cell = shared;
    }

    fn ring_frames(&self, rate: SampleRate) -> usize {
        (f64::from(self.config.ring_seconds) * f64::from(rate.0))
            .round()
            .max(4_096.0) as usize
    }

    fn running_mut(&mut self) -> Result<&mut Running, PortError> {
        self.running
            .as_mut()
            .ok_or_else(|| PortError("no graph is loaded".into()))
    }

    fn controls_of(&mut self, slot: SlotId) -> Result<&mut SlotControls, PortError> {
        self.running_mut()?
            .controls
            .get_mut(&slot)
            .ok_or_else(|| PortError(format!("slot {} has no plugin effect", slot.0)))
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
        let mut resampler =
            OutputResampler::new(project_rate, device_rate, MAX_DEVICE_BLOCK).map_err(port)?;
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
        let rates = self
            .backend
            .supported_rates(device_name.as_deref())
            .map_err(port)?;
        let default = self
            .backend
            .default_rate(device_name.as_deref())
            .map_err(port)?;
        let device_rate = negotiate(spec.sample_rate.0, &rates, default);

        let (messages, message_rx) = message_ring(256);
        let (retire_tx, retired) = queue::<Retired>(256);
        let shared = Arc::new(Shared::default());
        // The facts of the run are published before the stream opens, so a telemetry handle
        // never sees a half-filled run.
        shared
            .sample_rate
            .store(spec.sample_rate.0, Ordering::Relaxed);
        shared
            .buffer_frames
            .store(self.config.buffer_frames, Ordering::Relaxed);
        shared
            .resampling
            .store(device_rate != spec.sample_rate.0, Ordering::Relaxed);
        let ring = self.ring_frames(spec.sample_rate);
        let (live, controls) = build_live_with_controls(
            spec,
            &self.registry,
            &self.opener,
            &self.prefetcher,
            ring,
            message_rx,
            Arc::clone(&shared),
        )
        .map_err(port)?;
        let live = live.with_retirer(Retirer::new(retire_tx));
        let latencies = live.effect_latencies();
        let callback = Self::callback(live, Arc::clone(&shared), spec.sample_rate.0, device_rate)?;
        // Only now, with the new graph built, stop the old stream: an invalid graph or an unknown
        // effect leaves playback untouched.
        self.backend.close();

        let lost = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&lost);
        let on_error: crate::backend::ErrorCallback =
            Arc::new(move |_| flag.store(true, Ordering::Relaxed));
        let request = DeviceRequest {
            device: device_name,
            sample_rate: device_rate,
            buffer_frames: self.config.buffer_frames,
        };
        let device = match self.backend.open(&request, callback, on_error) {
            Ok(device) => device,
            Err(e) => {
                // The old stream is already closed, so the old `Running` is dead: keeping it
                // would report a frozen `playing: true`, never recover and swallow later
                // sends. `None` is the honest state; a retried `load` takes the full restart.
                self.running = None;
                self.set_telemetry(None);
                return Err(port(e));
            }
        };

        let mut running = Running {
            spec: spec.clone(),
            messages,
            retired,
            shared,
            device: device.clone(),
            resampling: device_rate != spec.sample_rate.0,
            lost,
            latencies,
            loop_region: None,
            seen_underruns: 0,
            seen_read_errors: 0,
            seen_xruns: 0,
            plugin_failures: 0,
            logged_leaked: 0,
            last_warn: Instant::now(),
            controls,
            graveyard: Vec::new(),
            restart_budget: HashMap::new(),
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
        let shared = self.running.as_ref().map(|r| Arc::clone(&r.shared));
        self.set_telemetry(shared);
        Ok(())
    }

    fn open_input(
        &self,
        stem: &StemSpec,
        rate: SampleRate,
    ) -> Result<Box<dyn StemInput>, PortError> {
        let reader = self.opener.open(&stem.source).map_err(port)?;
        if reader.info().channels != stem.channels {
            return Err(PortError(format!(
                "stem {:?}: the source does not have the stem's channel layout",
                stem.id
            )));
        }
        Ok(Box::new(open_stream(
            &self.prefetcher,
            reader,
            self.ring_frames(rate),
        )))
    }

    /// Applies the difference between the running graph and `spec` live.
    fn apply_diff(&mut self, spec: &GraphSpec) -> Result<(), PortError> {
        let registry = Arc::clone(&self.registry);
        let ctx = CompileContext {
            registry: &registry,
            max_block: MAX_BLOCK,
            ramp_frames: RAMP_FRAMES,
            controls: ControlSink::default(),
        };
        let rate = spec.sample_rate;
        let running = self
            .running
            .as_ref()
            .ok_or_else(|| PortError("no graph is loaded".into()))?;
        let old = running.spec.clone();
        let old_latencies = running.latencies.clone();
        let old_pdc = compensation(&old_latencies);

        // A chain is built only for new stems and for stems whose effects changed; the others
        // keep the latency they were built with.
        let mut chains: HashMap<StemId, ChainRuntime> = HashMap::new();
        let mut latencies = HashMap::with_capacity(spec.stems.len());
        for stem in &spec.stems {
            let cached = old
                .stem(stem.id)
                .filter(|previous| same_effects(previous, stem))
                .and_then(|_| old_latencies.get(&stem.id));
            let latency = match cached {
                Some(latency) => *latency,
                None => {
                    let chain = stem_chain(stem, &ctx, rate).map_err(port)?;
                    let latency = chain.latency();
                    chains.insert(stem.id, chain);
                    latency
                }
            };
            latencies.insert(stem.id, latency);
        }
        let new_pdc = compensation(&latencies);
        let any_solo = spec.any_solo();
        let mut chain_of = |stem: &StemSpec| match chains.remove(&stem.id) {
            Some(chain) => Ok(chain),
            None => stem_chain(stem, &ctx, rate).map_err(port),
        };

        let mut messages: Vec<Message> = Vec::new();
        for stem in &spec.stems {
            let pdc = new_pdc[&stem.id];
            match old.stem(stem.id) {
                None => {
                    let mut chain = chain_of(stem)?;
                    chain.set_pdc(pdc);
                    let input = self.open_input(stem, rate)?;
                    let voice = Voice::new(
                        stem,
                        stem.mix.audible(any_solo),
                        input,
                        chain,
                        spec.mono_pan_compensation,
                        MAX_BLOCK,
                        RAMP_FRAMES,
                    )
                    .with_fade_in();
                    messages.push(Message::AddStem {
                        voice: Box::new(voice),
                        mix: stem.mix,
                    });
                }
                Some(previous) => {
                    let source_changed = previous.source != stem.source
                        || previous.frames != stem.frames
                        || previous.channels != stem.channels;
                    if source_changed && previous.channels != stem.channels {
                        // A different layout cannot be crossfaded: replace the whole stem.
                        let mut chain = chain_of(stem)?;
                        chain.set_pdc(pdc);
                        let input = self.open_input(stem, rate)?;
                        messages.push(Message::RemoveStem(stem.id));
                        let voice = Voice::new(
                            stem,
                            stem.mix.audible(any_solo),
                            input,
                            chain,
                            spec.mono_pan_compensation,
                            MAX_BLOCK,
                            RAMP_FRAMES,
                        )
                        .with_fade_in();
                        messages.push(Message::AddStem {
                            voice: Box::new(voice),
                            mix: stem.mix,
                        });
                        continue;
                    }
                    if source_changed {
                        let input = self.open_input(stem, rate)?;
                        messages.push(Message::ReplaceSource {
                            stem: stem.id,
                            input,
                            length: stem.frames.0,
                        });
                    }
                    if !same_effects(previous, stem) {
                        let mut chain = chain_of(stem)?;
                        chain.set_pdc(pdc);
                        messages.push(Message::ReplaceChain {
                            stem: stem.id,
                            chain: Box::new(chain),
                        });
                    } else if old_pdc.get(&stem.id) != Some(&pdc) {
                        // Only the compensation changed: the effects keep their state.
                        messages.push(Message::SetPdc {
                            stem: stem.id,
                            compensation: Compensation::new(pdc),
                        });
                    }
                    if previous.mix != stem.mix || old.any_solo() != any_solo {
                        messages.push(Message::SetMix {
                            stem: stem.id,
                            mix: stem.mix,
                        });
                    }
                }
            }
        }
        for previous in &old.stems {
            if spec.stem(previous.id).is_none() {
                messages.push(Message::RemoveStem(previous.id));
            }
        }
        if !same_slots(&old.master.slots, &spec.master.slots) {
            let slots: Vec<&infamous_domain::EffectSlot> = spec.master.slots.iter().collect();
            let chain = ChainRuntime::build_collecting(&slots, 2, &registry, rate, &ctx.controls)
                .map_err(port)?;
            messages.push(Message::ReplaceMaster(Box::new(chain)));
        }
        if old.master.safety_limiter != spec.master.safety_limiter {
            messages.push(Message::SetSafetyLimiter(spec.master.safety_limiter));
        }
        if old.mono_pan_compensation != spec.mono_pan_compensation {
            messages.push(Message::SetCompensation(spec.mono_pan_compensation));
        }

        let new_controls = ctx.controls.take();
        let running = self.running_mut()?;
        if running.messages.slots() < messages.len() {
            return Err(PortError("the engine is busy; try again".into()));
        }
        for message in messages {
            let _ = running.messages.push(message);
        }
        // Controls of rebuilt chains replace the old ones, which wait in the graveyard until their
        // effects have been retired; controls of slots that no longer run go there as well.
        for (slot, controls) in new_controls {
            if let Some(old) = running.controls.insert(slot, controls) {
                running.graveyard.push(old);
            }
        }
        let live: std::collections::HashSet<SlotId> = spec
            .slots()
            .filter(|slot| !slot.bypassed)
            .map(|slot| slot.id)
            .collect();
        let gone: Vec<SlotId> = running
            .controls
            .keys()
            .filter(|slot| !live.contains(slot))
            .copied()
            .collect();
        for slot in gone {
            if let Some(controls) = running.controls.remove(&slot) {
                running.graveyard.push(controls);
            }
        }
        running.spec = spec.clone();
        running.latencies = latencies;
        Ok(())
    }

    /// Housekeeping: drops retired objects and reports counters.
    ///
    /// A lost device is only *reported* here: the recovery opens the device again and
    /// builds the plugin instances again, which takes as long as the device needs. That
    /// is far too long for the heartbeat of the app, so the poll arms the recovery
    /// ([`NativeEngine::recover_device`] carries it out) and goes on.
    pub fn poll(&mut self) -> Vec<EngineEvent> {
        let mut events = Vec::new();
        if let Some(running) = self.running.as_mut() {
            while running.retired.pop().is_ok() {}
            running.graveyard.retain(SlotControls::in_use);
            let underruns = running.shared.underruns.load(Ordering::Relaxed);
            if underruns > running.seen_underruns {
                events.push(EngineEvent::UnderrunsIncreased(
                    underruns - running.seen_underruns,
                ));
                running.seen_underruns = underruns;
            }
            let read_errors = running.shared.read_errors.load(Ordering::Relaxed);
            if read_errors > running.seen_read_errors {
                events.push(EngineEvent::SourceReadErrors(
                    read_errors - running.seen_read_errors,
                ));
                running.seen_read_errors = read_errors;
            }
            let xruns = running.shared.xruns.load(Ordering::Relaxed);
            if xruns > running.seen_xruns {
                events.push(EngineEvent::XrunsIncreased(xruns - running.seen_xruns));
                running.seen_xruns = xruns;
            }
            // This is what reads `Retirer::leaked`: objects the audio thread could not queue.
            let leaked = running.shared.leaked.load(Ordering::Relaxed);
            if should_log_leaked(leaked, running.logged_leaked) {
                running.logged_leaked = leaked;
                tracing::error!(count = leaked, "retired objects leaked on the audio thread");
            }
            // Plugin controls are main-thread handles: their requests are collected here, not
            // on the audio thread. A restart rebuilds the slot so the PDC cannot go stale.
            let mut restarts: Vec<SlotId> = Vec::new();
            let slots: Vec<SlotId> = running.controls.keys().copied().collect();
            for slot in slots {
                let Some(controls) = running.controls.get_mut(&slot) else {
                    continue;
                };
                for event in controls.poll() {
                    match event {
                        ControlEvent::StateChanged => {
                            events.push(EngineEvent::PluginStateChanged { slot });
                        }
                        ControlEvent::ProcessFailed { count } => {
                            running.plugin_failures = running.plugin_failures.saturating_add(count);
                            events.push(EngineEvent::PluginProcessFailures { slot, count });
                        }
                        ControlEvent::RestartRequested => restarts.push(slot),
                        ControlEvent::DroppedChanges { count } => {
                            // Only reachable if a change with `CLAP_INVALID_ID` ever entered
                            // the queue; `set_param` validates ids, so this is defensive —
                            // but it must not vanish without a trace (D7).
                            tracing::warn!(
                                count,
                                "parameter changes with an invalid CLAP id were dropped"
                            );
                        }
                    }
                }
            }
            // The telemetry handle reports the same number as `health`: the count is mirrored
            // into the shared values on every poll.
            running
                .shared
                .plugin_failures
                .store(running.plugin_failures, Ordering::Relaxed);
            if !restarts.is_empty() || running.restart_budget.values().any(|b| b.pending) {
                // Deferred requests are retried here even when no control reports anything
                // new: the refusal (or a delivery bail) is the only trace the request has
                // left, and dropping it would leave a latency change silently wrong.
                rebuild_restarted(running, &self.registry, &restarts, &mut events);
            }
            if running.lost.load(Ordering::Relaxed) && self.pending_recovery.is_none() {
                events.push(EngineEvent::DeviceLost);
                // The instances are about to be thrown away: take what they hold now (I1).
                // `baseline` stays the caller's spec — see the `same_effects` doc.
                let baseline = running.spec.clone();
                let mut snapshot = baseline.clone();
                let slots: Vec<SlotId> = running.controls.keys().copied().collect();
                carry_current_values(&mut snapshot, &mut running.controls, &slots);
                // The recovery waits for the app to ask for it: it must not run inside
                // the heartbeat of the window.
                self.pending_recovery = Some(Recovery {
                    position: running.shared.position.load(Ordering::Relaxed),
                    playing: running.shared.playing.load(Ordering::Relaxed),
                    region: running.loop_region,
                    baseline,
                    snapshot,
                });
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
                EngineEvent::UnderrunsIncreased(n) if warn_now => {
                    tracing::warn!(count = *n, "audio underruns")
                }
                EngineEvent::SourceReadErrors(n) if warn_now => {
                    tracing::warn!(count = *n, "source reads failed; the stems are silent")
                }
                EngineEvent::XrunsIncreased(n) if warn_now => {
                    tracing::warn!(count = *n, "audio callbacks over budget")
                }
                EngineEvent::PluginProcessFailures { count, .. } if warn_now => {
                    tracing::warn!(
                        count = *count,
                        "plugin process failed; audio passes through"
                    )
                }
                EngineEvent::DeviceLost => tracing::warn!("audio device lost"),
                _ => {}
            }
        }
        events
    }

    /// Recovers from a lost device, if one is waiting.
    ///
    /// The recovery opens the device again and builds the plugin instances again. It
    /// takes as long as the device needs, so it must not run inside the heartbeat of the
    /// app: the poll only reports the loss, and the app asks for the recovery at a
    /// lower rate.
    ///
    /// The plugin instances are built on the thread that asks for the recovery, which is
    /// the thread that owns the engine: a CLAP instance belongs to one thread for its
    /// whole life (spec S5).
    pub fn recover_device(&mut self) -> Vec<EngineEvent> {
        let Some(Recovery {
            position,
            playing,
            region,
            baseline,
            snapshot,
        }) = self.pending_recovery.take()
        else {
            return Vec::new();
        };
        let mut events = Vec::new();
        // Recover into a temporary flag so the user's configured device name is not lost.
        let recover_device = self.config.device.clone();
        self.config.device = None;
        self.running = None;
        self.set_telemetry(None);
        match self.start(&snapshot, Some((position, playing, region))) {
            Ok(()) => {
                self.config.device = recover_device;
                // The instances were built from the snapshot; later `load`s diff against
                // the caller's spec, so put that back (see `same_effects`).
                if let Some(running) = self.running.as_mut() {
                    running.spec = baseline;
                }
                let (sample_rate, resampling) = self
                    .running
                    .as_ref()
                    .map_or((0, false), |r| (r.device.sample_rate, r.resampling));
                tracing::info!(sample_rate, resampling, "audio device recovered");
                events.push(EngineEvent::DeviceRecovered {
                    sample_rate,
                    resampling,
                });
            }
            Err(e) => {
                self.config.device = recover_device;
                tracing::error!(error = %e, "audio device recovery failed");
                events.push(EngineEvent::RecoveryFailed(e.0));
            }
        }
        events
    }
}

/// One engine event as the application layer sees it.
///
/// The match is exhaustive on purpose: a new [`EngineEvent`] variant must be translated
/// here too, or the compiler says so.
fn notice(event: EngineEvent) -> EngineNotice {
    match event {
        EngineEvent::DeviceLost => EngineNotice::DeviceLost,
        EngineEvent::DeviceRecovered {
            sample_rate,
            resampling,
        } => EngineNotice::DeviceRecovered {
            sample_rate,
            resampling,
        },
        EngineEvent::RecoveryFailed(reason) => EngineNotice::RecoveryFailed(reason),
        EngineEvent::UnderrunsIncreased(count) => EngineNotice::UnderrunsIncreased(count),
        EngineEvent::SourceReadErrors(count) => EngineNotice::SourceReadErrors(count),
        EngineEvent::XrunsIncreased(count) => EngineNotice::XrunsIncreased(count),
        EngineEvent::PluginStateChanged { slot } => EngineNotice::PluginStateChanged { slot },
        EngineEvent::PluginRestarted { slot } => EngineNotice::PluginRestarted { slot },
        EngineEvent::PluginRestartFailed { slot, reason } => {
            EngineNotice::PluginRestartFailed { slot, reason }
        }
        EngineEvent::PluginProcessFailures { slot, count } => {
            EngineNotice::PluginProcessFailures { slot, count }
        }
    }
}

/// The delay that lines each stem up with the stem of the longest effect latency.
fn compensation(latencies: &HashMap<StemId, u32>) -> HashMap<StemId, u32> {
    let longest = latencies.values().copied().max().unwrap_or(0);
    latencies
        .iter()
        .map(|(id, latency)| (*id, longest - latency))
        .collect()
}

/// True when both specs describe the same effect chain — the same slots in the same order,
/// ignoring the values of plugin slots — so the compiled latency is the same.
///
/// `running.spec` is the *caller's baseline* — the last spec given to `load`, plus engine-side
/// mix edits — and is never overwritten with live plugin values: those belong to the running
/// instances. That is what lets a caller resend an unchanged spec without rebuilding its
/// plugins, and why device recovery (`poll`) builds its instances from a snapshot of the
/// controls but restores the baseline afterwards (review finding I1).
///
/// The slots themselves are compared by [`same_slot`], which ignores the values of a plugin
/// slot: a plugin owns its values once it runs (the app moves them with `set_effect_param`),
/// so a load that only carries new values must not restart it.
///
/// Residual, closed by the caller: the first `apply_diff` that re-compiles a stem for
/// another reason (bypass toggled, slot added, removed or moved) re-creates its plugins from
/// the *caller's* values. A caller that edits plugin parameters through `set_effect_param`
/// must therefore keep those values in the spec it passes — the app shell records them in its
/// `Project` (`sync_params`) and captures the live state before a rebuild (`capture_states`,
/// app-shell Task 8).
fn same_effects(a: &StemSpec, b: &StemSpec) -> bool {
    a.channels == b.channels
        && same_slots(&a.input_slots, &b.input_slots)
        && same_slots(&a.insert_slots, &b.insert_slots)
}

/// True when two slots build the same effect.
///
/// A plugin slot is identified by its id, its kind and the bypass flag: its `params` and
/// `state` are the values its instance was *built* with, and the plugin owns them from then
/// on — the app moves them with `set_effect_param` and records them in its `Project`. A
/// built-in effect is constructed from its `params`, so those are compared as well.
fn same_slot(a: &EffectSlot, b: &EffectSlot) -> bool {
    a.id == b.id
        && a.kind == b.kind
        && a.bypassed == b.bypassed
        && (a.kind.plugin_id().is_some() || (a.params == b.params && a.state == b.state))
}

/// True when two chains hold the same slots in the same order.
fn same_slots(a: &[EffectSlot], b: &[EffectSlot]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_slot(x, y))
}

impl<B: AudioBackend> AudioEngine for NativeEngine<B> {
    fn load(&mut self, spec: &GraphSpec) -> Result<(), PortError> {
        spec.validate().map_err(port)?;
        match &self.running {
            Some(running) if running.spec.sample_rate == spec.sample_rate => self.apply_diff(spec),
            _ => {
                let resume = self.running.as_ref().map(|r| {
                    let resume = (
                        r.shared.position.load(Ordering::Relaxed),
                        r.shared.playing.load(Ordering::Relaxed),
                        r.loop_region,
                    );
                    rescale_resume(resume, r.spec.sample_rate, spec.sample_rate)
                });
                self.start(spec, resume)
            }
        }
    }

    fn forget_graph(&mut self) -> Result<(), PortError> {
        let Some(running) = self.running.as_mut() else {
            // Nothing is running: there is nothing to forget.
            return Ok(());
        };
        // The audio thread lets go of the stems it runs and of the master chain. The
        // device keeps running: the engine goes on with no stems until a new graph is
        // loaded.
        let mut messages: Vec<Message> = Vec::new();
        for stem in &running.spec.stems {
            messages.push(Message::RemoveStem(stem.id));
        }
        let empty = ChainRuntime::build_collecting(
            &[],
            2,
            &self.registry,
            running.spec.sample_rate,
            &ControlSink::default(),
        )
        .map_err(port)?;
        messages.push(Message::ReplaceMaster(Box::new(empty)));
        if running.messages.slots() < messages.len() {
            // Nothing was delivered, so nothing is forgotten: the running graph stays as
            // it is, and the load that follows still finds the chains it may keep.
            return Err(PortError("the engine is busy; try again".into()));
        }
        for message in messages {
            let _ = running.messages.push(message);
        }
        // The baseline is emptied: the next load finds no chain it could keep and builds
        // every chain from the spec it is given — with that spec's own values.
        //
        // This is what a generation counter would do, without carrying one: the running
        // graph is gone, so there is nothing left that a slot of the next graph could be
        // "the same" as. The chains of the next graph are therefore compiled from its own
        // values, and the instances of the old graph are destroyed on their way out.
        running.spec.stems.clear();
        running.spec.master.slots.clear();
        running.latencies.clear();
        // The restart budget belongs to the instances that are on their way out.
        running.restart_budget.clear();
        // The controls of the running plugins are released. They wait in the graveyard
        // until the audio thread has dropped the effects they belong to: a plugin
        // instance may only be destroyed by its main-thread control, and only once its
        // audio half is gone (the drop-order contract).
        for (_, controls) in running.controls.drain() {
            running.graveyard.push(controls);
        }
        Ok(())
    }

    fn set_mix(&mut self, stem: StemId, mix: &StemMix) -> Result<(), PortError> {
        // Validate before sending, so an unknown stem never reaches the audio thread.
        let known = self
            .running
            .as_ref()
            .ok_or_else(|| PortError("no graph is loaded".into()))?
            .spec
            .stems
            .iter()
            .any(|s| s.id == stem);
        if !known {
            return Err(PortError(format!("unknown stem {stem:?}")));
        }
        self.send(Message::SetMix { stem, mix: *mix })?;
        // Only a message that reached the queue may be reflected in the stored spec.
        if let Some(running) = self.running.as_mut()
            && let Some(entry) = running.spec.stems.iter_mut().find(|s| s.id == stem)
        {
            entry.mix = *mix;
        }
        Ok(())
    }

    fn set_safety_limiter(&mut self, enabled: bool) -> Result<(), PortError> {
        if self.running.is_none() {
            return Err(PortError("no graph is loaded".into()));
        }
        self.send(Message::SetSafetyLimiter(enabled))?;
        if let Some(running) = self.running.as_mut() {
            running.spec.master.safety_limiter = enabled;
        }
        Ok(())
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
        if self.running.is_none() {
            return Err(PortError("no graph is loaded".into()));
        }
        let pair = region.map(|r| (r.start().0, r.end().0));
        self.send(Message::SetLoop(pair))?;
        if let Some(running) = self.running.as_mut() {
            running.loop_region = pair;
        }
        Ok(())
    }

    fn effect_params(&mut self, slot: SlotId) -> Result<Vec<EffectParam>, PortError> {
        Ok(self.controls_of(slot)?.primary().params())
    }

    fn set_effect_param(
        &mut self,
        slot: SlotId,
        param: u32,
        value: f64,
    ) -> Result<EffectParam, PortError> {
        // With the device lost no callback runs, so nothing could ever deliver a queued
        // change: refusing is honest, where queueing would fill the queue and then lose the
        // change in the recovery rebuild (review finding H-1).
        let lost = self
            .running
            .as_ref()
            .is_some_and(|r| r.lost.load(Ordering::Relaxed));
        if lost {
            return Err(PortError(
                "the audio device is lost; parameter changes cannot be delivered".to_owned(),
            ));
        }
        self.controls_of(slot)?
            .set_param(param, value)
            .map_err(port)
    }

    fn effect_state(&mut self, slot: SlotId) -> Result<EffectState, PortError> {
        self.controls_of(slot)?
            .primary()
            .save_state()
            .map(EffectState::new)
            .map_err(port)
    }

    fn loaded_effects(&mut self) -> Vec<LoadedEffect> {
        let Some(running) = self.running.as_mut() else {
            return Vec::new();
        };
        let mut loaded = Vec::new();
        for slot in running.spec.slots() {
            if let Some(controls) = running.controls.get_mut(&slot.id) {
                let control = controls.primary();
                loaded.push(LoadedEffect {
                    slot: slot.id,
                    plugin: slot.kind.plugin_id(),
                    name: control.name(),
                    latency: control.latency(),
                    available: control.available(),
                });
            }
        }
        loaded
    }

    fn poll_notices(&mut self) -> Vec<EngineNotice> {
        self.poll().into_iter().map(notice).collect()
    }

    fn recover_device(&mut self) -> Vec<EngineNotice> {
        self.recover_device().into_iter().map(notice).collect()
    }

    fn health(&self) -> EngineHealth {
        match &self.running {
            Some(r) => {
                let transport = r.shared.position.load(Ordering::Relaxed);
                let latency = r.shared.latency.load(Ordering::Relaxed);
                // Spec §5: what is being heard, i.e. the transport minus total latency.
                let heard = transport.saturating_sub(latency + u64::from(r.device.buffer_frames));
                EngineHealth {
                    dsp_load: f32::from_bits(r.shared.dsp_load_bits.load(Ordering::Relaxed)),
                    xruns: r.shared.xruns.load(Ordering::Relaxed),
                    underruns: r.shared.underruns.load(Ordering::Relaxed),
                    read_errors: r.shared.read_errors.load(Ordering::Relaxed),
                    plugin_failures: r.plugin_failures,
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
                read_errors: 0,
                plugin_failures: 0,
                sample_rate: SampleRate(0),
                buffer_frames: self.config.buffer_frames,
                resampling: false,
                playing: false,
                position: FrameCount(0),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemorySourceOpener;
    use crate::backend::FakeBackend;
    use crate::live::build_live;
    use crate::testing::*;
    use infamous_application::{AudioEngine, EngineNotice, EngineTelemetry, Peak, SourceOpener};
    use infamous_domain::{CLAP_KIND_PREFIX, Channels, EffectKind, EffectSlot, PluginId, SlotId};
    use infamous_units::FrameCount;

    fn engine(
        sources: Vec<(&str, Channels, Vec<f32>)>,
        backend: FakeBackend,
    ) -> NativeEngine<FakeBackend> {
        let opener: Arc<dyn SourceOpener> = Arc::new(opener(sources));
        NativeEngine::new(
            EngineConfig::default(),
            Arc::new(EffectRegistry::with_builtin()),
            opener,
            backend,
        )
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

    /// Controllable fake plugin halves for the restart-rebuild tests: a resolver that hands
    /// out effects with a chosen latency and controls that can fail snapshots and request
    /// restarts, while recording what the engine created and in which order the two halves
    /// of each instance are dropped.
    mod restart_fakes {
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};

        use infamous_application::EffectParam;
        use infamous_dsp::{AudioEffect, ChannelSupport};

        use super::*;
        use crate::effect_control::{ControlError, ControlEvent, EffectControl};
        use crate::registry::{CreateRequest, CreatedEffect, EffectResolver};

        /// What the fake plugin does in one test.
        #[derive(Clone)]
        pub(super) struct FakePlugin {
            /// Latency of the next created effects; settable while the engine runs.
            pub latency: Arc<AtomicU32>,
            pub save_state: Result<Vec<u8>, String>,
            pub params: Vec<EffectParam>,
            /// Announce a restart on *every* poll: the flapping, hostile plugin.
            pub request_restart: bool,
            /// A one-shot restart announcement, consumed by the first `poll` that sees it —
            /// exactly how the real control consumes `flags.restart`.
            pub restart_once: Arc<AtomicBool>,
            /// `(instance id, "effect" | "control")` in drop order.
            pub drops: Arc<Mutex<Vec<(u32, &'static str)>>>,
            /// The slot of every creation, in order.
            pub created: Arc<Mutex<Vec<EffectSlot>>>,
            /// While set, the resolver refuses to create effects: how a rebuild fails.
            pub fail_creations: Arc<AtomicBool>,
            /// While set, the resolver hands back a pass-through placeholder (an unavailable
            /// control) instead of the plugin: how the real resolver degrades a plugin that
            /// can no longer be started.
            pub placeholder_creations: Arc<AtomicBool>,
            /// Process failures the next control `poll` reports (then reset to 0).
            pub process_failures: Arc<AtomicU64>,
        }

        impl FakePlugin {
            pub(super) fn new() -> Self {
                Self {
                    latency: Arc::new(AtomicU32::new(0)),
                    save_state: Ok(vec![1]),
                    params: Vec::new(),
                    request_restart: false,
                    restart_once: Arc::new(AtomicBool::new(false)),
                    drops: Arc::default(),
                    created: Arc::default(),
                    fail_creations: Arc::new(AtomicBool::new(false)),
                    placeholder_creations: Arc::new(AtomicBool::new(false)),
                    process_failures: Arc::new(AtomicU64::new(0)),
                }
            }
        }

        /// One parameter as this plugin reports it.
        pub(super) fn effect_param(name: &str, value: f64) -> EffectParam {
            EffectParam {
                id: 1,
                name: name.to_owned(),
                module: String::new(),
                min: 0.0,
                max: 1.0,
                default: 0.0,
                value,
                text: value.to_string(),
                stepped: false,
            }
        }

        /// One parameter inside a group (the CLAP module), e.g. `Env`/`Amount`.
        pub(super) fn effect_param_in(module: &str, name: &str, value: f64) -> EffectParam {
            EffectParam {
                module: module.to_owned(),
                ..effect_param(name, value)
            }
        }

        pub(super) struct FakeResolver(pub FakePlugin);

        impl EffectResolver for FakeResolver {
            fn create(&self, request: &CreateRequest<'_>) -> Result<CreatedEffect, String> {
                self.0.created.lock().unwrap().push(request.slot.clone());
                if self.0.fail_creations.load(Ordering::Relaxed) {
                    return Err("the fake plugin refused to start".to_owned());
                }
                static NEXT: AtomicU32 = AtomicU32::new(1);
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                let placeholder = self.0.placeholder_creations.load(Ordering::Relaxed);
                Ok(CreatedEffect {
                    effect: Box::new(FakeEffect {
                        latency: self.0.latency.load(Ordering::Relaxed),
                        id,
                        drops: Arc::clone(&self.0.drops),
                    }),
                    control: Some(Box::new(FakeControl {
                        plugin: self.0.clone(),
                        id,
                        available: !placeholder,
                    })),
                })
            }
        }

        struct FakeEffect {
            latency: u32,
            id: u32,
            drops: Arc<Mutex<Vec<(u32, &'static str)>>>,
        }

        impl AudioEffect for FakeEffect {
            fn channel_support(&self) -> ChannelSupport {
                ChannelSupport::Either
            }
            fn latency(&self) -> u32 {
                self.latency
            }
            fn reset(&mut self) {}
            fn process(&mut self, _channels: &mut [&mut [f32]]) {}
        }

        impl Drop for FakeEffect {
            fn drop(&mut self) {
                self.drops.lock().unwrap().push((self.id, "effect"));
            }
        }

        struct FakeControl {
            plugin: FakePlugin,
            id: u32,
            /// False for the placeholder the resolver hands back when the plugin is gone.
            available: bool,
        }

        impl EffectControl for FakeControl {
            fn available(&self) -> bool {
                self.available
            }
            fn name(&self) -> String {
                if self.available {
                    "fake".to_owned()
                } else {
                    "fake (unavailable: the fake plugin is disabled)".to_owned()
                }
            }
            fn latency(&self) -> u32 {
                self.plugin.latency.load(Ordering::Relaxed)
            }
            fn params(&mut self) -> Vec<EffectParam> {
                self.plugin.params.clone()
            }
            fn check_param(&mut self, _id: u32, _value: f64) -> Result<(), ControlError> {
                Ok(())
            }
            fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
                Ok(effect_param(&format!("p{id}"), value))
            }
            fn save_state(&mut self) -> Result<Vec<u8>, ControlError> {
                self.plugin.save_state.clone().map_err(ControlError)
            }
            fn poll(&mut self) -> Vec<ControlEvent> {
                let failed = self.plugin.process_failures.swap(0, Ordering::Relaxed);
                if failed > 0 {
                    return vec![ControlEvent::ProcessFailed { count: failed }];
                }
                if self.plugin.request_restart {
                    return vec![ControlEvent::RestartRequested];
                }
                // Like the real `ClapControl::poll`, which consumes `flags.restart` with a
                // swap: once polled, the request exists nowhere unless the engine re-arms it.
                if self.plugin.restart_once.swap(false, Ordering::Relaxed) {
                    vec![ControlEvent::RestartRequested]
                } else {
                    Vec::new()
                }
            }
        }

        impl Drop for FakeControl {
            fn drop(&mut self) {
                self.plugin.drops.lock().unwrap().push((self.id, "control"));
            }
        }
    }

    use restart_fakes::{FakePlugin, FakeResolver};

    /// Review finding M1: failures were events only; health must carry the running total.
    #[test]
    fn plugin_process_failures_add_up_in_engine_health() {
        let plugin = FakePlugin::new();
        let failures = Arc::clone(&plugin.process_failures);
        let mut e = fake_engine(plugin);
        assert_eq!(e.health().plugin_failures, 0);

        failures.store(3, Ordering::Relaxed);
        let events = e.poll();
        assert!(
            events.contains(&EngineEvent::PluginProcessFailures {
                slot: SlotId(1),
                count: 3
            }),
            "{events:?}"
        );
        assert_eq!(e.health().plugin_failures, 3);

        failures.store(2, Ordering::Relaxed);
        e.poll();
        assert_eq!(e.health().plugin_failures, 5, "the total must accumulate");
    }

    /// An engine over one mono stem whose insert slot 1 resolves through `plugin`.
    fn fake_engine(plugin: FakePlugin) -> NativeEngine<FakeBackend> {
        fake_engine_with_backend(plugin).0
    }

    /// [`fake_engine`] plus its backend, for tests that drive the device callback themselves
    /// (to drain the message ring, for example).
    fn fake_engine_with_backend(plugin: FakePlugin) -> (NativeEngine<FakeBackend>, FakeBackend) {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let opener: Arc<dyn SourceOpener> =
            Arc::new(opener(vec![("a", Channels::Mono, vec![0.2; 10_000])]));
        let mut registry = EffectRegistry::with_builtin();
        registry.register_resolver("fake:", Arc::new(FakeResolver(plugin)));
        let mut e = NativeEngine::new(
            EngineConfig::default(),
            Arc::new(registry),
            opener,
            backend.clone(),
        );
        let mut spec = one_stem(10_000);
        spec.stems[0].insert_slots = vec![EffectSlot {
            id: SlotId(1),
            kind: EffectKind("fake:thing".into()),
            bypassed: false,
            state: None,
            params: BTreeMap::new(),
        }];
        e.load(&spec).unwrap();
        (e, backend)
    }

    /// A plugin that cannot be snapshotted — its `save_state` fails, exactly as for a CLAP
    /// plugin without the `state` extension — must not lose its current parameter values on
    /// a restart rebuild: they are carried into the slot and re-applied at creation (M4).
    /// Restoring the spec's stale load-time state, or nothing at all, would silently revert
    /// every edit made since load.
    #[test]
    fn a_rebuild_that_cannot_snapshot_carries_the_current_parameters() {
        let plugin = FakePlugin {
            save_state: Err("the plugin cannot save its state".to_owned()),
            params: vec![restart_fakes::effect_param("Gain", 0.75)],
            request_restart: true,
            ..FakePlugin::new()
        };
        let created = Arc::clone(&plugin.created);
        let mut e = fake_engine(plugin);
        let events = e.poll();
        assert!(
            events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
            "{events:?}"
        );
        let created = created.lock().unwrap();
        assert_eq!(created.len(), 2, "the slot was not rebuilt: {created:?}");
        let rebuilt = &created[1];
        assert!(
            rebuilt.state.is_none(),
            "stale spec state must not be restored: {:?}",
            rebuilt.state
        );
        assert_eq!(
            rebuilt.params.get("Gain"),
            Some(&0.75_f32),
            "the current parameter values must be carried into the rebuilt slot"
        );
    }

    /// Review finding M3: a rebuild whose chain cannot be compiled used to vanish. The running
    /// plugin must stay, the failure must be reported once, and the request must not loop.
    #[test]
    fn a_restart_whose_rebuild_fails_is_reported_and_keeps_the_running_plugin() {
        let plugin = FakePlugin::new();
        let restart_once = Arc::clone(&plugin.restart_once);
        let fail = Arc::clone(&plugin.fail_creations);
        let created = Arc::clone(&plugin.created);
        let mut e = fake_engine(plugin);
        assert_eq!(created.lock().unwrap().len(), 1);

        fail.store(true, Ordering::Relaxed);
        restart_once.store(true, Ordering::Relaxed);
        let events = e.poll();

        assert!(
            events.iter().any(|event| matches!(
                event,
                EngineEvent::PluginRestartFailed { slot, reason }
                    if *slot == SlotId(1) && reason.contains("the fake plugin refused to start")
            )),
            "the failed rebuild was not reported: {events:?}"
        );
        assert!(
            !events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
            "a failed rebuild claimed success: {events:?}"
        );
        assert_eq!(
            created.lock().unwrap().len(),
            2,
            "the rebuild was attempted once"
        );
        assert_eq!(
            e.loaded_effects().len(),
            1,
            "the running plugin must stay in place"
        );
        // The request was consumed: the next poll neither retries nor repeats the report.
        let quiet = e.poll();
        assert!(
            !quiet
                .iter()
                .any(|event| matches!(event, EngineEvent::PluginRestartFailed { .. })),
            "{quiet:?}"
        );
        assert_eq!(
            created.lock().unwrap().len(),
            2,
            "a failed rebuild must not be retried"
        );
    }

    /// Decision 8 / M3: the real resolver never fails a build for a plugin that cannot start,
    /// it substitutes a pass-through placeholder. A restart that ends that way must not be
    /// reported as a successful restart.
    #[test]
    fn a_restart_that_turns_the_plugin_into_a_placeholder_is_reported_as_failed() {
        let plugin = FakePlugin::new();
        let restart_once = Arc::clone(&plugin.restart_once);
        let placeholder = Arc::clone(&plugin.placeholder_creations);
        let mut e = fake_engine(plugin);
        assert!(e.loaded_effects().iter().all(|effect| effect.available));

        placeholder.store(true, Ordering::Relaxed);
        restart_once.store(true, Ordering::Relaxed);
        let events = e.poll();

        assert!(
            events.iter().any(|event| matches!(
                event,
                EngineEvent::PluginRestartFailed { slot, reason }
                    if *slot == SlotId(1) && reason.contains("pass-through")
                        && reason.contains("the fake plugin is disabled")
            )),
            "the placeholder was not reported as a failed restart: {events:?}"
        );
        assert!(
            !events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
            "a restart that left a placeholder claimed success: {events:?}"
        );
        // The new chain keeps running, as a failed build's chain would.
        assert_eq!(e.loaded_effects().len(), 1);
        assert!(e.loaded_effects().iter().all(|effect| !effect.available));
    }

    /// Guard for the placeholder check: a normal restart is still a restart.
    #[test]
    fn a_restart_that_keeps_the_plugin_is_still_reported_as_restarted() {
        let plugin = FakePlugin::new();
        let restart_once = Arc::clone(&plugin.restart_once);
        let mut e = fake_engine(plugin);
        restart_once.store(true, Ordering::Relaxed);
        let events = e.poll();
        assert!(
            events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
            "{events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, EngineEvent::PluginRestartFailed { .. })),
            "{events:?}"
        );
    }

    /// A rebuild whose messages cannot be delivered must leave the latency bookkeeping
    /// exactly as it was: on the capacity-bail path nothing was delivered, the running
    /// chains keep their old latencies, so the stored map must keep describing them —
    /// otherwise the next rebuild or `apply_diff` computes the PDC from a corrupted map
    /// and the stems are silently misaligned (M1).
    #[test]
    fn a_rebuild_that_cannot_be_delivered_leaves_the_latency_map_untouched() {
        let plugin = FakePlugin {
            request_restart: true,
            ..FakePlugin::new()
        };
        let latency = Arc::clone(&plugin.latency);
        let mut e = fake_engine(plugin);
        assert_eq!(
            e.running.as_ref().unwrap().latencies.get(&StemId(1)),
            Some(&0),
            "the loaded chain starts without latency"
        );
        // The plugin changes its latency, which is what asks for the rebuild.
        latency.store(128, Ordering::Relaxed);
        // Fill the message ring to the brim: the rebuild's ReplaceChain cannot be pushed.
        while e.set_loop(None).is_ok() {}
        let events = e.poll();
        assert!(
            !events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
            "the rebuild claimed success although nothing was delivered: {events:?}"
        );
        let running = e.running.as_ref().unwrap();
        assert_eq!(
            running.latencies.get(&StemId(1)),
            Some(&0),
            "the latency map claims the rebuilt latency although the old chain still runs"
        );
    }

    /// On the capacity-bail path the freshly built effects must be dropped *before* their
    /// controls: a plugin instance's main half is destroyed by its control, and the
    /// drop-order contract says the audio half must already be gone by then — the
    /// graveyard mechanism exists to keep that inversion from ever happening (M2).
    #[test]
    fn a_rebuild_that_cannot_be_delivered_drops_its_effects_before_its_controls() {
        let plugin = FakePlugin {
            request_restart: true,
            ..FakePlugin::new()
        };
        let drops = Arc::clone(&plugin.drops);
        let mut e = fake_engine(plugin);
        // Fill the message ring to the brim, then trigger a rebuild that cannot be delivered.
        while e.set_loop(None).is_ok() {}
        e.poll();
        let drops = drops.lock().unwrap();
        assert!(!drops.is_empty(), "the bailed rebuild dropped nothing");
        let ids: std::collections::BTreeSet<u32> = drops.iter().map(|(id, _)| *id).collect();
        for id in ids {
            let effect_at = drops
                .iter()
                .position(|(i, kind)| *i == id && *kind == "effect")
                .unwrap_or_else(|| panic!("the effect of instance {id} was never dropped"));
            let control_at = drops
                .iter()
                .position(|(i, kind)| *i == id && *kind == "control")
                .unwrap_or_else(|| panic!("the control of instance {id} was never dropped"));
            assert!(
                effect_at < control_at,
                "the control of instance {id} was dropped before its effect: {drops:?}"
            );
        }
    }

    /// A plugin that announces a restart on every block — broken or hostile — must not
    /// keep the main thread rebuilding forever: rebuilds are bounded per slot within a
    /// window (M3). A plugin that changes its latency once is unaffected (the tests above
    /// rebuild exactly once).
    #[test]
    fn repeated_restart_requests_are_capped_so_a_flapping_plugin_cannot_rebuild_forever() {
        let plugin = FakePlugin {
            request_restart: true,
            ..FakePlugin::new()
        };
        let created = Arc::clone(&plugin.created);
        let mut e = fake_engine(plugin);
        let polls = MAX_RESTART_REBUILDS + 5;
        let mut rebuilds = 0;
        for _ in 0..polls {
            if e.poll()
                .contains(&EngineEvent::PluginRestarted { slot: SlotId(1) })
            {
                rebuilds += 1;
            }
        }
        assert_eq!(
            rebuilds, MAX_RESTART_REBUILDS,
            "restart rebuilds must be bounded within the window"
        );
        // The instance churn stopped with the rebuilds: only the bounded number was built.
        assert_eq!(
            created.lock().unwrap().len(),
            1 + MAX_RESTART_REBUILDS as usize,
            "the flapping plugin kept the engine instantiating new instances"
        );
        // The cap defers instead of dropping: the last refused request is kept pending, so
        // a legitimate change cannot be lost with it (final review Fix 1).
        {
            let budget = e
                .running
                .as_ref()
                .unwrap()
                .restart_budget
                .get(&SlotId(1))
                .expect("the flapping slot has a budget");
            assert!(
                budget.pending,
                "a refused restart must be deferred, not dropped"
            );
        }
        // And once the window allows rebuilds again, the deferred request goes through —
        // the budget refills instead of the plugin staying dead until it re-announces.
        rewind_restart_window(&mut e);
        let events = e.poll();
        assert!(
            events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
            "the deferred restart was not applied when the window reset: {events:?}"
        );
        assert_eq!(
            created.lock().unwrap().len(),
            1 + MAX_RESTART_REBUILDS as usize + 1,
            "the window reset did not resume the bounded rebuilds"
        );
    }

    /// A legitimate latency change that arrives while the budget is spent — the fourth
    /// change inside one window, as when a stepped lookahead knob is dragged — must be
    /// deferred, not dropped: the control already consumed the request, so unless the
    /// engine re-arms it, the knob stays dead until the plugin happens to announce again
    /// (Review Focus 5: a latency change is never silently wrong).
    #[test]
    fn a_latency_change_after_the_budget_is_exhausted_is_applied_once_the_window_allows() {
        let plugin = FakePlugin::new();
        let announce = Arc::clone(&plugin.restart_once);
        let created = Arc::clone(&plugin.created);
        let mut e = fake_engine(plugin);
        // Three legitimate changes in a row: each is announced once and rebuilt.
        for change in 0..MAX_RESTART_REBUILDS {
            announce.store(true, Ordering::Relaxed);
            let events = e.poll();
            assert!(
                events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
                "change {change} was not rebuilt: {events:?}"
            );
        }
        // The fourth arrives inside the same window: the budget refuses it. The request is
        // consumed by this poll, so nothing outside the engine still holds it.
        announce.store(true, Ordering::Relaxed);
        let events = e.poll();
        assert!(
            !events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
            "the cap must still hold inside the window: {events:?}"
        );
        // The window passes (simulated instead of sleeping ten seconds). No new
        // announcement arrives: the deferred request alone must produce the rebuild.
        rewind_restart_window(&mut e);
        let events = e.poll();
        assert!(
            events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
            "the refused restart was dropped instead of deferred: {events:?}"
        );
        assert_eq!(
            created.lock().unwrap().len(),
            1 + MAX_RESTART_REBUILDS as usize + 1,
            "the legitimate change after the window was never applied"
        );
    }

    /// A rebuild whose messages cannot fit into the message ring never reaches the audio
    /// thread — it must not charge the restart budget either, or three bailed attempts
    /// would exhaust the budget of a healthy plugin and its latency change would be lost
    /// (Review Focus 5).
    #[test]
    fn a_rebuild_that_bails_on_capacity_does_not_consume_the_restart_budget() {
        let plugin = FakePlugin::new();
        let announce = Arc::clone(&plugin.restart_once);
        let (mut e, backend) = fake_engine_with_backend(plugin);
        let capacity = e.running.as_ref().unwrap().messages.slots();
        // Fill the message ring to the brim: no rebuild message can be pushed.
        while e.set_loop(None).is_ok() {}
        assert_eq!(
            e.running.as_ref().unwrap().messages.slots(),
            0,
            "the message ring must be full for this test"
        );
        // More attempts than the whole budget: every one bails on capacity.
        for attempt in 0..MAX_RESTART_REBUILDS + 1 {
            announce.store(true, Ordering::Relaxed);
            let events = e.poll();
            assert!(
                !events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
                "attempt {attempt} claimed success although nothing was delivered: {events:?}"
            );
        }
        assert_eq!(
            e.running.as_ref().unwrap().restart_budget[&SlotId(1)].rebuilt,
            0,
            "bailed attempts consumed the restart budget"
        );
        // The audio callback drains the ring; the next attempt must go through — it could
        // only be refused if the bails had spent the budget.
        assert!(
            wait_until(|| {
                backend.drive(256);
                e.running.as_ref().unwrap().messages.slots() == capacity
            }),
            "the message ring never drained"
        );
        announce.store(true, Ordering::Relaxed);
        let events = e.poll();
        assert!(
            events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
            "the restart after the ring drained was refused although the bails must not \
             consume the budget: {events:?}"
        );
    }

    /// Simulates [`RESTART_WINDOW`] having passed for slot 1, so the tests do not sleep
    /// ten seconds to watch a window-based budget reset.
    fn rewind_restart_window(e: &mut NativeEngine<FakeBackend>) {
        let running = e.running.as_mut().expect("a graph is loaded");
        let budget = running
            .restart_budget
            .get_mut(&SlotId(1))
            .expect("the restarted slot has a budget");
        budget.window = Instant::now() - RESTART_WINDOW;
    }

    /// A plugin that cannot be snapshotted must carry its parameter values over by
    /// *module-qualified* keys: two parameters with the same display name in different
    /// groups (the CLAP modules — `EffectParam.module`, final review L-3) are distinct
    /// parameters, and a plain display-name key would collapse them into whichever the
    /// iteration reached last, binding saved values to the wrong parameter.
    #[test]
    fn carried_parameters_are_keyed_by_module_and_name() {
        let plugin = FakePlugin {
            save_state: Err("the plugin cannot save its state".to_owned()),
            params: vec![
                restart_fakes::effect_param_in("Amp", "Amount", 0.25),
                restart_fakes::effect_param_in("Env", "Amount", 0.75),
                restart_fakes::effect_param("Amount", 0.5),
            ],
            request_restart: true,
            ..FakePlugin::new()
        };
        let created = Arc::clone(&plugin.created);
        let mut e = fake_engine(plugin);
        assert!(
            e.poll()
                .contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
            "the slot must be rebuilt for its values to carry over"
        );
        let created = created.lock().unwrap();
        let rebuilt = &created[1];
        assert_eq!(
            rebuilt.params.len(),
            3,
            "same-name parameters collided in the slot map: {:?}",
            rebuilt.params
        );
        assert_eq!(
            rebuilt.params.get("Amp/Amount"),
            Some(&0.25),
            "the Amp/Amount value was not keyed by module+name: {:?}",
            rebuilt.params
        );
        assert_eq!(
            rebuilt.params.get("Env/Amount"),
            Some(&0.75),
            "the Env/Amount value was not keyed by module+name: {:?}",
            rebuilt.params
        );
        assert_eq!(
            rebuilt.params.get("Amount"),
            Some(&0.5),
            "a top-level parameter keeps its plain display name as the key: {:?}",
            rebuilt.params
        );
    }

    /// A lost device must not revert the plugins: recovery restarts them from what they
    /// hold now (review finding I1). The fake plugin's `save_state` answers `[42]`; the
    /// load-time spec carries no state, so only a snapshot can put `[42]` into the rebuild.
    #[test]
    fn device_recovery_restarts_plugins_from_their_current_state() {
        let plugin = FakePlugin {
            save_state: Ok(vec![42]),
            ..FakePlugin::new()
        };
        let created = Arc::clone(&plugin.created);
        let (mut e, backend) = fake_engine_with_backend(plugin);
        backend.lose_device();
        let events = e.poll();
        assert!(events.contains(&EngineEvent::DeviceLost), "{events:?}");
        // The recovery is not part of the poll: the app asks for it separately.
        let events = e.recover_device();
        assert!(
            events
                .iter()
                .any(|ev| matches!(ev, EngineEvent::DeviceRecovered { .. })),
            "{events:?}"
        );
        let created = created.lock().unwrap();
        assert_eq!(created.len(), 2, "recovery did not rebuild the plugin");
        assert_eq!(
            created[1].state,
            Some(EffectState::new(vec![42])),
            "the recovered plugin was built from the load-time spec, not its current state"
        );
    }

    /// A plugin that cannot save its state carries its current parameter values instead,
    /// as in a restart rebuild (M4).
    #[test]
    fn device_recovery_carries_parameters_when_the_plugin_cannot_snapshot() {
        let plugin = FakePlugin {
            save_state: Err("the plugin cannot save its state".to_owned()),
            params: vec![restart_fakes::effect_param("Gain", 0.75)],
            ..FakePlugin::new()
        };
        let created = Arc::clone(&plugin.created);
        let (mut e, backend) = fake_engine_with_backend(plugin);
        backend.lose_device();
        e.poll();
        e.recover_device();
        let created = created.lock().unwrap();
        assert_eq!(created.len(), 2);
        assert!(created[1].state.is_none());
        assert_eq!(
            created[1].params.get("Gain"),
            Some(&0.75_f32),
            "{created:?}"
        );
    }

    /// Guard (green before the fix too): the snapshot must go into the *instances* only.
    /// If recovery stored it as `running.spec`, a caller resending its unchanged spec would
    /// see every plugin slot as changed and reset every plugin.
    #[test]
    fn a_load_of_the_unchanged_spec_after_recovery_does_not_rebuild_plugins() {
        let plugin = FakePlugin {
            save_state: Ok(vec![42]),
            ..FakePlugin::new()
        };
        let created = Arc::clone(&plugin.created);
        let (mut e, backend) = fake_engine_with_backend(plugin);
        let caller_spec = e.running.as_ref().unwrap().spec.clone();
        backend.lose_device();
        e.poll();
        e.recover_device();
        assert_eq!(created.lock().unwrap().len(), 2);
        e.load(&caller_spec).unwrap();
        assert_eq!(
            created.lock().unwrap().len(),
            2,
            "an unchanged spec rebuilt the plugin after recovery"
        );
    }

    #[test]
    fn leaked_objects_are_logged_only_when_the_count_changes() {
        assert!(!should_log_leaked(0, 0));
        assert!(should_log_leaked(2, 0));
        assert!(!should_log_leaked(2, 2));
        assert!(should_log_leaked(3, 2));
    }

    #[test]
    fn plays_through_the_device_callback_at_the_project_rate() {
        let backend = FakeBackend::new(vec![44_100, 48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.2; 200_000])],
            backend.clone(),
        );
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
            m.insert(
                infamous_domain::CacheKey("a".into()),
                Channels::Mono,
                SampleRate(44_100),
                tone,
            );
            Arc::new(m)
        };
        let mut e = NativeEngine::new(
            EngineConfig::default(),
            Arc::new(EffectRegistry::with_builtin()),
            o,
            backend.clone(),
        );
        e.load(&spec).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 480);
        backend.drive(4_800);
        let mut left: Vec<f32> = Vec::new();
        for _ in 0..100 {
            left.extend(backend.drive(480).iter().step_by(2));
        }
        let crossings = left
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        assert!((997..=1_003).contains(&crossings), "crossings {crossings}");
        assert!(e.health().resampling);
        assert_eq!(backend.opened_requests()[0].sample_rate, 48_000);
    }

    #[test]
    fn device_loss_emits_an_event_and_recovers_on_the_default_device() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.2; 400_000])],
            backend.clone(),
        );
        e.load(&one_stem(400_000)).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        backend.drive(2_560);
        let before = e.health().position.0;
        backend.lose_device();
        // The poll only reports the loss: the recovery waits for the app to ask for it,
        // because opening the device again takes as long as the device needs.
        let events = e.poll();
        assert!(events.contains(&EngineEvent::DeviceLost), "{events:?}");
        assert!(
            !events
                .iter()
                .any(|ev| matches!(ev, EngineEvent::DeviceRecovered { .. })),
            "the poll recovered the device: {events:?}"
        );
        assert_eq!(
            backend.opened_requests().len(),
            1,
            "the device was opened again"
        );
        let events = e.recover_device();
        assert!(
            events
                .iter()
                .any(|ev| matches!(ev, EngineEvent::DeviceRecovered { .. })),
            "{events:?}"
        );
        assert_eq!(backend.opened_requests().len(), 2);
        drive_until_sound(&backend, 256);
        assert!(e.health().position.0 >= before.saturating_sub(1_000));
    }

    /// The loss is reported once, not on every poll: the app would show the warning over
    /// and over while it waits for the recovery.
    #[test]
    fn a_lost_device_is_reported_once_while_the_recovery_waits() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.2; 50_000])],
            backend.clone(),
        );
        e.load(&one_stem(50_000)).unwrap();
        backend.lose_device();
        assert!(e.poll().contains(&EngineEvent::DeviceLost));
        assert!(!e.poll().contains(&EngineEvent::DeviceLost));
    }

    #[test]
    fn a_failed_recovery_is_reported_not_panicked() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.2; 50_000])],
            backend.clone(),
        );
        e.load(&one_stem(50_000)).unwrap();
        backend.refuse_next_open();
        backend.lose_device();
        let events = e.poll();
        assert!(events.contains(&EngineEvent::DeviceLost));
        let events = e.recover_device();
        assert!(
            events
                .iter()
                .any(|ev| matches!(ev, EngineEvent::RecoveryFailed(_))),
            "{events:?}"
        );
    }

    #[test]
    fn telemetry_reports_playhead_and_peaks_and_resets_the_peaks() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Stereo, sine(440.0, 0.5, 96_000))],
            backend.clone(),
        );
        let telemetry = e.telemetry();
        let idle = telemetry.snapshot();
        assert!(!idle.health.playing && idle.stems.is_empty());
        e.load(&graph(vec![stem(1, "a", Channels::Stereo, 48_000)]))
            .unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        let snap = telemetry.snapshot();
        assert!(snap.health.playing);
        assert_eq!(snap.stems.len(), 1);
        assert_eq!(snap.stems[0].0, StemId(1));
        assert!(snap.stems[0].1.left > 0.2, "{:?}", snap.stems[0].1);
        assert!(
            snap.master.left > 0.2 && snap.master.left <= 1.0,
            "{:?}",
            snap.master
        );
        e.pause().unwrap();
        backend.drive(256);
        backend.drive(256);
        let _ = telemetry.snapshot();
        let quiet = telemetry.snapshot();
        assert_eq!(quiet.master, Peak::default());
    }

    #[test]
    fn the_telemetry_handle_survives_a_project_rate_change() {
        let backend = FakeBackend::new(vec![48_000, 44_100], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.3; 100_000])],
            backend.clone(),
        );
        let telemetry = e.telemetry();
        e.load(&graph(vec![stem(1, "a", Channels::Mono, 40_000)]))
            .unwrap();
        let mut other = graph(vec![stem(1, "a", Channels::Mono, 40_000)]);
        other.sample_rate = SampleRate(44_100);
        e.load(&other).unwrap();
        assert_eq!(telemetry.snapshot().health.sample_rate, SampleRate(44_100));
    }

    #[test]
    fn the_telemetry_handle_agrees_with_the_engines_own_health() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.2; 100_000])],
            backend.clone(),
        );
        let telemetry = e.telemetry();
        e.load(&graph(vec![stem(1, "a", Channels::Mono, 50_000)]))
            .unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        // A poll is what mirrors the plugin failure count into the shared values.
        let _ = e.poll();
        assert_eq!(telemetry.snapshot().health, e.health());
    }

    #[test]
    fn poll_notices_translates_every_engine_event() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.2; 100_000])],
            backend.clone(),
        );
        e.load(&graph(vec![stem(1, "a", Channels::Mono, 50_000)]))
            .unwrap();
        e.play().unwrap();
        backend.lose_device();
        let notices = AudioEngine::poll_notices(&mut e);
        assert!(notices.contains(&EngineNotice::DeviceLost), "{notices:?}");
        assert!(
            AudioEngine::poll_notices(&mut e)
                .iter()
                .all(|n| *n != EngineNotice::DeviceLost),
            "each notice is delivered once"
        );
    }

    #[test]
    fn a_second_load_changes_the_running_graph_live() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![
                ("a", Channels::Mono, vec![0.1; 400_000]),
                ("b", Channels::Mono, vec![0.2; 400_000]),
            ],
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
            state: None,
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
        assert!(wait_until(
            || (backend.drive(256)[2 * 255] - 0.05).abs() < 1e-3
        ));
    }

    #[test]
    fn an_invalid_graph_is_rejected_and_playback_continues() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.2; 200_000])],
            backend.clone(),
        );
        e.load(&one_stem(200_000)).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        let mut bad = one_stem(200_000);
        bad.stems[0].insert_slots = vec![EffectSlot {
            id: SlotId(9),
            kind: EffectKind("does-not-exist".into()),
            bypassed: false,
            state: None,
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

    #[test]
    fn a_failed_reopen_on_load_leaves_no_stale_state() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.2; 400_000])],
            backend.clone(),
        );
        e.load(&one_stem(400_000)).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        // The reopen will fail — but only after the old stream has already been closed.
        backend.refuse_next_open();
        // A different rate forces the full-restart path that goes through `start`.
        let mut other = one_stem(400_000);
        other.sample_rate = SampleRate(44_100);
        assert!(e.load(&other).is_err());
        // No stale `Running` is left behind: the honest state is "nothing loaded".
        let h = e.health();
        assert!(!h.playing, "playing {}", h.playing);
        assert_eq!(h.position, FrameCount(0));
        // A retried load takes the full-restart branch; the transport starts fresh (paused).
        e.load(&one_stem(400_000)).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
    }

    #[test]
    fn a_layout_change_replaces_the_stem_without_a_click() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        // The same ramp on both sides of the swap: a mono source, then a stereo source whose
        // two channels carry identical content — so the expected output is unchanged.
        let ramp = ramp_signal(200_000);
        let stereo: Vec<f32> = ramp.iter().flat_map(|&v| [v, v]).collect();
        let mut e = engine(
            vec![("m", Channels::Mono, ramp), ("s", Channels::Stereo, stereo)],
            backend.clone(),
        );
        let mut spec = graph(vec![stem(1, "m", Channels::Mono, 200_000)]);
        e.load(&spec).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        // Swap late enough that a level discontinuity would be audible (ramp level ≥ 0.03).
        assert!(wait_until(|| {
            backend.drive(256);
            e.health().position.0 > 30_000
        }));
        spec.stems[0] = stem(1, "s", Channels::Stereo, 200_000);
        e.load(&spec).unwrap();
        // The layout change takes the RemoveStem + AddStem path: the old voice fades out
        // immediately, and the new one (a fresh stream that must first sync to the transport)
        // starts its 240-frame fade-in only once its stream can deliver. The ramp advances
        // 1e-6 per frame and each voice's level ramps over 240 frames, so a click — a jump
        // of the signal level — would sit far above this bound.
        let mut window: Vec<f32> = Vec::new();
        for _ in 0..40 {
            window.extend(backend.drive(256));
        }
        let left: Vec<f32> = window.iter().step_by(2).copied().collect();
        let right: Vec<f32> = window.iter().skip(1).step_by(2).copied().collect();
        let step = max_step(&left).max(max_step(&right));
        // Measured 0.00013 post-fix (the 0.031 signal over a 240-frame ramp); pre-fix the
        // new stem entered at full level: a step of 0.031.
        assert!(step < 0.005, "step {step}");
        // The stereo stem lands: both channels keep playing the same content (the compensated
        // mono level equals the W3C balance pass-through of the stereo stem at pan 0).
        let tail = left.len() - 512;
        for i in tail..left.len() {
            assert!((left[i] - right[i]).abs() < 1e-6, "channel mismatch at {i}");
            assert!(left[i] > 0.0, "tail went silent at {i}");
        }
    }

    fn max_step(channel: &[f32]) -> f32 {
        channel
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0_f32, f32::max)
    }

    #[test]
    fn a_stream_backed_stem_added_while_playing_fades_in_without_a_click() {
        // Task 9's add-stem test with a prefetch-stream input instead of `DirectInput` — the
        // live engine's `apply_diff` shape: the stream must sync to the transport before the
        // level ramps, or the stem enters at full level (a step of its whole amplitude).
        let registry = EffectRegistry::with_builtin();
        let opener: Arc<dyn SourceOpener> = Arc::new(opener(vec![
            ("a", Channels::Mono, vec![0.1; 200_000]),
            ("b", Channels::Mono, vec![0.2; 200_000]),
        ]));
        let prefetcher = Prefetcher::new(2);
        let (mut messages, message_rx) = message_ring(64);
        let (retire_tx, _retired) = queue::<Retired>(64);
        let shared = Arc::new(Shared::default());
        let spec = graph(vec![stem(1, "a", Channels::Mono, 200_000)]);
        let mut live = build_live(
            &spec,
            &registry,
            &opener,
            &prefetcher,
            96_000,
            message_rx,
            Arc::clone(&shared),
        )
        .unwrap()
        .with_retirer(Retirer::new(retire_tx));
        let mut out = vec![0.0_f32; 512];
        assert!(messages.push(Message::Play).is_ok());
        assert!(wait_until(|| {
            live.process(&mut out, 256);
            out.iter().any(|v| *v != 0.0)
        }));
        // Advance the transport, so the added stem's stream must sync to a non-zero position.
        for _ in 0..120 {
            live.process(&mut out, 256);
        }
        // The second stem's voice, built exactly like `apply_diff` builds one — stream-backed.
        let spec_b = stem(2, "b", Channels::Mono, 200_000);
        let ctx = CompileContext {
            registry: &registry,
            max_block: 4_096,
            ramp_frames: 240,
            controls: ControlSink::default(),
        };
        let chain = stem_chain(&spec_b, &ctx, RATE).unwrap();
        let reader = opener.open(&spec_b.source).unwrap();
        let input = open_stream(&prefetcher, reader, 96_000);
        let voice =
            Voice::new(&spec_b, true, Box::new(input), chain, true, 4_096, 240).with_fade_in();
        assert!(
            messages
                .push(Message::AddStem {
                    voice: Box::new(voice),
                    mix: spec_b.mix,
                })
                .is_ok()
        );
        let mut window: Vec<f32> = Vec::new();
        for _ in 0..40 {
            live.process(&mut out, 256);
            window.extend_from_slice(&out);
        }
        let left: Vec<f32> = window.iter().step_by(2).copied().collect();
        let step = max_step(&left);
        // Both signals are constant, so every step comes from the new stem's entry: a full
        // level jump (0.2) would be ten times this bound; the 240-frame ramp steps 0.0008
        // (measured 0.000833 post-fix; 0.20000002 pre-fix, the stem entering at full level).
        assert!(step < 0.02, "step {step}");
        // The added stem becomes audible on top of the constant 0.1 at its full 0.2 level.
        let last = left[left.len() - 1];
        assert!((last - 0.3).abs() < 1e-4, "{last}");
    }

    #[test]
    fn add_then_remove_before_ready_leaves_no_ghost_stem() {
        // A stem added live and removed again before its fresh stream can buffer must be
        // swept — not fade in later and mix at full level forever (the removed-while-pending
        // ghost). gap 0/1 remove it before the stream is ready (swept at parked silence);
        // gap 2 is the ghost window (readiness lands on the removal block itself); gap 3
        // removes it after the fade-in began (a normal ramp-down).
        for gap in [0, 1, 2, 3] {
            let backend = FakeBackend::new(vec![48_000], 48_000);
            let mut e = engine(
                vec![
                    ("a", Channels::Mono, vec![0.1; 200_000]),
                    ("b", Channels::Mono, vec![0.2; 200_000]),
                ],
                backend.clone(),
            );
            let mut spec = graph(vec![stem(1, "a", Channels::Mono, 200_000)]);
            e.load(&spec).unwrap();
            e.play().unwrap();
            drive_until_sound(&backend, 256);
            // Add stem b live…
            spec.stems.push(stem(2, "b", Channels::Mono, 200_000));
            e.load(&spec).unwrap();
            // …and remove it again before its stream can buffer MIN_FILL_FRAMES.
            for _ in 0..gap {
                backend.drive(256);
            }
            spec.stems.truncate(1);
            e.load(&spec).unwrap();
            // Drain; only stem a (0.1) may remain — a ghost stem would mix at 0.3 forever.
            for _ in 0..60 {
                backend.drive(256);
            }
            let out = backend.drive(256);
            for v in &out[out.len() - 4..] {
                assert!(
                    (v - 0.1).abs() < 1e-6,
                    "gap {gap}: ghost stem still audible: {v}"
                );
            }
        }
    }

    #[test]
    fn the_resampled_callback_never_allocates() {
        use assert_no_alloc::assert_no_alloc;
        // End to end over the fake: the device only offers 44.1 kHz, so the project rate is
        // converted by the output resampler.
        let backend = FakeBackend::new(vec![44_100], 44_100);
        let sources = vec![("a", Channels::Mono, vec![0.2; 200_000])];
        let mut e = engine(sources.clone(), backend.clone());
        e.load(&one_stem(200_000)).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 480);
        assert!(e.health().resampling);
        // `FakeBackend::drive` allocates its own output Vec on the calling thread, which the
        // guard would flag as the fake's, not the callback's — and `drive`'s signature is
        // fixed. So run the engine's own resampled callback (built exactly as `start` builds
        // it) over a pre-allocated buffer instead.
        let registry = EffectRegistry::with_builtin();
        let opener: Arc<dyn SourceOpener> = Arc::new(opener(sources));
        let prefetcher = Prefetcher::new(2);
        let (mut messages, message_rx) = message_ring(64);
        let (retire_tx, _retired) = queue::<Retired>(64);
        let shared = Arc::new(Shared::default());
        let spec = one_stem(200_000);
        let live = build_live(
            &spec,
            &registry,
            &opener,
            &prefetcher,
            96_000,
            message_rx,
            Arc::clone(&shared),
        )
        .unwrap()
        .with_retirer(Retirer::new(retire_tx));
        let mut callback =
            NativeEngine::<FakeBackend>::callback(live, shared, 48_000, 44_100).unwrap();
        assert!(messages.push(Message::Play).is_ok());
        let mut out = vec![0.0_f32; 960];
        // Warm-up outside the guard until the stream has filled and the fade-in is audible.
        assert!(wait_until(|| {
            callback(&mut out);
            out.iter().any(|v| *v != 0.0)
        }));
        assert_no_alloc(|| {
            for _ in 0..10 {
                callback(&mut out);
            }
        });
    }

    #[test]
    fn a_project_rate_change_resumes_at_the_same_time_position() {
        let backend = FakeBackend::new(vec![44_100, 48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.2; 1_200_000])],
            backend.clone(),
        );
        let mut at_44k = one_stem(1_200_000);
        at_44k.sample_rate = SampleRate(44_100);
        e.load(&at_44k).unwrap();
        e.set_loop(Some(
            LoopRegion::new(FrameCount(441_000), FrameCount(882_000)).unwrap(),
        ))
        .unwrap();
        e.seek(FrameCount(441_000)).unwrap();
        backend.drive(256);
        assert_eq!(
            e.running
                .as_ref()
                .unwrap()
                .shared
                .position
                .load(Ordering::Relaxed),
            441_000
        );

        e.load(&one_stem(1_200_000)).unwrap(); // 48 kHz
        backend.drive(256);

        let running = e.running.as_ref().unwrap();
        assert_eq!(running.shared.position.load(Ordering::Relaxed), 480_000);
        assert_eq!(running.loop_region, Some((480_000, 960_000)));
    }

    /// Adds the number of frames processed so far (times 1e-6) to the signal: its state is
    /// audible, so a reset shows up as the output dropping back towards zero.
    struct FrameCounter(usize);

    impl infamous_dsp::AudioEffect for FrameCounter {
        fn channel_support(&self) -> infamous_dsp::ChannelSupport {
            infamous_dsp::ChannelSupport::Either
        }
        fn reset(&mut self) {
            self.0 = 0;
        }
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            let frames = channels.first().map_or(0, |c| c.len());
            for channel in channels.iter_mut() {
                for (i, sample) in channel.iter_mut().enumerate() {
                    *sample += (self.0 + i) as f32 * 1e-6;
                }
            }
            self.0 += frames;
        }
    }

    /// A fixed 64-frame latency that passes the signal through.
    struct Latent64(infamous_dsp::DelayLine);

    impl infamous_dsp::AudioEffect for Latent64 {
        fn channel_support(&self) -> infamous_dsp::ChannelSupport {
            infamous_dsp::ChannelSupport::StereoOnly
        }
        fn latency(&self) -> u32 {
            64
        }
        fn reset(&mut self) {
            self.0.reset();
        }
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            if let Some(left) = channels.first_mut() {
                self.0.process(left);
            }
        }
    }

    fn effect_slot(id: u32, kind: &str) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind(kind.into()),
            bypassed: false,
            state: None,
            params: std::collections::BTreeMap::new(),
        }
    }

    #[test]
    fn a_compensation_only_change_keeps_the_effect_state() {
        let mut registry = EffectRegistry::with_builtin();
        registry.register(
            "counter",
            Box::new(|_, _| Ok(Box::new(FrameCounter(0)) as Box<dyn infamous_dsp::AudioEffect>)),
        );
        registry.register(
            "latent64",
            Box::new(|_, _| {
                Ok(Box::new(Latent64(infamous_dsp::DelayLine::new(64)))
                    as Box<dyn infamous_dsp::AudioEffect>)
            }),
        );
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let opener: Arc<dyn SourceOpener> = Arc::new(opener(vec![
            ("a", Channels::Mono, vec![0.0; 400_000]),
            ("b", Channels::Mono, vec![0.0; 400_000]),
        ]));
        let mut e = NativeEngine::new(
            EngineConfig::default(),
            Arc::new(registry),
            opener,
            backend.clone(),
        );
        let mut counted = stem(1, "a", Channels::Mono, 400_000);
        counted.insert_slots = vec![effect_slot(1, "counter")];
        let mut spec = graph(vec![counted, stem(2, "b", Channels::Mono, 400_000)]);
        e.load(&spec).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        let mut before = Vec::new();
        for _ in 0..100 {
            before = backend.drive(256);
        }
        let level_before = before[2 * 255];

        // Stem 2 gains latency, so stem 1's compensation changes; its effects do not.
        spec.stems[1].insert_slots = vec![effect_slot(2, "latent64")];
        e.load(&spec).unwrap();
        let mut after = Vec::new();
        for _ in 0..20 {
            after.extend(backend.drive(256).iter().step_by(2).copied());
        }
        // The delay shift itself leaves a short gap; the counter, if kept, keeps climbing.
        let level_after = after[after.len() - 1];
        assert!(
            level_after > level_before,
            "effect state was reset: {level_after} after {level_before}"
        );
    }

    fn failing_engine(backend: &FakeBackend) -> NativeEngine<FakeBackend> {
        let inner = opener(vec![("a", Channels::Mono, vec![0.2; 50_000])]);
        NativeEngine::new(
            EngineConfig::default(),
            Arc::new(EffectRegistry::with_builtin()),
            Arc::new(FailingOpener {
                inner,
                fail_from: 2_000,
            }),
            backend.clone(),
        )
    }

    #[test]
    fn poll_reports_source_read_errors_once() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = failing_engine(&backend);
        e.load(&one_stem(50_000)).unwrap();
        e.play().unwrap();
        let mut reported = 0;
        assert!(wait_until(|| {
            backend.drive(256);
            reported += e
                .poll()
                .iter()
                .filter_map(|event| match event {
                    EngineEvent::SourceReadErrors(n) => Some(*n),
                    _ => None,
                })
                .sum::<u64>();
            reported > 0
        }));
        // Already reported: a poll without new errors stays quiet about them.
        let again = e.poll();
        assert!(
            !again
                .iter()
                .any(|event| matches!(event, EngineEvent::SourceReadErrors(_))),
            "{again:?}"
        );
    }

    #[test]
    fn health_reports_the_read_errors() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = failing_engine(&backend);
        assert_eq!(e.health().read_errors, 0);
        e.load(&one_stem(50_000)).unwrap();
        e.play().unwrap();
        assert!(wait_until(|| {
            backend.drive(256);
            e.health().read_errors > 0
        }));
    }

    #[test]
    fn resume_state_rescales_through_seconds() {
        let from = SampleRate(44_100);
        let to = SampleRate(48_000);
        assert_eq!(
            rescale_resume((441_000, true, Some((44_100, 88_200))), from, to),
            (480_000, true, Some((48_000, 96_000)))
        );
        assert_eq!(rescale_resume((0, false, None), from, to), (0, false, None));
        // A one-frame loop must not collapse into an empty one when the rate shrinks.
        for start in 0..1_000 {
            let resume = (0, false, Some((start, start + 1)));
            let (_, _, region) = rescale_resume(resume, to, from);
            let (new_start, new_end) = region.unwrap();
            assert!(new_end > new_start, "{start}: {new_start}..{new_end}");
        }
        assert_eq!(
            rescale_resume((480_000, false, None), to, from),
            (441_000, false, None)
        );
    }

    // --- Plugin values against a graph load ---------------------------------------------
    //
    // A plugin owns its values once it runs: `params` and `state` are the values its
    // instance was *built* with, and the app moves them with `set_effect_param`. A load
    // must therefore not compile the chain again just because those values differ — that
    // would restart the plugin and glitch the audio. Everything else about a slot (its
    // id, its kind, the bypass flag, its place in the chain) still decides.

    /// A plugin slot: its kind names a CLAP plugin, so `EffectKind::plugin_id` finds it.
    fn clap_slot(id: u32, plugin: &str, params: &[(&str, f32)]) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind::clap(&PluginId(plugin.to_owned())),
            bypassed: false,
            state: None,
            params: params.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
        }
    }

    /// One stem whose insert chain holds `slots`.
    fn stem_with(slots: Vec<EffectSlot>) -> StemSpec {
        let mut s = stem(1, "a", Channels::Mono, 1_000);
        s.insert_slots = slots;
        s
    }

    #[test]
    fn plugin_slots_that_differ_only_in_values_count_as_the_same_chain() {
        let a = stem_with(vec![clap_slot(1, "com.example.fake", &[("Gain", 0.1)])]);
        let mut changed = clap_slot(1, "com.example.fake", &[("Gain", 0.9)]);
        changed.state = Some(EffectState::new(vec![1, 2, 3]));
        let b = stem_with(vec![changed]);
        assert!(same_effects(&a, &b));
    }

    #[test]
    fn a_plugin_slot_that_is_bypassed_added_or_re_kinded_is_a_different_chain() {
        let base = stem_with(vec![clap_slot(1, "com.example.fake", &[])]);
        let mut bypassed = base.clone();
        bypassed.insert_slots[0].bypassed = true;
        assert!(!same_effects(&base, &bypassed));
        assert!(!same_effects(
            &base,
            &stem_with(vec![
                clap_slot(1, "com.example.fake", &[]),
                clap_slot(2, "com.example.fake", &[])
            ])
        ));
        let mut other_kind = base.clone();
        other_kind.insert_slots[0].kind = EffectKind::clap(&PluginId("com.example.other".into()));
        assert!(!same_effects(&base, &other_kind));
    }

    #[test]
    fn built_in_effects_still_compare_their_construction_parameters() {
        let slot = |db: f32| EffectSlot {
            id: SlotId(1),
            kind: EffectKind("gain".into()),
            bypassed: false,
            state: None,
            params: std::collections::BTreeMap::from([("db".to_owned(), db)]),
        };
        assert!(same_effects(
            &stem_with(vec![slot(1.0)]),
            &stem_with(vec![slot(1.0)])
        ));
        assert!(!same_effects(
            &stem_with(vec![slot(1.0)]),
            &stem_with(vec![slot(2.0)])
        ));
    }

    /// An engine over one mono stem whose insert chain holds two plugin slots: slot 1 is
    /// the one under test, slot 2 is the witness that shows whether the chain was compiled
    /// again. The resolver is registered under the `clap:` prefix, so the slots are plugin
    /// slots (`EffectKind::plugin_id`).
    ///
    /// Both slots hold the *same* plugin: only their ids and their order tell them apart,
    /// so a comparison that looked at the kinds alone would mistake a move for the same
    /// chain.
    fn fake_clap_engine(plugin: FakePlugin) -> (NativeEngine<FakeBackend>, GraphSpec) {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let opener: Arc<dyn SourceOpener> =
            Arc::new(opener(vec![("a", Channels::Mono, vec![0.2; 10_000])]));
        let mut registry = EffectRegistry::with_builtin();
        registry.register_resolver(CLAP_KIND_PREFIX, Arc::new(FakeResolver(plugin)));
        let mut e = NativeEngine::new(
            EngineConfig::default(),
            Arc::new(registry),
            opener,
            backend.clone(),
        );
        let mut spec = one_stem(10_000);
        spec.stems[0].insert_slots = vec![
            clap_slot(1, "com.example.fake", &[]),
            clap_slot(2, "com.example.fake", &[]),
        ];
        e.load(&spec).unwrap();
        (e, spec)
    }

    /// How often the plugin of `slot` was created.
    fn creations(created: &Arc<std::sync::Mutex<Vec<EffectSlot>>>, slot: SlotId) -> usize {
        created
            .lock()
            .unwrap()
            .iter()
            .filter(|entry| entry.id == slot)
            .count()
    }

    /// A graph load must not restart a running plugin just because its values changed.
    #[test]
    fn a_second_load_with_new_plugin_values_does_not_rebuild_the_plugin() {
        let plugin = FakePlugin::new();
        let created = Arc::clone(&plugin.created);
        let (mut e, spec) = fake_clap_engine(plugin);
        assert_eq!(creations(&created, SlotId(1)), 1, "the plugin was created");

        let mut changed = spec.clone();
        changed.stems[0].insert_slots[0]
            .params
            .insert("Gain".into(), 0.9);
        e.load(&changed).unwrap();
        assert_eq!(
            creations(&created, SlotId(1)),
            1,
            "the plugin was rebuilt because its values changed"
        );

        changed.stems[0].insert_slots[0].state = Some(EffectState::new(vec![1, 2, 3]));
        e.load(&changed).unwrap();
        assert_eq!(
            creations(&created, SlotId(1)),
            1,
            "the plugin was rebuilt because its state changed"
        );
    }

    /// Only the values are ignored: a slot that is bypassed, added, removed or re-kinded
    /// still compiles its chain again.
    #[test]
    fn a_bypassed_added_removed_or_re_kinded_plugin_slot_rebuilds_the_chain() {
        let plugin = FakePlugin::new();
        let created = Arc::clone(&plugin.created);
        let (mut e, spec) = fake_clap_engine(plugin);
        // The witness plugin is created again whenever the chain is compiled again.
        let witness = SlotId(2);
        assert_eq!(creations(&created, witness), 1, "the witness was created");

        let mut bypassed = spec.clone();
        bypassed.stems[0].insert_slots[0].bypassed = true;
        e.load(&bypassed).unwrap();
        assert_eq!(
            creations(&created, witness),
            2,
            "a bypass does not rebuild the chain"
        );

        let mut added = spec.clone();
        added.stems[0]
            .insert_slots
            .push(clap_slot(3, "com.example.third", &[]));
        e.load(&added).unwrap();
        assert_eq!(
            creations(&created, witness),
            3,
            "an added slot does not rebuild the chain"
        );

        let mut removed = spec.clone();
        removed.stems[0].insert_slots.remove(0);
        e.load(&removed).unwrap();
        assert_eq!(
            creations(&created, witness),
            4,
            "a removed slot does not rebuild the chain"
        );

        let mut re_kinded = spec.clone();
        re_kinded.stems[0].insert_slots[0].kind =
            EffectKind::clap(&PluginId("com.example.other".into()));
        e.load(&re_kinded).unwrap();
        assert_eq!(
            creations(&created, witness),
            5,
            "a re-kinded slot does not rebuild the chain"
        );
    }

    /// A chain whose slots were *moved* is a different chain: the plugins sit in another
    /// order now, so the chain has to be compiled again. A comparison that looked at the
    /// kinds and the flags alone would miss the move and leave the old order playing.
    #[test]
    fn a_reordered_plugin_chain_is_rebuilt() {
        let plugin = FakePlugin::new();
        let created = Arc::clone(&plugin.created);
        let (mut e, spec) = fake_clap_engine(plugin);
        // The witness plugin is created again whenever the chain is compiled again.
        let witness = SlotId(2);
        assert_eq!(creations(&created, witness), 1, "the witness was created");

        let mut reordered = spec.clone();
        reordered.stems[0].insert_slots.swap(0, 1);
        assert!(
            !same_effects(&spec.stems[0], &reordered.stems[0]),
            "a moved slot must be a different chain"
        );
        e.load(&reordered).unwrap();
        assert_eq!(
            creations(&created, witness),
            2,
            "a reordered chain is not rebuilt"
        );
    }

    /// The master chain is compared the same way: a plugin's values alone must not restart
    /// it either.
    #[test]
    fn a_second_load_with_new_master_plugin_values_does_not_rebuild_the_master_chain() {
        let plugin = FakePlugin::new();
        let created = Arc::clone(&plugin.created);
        let (mut e, mut spec) = fake_clap_engine(plugin);
        spec.master.slots = vec![
            clap_slot(3, "com.example.master", &[]),
            clap_slot(4, "com.example.master", &[]),
        ];
        e.load(&spec).unwrap();
        let witness = SlotId(4);
        let before = creations(&created, witness);
        assert_eq!(before, 1, "the master plugin was created");

        let mut changed = spec.clone();
        changed.master.slots[0].params.insert("Gain".into(), 0.9);
        e.load(&changed).unwrap();
        assert_eq!(
            creations(&created, witness),
            before,
            "the master chain was rebuilt because its plugin's values changed"
        );

        // A bypass is not a value: the master chain is compiled again.
        let mut bypassed = changed.clone();
        bypassed.master.slots[0].bypassed = true;
        e.load(&bypassed).unwrap();
        assert_eq!(
            creations(&created, witness),
            before + 1,
            "a bypass does not rebuild the master chain"
        );
    }

    // --- A new project against a running one ---------------------------------------------
    //
    // The slot and stem ids are per-project counters, so two projects collide: project A
    // and project B both have a `SlotId(1)`. A load of B's graph while A's graph still
    // runs therefore sees the same id, the same kind and the same bypass flag — and for a
    // plugin slot the values are ignored on purpose (the plugin owns them once it runs).
    // The engine would keep A's running instance, and B would play with A's parameter
    // values and A's plugin state.

    /// Like [`fake_clap_engine`], but the fake device is handed back as well: the test
    /// drives it, so the audio thread lets go of the chains the engine retires.
    fn fake_clap_engine_with_backend(
        plugin: FakePlugin,
    ) -> (NativeEngine<FakeBackend>, FakeBackend) {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let opener: Arc<dyn SourceOpener> =
            Arc::new(opener(vec![("a", Channels::Mono, vec![0.2; 10_000])]));
        let mut registry = EffectRegistry::with_builtin();
        registry.register_resolver(CLAP_KIND_PREFIX, Arc::new(FakeResolver(plugin)));
        let e = NativeEngine::new(
            EngineConfig::default(),
            Arc::new(registry),
            opener,
            backend.clone(),
        );
        (e, backend)
    }

    /// A project whose stem carries one plugin slot with `params` and `state`.
    fn project_with_plugin_slot(params: &[(&str, f32)], state: Option<Vec<u8>>) -> GraphSpec {
        let mut spec = one_stem(10_000);
        let mut slot = clap_slot(1, "com.example.fake", params);
        slot.state = state.map(EffectState::new);
        spec.stems[0].insert_slots = vec![slot];
        spec
    }

    /// A new project must not inherit the plugin instances of the project it replaces.
    ///
    /// The engine is told that a different graph is coming: it lets go of the running one
    /// — destroying its plugin instances — and the load that follows builds the new
    /// project's plugins from the new project's own values.
    #[test]
    fn a_graph_that_replaces_another_one_does_not_keep_the_plugin_instances() {
        let plugin = FakePlugin::new();
        let created = Arc::clone(&plugin.created);
        let drops = Arc::clone(&plugin.drops);
        let (mut e, backend) = fake_clap_engine_with_backend(plugin);

        // Project A: a plugin slot with a parameter value and a plugin state.
        let project_a = project_with_plugin_slot(&[("Gain", 0.9)], Some(vec![1, 2, 3]));
        e.load(&project_a).unwrap();
        assert_eq!(created.lock().unwrap().len(), 1, "A's plugin was created");

        // Project B: the same slot id and the same kind, but B's own values.
        let project_b = project_with_plugin_slot(&[("Gain", 0.1)], Some(vec![9, 9, 9]));
        // The engine is told that a different graph is coming.
        e.forget_graph().unwrap();
        e.load(&project_b).unwrap();

        {
            let created = created.lock().unwrap();
            assert_eq!(
                created.len(),
                2,
                "the plugin instance was not rebuilt: {created:?}"
            );
            assert_eq!(
                created[1].params.get("Gain"),
                Some(&0.1),
                "B's instance was built with A's values: {created:?}"
            );
            assert_eq!(
                created[1].state, project_b.stems[0].insert_slots[0].state,
                "B's instance was built with A's state: {created:?}"
            );
        }

        // The old instance is destroyed, not detached: both of its halves are dropped.
        backend.drive(64);
        e.poll();
        let drops = drops.lock().unwrap();
        assert_eq!(
            drops.iter().filter(|(_, half)| *half == "control").count(),
            1,
            "the old instance was not destroyed: {drops:?}"
        );
        assert_eq!(
            drops.iter().filter(|(_, half)| *half == "effect").count(),
            1,
            "the old effect was not released: {drops:?}"
        );
    }

    /// The device stays open when the running graph is forgotten: the engine goes on with
    /// no stems, and the graph that follows is played by the same device. Opening a
    /// project must not interrupt the device.
    #[test]
    fn forgetting_the_graph_keeps_the_device_open() {
        let plugin = FakePlugin::new();
        let (mut e, backend) = fake_clap_engine_with_backend(plugin);
        let mut spec = one_stem(10_000);
        spec.stems[0].insert_slots = vec![clap_slot(1, "com.example.fake", &[])];
        e.load(&spec).unwrap();
        assert_eq!(backend.opened_requests().len(), 1, "the device was opened");

        e.forget_graph().unwrap();
        e.load(&spec).unwrap();

        assert_eq!(
            backend.opened_requests().len(),
            1,
            "the device was closed and opened again"
        );
    }
}
