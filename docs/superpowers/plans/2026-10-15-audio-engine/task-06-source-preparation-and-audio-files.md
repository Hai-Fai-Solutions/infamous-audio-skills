# Task 6 — Source preparation and audio files

> This is Task 6. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../../specs/2026-10-15-audio-engine-design.md).

### Task 6: Source preparation — `PrepareSource` use case and the `audio-files` adapter

**Files:**
- Create: `crates/application/src/prepare_source.rs`
- Modify: `crates/application/src/fakes.rs`, `crates/application/src/lib.rs`
- Create: `crates/adapters/audio-files/Cargo.toml`, `src/lib.rs`, `src/cache.rs`, `src/decode.rs`,
  `src/resample.rs`, `tests/prepare.rs`
- Modify: root `Cargo.toml` (member, dependencies `symphonia`, `rubato`, `blake3`, `hound`)

**Interfaces:**
- Consumes: the source ports of Task 5.
- Produces:
  - `PrepareSource::new(&dyn AudioDecoder, &dyn ResamplerFactory, &dyn SourceCache)`,
    `run(&self, path: &Path, project_rate: SampleRate, cancel: &CancelToken, progress: &mut dyn FnMut(u64)) -> Result<PreparedSource, PrepareError>`
    (`progress` receives cumulative decoded input frames);
    `PreparedSource { key: CacheKey, info: SourceInfo, from_cache: bool }`;
    `PrepareError::{Port(PortError), Cancelled, Empty}`;
    `cache_key(hash: &ContentHash, rate: SampleRate, decoder: u32, resampler: u32) -> CacheKey`.
  - Fakes (`feature = "fakes"`): `FakeDecoder::new(rate, channels, samples)` (`with_chunk_frames`,
    `opens()`), `FakeResamplerFactory` (integer-factor upsampling by repetition), `FakeSourceCache`
    (`entry_count()`, `samples(&CacheKey)`, `begins()`); all `Send` and clone-shared.
  - `infamous_adapter_audio_files::{FileSourceCache, SymphoniaDecoder, RubatoFactory}`;
    `FileSourceCache::new(dir)` implements `SourceCache` and `SourceOpener`.
  - Cache file: 32-byte header `IAF1`, version `1u32`, rate `u32`, channels `u32`, frames `u64`,
    hash `u64` (all little-endian), then raw interleaved f32 LE; name `{key}.f32`.

- [ ] **Step 1: Write the failing use-case tests**

`crates/application/src/prepare_source.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeDecoder, FakeResamplerFactory, FakeSourceCache};
    use infamous_domain::Channels;
    use std::path::PathBuf;

    const RATE: SampleRate = SampleRate(48_000);

    fn path() -> PathBuf {
        PathBuf::from("/music/kick.wav")
    }

    fn prepare(
        decoder: &FakeDecoder,
        cache: &FakeSourceCache,
        rate: SampleRate,
        cancel: &CancelToken,
    ) -> Result<PreparedSource, PrepareError> {
        let factory = FakeResamplerFactory;
        PrepareSource::new(decoder, &factory, cache).run(&path(), rate, cancel, &mut |_| {})
    }

    #[test]
    fn decodes_and_writes_a_cache_entry() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![0.1, 0.2, 0.3, 0.4]);
        let cache = FakeSourceCache::default();
        let prepared = prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        assert!(!prepared.from_cache);
        assert_eq!(prepared.info.frames.0, 4);
        assert_eq!(cache.samples(&prepared.key), Some(vec![0.1, 0.2, 0.3, 0.4]));
    }

    #[test]
    fn a_second_run_is_served_from_the_cache() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![0.5; 100]);
        let cache = FakeSourceCache::default();
        prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        let again = prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        assert!(again.from_cache);
        assert_eq!(decoder.opens(), 1);
        assert_eq!(cache.begins(), 1);
    }

    #[test]
    fn non_finite_samples_are_zeroed() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![f32::NAN, 1.0, f32::INFINITY, -f32::INFINITY]);
        let cache = FakeSourceCache::default();
        let prepared = prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        assert_eq!(cache.samples(&prepared.key), Some(vec![0.0, 1.0, 0.0, 0.0]));
    }

    #[test]
    fn other_rates_go_through_the_resampler() {
        let decoder = FakeDecoder::new(SampleRate(24_000), Channels::Mono, vec![1.0, 2.0, 3.0]);
        let cache = FakeSourceCache::default();
        let prepared = prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        assert_eq!(prepared.info.sample_rate, RATE);
        assert_eq!(cache.samples(&prepared.key), Some(vec![1.0, 1.0, 2.0, 2.0, 3.0, 3.0]));
    }

    #[test]
    fn the_project_rate_is_part_of_the_cache_key() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![0.5; 10]);
        let cache = FakeSourceCache::default();
        let a = prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        let b = prepare(&decoder, &cache, SampleRate(96_000), &CancelToken::new()).unwrap();
        assert_ne!(a.key, b.key);
        assert_eq!(cache.entry_count(), 2);
    }

    #[test]
    fn cancelling_leaves_no_entry() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![0.5; 1_000]).with_chunk_frames(10);
        let cache = FakeSourceCache::default();
        let cancel = CancelToken::new();
        let factory = FakeResamplerFactory;
        let c2 = cancel.clone();
        let result = PrepareSource::new(&decoder, &factory, &cache).run(&path(), RATE, &cancel, &mut |done| {
            if done >= 30 {
                c2.cancel();
            }
        });
        assert_eq!(result, Err(PrepareError::Cancelled));
        assert_eq!(cache.entry_count(), 0);
    }

    #[test]
    fn an_empty_file_is_an_error() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![]);
        let cache = FakeSourceCache::default();
        assert_eq!(prepare(&decoder, &cache, RATE, &CancelToken::new()), Err(PrepareError::Empty));
        assert_eq!(cache.entry_count(), 0);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-application prepare_source`
Expected: FAIL to compile.

- [ ] **Step 3: Implement the use case and the fakes**

`prepare_source.rs` (above the tests):

```rust
//! Prepares an audio file for the engine: decode, resample to the project rate, write the cache.

use std::path::Path;

use infamous_domain::CacheKey;
use infamous_units::SampleRate;

use crate::ports::PortError;
use crate::source_ports::{
    AudioDecoder, CancelToken, ContentHash, ResamplerFactory, SourceCache, SourceInfo,
};

/// The prepared source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedSource {
    /// Name of the cache entry.
    pub key: CacheKey,
    /// Format of the entry.
    pub info: SourceInfo,
    /// True when an existing entry was reused.
    pub from_cache: bool,
}

/// Why preparation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PrepareError {
    /// An adapter failed (decode error, unsupported layout, disk).
    #[error("{0}")]
    Port(#[from] PortError),
    /// The job was cancelled; no cache entry was left behind.
    #[error("preparation was cancelled")]
    Cancelled,
    /// The file decoded to zero frames.
    #[error("the file contains no audio")]
    Empty,
}

/// Cache key: content hash, project rate and the decoder/resampler versions.
pub fn cache_key(hash: &ContentHash, rate: SampleRate, decoder: u32, resampler: u32) -> CacheKey {
    CacheKey(format!("{}-{}-d{}-r{}", hash.0, rate.0, decoder, resampler))
}

/// The use case; a plain function over ports so a job runner can wrap it unchanged.
pub struct PrepareSource<'a> {
    decoder: &'a dyn AudioDecoder,
    resamplers: &'a dyn ResamplerFactory,
    cache: &'a dyn SourceCache,
}

impl<'a> PrepareSource<'a> {
    /// A use case over the given ports.
    pub fn new(
        decoder: &'a dyn AudioDecoder,
        resamplers: &'a dyn ResamplerFactory,
        cache: &'a dyn SourceCache,
    ) -> Self {
        Self { decoder, resamplers, cache }
    }

    /// Prepares `path` for `project_rate`; `progress` receives the cumulative decoded frames.
    pub fn run(
        &self,
        path: &Path,
        project_rate: SampleRate,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(u64),
    ) -> Result<PreparedSource, PrepareError> {
        let hash = self.cache.fingerprint(path)?;
        let key = cache_key(&hash, project_rate, self.decoder.version(), self.resamplers.version());
        if let Some(info) = self.cache.lookup(&key)? {
            return Ok(PreparedSource { key, info, from_cache: true });
        }

        let mut stream = self.decoder.open(path)?;
        let source = stream.info();
        let channels = source.channels.count();
        let mut resampler = if source.sample_rate == project_rate {
            None
        } else {
            Some(self.resamplers.create(source.sample_rate, project_rate, source.channels)?)
        };
        let mut writer = self.cache.begin(&key, source.channels, project_rate)?;

        let mut decoded: Vec<f32> = Vec::new();
        let mut converted: Vec<f32> = Vec::new();
        let mut input_frames = 0_u64;
        let mut written_frames = 0_u64;
        loop {
            if cancel.is_cancelled() {
                return Err(PrepareError::Cancelled);
            }
            decoded.clear();
            if !stream.next_chunk(&mut decoded)? {
                break;
            }
            for sample in &mut decoded {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
            input_frames += (decoded.len() / channels) as u64;
            progress(input_frames);
            if cancel.is_cancelled() {
                return Err(PrepareError::Cancelled);
            }
            match resampler.as_mut() {
                Some(r) => {
                    converted.clear();
                    r.process(&decoded, &mut converted)?;
                    written_frames += (converted.len() / channels) as u64;
                    writer.write(&converted)?;
                }
                None => {
                    written_frames += (decoded.len() / channels) as u64;
                    writer.write(&decoded)?;
                }
            }
        }
        if let Some(r) = resampler.as_mut() {
            converted.clear();
            r.finish(&mut converted)?;
            written_frames += (converted.len() / channels) as u64;
            writer.write(&converted)?;
        }
        if written_frames == 0 {
            return Err(PrepareError::Empty);
        }
        let info = writer.commit()?;
        Ok(PreparedSource { key, info, from_cache: false })
    }
}
```

Add to `fakes.rs` (and the needed `use` lines: `std::collections::HashMap`,
`std::sync::{Arc, Mutex, MutexGuard, PoisonError}`, `std::sync::atomic::{AtomicUsize, Ordering}`,
`std::path::Path`, `infamous_domain::{CacheKey, Channels}`, and the source ports):

```rust
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Decoder over in-memory samples; clones share the `opens` counter.
#[derive(Debug, Clone)]
pub struct FakeDecoder {
    info: DecodedInfo,
    samples: Arc<Vec<f32>>,
    chunk_samples: usize,
    opens: Arc<AtomicUsize>,
}

impl FakeDecoder {
    /// Decodes `samples` (interleaved) in chunks of 4096 frames.
    pub fn new(rate: SampleRate, channels: Channels, samples: Vec<f32>) -> Self {
        Self {
            info: DecodedInfo { sample_rate: rate, channels },
            samples: Arc::new(samples),
            chunk_samples: 4096 * channels.count(),
            opens: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Chunk size in frames.
    #[must_use]
    pub fn with_chunk_frames(mut self, frames: usize) -> Self {
        self.chunk_samples = frames.max(1) * self.info.channels.count();
        self
    }

    /// How many times `open` was called.
    pub fn opens(&self) -> usize {
        self.opens.load(Ordering::Relaxed)
    }
}

struct FakeStream {
    info: DecodedInfo,
    samples: Arc<Vec<f32>>,
    position: usize,
    chunk_samples: usize,
}

impl DecodeStream for FakeStream {
    fn info(&self) -> DecodedInfo {
        self.info
    }

    fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, PortError> {
        if self.position >= self.samples.len() {
            return Ok(false);
        }
        let end = (self.position + self.chunk_samples).min(self.samples.len());
        out.extend_from_slice(&self.samples[self.position..end]);
        self.position = end;
        Ok(true)
    }
}

impl AudioDecoder for FakeDecoder {
    fn open(&self, _path: &Path) -> Result<Box<dyn DecodeStream>, PortError> {
        self.opens.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(FakeStream {
            info: self.info,
            samples: Arc::clone(&self.samples),
            position: 0,
            chunk_samples: self.chunk_samples,
        }))
    }

    fn version(&self) -> u32 {
        1
    }
}

/// Resampler that repeats each frame `to / from` times (integer factors only).
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeResamplerFactory;

struct FakeResampler {
    channels: usize,
    factor: usize,
}

impl Resampler for FakeResampler {
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), PortError> {
        for frame in input.chunks_exact(self.channels) {
            for _ in 0..self.factor {
                out.extend_from_slice(frame);
            }
        }
        Ok(())
    }

    fn finish(&mut self, _out: &mut Vec<f32>) -> Result<(), PortError> {
        Ok(())
    }
}

impl ResamplerFactory for FakeResamplerFactory {
    fn create(
        &self,
        from: SampleRate,
        to: SampleRate,
        channels: Channels,
    ) -> Result<Box<dyn Resampler>, PortError> {
        if !to.0.is_multiple_of(from.0) {
            return Err(PortError("fake resampler needs an integer factor".into()));
        }
        Ok(Box::new(FakeResampler { channels: channels.count(), factor: (to.0 / from.0) as usize }))
    }

    fn version(&self) -> u32 {
        1
    }
}

type Entries = Arc<Mutex<HashMap<String, (SourceInfo, Vec<f32>)>>>;

/// In-memory source cache; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakeSourceCache {
    entries: Entries,
    begins: Arc<AtomicUsize>,
}

impl FakeSourceCache {
    /// Number of committed entries.
    pub fn entry_count(&self) -> usize {
        locked(&self.entries).len()
    }

    /// Samples of an entry.
    pub fn samples(&self, key: &CacheKey) -> Option<Vec<f32>> {
        locked(&self.entries).get(&key.0).map(|(_, s)| s.clone())
    }

    /// How many entries were begun.
    pub fn begins(&self) -> usize {
        self.begins.load(Ordering::Relaxed)
    }
}

struct FakeCacheWriter {
    entries: Entries,
    key: String,
    info: SourceInfo,
    data: Vec<f32>,
}

impl CacheWriter for FakeCacheWriter {
    fn write(&mut self, interleaved: &[f32]) -> Result<(), PortError> {
        self.data.extend_from_slice(interleaved);
        Ok(())
    }

    fn commit(self: Box<Self>) -> Result<SourceInfo, PortError> {
        let channels = self.info.channels.count();
        let info = SourceInfo { frames: FrameCount((self.data.len() / channels) as u64), ..self.info };
        locked(&self.entries).insert(self.key.clone(), (info, self.data.clone()));
        Ok(info)
    }
}

impl SourceCache for FakeSourceCache {
    fn fingerprint(&self, path: &Path) -> Result<ContentHash, PortError> {
        Ok(ContentHash(path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())))
    }

    fn lookup(&self, key: &CacheKey) -> Result<Option<SourceInfo>, PortError> {
        Ok(locked(&self.entries).get(&key.0).map(|(info, _)| *info))
    }

    fn begin(
        &self,
        key: &CacheKey,
        channels: Channels,
        rate: SampleRate,
    ) -> Result<Box<dyn CacheWriter>, PortError> {
        self.begins.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(FakeCacheWriter {
            entries: Arc::clone(&self.entries),
            key: key.0.clone(),
            info: SourceInfo { frames: FrameCount(0), channels, sample_rate: rate },
            data: Vec::new(),
        }))
    }
}
```

In `lib.rs` add `mod prepare_source;` and
`pub use prepare_source::{cache_key, PrepareError, PrepareSource, PreparedSource};`.

- [ ] **Step 4: Run to verify the use-case tests pass**

Run: `cargo test -p infamous-application`
Expected: PASS (the 7 new tests plus the earlier ones).

- [ ] **Step 5: Create the adapter crate and write its failing tests**

Root `Cargo.toml`: add `"crates/adapters/audio-files"` to `members` and
`infamous-adapter-audio-files = { path = "crates/adapters/audio-files" }`,
`symphonia = { version = "0.5", default-features = false, features = ["all"] }`,
`rubato = "0.16"`, `blake3 = "1"`, `hound = "3.5"` to `[workspace.dependencies]` (pinned per the
Global Constraints; newer `rubato` and `symphonia` lines have different APIs).

`crates/adapters/audio-files/Cargo.toml`:

```toml
[package]
name = "infamous-adapter-audio-files"
description = "Audio file adapter: symphonia decoding, rubato resampling and the f32 cache format."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
infamous-application.workspace = true
infamous-domain.workspace = true
infamous-units.workspace = true
symphonia.workspace = true
rubato.workspace = true
blake3.workspace = true

[dev-dependencies]
hound.workspace = true
tempfile.workspace = true

[lints]
workspace = true
```

`src/lib.rs`:

```rust
//! Audio file adapter: decoding (symphonia), resampling (rubato), the f32 source cache and the
//! positioned reader the engine streams from.

mod cache;
mod decode;
mod resample;

pub use cache::FileSourceCache;
pub use decode::SymphoniaDecoder;
pub use resample::RubatoFactory;
```

Tests, each at the bottom of its file:

`cache.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn key(name: &str) -> CacheKey {
        CacheKey(format!("{name}-48000-d1-r1"))
    }

    fn write_entry(cache: &FileSourceCache, k: &CacheKey, channels: Channels, samples: &[f32]) {
        let mut w = cache.begin(k, channels, SampleRate(48_000)).unwrap();
        w.write(samples).unwrap();
        w.commit().unwrap();
    }

    #[test]
    fn written_entries_can_be_looked_up_and_read_by_position() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let k = key("a");
        let samples: Vec<f32> = (0..20).map(|i| i as f32 / 10.0).collect();
        write_entry(&cache, &k, Channels::Stereo, &samples);

        let info = cache.lookup(&k).unwrap().unwrap();
        assert_eq!((info.frames.0, info.channels, info.sample_rate), (10, Channels::Stereo, SampleRate(48_000)));

        let mut reader = cache.open(&k).unwrap();
        let mut out = vec![0.0_f32; 8];
        assert_eq!(reader.read(FrameCount(3), &mut out).unwrap(), 4);
        assert_eq!(out, samples[6..14]);
        // A read that crosses the end returns the frames that exist; beyond the end returns 0.
        assert_eq!(reader.read(FrameCount(8), &mut out).unwrap(), 2);
        assert_eq!(&out[..4], &samples[16..20]);
        assert_eq!(reader.read(FrameCount(10), &mut out).unwrap(), 0);
        assert_eq!(reader.read(FrameCount(99), &mut out).unwrap(), 0);
    }

    #[test]
    fn dropping_a_writer_leaves_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let k = key("gone");
        {
            let mut w = cache.begin(&k, Channels::Mono, SampleRate(48_000)).unwrap();
            w.write(&[0.1, 0.2]).unwrap();
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        assert_eq!(cache.lookup(&k).unwrap(), None);
    }

    #[test]
    fn truncated_cache_file_is_an_error_or_short_read() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let k = key("cut");
        write_entry(&cache, &k, Channels::Mono, &[0.5; 100]);
        let path = dir.path().join(format!("{}.f32", k.0));
        let len = fs::metadata(&path).unwrap().len();
        fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(len - 40).unwrap();
        assert_eq!(cache.lookup(&k).unwrap(), None);
        assert!(cache.open(&k).is_err());
    }

    #[test]
    fn foreign_files_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let k = key("foreign");
        fs::write(dir.path().join(format!("{}.f32", k.0)), vec![7_u8; 200]).unwrap();
        assert_eq!(cache.lookup(&k).unwrap(), None);
        assert!(cache.open(&k).is_err());
        assert!(cache.open(&key("missing")).is_err());
    }

    #[test]
    fn fingerprints_follow_the_content_not_the_name() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let (a, b, c) = (dir.path().join("a.bin"), dir.path().join("b.bin"), dir.path().join("c.bin"));
        fs::write(&a, b"same bytes").unwrap();
        fs::write(&b, b"same bytes").unwrap();
        fs::write(&c, b"other bytes").unwrap();
        assert_eq!(cache.fingerprint(&a).unwrap(), cache.fingerprint(&b).unwrap());
        assert_ne!(cache.fingerprint(&a).unwrap(), cache.fingerprint(&c).unwrap());
    }
}
```

`decode.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn write_wav(path: &Path, channels: u16, rate: u32, frames: usize) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for n in 0..frames {
            for c in 0..channels {
                w.write_sample((((n + usize::from(c)) % 100) as i16) * 100).unwrap();
            }
        }
        w.finalize().unwrap();
    }

    fn decode_all(path: &Path) -> (DecodedInfo, Vec<f32>) {
        let mut stream = SymphoniaDecoder.open(path).unwrap();
        let info = stream.info();
        let mut all = Vec::new();
        while stream.next_chunk(&mut all).unwrap() {}
        (info, all)
    }

    #[test]
    fn decodes_a_stereo_wav() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.wav");
        write_wav(&p, 2, 8_000, 500);
        let (info, samples) = decode_all(&p);
        assert_eq!((info.sample_rate, info.channels), (SampleRate(8_000), Channels::Stereo));
        assert_eq!(samples.len(), 1_000);
        assert!((samples[2] - (1.0 * 100.0 / 32_768.0)).abs() < 1e-6);
    }

    #[test]
    fn decodes_a_mono_wav() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("m.wav");
        write_wav(&p, 1, 44_100, 300);
        let (info, samples) = decode_all(&p);
        assert_eq!((info.sample_rate, info.channels), (SampleRate(44_100), Channels::Mono));
        assert_eq!(samples.len(), 300);
    }

    #[test]
    fn more_than_two_channels_is_a_typed_error() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("six.wav");
        write_wav(&p, 6, 48_000, 100);
        let err = SymphoniaDecoder.open(&p).err().unwrap();
        assert!(err.0.contains("unsupported channel layout"), "{}", err.0);
    }

    #[test]
    fn missing_and_garbage_files_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert!(SymphoniaDecoder.open(&dir.path().join("nope.wav")).is_err());
        let junk = dir.path().join("junk.wav");
        std::fs::write(&junk, vec![1_u8; 64]).unwrap();
        assert!(SymphoniaDecoder.open(&junk).is_err());
    }
}
```

`resample.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| (2.0 * std::f32::consts::PI * freq * n as f32 / rate as f32).sin() * 0.8)
            .collect()
    }

    fn convert(input: &[f32], from: u32, to: u32, channels: Channels, block: usize) -> Vec<f32> {
        let mut r = RubatoFactory.create(SampleRate(from), SampleRate(to), channels).unwrap();
        let mut out = Vec::new();
        for chunk in input.chunks(block * channels.count()) {
            r.process(chunk, &mut out).unwrap();
        }
        r.finish(&mut out).unwrap();
        out
    }

    #[test]
    fn length_follows_the_rate_ratio_exactly() {
        let out = convert(&sine(440.0, 44_100, 44_100), 44_100, 48_000, Channels::Mono, 1_000);
        assert_eq!(out.len(), 48_000);
        let out = convert(&sine(440.0, 96_000, 9_600), 96_000, 48_000, Channels::Mono, 777);
        assert_eq!(out.len(), 4_800);
    }

    #[test]
    fn frequency_and_level_are_preserved() {
        let out = convert(&sine(1_000.0, 44_100, 44_100), 44_100, 48_000, Channels::Mono, 4_096);
        let crossings = out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((999..=1_001).contains(&crossings), "crossings {crossings}");
        let peak = out[4_000..44_000].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.8).abs() < 0.02, "peak {peak}");
    }

    #[test]
    fn stereo_channels_stay_separate() {
        let left = sine(300.0, 44_100, 22_050);
        let mut interleaved = Vec::new();
        for l in &left {
            interleaved.push(*l);
            interleaved.push(0.0);
        }
        let out = convert(&interleaved, 44_100, 48_000, Channels::Stereo, 2_048);
        assert_eq!(out.len(), 2 * 24_000);
        let right_peak = out.iter().skip(1).step_by(2).fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(right_peak < 1e-4, "right peak {right_peak}");
    }

    #[test]
    fn block_size_of_the_input_does_not_change_the_result() {
        let input = sine(500.0, 44_100, 20_000);
        let a = convert(&input, 44_100, 48_000, Channels::Mono, 512);
        let b = convert(&input, 44_100, 48_000, Channels::Mono, 7_001);
        assert_eq!(a.len(), b.len());
        let max_diff = a.iter().zip(&b).fold(0.0_f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(max_diff < 1e-4, "max diff {max_diff}");
    }
}
```

`tests/prepare.rs` (integration):

```rust
//! The real adapters behind the use case: WAV at 44.1 kHz becomes a 48 kHz cache entry.

use infamous_adapter_audio_files::{FileSourceCache, RubatoFactory, SymphoniaDecoder};
use infamous_application::{CancelToken, PrepareSource, SourceOpener};
use infamous_units::{FrameCount, SampleRate};

#[test]
fn a_wav_file_is_prepared_and_readable_at_the_project_rate() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("tone.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(&wav, spec).unwrap();
    for n in 0..44_100 {
        let v = (2.0 * std::f32::consts::PI * 440.0 * n as f32 / 44_100.0).sin() * 0.5;
        w.write_sample((v * 32_767.0) as i16).unwrap();
    }
    w.finalize().unwrap();

    let cache = FileSourceCache::new(dir.path().join("cache"));
    let factory = RubatoFactory;
    let prepared = PrepareSource::new(&SymphoniaDecoder, &factory, &cache)
        .run(&wav, SampleRate(48_000), &CancelToken::new(), &mut |_| {})
        .unwrap();
    assert!(!prepared.from_cache);
    assert_eq!(prepared.info.frames, FrameCount(48_000));

    let mut reader = cache.open(&prepared.key).unwrap();
    let mut out = vec![0.0_f32; 48_000];
    assert_eq!(reader.read(FrameCount(0), &mut out).unwrap(), 48_000);
    let peak = out[2_000..46_000].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
    assert!((peak - 0.5).abs() < 0.02, "peak {peak}");

    let again = PrepareSource::new(&SymphoniaDecoder, &factory, &cache)
        .run(&wav, SampleRate(48_000), &CancelToken::new(), &mut |_| {})
        .unwrap();
    assert!(again.from_cache);
}
```

- [ ] **Step 6: Run to verify failure**

Run: `cargo test -p infamous-adapter-audio-files`
Expected: FAIL to compile.

- [ ] **Step 7: Implement the adapter**

`cache.rs` (above the tests):

```rust
//! The f32 source cache: file format, writer, positioned reader.

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use infamous_application::{
    CacheWriter, ContentHash, PortError, SourceCache, SourceInfo, SourceOpener, SourceReader,
};
use infamous_domain::{CacheKey, Channels};
use infamous_units::{FrameCount, SampleRate};

const MAGIC: [u8; 4] = *b"IAF1";
const VERSION: u32 = 1;
const HEADER_LEN: u64 = 32;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy)]
struct Header {
    rate: u32,
    channels: u32,
    frames: u64,
    hash: u64,
}

impl Header {
    fn to_bytes(self) -> [u8; 32] {
        let mut b = [0_u8; 32];
        b[0..4].copy_from_slice(&MAGIC);
        b[4..8].copy_from_slice(&VERSION.to_le_bytes());
        b[8..12].copy_from_slice(&self.rate.to_le_bytes());
        b[12..16].copy_from_slice(&self.channels.to_le_bytes());
        b[16..24].copy_from_slice(&self.frames.to_le_bytes());
        b[24..32].copy_from_slice(&self.hash.to_le_bytes());
        b
    }

    fn parse(b: &[u8; 32]) -> Result<Self, String> {
        if b[0..4] != MAGIC {
            return Err("not an infamous-audio cache file".into());
        }
        let version = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        if version != VERSION {
            return Err(format!("unsupported cache format version {version}"));
        }
        let rate = u32::from_le_bytes([b[8], b[9], b[10], b[11]]);
        let channels = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
        if rate == 0 || !(1..=2).contains(&channels) {
            return Err("invalid cache header".into());
        }
        let mut frames = [0_u8; 8];
        frames.copy_from_slice(&b[16..24]);
        let mut hash = [0_u8; 8];
        hash.copy_from_slice(&b[24..32]);
        Ok(Self { rate, channels, frames: u64::from_le_bytes(frames), hash: u64::from_le_bytes(hash) })
    }

    fn info(self) -> Option<SourceInfo> {
        Some(SourceInfo {
            frames: FrameCount(self.frames),
            channels: Channels::from_count(self.channels as usize)?,
            sample_rate: SampleRate(self.rate),
        })
    }
}

fn io_error(context: &str, error: std::io::Error) -> PortError {
    PortError(format!("{context}: {error}"))
}

/// Reads and validates the header, including that the file has exactly the promised length.
fn validated_header(file: &File) -> Result<(Header, SourceInfo), String> {
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let mut bytes = [0_u8; 32];
    file.read_exact_at(&mut bytes, 0).map_err(|e| format!("cannot read the header: {e}"))?;
    let header = Header::parse(&bytes)?;
    let expected = HEADER_LEN + header.frames * u64::from(header.channels) * 4;
    if length != expected {
        return Err(format!("cache file has {length} bytes, expected {expected}"));
    }
    let info = header.info().ok_or("unsupported channel count")?;
    Ok((header, info))
}

fn key_hash(key: &CacheKey) -> u64 {
    let hex = key.0.split('-').next().unwrap_or("");
    u64::from_str_radix(&hex[..hex.len().min(16)], 16).unwrap_or(0)
}

/// The cache directory with its entries `{key}.f32`.
#[derive(Debug, Clone)]
pub struct FileSourceCache {
    directory: PathBuf,
}

impl FileSourceCache {
    /// A cache in `directory` (created on first write).
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self { directory: directory.into() }
    }

    fn path_for(&self, key: &CacheKey) -> PathBuf {
        self.directory.join(format!("{}.f32", key.0))
    }
}

impl SourceCache for FileSourceCache {
    fn fingerprint(&self, path: &Path) -> Result<ContentHash, PortError> {
        let mut file = File::open(path).map_err(|e| io_error(&format!("cannot open {}", path.display()), e))?;
        let mut hasher = blake3::Hasher::new();
        let mut buffer = vec![0_u8; 1 << 20];
        loop {
            let read = file.read(&mut buffer).map_err(|e| io_error("cannot read the file", e))?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok(ContentHash(hasher.finalize().to_hex().as_str()[..32].to_owned()))
    }

    fn lookup(&self, key: &CacheKey) -> Result<Option<SourceInfo>, PortError> {
        let file = match File::open(self.path_for(key)) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_error("cannot open the cache entry", e)),
        };
        // A damaged entry is treated as absent so that it is rebuilt.
        Ok(validated_header(&file).ok().map(|(_, info)| info))
    }

    fn begin(
        &self,
        key: &CacheKey,
        channels: Channels,
        rate: SampleRate,
    ) -> Result<Box<dyn CacheWriter>, PortError> {
        fs::create_dir_all(&self.directory).map_err(|e| io_error("cannot create the cache directory", e))?;
        let target = self.path_for(key);
        let name = target.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let temp = self.directory.join(format!(
            "{name}.tmp-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| io_error("cannot create the cache file", e))?;
        let header = Header { rate: rate.0, channels: channels.count() as u32, frames: 0, hash: key_hash(key) };
        let mut out = BufWriter::new(file);
        out.write_all(&header.to_bytes()).map_err(|e| io_error("cannot write the header", e))?;
        Ok(Box::new(FileCacheWriter { temp, target, out, header, samples: 0, committed: false }))
    }
}

struct FileCacheWriter {
    temp: PathBuf,
    target: PathBuf,
    out: BufWriter<File>,
    header: Header,
    samples: u64,
    committed: bool,
}

impl CacheWriter for FileCacheWriter {
    fn write(&mut self, interleaved: &[f32]) -> Result<(), PortError> {
        for sample in interleaved {
            self.out
                .write_all(&sample.to_le_bytes())
                .map_err(|e| io_error("cannot write the cache file", e))?;
        }
        self.samples += interleaved.len() as u64;
        Ok(())
    }

    fn commit(mut self: Box<Self>) -> Result<SourceInfo, PortError> {
        let channels = u64::from(self.header.channels);
        if !self.samples.is_multiple_of(channels) {
            return Err(PortError("sample count is not a multiple of the channel count".into()));
        }
        let frames = self.samples / channels;
        let header = Header { frames, ..self.header };
        self.out.flush().map_err(|e| io_error("cannot flush the cache file", e))?;
        let file = self.out.get_ref();
        file.write_all_at(&header.to_bytes(), 0).map_err(|e| io_error("cannot finish the header", e))?;
        file.sync_all().map_err(|e| io_error("cannot sync the cache file", e))?;
        fs::rename(&self.temp, &self.target).map_err(|e| io_error("cannot publish the cache file", e))?;
        self.committed = true;
        header.info().ok_or_else(|| PortError("unsupported channel count".into()))
    }
}

impl Drop for FileCacheWriter {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.temp);
        }
    }
}

impl SourceOpener for FileSourceCache {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        let path = self.path_for(key);
        let file = File::open(&path).map_err(|e| io_error(&format!("cannot open {}", path.display()), e))?;
        let (_, info) = validated_header(&file).map_err(PortError)?;
        Ok(Box::new(FileSourceReader { file, info, scratch: Vec::new() }))
    }
}

struct FileSourceReader {
    file: File,
    info: SourceInfo,
    scratch: Vec<u8>,
}

impl SourceReader for FileSourceReader {
    fn info(&self) -> SourceInfo {
        self.info
    }

    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError> {
        let channels = self.info.channels.count();
        let total = self.info.frames.0;
        if start.0 >= total || out.len() < channels {
            return Ok(0);
        }
        let wanted = ((out.len() / channels) as u64).min(total - start.0) as usize;
        self.scratch.resize(wanted * channels * 4, 0);
        let offset = HEADER_LEN + start.0 * channels as u64 * 4;
        let mut read = 0;
        while read < self.scratch.len() {
            match self.file.read_at(&mut self.scratch[read..], offset + read as u64) {
                Ok(0) => break,
                Ok(n) => read += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(io_error("cannot read the cache file", e)),
            }
        }
        let frames = read / (channels * 4);
        for (slot, bytes) in out.iter_mut().zip(self.scratch[..frames * channels * 4].as_chunks::<4>().0) {
            *slot = f32::from_le_bytes(*bytes);
        }
        Ok(frames)
    }
}
```

`decode.rs` (above the tests; this file touches the `symphonia` API, adjust names per the pinned
version if needed):

```rust
//! Decoding with symphonia: WAV, FLAC, MP3, OGG/Vorbis, AAC/M4A, AIFF and more.

use std::fs::File;
use std::path::Path;

use infamous_application::{AudioDecoder, DecodeStream, DecodedInfo, PortError};
use infamous_domain::Channels;
use infamous_units::SampleRate;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// The symphonia-based decoder.
#[derive(Debug, Clone, Copy, Default)]
pub struct SymphoniaDecoder;

struct SymphoniaStream {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    info: DecodedInfo,
}

fn error(context: &str, e: impl std::fmt::Display) -> PortError {
    PortError(format!("{context}: {e}"))
}

impl AudioDecoder for SymphoniaDecoder {
    fn open(&self, path: &Path) -> Result<Box<dyn DecodeStream>, PortError> {
        let file = File::open(path).map_err(|e| error(&format!("cannot open {}", path.display()), e))?;
        let source = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(extension);
        }
        let probed = symphonia::default::get_probe()
            .format(&hint, source, &FormatOptions::default(), &MetadataOptions::default())
            .map_err(|e| error("unsupported or damaged audio file", e))?;
        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| PortError("the file has no audio track".into()))?;
        let rate = track
            .codec_params
            .sample_rate
            .ok_or_else(|| PortError("the file does not state a sample rate".into()))?;
        let count = track
            .codec_params
            .channels
            .map(|c| c.count())
            .ok_or_else(|| PortError("the file does not state its channels".into()))?;
        let channels = Channels::from_count(count)
            .ok_or_else(|| PortError(format!("unsupported channel layout: {count} channels")))?;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| error("unsupported codec", e))?;
        let track_id = track.id;
        Ok(Box::new(SymphoniaStream {
            format,
            decoder,
            track_id,
            info: DecodedInfo { sample_rate: SampleRate(rate), channels },
        }))
    }

    fn version(&self) -> u32 {
        1
    }
}

impl DecodeStream for SymphoniaStream {
    fn info(&self) -> DecodedInfo {
        self.info
    }

    fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, PortError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false);
                }
                Err(SymphoniaError::ResetRequired) => return Ok(false),
                Err(e) => return Err(error("cannot read the audio stream", e)),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
                    buffer.copy_interleaved_ref(decoded);
                    out.extend_from_slice(buffer.samples());
                    return Ok(true);
                }
                // A damaged packet is skipped, as players do.
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(e) => return Err(error("cannot decode the audio stream", e)),
            }
        }
    }
}
```

`resample.rs` (above the tests; touches the `rubato` API, adjust per the pinned version):

```rust
//! Offline sample-rate conversion with rubato's high-quality sinc resampler (`SincFixedIn`).

use infamous_application::{PortError, Resampler, ResamplerFactory};
use infamous_domain::Channels;
use infamous_units::SampleRate;
use rubato::{
    Resampler as _, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

const CHUNK_FRAMES: usize = 1_024;

/// High-quality offline settings (long sinc, Blackman-Harris window).
fn sinc_parameters() -> SincInterpolationParameters {
    SincInterpolationParameters {
        sinc_len: 256,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Linear,
        oversampling_factor: 256,
        window: WindowFunction::BlackmanHarris2,
    }
}

/// Creates rubato-based converters.
#[derive(Debug, Clone, Copy, Default)]
pub struct RubatoFactory;

struct RubatoResampler {
    inner: SincFixedIn<f32>,
    channels: usize,
    pending: Vec<Vec<f32>>,
    ratio: f64,
    frames_in: u64,
    frames_out: u64,
}

fn error(e: impl std::fmt::Display) -> PortError {
    PortError(format!("resampling failed: {e}"))
}

impl ResamplerFactory for RubatoFactory {
    fn create(
        &self,
        from: SampleRate,
        to: SampleRate,
        channels: Channels,
    ) -> Result<Box<dyn Resampler>, PortError> {
        let ratio = f64::from(to.0) / f64::from(from.0);
        let inner = SincFixedIn::<f32>::new(ratio, 1.0, sinc_parameters(), CHUNK_FRAMES, channels.count())
            .map_err(error)?;
        // No leading frames are skipped: `SincFixedIn`'s first output frame already lines up with
        // the first input frame (an impulse at input frame n comes out at n · ratio). Its
        // `output_delay()` (half the sinc length) must not be skipped, or the start is cut off.
        Ok(Box::new(RubatoResampler {
            inner,
            channels: channels.count(),
            pending: vec![Vec::new(); channels.count()],
            ratio,
            frames_in: 0,
            frames_out: 0,
        }))
    }

    fn version(&self) -> u32 {
        1
    }
}

impl RubatoResampler {
    fn run_chunks(&mut self, out: &mut Vec<f32>) -> Result<(), PortError> {
        loop {
            let need = self.inner.input_frames_next();
            if self.pending[0].len() < need {
                return Ok(());
            }
            let chunk: Vec<Vec<f32>> = self.pending.iter_mut().map(|p| p.drain(..need).collect()).collect();
            let produced = self.inner.process(&chunk, None).map_err(error)?;
            self.emit(&produced, out);
        }
    }

    fn emit(&mut self, planar: &[Vec<f32>], out: &mut Vec<f32>) {
        let frames = planar.first().map_or(0, Vec::len);
        for i in 0..frames {
            for channel in planar {
                out.push(channel[i]);
            }
            self.frames_out += 1;
        }
    }
}

impl Resampler for RubatoResampler {
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), PortError> {
        for frame in input.chunks_exact(self.channels) {
            for (c, sample) in frame.iter().enumerate() {
                self.pending[c].push(*sample);
            }
        }
        self.frames_in += (input.len() / self.channels) as u64;
        self.run_chunks(out)
    }

    fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), PortError> {
        let expected = (self.frames_in as f64 * self.ratio).round() as u64;
        // Zero-pad: feed silent chunks until every real frame has come out of the filter.
        while self.frames_out < expected {
            let need = self.inner.input_frames_next();
            for p in &mut self.pending {
                p.resize(need.max(p.len()), 0.0);
            }
            self.run_chunks(out)?;
        }
        let extra = (self.frames_out - expected) as usize;
        out.truncate(out.len() - extra * self.channels);
        self.frames_out = expected;
        Ok(())
    }
}
```

- [ ] **Step 8: Run to verify everything passes**

Run: `cargo test -p infamous-adapter-audio-files && cargo test --workspace --all-features`
Expected: PASS. If `block_size_of_the_input_does_not_change_the_result` fails because rubato's
chunking makes tiny differences larger than `1e-4`, report the measured maximum difference; do
not silently widen the tolerance.

- [ ] **Step 9: Lint, licence check and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check && cargo deny check`
Expected: clean. `symphonia` is MPL-2.0: allowed since the user's decision (unmodified
dependency); any other new licence that is not on the allow list must be reported, not added.

```bash
git add Cargo.toml Cargo.lock crates/application crates/adapters/audio-files
git commit -m "feat(audio-files): add source preparation, f32 cache, symphonia decoder and rubato resampler"
```
