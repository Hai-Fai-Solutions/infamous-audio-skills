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
///
/// Every error names the file it is about: a consumer that shows only the message must
/// still be able to say which file failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PrepareError {
    /// An adapter failed (decode error, unsupported layout, disk).
    #[error("{0}")]
    Port(#[from] PortError),
    /// The job was cancelled; no cache entry was left behind.
    #[error("the preparation of {file} was cancelled")]
    Cancelled {
        /// The file that was being prepared.
        file: String,
    },
    /// The file decoded to zero frames.
    #[error("the file {file} contains no audio")]
    Empty {
        /// The file that decoded to nothing.
        file: String,
    },
}

impl PrepareError {
    /// The job was cancelled while `file` was being prepared.
    pub fn cancelled(file: &Path) -> Self {
        Self::Cancelled {
            file: file_name(file),
        }
    }

    /// The file `file` decoded to zero frames.
    pub fn empty(file: &Path) -> Self {
        Self::Empty {
            file: file_name(file),
        }
    }

    /// The error, with the name of `file` in it.
    ///
    /// A [`Port`](Self::Port) error carries the name in its message; the other two carry it
    /// in a field of their own, so the name travels with the error wherever it goes.
    pub fn named(self, file: &Path) -> Self {
        let name = file_name(file);
        match self {
            Self::Port(port) => Self::Port(PortError(format!("{name}: {port}"))),
            Self::Cancelled { .. } => Self::Cancelled { file: name },
            Self::Empty { .. } => Self::Empty { file: name },
        }
    }
}

/// The name a file is known by in a message: its file name, never its whole path.
fn file_name(file: &Path) -> String {
    file.file_name()
        .unwrap_or(file.as_os_str())
        .to_string_lossy()
        .into_owned()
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
        Self {
            decoder,
            resamplers,
            cache,
        }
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
        let key = cache_key(
            &hash,
            project_rate,
            self.decoder.version(),
            self.resamplers.version(),
        );
        if let Some(info) = self.cache.lookup(&key)? {
            return Ok(PreparedSource {
                key,
                info,
                from_cache: true,
            });
        }

        let mut stream = self.decoder.open(path)?;
        let source = stream.info();
        let channels = source.channels.count();
        let mut resampler = if source.sample_rate == project_rate {
            None
        } else {
            Some(
                self.resamplers
                    .create(source.sample_rate, project_rate, source.channels)?,
            )
        };
        let mut writer = self.cache.begin(&key, source.channels, project_rate)?;

        let mut decoded: Vec<f32> = Vec::new();
        let mut converted: Vec<f32> = Vec::new();
        let mut input_frames = 0_u64;
        let mut written_frames = 0_u64;
        loop {
            if cancel.is_cancelled() {
                return Err(PrepareError::cancelled(path));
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
                return Err(PrepareError::cancelled(path));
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
            return Err(PrepareError::empty(path));
        }
        let info = writer.commit()?;
        Ok(PreparedSource {
            key,
            info,
            from_cache: false,
        })
    }
}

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
        let decoder = FakeDecoder::new(
            RATE,
            Channels::Mono,
            vec![f32::NAN, 1.0, f32::INFINITY, -f32::INFINITY],
        );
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
        assert_eq!(
            cache.samples(&prepared.key),
            Some(vec![1.0, 1.0, 2.0, 2.0, 3.0, 3.0])
        );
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
        let decoder =
            FakeDecoder::new(RATE, Channels::Mono, vec![0.5; 1_000]).with_chunk_frames(10);
        let cache = FakeSourceCache::default();
        let cancel = CancelToken::new();
        let factory = FakeResamplerFactory;
        let c2 = cancel.clone();
        let result = PrepareSource::new(&decoder, &factory, &cache).run(
            &path(),
            RATE,
            &cancel,
            &mut |done| {
                if done >= 30 {
                    c2.cancel();
                }
            },
        );
        assert_eq!(result, Err(PrepareError::cancelled(&path())));
        assert_eq!(cache.entry_count(), 0);
    }

    #[test]
    fn an_empty_file_is_an_error() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![]);
        let cache = FakeSourceCache::default();
        assert_eq!(
            prepare(&decoder, &cache, RATE, &CancelToken::new()),
            Err(PrepareError::empty(&path()))
        );
        assert_eq!(cache.entry_count(), 0);
    }
}
