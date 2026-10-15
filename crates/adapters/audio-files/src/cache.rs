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
        Ok(Self {
            rate,
            channels,
            frames: u64::from_le_bytes(frames),
            hash: u64::from_le_bytes(hash),
        })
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
    file.read_exact_at(&mut bytes, 0)
        .map_err(|e| format!("cannot read the header: {e}"))?;
    let header = Header::parse(&bytes)?;
    let frames_bytes = header
        .frames
        .checked_mul(u64::from(header.channels))
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "implausible frame count".to_owned())?;
    let expected = HEADER_LEN
        .checked_add(frames_bytes)
        .ok_or_else(|| "implausible frame count".to_owned())?;
    if length != expected {
        return Err(format!(
            "cache file has {length} bytes, expected {expected}"
        ));
    }
    let info = header.info().ok_or("unsupported channel count")?;
    Ok((header, info))
}

fn key_hash(key: &CacheKey) -> u64 {
    let hex = key.0.split('-').next().unwrap_or("");
    // Slice bytes, not `&str`: a byte 16 inside a multibyte char must not panic.
    let bytes = &hex.as_bytes()[..hex.len().min(16)];
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| u64::from_str_radix(s, 16).ok())
        .unwrap_or(0)
}

/// The cache directory with its entries `{key}.f32`.
#[derive(Debug, Clone)]
pub struct FileSourceCache {
    directory: PathBuf,
}

impl FileSourceCache {
    /// A cache in `directory` (created on first write).
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    fn path_for(&self, key: &CacheKey) -> PathBuf {
        self.directory.join(format!("{}.f32", key.0))
    }
}

impl SourceCache for FileSourceCache {
    fn fingerprint(&self, path: &Path) -> Result<ContentHash, PortError> {
        let mut file = File::open(path)
            .map_err(|e| io_error(&format!("cannot open {}", path.display()), e))?;
        let mut hasher = blake3::Hasher::new();
        let mut buffer = vec![0_u8; 1 << 20];
        loop {
            let read = file
                .read(&mut buffer)
                .map_err(|e| io_error("cannot read the file", e))?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok(ContentHash(
            hasher.finalize().to_hex().as_str()[..32].to_owned(),
        ))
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
        fs::create_dir_all(&self.directory)
            .map_err(|e| io_error("cannot create the cache directory", e))?;
        let target = self.path_for(key);
        let name = target
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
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
        let header = Header {
            rate: rate.0,
            channels: channels.count() as u32,
            frames: 0,
            hash: key_hash(key),
        };
        let mut out = BufWriter::new(file);
        out.write_all(&header.to_bytes())
            .map_err(|e| io_error("cannot write the header", e))?;
        Ok(Box::new(FileCacheWriter {
            temp,
            target,
            out,
            header,
            samples: 0,
            committed: false,
        }))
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
            return Err(PortError(
                "sample count is not a multiple of the channel count".into(),
            ));
        }
        let frames = self.samples / channels;
        let header = Header {
            frames,
            ..self.header
        };
        self.out
            .flush()
            .map_err(|e| io_error("cannot flush the cache file", e))?;
        let file = self.out.get_ref();
        file.write_all_at(&header.to_bytes(), 0)
            .map_err(|e| io_error("cannot finish the header", e))?;
        file.sync_all()
            .map_err(|e| io_error("cannot sync the cache file", e))?;
        fs::rename(&self.temp, &self.target)
            .map_err(|e| io_error("cannot publish the cache file", e))?;
        self.committed = true;
        header
            .info()
            .ok_or_else(|| PortError("unsupported channel count".into()))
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
        let file = File::open(&path)
            .map_err(|e| io_error(&format!("cannot open {}", path.display()), e))?;
        let (_, info) = validated_header(&file).map_err(PortError)?;
        Ok(Box::new(FileSourceReader {
            file,
            info,
            scratch: Vec::new(),
        }))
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
            match self
                .file
                .read_at(&mut self.scratch[read..], offset + read as u64)
            {
                Ok(0) => break,
                Ok(n) => read += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(io_error("cannot read the cache file", e)),
            }
        }
        let frames = read / (channels * 4);
        for (slot, bytes) in out
            .iter_mut()
            .zip(self.scratch[..frames * channels * 4].as_chunks::<4>().0)
        {
            *slot = f32::from_le_bytes(*bytes);
        }
        Ok(frames)
    }
}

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
        assert_eq!(
            (info.frames.0, info.channels, info.sample_rate),
            (10, Channels::Stereo, SampleRate(48_000))
        );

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
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(len - 40)
            .unwrap();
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
        let (a, b, c) = (
            dir.path().join("a.bin"),
            dir.path().join("b.bin"),
            dir.path().join("c.bin"),
        );
        fs::write(&a, b"same bytes").unwrap();
        fs::write(&b, b"same bytes").unwrap();
        fs::write(&c, b"other bytes").unwrap();
        assert_eq!(
            cache.fingerprint(&a).unwrap(),
            cache.fingerprint(&b).unwrap()
        );
        assert_ne!(
            cache.fingerprint(&a).unwrap(),
            cache.fingerprint(&c).unwrap()
        );
    }

    #[test]
    fn a_crafted_oversized_header_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let k = key("huge");
        let mut header = [0_u8; 32];
        header[0..4].copy_from_slice(&MAGIC);
        header[4..8].copy_from_slice(&VERSION.to_le_bytes());
        header[8..12].copy_from_slice(&48_000_u32.to_le_bytes());
        header[12..16].copy_from_slice(&1_u32.to_le_bytes());
        // frames = 2^62: times 4 channels-per-frame bytes this overflows u64.
        header[16..24].copy_from_slice(&(1_u64 << 62).to_le_bytes());
        fs::write(dir.path().join(format!("{}.f32", k.0)), header).unwrap();
        assert_eq!(cache.lookup(&k).unwrap(), None);
        assert!(cache.open(&k).is_err());
    }

    #[test]
    fn a_non_ascii_key_does_not_panic() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let k = CacheKey("日本語日本語-48000-d1-r1".to_owned());
        write_entry(&cache, &k, Channels::Mono, &[0.25, 0.5]);
        let info = cache.lookup(&k).unwrap().unwrap();
        assert_eq!(info.frames.0, 2);
        let mut reader = cache.open(&k).unwrap();
        let mut out = vec![0.0_f32; 2];
        assert_eq!(reader.read(FrameCount(0), &mut out).unwrap(), 2);
        assert_eq!(out, [0.25, 0.5]);
    }
}
