//! Music information retrieval algorithms: onsets, beat tracking, pitch tracking and drum
//! classification. Pure computation on top of `infamous-dsp`; no I/O, no logging.

mod preset_suggestion;

pub use preset_suggestion::{SignalFeatures, analyse, choose_preset, suggest_compressor_preset};
