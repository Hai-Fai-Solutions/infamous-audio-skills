//! CLAP plugin hosting: loading bundles, reading descriptors and running plugin instances as
//! effects of the engine.
//!
//! A plugin instance is split in two. [`effect::ClapEffect`] runs on the audio thread and only
//! ever sees preallocated buffers and a lock-free queue of parameter changes.
//! [`control::ClapControl`] stays on the thread that created the instance (the CLAP main thread)
//! and handles parameters, state and requests from the plugin. A plugin that cannot be loaded is
//! replaced by a pass-through that keeps its saved state ([`placeholder`]).

mod entry;

pub use entry::{ClapError, ScanReport, ScannedPlugin, scan_bundle};

// Tasks 13 and 14 are written against these; nothing in the crate uses them until then, and
// `clippy -- -D warnings` reports "never used" as an error.
/// Largest block a plugin is activated for (the engine's maximum block).
#[allow(dead_code)]
pub(crate) const MAX_FRAMES: usize = 4_096;
/// Channels per main port the host supports.
#[allow(dead_code)]
pub(crate) const MAX_CHANNELS: usize = 2;
/// Parameter changes that can wait for the next block.
#[allow(dead_code)]
pub(crate) const CHANGE_QUEUE: usize = 256;
/// Most events handed to a plugin per block.
#[allow(dead_code)]
pub(crate) const EVENT_CAPACITY: usize = 256;

/// A parameter change travelling from the control to the audio thread.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ParamChange {
    /// CLAP parameter id.
    pub id: u32,
    /// New value in the plugin's units.
    pub value: f64,
}
