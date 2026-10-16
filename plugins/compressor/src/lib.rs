//! The first-party compressor as a CLAP plugin, loadable by any CLAP host.
//!
//! Built on `infamous-plugin-sdk` and `infamous-dsp` only (design decision D2), so a foreign DAW
//! can load it without pulling in the application's domain types.

mod params;
mod plugin;

pub use params::CompressorParams;
pub use plugin::InfamousCompressor;

nice_plug::nice_export_clap!(InfamousCompressor);
