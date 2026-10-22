//! Peak files beside the cache entries: `cache/<key>.peaks` (spec section 4).

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use infamous_application::{CancelToken, PeakStore, PortError, SourceOpener};
use infamous_domain::{CacheKey, Channels};
use infamous_dsp::{PeakBuilder, PeakPair, PeakPyramid};
use infamous_units::FrameCount;

use crate::FileSourceCache;

const MAGIC: [u8; 4] = *b"IAPK";
const VERSION: u16 = 1;
const HEADER_LEN: usize = 24;
/// The largest peak file that is read (a 3-hour stereo stem is about 22 MB).
pub(crate) const MAX_PEAK_FILE: u64 = 64 * 1024 * 1024;
/// Frames read from the cache entry per step while building.
const CHUNK_FRAMES: usize = 65_536;
/// A header claiming more levels than any pyramid of `u64` frames can have is refused
/// before anything is allocated (a pyramid with a base of one bucket has at most 33).
const MAX_LEVELS: usize = 64;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Peak files beside the cache entries; stateless, so one store serves every project.
#[derive(Debug, Clone, Copy, Default)]
pub struct FilePeakStore;

impl FilePeakStore {
    /// A store.
    pub fn new() -> Self {
        Self
    }
}

fn peak_path(cache_dir: &Path, key: &CacheKey) -> PathBuf {
    cache_dir.join(format!("{}.peaks", key.0))
}

/// The bytes of a peak file for a source of `channels` channels (peaks are already
/// folded across channels, so the count is only ever used for checks).
pub(crate) fn encode(p: &PeakPyramid, channels: u16) -> Vec<u8> {
    let pairs: usize = (0..p.level_count()).map(|l| p.level(l).len()).sum();
    let mut out = Vec::with_capacity(HEADER_LEN + pairs * 4);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&p.frames().to_le_bytes());
    out.extend_from_slice(&p.base_frames().to_le_bytes());
    // A pyramid of u64 frames with a base of 128 and factor 4 has at most 30 levels.
    out.extend_from_slice(&(p.level_count() as u16).to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    for level in 0..p.level_count() {
        for pair in p.level(level) {
            out.extend_from_slice(&pair.min.to_le_bytes());
            out.extend_from_slice(&pair.max.to_le_bytes());
        }
    }
    out
}

/// A decoded peak file: the channels it was written for and the pyramid itself.
struct Stored {
    channels: u16,
    peaks: PeakPyramid,
}

/// A pyramid from the bytes of a peak file, or `None` when anything does not fit.
///
/// The production path uses [`decode_stored`] (it also needs the channels); this
/// wrapper exists for the decode tests.
#[cfg(test)]
pub(crate) fn decode(bytes: &[u8]) -> Option<PeakPyramid> {
    decode_stored(bytes).map(|stored| stored.peaks)
}

/// The full content of a peak file, or `None` when anything does not fit.
///
/// Every count in the header is computed with checked arithmetic, and the implied
/// total is held against the [`MAX_PEAK_FILE`] cap **before** any of the level vectors
/// is allocated: [`PeakPyramid::from_levels`] validates only after the caller has
/// built its vectors, so an over-large header must be refused here, not there.
fn decode_stored(bytes: &[u8]) -> Option<Stored> {
    let header = bytes.get(..HEADER_LEN)?;
    if header[0..4] != MAGIC || u16::from_le_bytes([header[4], header[5]]) != VERSION {
        return None;
    }
    let channels = u16::from_le_bytes([header[6], header[7]]);
    // Only the layouts the cache supports (one or two channels) are ever folded;
    // a file claiming anything else is not ours.
    Channels::from_count(usize::from(channels))?;
    let frames = u64::from_le_bytes(header[8..16].try_into().ok()?);
    let base = u32::from_le_bytes(header[16..20].try_into().ok()?);
    let levels = usize::from(u16::from_le_bytes([header[20], header[21]]));
    if base == 0 || levels == 0 || levels > MAX_LEVELS {
        return None;
    }
    // The length the header implies, with checked arithmetic, before anything is allocated.
    let mut expected: u64 = HEADER_LEN as u64;
    let mut bucket = u64::from(base);
    let mut counts = Vec::with_capacity(levels);
    for _ in 0..levels {
        let count = frames.div_ceil(bucket);
        expected = expected.checked_add(count.checked_mul(4)?)?;
        counts.push(usize::try_from(count).ok()?);
        bucket = bucket.saturating_mul(4);
    }
    // Round-2 review note: a header over the 64 MiB cap is refused here, before a
    // single `Vec<PeakPair>` is allocated; only the bounded `counts` exists so far.
    if expected > MAX_PEAK_FILE {
        return None;
    }
    if expected != u64::try_from(bytes.len()).ok()? {
        return None;
    }
    let (pairs, _) = bytes[HEADER_LEN..].as_chunks::<4>();
    let mut data = pairs.iter();
    let mut out = Vec::with_capacity(levels);
    for count in counts {
        let level: Vec<PeakPair> = data
            .by_ref()
            .take(count)
            .map(|c| PeakPair {
                min: i16::from_le_bytes([c[0], c[1]]),
                max: i16::from_le_bytes([c[2], c[3]]),
            })
            .collect();
        out.push(level);
    }
    Some(Stored {
        channels,
        peaks: PeakPyramid::from_levels(frames, base, out).ok()?,
    })
}

/// Reads the peak file; `None` when it is missing, too large or damaged.
fn load(path: &Path) -> Option<Stored> {
    let file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > MAX_PEAK_FILE {
        return None;
    }
    let mut bytes = Vec::with_capacity(usize::try_from(len).ok()?);
    file.take(MAX_PEAK_FILE).read_to_end(&mut bytes).ok()?;
    decode_stored(&bytes)
}

/// Writes a whole file and flushes it to the disk.
fn write_synced(temp: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = File::create(temp)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Writes `bytes` to `path` through a temporary file in the same folder:
/// create, `sync_all`, `rename` — the peak file is never seen half-written.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let temp = path.with_file_name(format!(
        "{name}.tmp-{}-{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = write_synced(&temp, bytes).and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

impl PeakStore for FilePeakStore {
    fn peaks(
        &self,
        cache_dir: &Path,
        key: &CacheKey,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PeakPyramid, PortError> {
        let mut reader = FileSourceCache::new(cache_dir).open(key)?;
        let info = reader.info();
        let path = peak_path(cache_dir, key);
        // A damaged, foreign or stale file is *missing*: rebuilt, never an error dialog.
        if let Some(stored) = load(&path)
            && usize::from(stored.channels) == info.channels.count()
            && stored.peaks.frames() == info.frames.0
        {
            progress(1.0);
            return Ok(stored.peaks);
        }
        let channels = info.channels.count();
        let mut builder = PeakBuilder::new(channels);
        let mut buffer = vec![0.0_f32; CHUNK_FRAMES * channels];
        let mut position = 0_u64;
        let total = info.frames.0.max(1) as f32;
        while position < info.frames.0 {
            if cancel.is_cancelled() {
                return Err(PortError("building the waveform was cancelled".into()));
            }
            let read = reader.read(FrameCount(position), &mut buffer)?;
            if read == 0 {
                break;
            }
            builder.push(&buffer[..read * channels]);
            position += read as u64;
            progress(position as f32 / total);
        }
        let peaks = builder.finish();
        let channel_count = u16::try_from(channels).unwrap_or(1);
        if let Err(error) = write_atomic(&path, &encode(&peaks, channel_count)) {
            tracing::warn!(path = %path.display(), %error, "the waveform could not be stored; it is rebuilt next time");
        }
        Ok(peaks)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use infamous_application::{CancelToken, PeakStore, SourceCache};
    use infamous_domain::{CacheKey, Channels};
    use infamous_dsp::{PEAK_BASE_FRAMES, PeakBuilder, PeakPyramid};
    use infamous_units::SampleRate;

    use super::*;
    use crate::FileSourceCache;

    fn key() -> CacheKey {
        CacheKey("abc-48000-d1-r1".into())
    }

    fn entry_with(dir: &Path, samples: &[f32]) {
        let cache = FileSourceCache::new(dir);
        let _ = fs::remove_file(dir.join(format!("{}.f32", key().0)));
        let mut writer = cache
            .begin(&key(), Channels::Stereo, SampleRate(48_000))
            .unwrap();
        writer.write(samples).unwrap();
        writer.commit().unwrap();
    }

    /// Writes a stereo cache entry of `frames` frames of a ramp and returns the samples.
    fn entry(dir: &Path, frames: usize) -> Vec<f32> {
        let samples: Vec<f32> = (0..frames * 2)
            .map(|n| (n as f32 / (frames * 2) as f32) * 2.0 - 1.0)
            .collect();
        entry_with(dir, &samples);
        samples
    }

    fn expected(samples: &[f32]) -> PeakPyramid {
        let mut b = PeakBuilder::new(2);
        b.push(samples);
        b.finish()
    }

    fn peaks(dir: &Path) -> PeakPyramid {
        FilePeakStore::new()
            .peaks(dir, &key(), &CancelToken::new(), &mut |_| {})
            .unwrap()
    }

    fn peak_file(dir: &Path) -> std::path::PathBuf {
        dir.join(format!("{}.peaks", key().0))
    }

    fn quiet(frames: usize) -> Vec<f32> {
        vec![0.3_f32; 2 * frames]
    }

    #[test]
    fn missing_peaks_are_built_from_the_cache_entry_and_written() {
        let dir = tempfile::tempdir().unwrap();
        let samples = entry(dir.path(), 70_000);
        assert_eq!(peaks(dir.path()), expected(&samples));
        assert!(peak_file(dir.path()).is_file());
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".tmp-")
            })
            .collect();
        assert!(leftovers.is_empty(), "no temporary file stays behind");
    }

    #[test]
    fn a_valid_file_is_read_not_rebuilt() {
        let dir = tempfile::tempdir().unwrap();
        let samples = entry(dir.path(), 10_000);
        let first = peaks(dir.path());
        // Replace the cache entry's audio with silence of the same length: a rebuild would differ.
        entry_with(dir.path(), &quiet(samples.len() / 2));
        assert_eq!(peaks(dir.path()), first);
    }

    #[test]
    fn encode_and_decode_round_trip() {
        let samples = quiet(9_999);
        let p = expected(&samples);
        assert_eq!(decode(&encode(&p, 2)), Some(p));
    }

    #[test]
    fn a_truncated_file_is_missing() {
        let samples = quiet(9_999);
        let mut bytes = encode(&expected(&samples), 2);
        bytes.truncate(bytes.len() - 1);
        assert_eq!(decode(&bytes), None);
        assert_eq!(decode(&bytes[..10]), None);
    }

    #[test]
    fn a_header_that_lies_about_its_length_is_missing() {
        let samples = quiet(500);
        let mut bytes = encode(&expected(&samples), 2);
        bytes[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(decode(&bytes), None, "refused before any allocation");
        // A header whose per-level bucket counts are merely over the 64 MiB cap is
        // refused the same way — before any of the level vectors is allocated.
        let mut over_cap = encode(&expected(&samples), 2);
        over_cap[8..16].copy_from_slice(&(128_u64 * 20_000_000).to_le_bytes());
        assert_eq!(decode(&over_cap), None, "refused by the cap, not by luck");
    }

    /// A **self-consistent** file that is over the 64 MiB cap: every count in the header
    /// matches the bytes that follow, so each other check passes and only the cap can
    /// turn it away (round 7 review).
    #[test]
    fn a_self_consistent_file_over_the_cap_is_missing() {
        // 2 billion frames at the fixed base of 128: a pyramid of about 79 MiB.
        let frames = 2_000_000_000_u64;
        let mut header = Vec::new();
        header.extend_from_slice(&MAGIC);
        header.extend_from_slice(&VERSION.to_le_bytes());
        header.extend_from_slice(&2_u16.to_le_bytes());
        header.extend_from_slice(&frames.to_le_bytes());
        header.extend_from_slice(&PEAK_BASE_FRAMES.to_le_bytes());
        // The per-level counts exactly as `decode_stored` reads them back.
        let mut counts = Vec::new();
        let mut bucket = u64::from(PEAK_BASE_FRAMES);
        while frames.div_ceil(bucket) > 1 {
            counts.push(frames.div_ceil(bucket));
            bucket *= 4;
        }
        counts.push(1);
        header.extend_from_slice(&(counts.len() as u16).to_le_bytes());
        header.extend_from_slice(&0_u16.to_le_bytes());
        let total = HEADER_LEN as u64 + counts.iter().sum::<u64>() * 4;
        assert!(total > MAX_PEAK_FILE, "the fixture must be over the cap");
        let mut bytes = header;
        bytes.resize(total as usize, 0); // Zero pairs: every min and max is 0.
        assert_eq!(
            decode(&bytes),
            None,
            "refused by the cap, not by another check"
        );
    }

    #[test]
    fn another_version_or_magic_is_missing() {
        let samples = quiet(500);
        let good = encode(&expected(&samples), 2);
        let mut version = good.clone();
        version[4] = 2;
        assert_eq!(decode(&version), None);
        let mut magic = good;
        magic[0] = b'X';
        assert_eq!(decode(&magic), None);
    }

    #[test]
    fn a_damaged_file_is_rebuilt_on_the_next_request() {
        let dir = tempfile::tempdir().unwrap();
        let samples = entry(dir.path(), 5_000);
        fs::write(peak_file(dir.path()), b"garbage").unwrap();
        assert_eq!(peaks(dir.path()), expected(&samples));
        assert_eq!(
            decode(&fs::read(peak_file(dir.path())).unwrap()),
            Some(expected(&samples))
        );
    }

    #[test]
    fn a_file_over_the_cap_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let samples = entry(dir.path(), 1_000);
        let file = fs::File::create(peak_file(dir.path())).unwrap();
        file.set_len(MAX_PEAK_FILE + 1).unwrap();
        assert_eq!(peaks(dir.path()), expected(&samples));
    }

    #[test]
    fn peaks_of_another_length_are_rebuilt() {
        let dir = tempfile::tempdir().unwrap();
        entry(dir.path(), 4_000);
        peaks(dir.path());
        let samples = vec![0.5_f32; 2 * 6_000];
        entry_with(dir.path(), &samples);
        assert_eq!(peaks(dir.path()).frames(), 6_000);
    }

    #[test]
    fn a_file_for_other_channels_is_rebuilt() {
        let dir = tempfile::tempdir().unwrap();
        let samples = entry(dir.path(), 4_000);
        let first = peaks(dir.path());
        // The same pyramid, but written for mono: the file does not belong to this entry.
        fs::write(peak_file(dir.path()), encode(&first, 1)).unwrap();
        assert_eq!(peaks(dir.path()), expected(&samples));
        assert_eq!(
            fs::read(peak_file(dir.path())).unwrap(),
            encode(&first, 2),
            "the rebuilt file carries the entry's channels again"
        );
        // An impossible channel count is not even decodable.
        assert_eq!(decode(&encode(&first, 7)), None);
    }

    #[test]
    fn atomic_write() {
        let dir = tempfile::tempdir().unwrap();
        let samples = entry(dir.path(), 4_000);
        // A damaged file in place: it is replaced whole through a rename, not edited.
        fs::write(peak_file(dir.path()), b"old garbage").unwrap();
        let built = expected(&samples);
        assert_eq!(peaks(dir.path()), built);
        assert_eq!(
            fs::read(peak_file(dir.path())).unwrap(),
            encode(&built, 2),
            "the file lands complete, through a rename"
        );
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".tmp-")
            })
            .collect();
        assert!(leftovers.is_empty(), "no temporary file stays behind");
    }

    #[test]
    fn a_missing_cache_entry_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            FilePeakStore::new()
                .peaks(dir.path(), &key(), &CancelToken::new(), &mut |_| {})
                .is_err()
        );
    }

    #[test]
    fn a_cancelled_build_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        entry(dir.path(), 300_000);
        let cancel = CancelToken::new();
        cancel.cancel();
        assert!(
            FilePeakStore::new()
                .peaks(dir.path(), &key(), &cancel, &mut |_| {})
                .is_err()
        );
        assert!(!peak_file(dir.path()).exists());
    }
}
