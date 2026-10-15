//! Realtime-safe DSP algorithms shared by the audio engine and the CLAP plugins.
//!
//! Rules (architecture spec, section 1): no allocation inside `process()`, no I/O, no logging,
//! no dependency on any other crate of this workspace.
