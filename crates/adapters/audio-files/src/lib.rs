//! Audio file adapter: decoding (symphonia), resampling (rubato), the f32 source cache and the
//! positioned reader the engine streams from.

mod cache;
mod decode;
mod importer;
mod resample;
mod switchable;
mod wav;

pub use cache::FileSourceCache;
pub use decode::SymphoniaDecoder;
pub use importer::{FileStemImporter, safe_audio_name};
pub use resample::RubatoFactory;
pub use switchable::SwitchableSourceStore;
pub use wav::WavFileFactory;
