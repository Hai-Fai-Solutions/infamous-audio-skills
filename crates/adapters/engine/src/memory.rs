//! In-memory sources for tests, tools and offline use.

use std::collections::HashMap;
use std::sync::Arc;

use infamous_application::{PortError, SourceInfo, SourceOpener, SourceReader};
use infamous_domain::{CacheKey, Channels};
use infamous_units::{FrameCount, SampleRate};

/// A [`SourceOpener`] over interleaved samples held in memory.
#[derive(Debug, Default, Clone)]
pub struct MemorySourceOpener {
    sources: HashMap<CacheKey, (SourceInfo, Arc<Vec<f32>>)>,
}

impl MemorySourceOpener {
    /// An opener without sources.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a source from interleaved samples.
    pub fn insert(
        &mut self,
        key: CacheKey,
        channels: Channels,
        rate: SampleRate,
        interleaved: Vec<f32>,
    ) {
        let frames = FrameCount((interleaved.len() / channels.count()) as u64);
        let info = SourceInfo {
            frames,
            channels,
            sample_rate: rate,
        };
        self.sources.insert(key, (info, Arc::new(interleaved)));
    }
}

struct MemoryReader {
    info: SourceInfo,
    data: Arc<Vec<f32>>,
}

impl SourceReader for MemoryReader {
    fn info(&self) -> SourceInfo {
        self.info
    }

    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError> {
        let ch = self.info.channels.count();
        let begin = (start.0 as usize).saturating_mul(ch);
        if begin >= self.data.len() {
            return Ok(0);
        }
        let n = (out.len().min(self.data.len() - begin) / ch) * ch;
        out[..n].copy_from_slice(&self.data[begin..begin + n]);
        Ok(n / ch)
    }
}

impl SourceOpener for MemorySourceOpener {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        let (info, data) = self
            .sources
            .get(key)
            .ok_or_else(|| PortError(format!("no source {}", key.0)))?;
        Ok(Box::new(MemoryReader {
            info: *info,
            data: Arc::clone(data),
        }))
    }
}
