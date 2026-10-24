//! The port for waveform peaks (spec section 4).

use std::path::Path;

use infamous_domain::CacheKey;
use infamous_dsp::PeakPyramid;

use crate::ports::PortError;
use crate::source_ports::CancelToken;

/// Hands out the peaks of a cache entry, building and storing them when needed.
///
/// It runs inside a job on a worker thread, so it is `Send + Sync` and gets the project's
/// `cache/` folder with every call (one store serves every project).
pub trait PeakStore: Send + Sync {
    /// The peaks of `key` in `cache_dir`: read from the peak file, or built from the cache
    /// entry and written when the file is missing or damaged.
    fn peaks(
        &self,
        cache_dir: &Path,
        key: &CacheKey,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PeakPyramid, PortError>;
}
