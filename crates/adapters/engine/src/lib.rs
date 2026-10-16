//! Real-time audio engine adapter.
//!
//! The real-time core (`core`, `voice`, `chain`) never allocates, locks, logs or does I/O inside
//! `process_block`; sources are read by worker threads (`prefetch`, Task 8) or directly for
//! offline renders (`render`).

// Some internals are only used by the live engine of Tasks 8–10; Task 10 removes this allowance.
#![allow(dead_code)]

mod chain;
mod compile;
mod core;
mod input;
mod live;
mod memory;
mod planar;
mod prefetch;
mod registry;
mod render;
mod retire;
mod ring;
mod transport;
mod voice;

#[cfg(test)]
mod live_changes_tests;

#[cfg(test)]
mod testing;

pub use memory::MemorySourceOpener;
pub use registry::{CompileError, EffectBuilder, EffectRegistry};
pub use render::OfflineEngine;
