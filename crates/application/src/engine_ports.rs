//! Ports of the audio engine.

use infamous_domain::{GraphSpec, LoopRegion, StemId, StemMix};
use infamous_units::{FrameCount, SampleRate};

use crate::ports::PortError;
use crate::source_ports::CancelToken;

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

/// The real-time engine as seen by the application layer.
pub trait AudioEngine {
    /// Loads or updates the whole graph (diffed against the running one). On error the engine is
    /// left unloaded or with its previous graph intact; nothing is partially applied.
    fn load(&mut self, spec: &GraphSpec) -> Result<(), PortError>;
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
    /// Current health.
    fn health(&self) -> EngineHealth;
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
