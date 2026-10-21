//! Real-time audio engine adapter.
//!
//! The real-time core (`core`, `voice`, `chain`) never allocates, locks, logs or does I/O inside
//! `process_block`; sources are read by worker threads (`prefetch`, Task 8) or directly for
//! offline renders (`render`).

mod backend;
mod chain;
mod clap;
mod compile;
mod core;
mod effect_control;
mod engine;
mod input;
mod live;
mod memory;
mod meters;
mod output_resampler;
mod planar;
mod prefetch;
mod registry;
mod render;
mod retire;
mod ring;
mod telemetry;
mod transport;
mod voice;

#[cfg(test)]
mod live_changes_tests;

#[cfg(test)]
mod testing;

pub use backend::{
    AudioBackend, BackendError, CpalBackend, DeviceRequest, FakeBackend, OpenedDevice, negotiate,
};
pub use clap::{ClapEffectResolver, ClapError, ScanReport, ScannedPlugin, scan_bundle};
pub use effect_control::{ControlError, ControlEvent, EffectControl, SlotControls};
pub use engine::{EngineConfig, EngineEvent, NativeEngine};
pub use memory::MemorySourceOpener;
pub use registry::{
    CompileError, CreateRequest, CreatedEffect, EffectBuilder, EffectRegistry, EffectResolver,
};
pub use render::OfflineEngine;
pub use telemetry::EngineTelemetryHandle;
