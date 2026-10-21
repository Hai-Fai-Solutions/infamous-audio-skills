//! Ports of the audio engine.

use infamous_domain::{EffectState, GraphSpec, LoopRegion, PluginId, SlotId, StemId, StemMix};
use infamous_units::{FrameCount, SampleRate};

use crate::ports::PortError;
use crate::source_ports::CancelToken;
use crate::telemetry_ports::EngineNotice;

/// Read-only health snapshot of the engine (spec section 5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineHealth {
    /// Share of the callback time budget in use, 0…1 (can exceed 1 on overrun).
    pub dsp_load: f32,
    /// Callbacks that exceeded their time budget.
    pub xruns: u64,
    /// Stream refills that were not ready in time.
    pub underruns: u64,
    /// Source reads that failed; the affected stems stay silent.
    pub read_errors: u64,
    /// Plugin `process` calls that failed since the current audio stream started; the block
    /// passed through unchanged each time. As fresh as the engine's last `poll`.
    pub plugin_failures: u64,
    /// Engine (project) sample rate.
    pub sample_rate: SampleRate,
    /// Device buffer size in frames.
    pub buffer_frames: u32,
    /// True when the output resampler is in use.
    pub resampling: bool,
    /// Whether the transport is playing.
    pub playing: bool,
    /// Position being heard (transport position minus latency and device buffer).
    pub position: FrameCount,
}

/// One parameter of an effect, as the plugin describes it.
///
/// The fields are what every plugin API offers (a numeric id, a name, an optional group path, a
/// range, a step flag); nothing here is specific to one plugin format.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectParam {
    /// Stable id inside the plugin.
    pub id: u32,
    /// Display name.
    pub name: String,
    /// Group path such as `Filter/Envelope`; empty for top-level parameters.
    pub module: String,
    /// Lowest value in the plugin's own units.
    pub min: f64,
    /// Highest value.
    pub max: f64,
    /// Default value.
    pub default: f64,
    /// Current value.
    pub value: f64,
    /// The current value as the plugin shows it, for example `-18.0 dB`.
    pub text: String,
    /// True for parameters that only take whole steps.
    pub stepped: bool,
}

impl EffectParam {
    /// The key this parameter is stored under in an `EffectSlot::params` map: the group
    /// path plus the display name (`Envelope/Amount`), or just the display name for a
    /// top-level parameter (`Amount`).
    ///
    /// The display name alone is not a key: two parameters with the same name in
    /// different groups are distinct parameters, and a name-keyed map would silently bind
    /// a saved value to whichever of them the lookup reached first (final review L-3).
    /// The side that carries a slot's values over and the side that re-applies them both
    /// key by this method, so the two cannot drift apart.
    pub fn slot_key(&self) -> String {
        if self.module.is_empty() {
            self.name.clone()
        } else {
            format!("{}/{}", self.module, self.name)
        }
    }
}

/// An effect that is part of the running graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedEffect {
    /// The slot it runs in.
    pub slot: SlotId,
    /// The plugin, for plugin effects.
    pub plugin: Option<PluginId>,
    /// Display name.
    pub name: String,
    /// Latency in frames that is compensated on the other stems.
    pub latency: u32,
    /// False when the plugin could not be loaded and the slot passes audio through.
    pub available: bool,
}

/// The real-time engine as seen by the application layer.
pub trait AudioEngine {
    /// Loads or updates the whole graph (diffed against the running one). On error the engine is
    /// left unloaded or with its previous graph intact; nothing is partially applied.
    fn load(&mut self, spec: &GraphSpec) -> Result<(), PortError>;
    /// Lets go of the running graph: the stems are taken away and every plugin instance of
    /// the running graph is destroyed, while the device keeps running.
    ///
    /// A project that replaces another one must call this before it loads its graph. The
    /// slot and stem ids are per-project counters, so two projects collide (`SlotId(1)`
    /// exists in both), and a plugin slot is identified by its id, its kind and its bypass
    /// flag alone — the values a plugin slot carries are the ones its *running* instance
    /// owns. Without this call the new project would keep the plugin instances of the
    /// previous one: it would play with their parameter values and their plugin state.
    ///
    /// The graph that is loaded afterwards is therefore built from scratch, from its own
    /// values. A load that belongs to the *same* project does not call this: a live
    /// parameter edit must not restart the plugin that owns the value.
    fn forget_graph(&mut self) -> Result<(), PortError>;
    /// Updates one stem's mixer state with ramps; solo/mute interplay is resolved by the engine.
    fn set_mix(&mut self, stem: StemId, mix: &StemMix) -> Result<(), PortError>;
    /// Enables or disables the master safety limiter.
    fn set_safety_limiter(&mut self, enabled: bool) -> Result<(), PortError>;
    /// Starts playback.
    fn play(&mut self) -> Result<(), PortError>;
    /// Pauses playback.
    fn pause(&mut self) -> Result<(), PortError>;
    /// Moves the transport.
    fn seek(&mut self, position: FrameCount) -> Result<(), PortError>;
    /// Sets or clears the loop region.
    fn set_loop(&mut self, region: Option<LoopRegion>) -> Result<(), PortError>;
    /// The parameters of the plugin effect in `slot`, with their current values.
    fn effect_params(&mut self, slot: SlotId) -> Result<Vec<EffectParam>, PortError>;
    /// Changes one parameter (in the plugin's own units) and returns it as it now stands. Takes
    /// effect at the next audio block without a click.
    fn set_effect_param(
        &mut self,
        slot: SlotId,
        param: u32,
        value: f64,
    ) -> Result<EffectParam, PortError>;
    /// The saved state of the plugin effect in `slot`, for the project file.
    fn effect_state(&mut self, slot: SlotId) -> Result<EffectState, PortError>;
    /// Every plugin effect of the running graph.
    fn loaded_effects(&mut self) -> Vec<LoadedEffect>;
    /// Current health.
    fn health(&self) -> EngineHealth;
    /// Things that happened inside the engine since the last call (device events, counters). The
    /// composition root's pump calls this through `Command::PollEngine`.
    ///
    /// It never waits: a device that was lost is only reported here, and the recovery
    /// waits for [`AudioEngine::recover_device`].
    fn poll_notices(&mut self) -> Vec<EngineNotice> {
        Vec::new()
    }
    /// Recovers from a lost device, if one is waiting.
    ///
    /// The recovery opens the device again and builds the plugin instances again, which
    /// takes as long as the device needs. It must therefore not run inside the
    /// heartbeat of the app: the app calls this at a lower rate, through
    /// `Command::RecoverDevice`.
    ///
    /// The plugin instances are built on the calling thread, which is the thread that
    /// owns the engine: a CLAP instance belongs to one thread for its whole life.
    fn recover_device(&mut self) -> Vec<EngineNotice> {
        Vec::new()
    }
}

/// Receives rendered interleaved stereo frames.
pub trait RenderSink {
    /// Writes a block of interleaved stereo samples.
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError>;
}

/// What to render offline.
#[derive(Debug, Clone, Copy)]
pub struct RenderRequest<'a> {
    /// The graph to render; the safety limiter is disabled during export.
    pub spec: &'a GraphSpec,
    /// First frame (inclusive).
    pub start: FrameCount,
    /// End frame (exclusive).
    pub end: FrameCount,
    /// Processing block size in frames.
    pub block_frames: u32,
    /// Loop the voices over this region; `None` plays straight through.
    pub loop_region: Option<LoopRegion>,
}

/// Renders a graph faster than real time without a device.
pub trait OfflineRenderer {
    /// Renders `[start, end)` into `sink`; returns the frames written.
    fn render(
        &self,
        request: &RenderRequest<'_>,
        sink: &mut dyn RenderSink,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(FrameCount),
    ) -> Result<FrameCount, PortError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One parameter as an effect would report it.
    fn listed(module: &str, name: &str) -> EffectParam {
        EffectParam {
            id: 1,
            name: name.to_owned(),
            module: module.to_owned(),
            min: 0.0,
            max: 1.0,
            default: 0.0,
            value: 0.0,
            text: String::new(),
            stepped: false,
        }
    }

    /// The slot key qualifies grouped parameters and leaves top-level ones plain, so two
    /// same-named parameters in different groups are different keys (L-3).
    #[test]
    fn the_slot_key_qualifies_grouped_parameters_only() {
        assert_eq!(listed("Envelope", "Amount").slot_key(), "Envelope/Amount");
        assert_eq!(
            listed("Filter/Envelope", "Amount").slot_key(),
            "Filter/Envelope/Amount"
        );
        assert_eq!(listed("", "Amount").slot_key(), "Amount");
        assert_ne!(
            listed("Filter", "Amount").slot_key(),
            listed("Amp", "Amount").slot_key()
        );
    }
}
