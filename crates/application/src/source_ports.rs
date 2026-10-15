//! Ports for preparing and reading audio sources.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use infamous_domain::{CacheKey, Channels};
use infamous_units::{FrameCount, SampleRate};

use crate::ports::PortError;

/// Format of a prepared (cached) source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceInfo {
    /// Length in frames at the project rate.
    pub frames: FrameCount,
    /// Channel layout.
    pub channels: Channels,
    /// Sample rate of the cached audio (the project rate).
    pub sample_rate: SampleRate,
}

/// Positioned reader over one prepared source; interleaved `f32`.
pub trait SourceReader: Send {
    /// Format of the source.
    fn info(&self) -> SourceInfo;

    /// Reads up to `out.len() / channels` frames starting at `start`; returns the frames read
    /// (0 at or after the end). Must be safe to call from a non-real-time worker thread.
    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError>;
}

/// Opens prepared sources by cache key.
pub trait SourceOpener: Send + Sync {
    /// Opens the source, or reports why it cannot be read.
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError>;
}

/// Format of a decoded stream before resampling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedInfo {
    /// Sample rate of the file.
    pub sample_rate: SampleRate,
    /// Channel layout of the file.
    pub channels: Channels,
}

/// A decoder reading one file chunk by chunk.
pub trait DecodeStream: Send {
    /// Format of the stream.
    fn info(&self) -> DecodedInfo;

    /// Appends the next chunk of interleaved samples to `out`; `false` at the end of the stream.
    /// `Ok(false)` is only returned when nothing was appended: the last samples are always
    /// delivered by an `Ok(true)` call.
    fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, PortError>;
}

/// Opens audio files for decoding.
pub trait AudioDecoder {
    /// Opens `path`; unsupported formats and channel layouts are errors.
    fn open(&self, path: &Path) -> Result<Box<dyn DecodeStream>, PortError>;

    /// Version of the decoder behaviour; part of the cache key.
    fn version(&self) -> u32;
}

/// An offline streaming sample-rate converter.
pub trait Resampler: Send {
    /// Converts interleaved input, appending interleaved output.
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), PortError>;

    /// Flushes buffered samples at the end of the stream.
    fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), PortError>;
}

/// Creates resamplers.
pub trait ResamplerFactory {
    /// A converter from `from` to `to`.
    fn create(
        &self,
        from: SampleRate,
        to: SampleRate,
        channels: Channels,
    ) -> Result<Box<dyn Resampler>, PortError>;

    /// Version of the resampling behaviour; part of the cache key.
    fn version(&self) -> u32;
}

/// Hash of a file's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentHash(pub String);

/// Writes one cache entry; dropping it without `commit` leaves no file behind.
pub trait CacheWriter: Send {
    /// Appends interleaved samples.
    fn write(&mut self, interleaved: &[f32]) -> Result<(), PortError>;

    /// Finishes the entry atomically and returns its format.
    fn commit(self: Box<Self>) -> Result<SourceInfo, PortError>;
}

/// The cache of prepared sources.
pub trait SourceCache {
    /// Content hash of the file at `path`.
    fn fingerprint(&self, path: &Path) -> Result<ContentHash, PortError>;

    /// Format of an existing entry.
    fn lookup(&self, key: &CacheKey) -> Result<Option<SourceInfo>, PortError>;

    /// Starts a new entry.
    fn begin(
        &self,
        key: &CacheKey,
        channels: Channels,
        rate: SampleRate,
    ) -> Result<Box<dyn CacheWriter>, PortError>;
}

/// Cooperative cancellation shared between a job and its controller.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A token that is not cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
