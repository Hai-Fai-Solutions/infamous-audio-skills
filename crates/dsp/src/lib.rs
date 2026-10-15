//! Realtime-safe DSP algorithms shared by the audio engine and the CLAP plugins.
//!
//! Rules (architecture spec, section 1): no allocation inside `process()`, no I/O, no logging;
//! the only dependency on another crate of this workspace is `infamous-units`.

mod crossfade;
mod delay;
mod effect;
mod effects;
mod pan;
mod ramp;

pub use crossfade::{Crossfade, FadeShape};
pub use delay::DelayLine;
pub use effect::{AudioEffect, ChannelSupport};
pub use effects::{GainEffect, LowPass};
pub use pan::{BalanceGains, apply_balance, balance_gains, mono_gains};
pub use ramp::Ramp;
