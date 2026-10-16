//! Realtime-safe DSP algorithms shared by the audio engine and the CLAP plugins.
//!
//! Rules (architecture spec, section 1): no allocation inside `process()`, no I/O, no logging;
//! the only dependency on another crate of this workspace is `infamous-units`.

mod compressor;
mod crossfade;
mod delay;
mod effect;
mod effects;
mod limiter;
mod loudness;
mod pan;
mod ramp;
mod true_peak;

pub use compressor::{
    ATTACK_RANGE, Compressor, CompressorPreset, CompressorSettings, MAKEUP_RANGE, RATIO_RANGE,
    RELEASE_RANGE, THRESHOLD_MAX, THRESHOLD_MIN, WET_RANGE, auto_makeup,
};
pub use crossfade::{Crossfade, FadeShape};
pub use delay::DelayLine;
pub use effect::{AudioEffect, ChannelSupport};
pub use effects::{GainEffect, LowPass};
pub use limiter::TruePeakLimiter;
pub use loudness::{FinalizeMode, LoudnessMeter, finalize_gain};
pub use pan::{BalanceGains, apply_balance, balance_gains, mono_gains};
pub use ramp::Ramp;
pub use true_peak::{TRUE_PEAK_LATENCY, TruePeakDetector, TruePeakMeter, true_peak};
