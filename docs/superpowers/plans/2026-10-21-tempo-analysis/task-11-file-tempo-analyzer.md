# Task 11 — `audio-files`: `FileTempoAnalyzer`

> Task 11 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 5, 9 · **Can run in parallel with:** none · **Shared files:** `crates/adapters/audio-files/src/lib.rs`, `crates/adapters/audio-files/Cargo.toml`

The adapter behind `TempoAnalyzer` (spec section 3, T9). It mixes the included stems straight from
their decoded `cache/` entries — mean over channels, then sum, as v0.11.0's `read_mono` and
`sum_signals` did — **without holding the mix in memory**: a `SampleSource` reads blocks on demand,
so a 3-hour rehearsal costs a few MB, not 2 GB. It runs `infamous_mir::beats::analyse` and turns
sample positions into project frames (the analysis runs at the project rate, so they are the same
numbers).

A read error cannot travel through `mir` (its only error is `Cancelled`): the source reads zeros,
remembers the error, and the progress callback returns `false`; the adapter then reports the
remembered error instead of "cancelled".

**Files:**
- Create: `crates/adapters/audio-files/src/tempo.rs`
- Modify: `crates/adapters/audio-files/src/lib.rs` (`mod tempo; pub use tempo::FileTempoAnalyzer;`)
- Modify: `crates/adapters/audio-files/Cargo.toml` (`infamous-mir.workspace = true`)

**Interfaces:**
- Consumes: Task 5 (`analyse`, `SampleSource`, `Stage`, `Analysis`), Task 9 (`TempoAnalyzer`,
  `TempoRequest`, `TempoResult`), `FileSourceCache::open` → `SourceReader { info, read }`.
- Produces: `pub struct FileTempoAnalyzer;` — `new()`, `impl TempoAnalyzer`
- Errors (as `PortError` text): `"<key>: the cache entry is at <r> Hz, the project at <p> Hz"`,
  `"<key>: <reader error>"`, `"the tempo analysis was cancelled"`

- [ ] **Step 1: Write the failing tests**

`crates/adapters/audio-files/src/tempo.rs`:

```rust
//! The tempo analysis over the decoded stems in `cache/` (spec section 3).

#[cfg(test)]
mod tests {
    use std::path::Path;

    use infamous_application::{CancelToken, SourceCache, TempoAnalyzer, TempoRequest};
    use infamous_domain::{CacheKey, Channels, TempoFactor};
    use infamous_mir::beats::{SliceSource, analyse};
    use infamous_units::{FrameCount, SampleRate};

    use super::*;
    use crate::FileSourceCache;

    fn entry(dir: &Path, key: &str, channels: Channels, rate: u32, samples: &[f32]) {
        let cache = FileSourceCache::new(dir);
        let mut w = cache.begin(&CacheKey(key.into()), channels, SampleRate(rate)).unwrap();
        w.write(samples).unwrap();
        w.commit().unwrap();
    }

    /// Clicks every half second (120 BPM), `seconds` long, mono.
    fn clicks(seconds: usize, amp: f32) -> Vec<f32> {
        let mut y = vec![0.0_f32; 48_000 * seconds];
        let mut n = 12_000;
        while n + 480 < y.len() {
            for k in 0..480 {
                y[n + k] = amp * (k as f32 * 0.2).sin();
            }
            n += 24_000;
        }
        y
    }

    fn request(dir: &Path, keys: &[&str]) -> TempoRequest {
        TempoRequest {
            cache_dir: dir.to_path_buf(),
            stems: keys.iter().map(|k| CacheKey((*k).into())).collect(),
            factor: TempoFactor::default(),
            sample_rate: SampleRate(48_000),
        }
    }

    #[test]
    fn the_stems_are_folded_and_summed_like_v0_11_0() {
        let dir = tempfile::tempdir().unwrap();
        let a = clicks(12, 0.4);
        let b: Vec<f32> = clicks(12, 0.2);
        // b is stereo with both channels equal: its mean is b itself.
        let b_stereo: Vec<f32> = b.iter().flat_map(|s| [*s, *s]).collect();
        entry(dir.path(), "a", Channels::Mono, 48_000, &a);
        entry(dir.path(), "b", Channels::Stereo, 48_000, &b_stereo);
        let got = FileTempoAnalyzer::new().analyse(&request(dir.path(), &["a", "b"]), &CancelToken::new(), &mut |_| {}).unwrap();
        let mix: Vec<f32> = a.iter().zip(&b).map(|(x, y)| x + y).collect();
        let expected = analyse(&mut SliceSource::new(&mix), 48_000, 0, &mut |_, _| true).unwrap();
        assert_eq!(got.beats, expected.beats.iter().map(|b| FrameCount(*b)).collect::<Vec<_>>());
        assert_eq!(got.estimate_bpm, expected.estimate_bpm);
    }

    #[test]
    fn stems_of_different_lengths_are_padded_with_silence() {
        let dir = tempfile::tempdir().unwrap();
        entry(dir.path(), "long", Channels::Mono, 48_000, &clicks(12, 0.4));
        entry(dir.path(), "short", Channels::Mono, 48_000, &clicks(3, 0.4));
        let got = FileTempoAnalyzer::new().analyse(&request(dir.path(), &["long", "short"]), &CancelToken::new(), &mut |_| {}).unwrap();
        assert!(got.beats.last().unwrap().0 > 48_000 * 9, "beats continue after the short stem ends");
    }

    #[test]
    fn a_cache_entry_at_another_rate_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        entry(dir.path(), "a", Channels::Mono, 44_100, &clicks(2, 0.4));
        let error = FileTempoAnalyzer::new().analyse(&request(dir.path(), &["a"]), &CancelToken::new(), &mut |_| {}).unwrap_err();
        assert!(error.0.contains("44100") && error.0.contains("48000"), "{}", error.0);
    }

    #[test]
    fn a_missing_cache_entry_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(FileTempoAnalyzer::new().analyse(&request(dir.path(), &["nope"]), &CancelToken::new(), &mut |_| {}).is_err());
    }

    #[test]
    fn a_cancelled_analysis_says_so() {
        let dir = tempfile::tempdir().unwrap();
        entry(dir.path(), "a", Channels::Mono, 48_000, &clicks(12, 0.4));
        let cancel = CancelToken::new();
        cancel.cancel();
        let error = FileTempoAnalyzer::new().analyse(&request(dir.path(), &["a"]), &cancel, &mut |_| {}).unwrap_err();
        assert_eq!(error.0, "the tempo analysis was cancelled");
    }

    #[test]
    fn progress_climbs_to_one() {
        let dir = tempfile::tempdir().unwrap();
        entry(dir.path(), "a", Channels::Mono, 48_000, &clicks(6, 0.4));
        let mut seen = Vec::new();
        FileTempoAnalyzer::new().analyse(&request(dir.path(), &["a"]), &CancelToken::new(), &mut |f| seen.push(f)).unwrap();
        assert!(seen.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(seen.last(), Some(&1.0));
    }

    #[test]
    fn the_block_source_reads_the_same_as_a_slice() {
        let dir = tempfile::tempdir().unwrap();
        let a = clicks(4, 0.4);
        entry(dir.path(), "a", Channels::Mono, 48_000, &a);
        let mut source = MixSource::open(dir.path(), &[CacheKey("a".into())], SampleRate(48_000)).unwrap();
        let mut out = vec![0.0_f32; 3_000];
        for start in [0, 70_000, 191_000, 300_000] {
            source.read(start, &mut out);
            let expected: Vec<f32> = (0..3_000).map(|i| a.get(start + i).copied().unwrap_or(0.0)).collect();
            assert_eq!(out, expected, "from {start}");
        }
    }
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-adapter-audio-files --release tempo::`
Expected: FAIL to compile — `FileTempoAnalyzer`, `MixSource` not found.

- [ ] **Step 3: Implement**

```rust
use std::path::Path;

use infamous_application::{CancelToken, PortError, SourceOpener, SourceReader, TempoAnalyzer, TempoRequest, TempoResult};
use infamous_domain::CacheKey;
use infamous_mir::beats::{SampleSource, Stage, analyse};
use infamous_units::{FrameCount, SampleRate};

use crate::FileSourceCache;

/// Samples kept per block of the mix.
const BLOCK: usize = 1 << 16;

/// The mono mix of several cache entries, read block by block.
pub(crate) struct MixSource {
    readers: Vec<(String, Box<dyn SourceReader>, usize)>, // key, reader, channels
    len: usize,
    block_start: usize,
    block: Vec<f32>,
    scratch: Vec<f32>,
    failure: Option<String>,
}

impl MixSource {
    /// Opens every entry; refuses one at another rate.
    pub(crate) fn open(cache_dir: &Path, keys: &[CacheKey], rate: SampleRate) -> Result<Self, PortError> {
        let cache = FileSourceCache::new(cache_dir);
        let mut readers = Vec::new();
        let mut len = 0;
        for key in keys {
            let reader = cache.open(key).map_err(|e| PortError(format!("{}: {}", key.0, e.0)))?;
            let info = reader.info();
            if info.sample_rate != rate {
                return Err(PortError(format!(
                    "{}: the cache entry is at {} Hz, the project at {} Hz",
                    key.0, info.sample_rate.0, rate.0
                )));
            }
            len = len.max(info.frames.0 as usize);
            readers.push((key.0.clone(), reader, info.channels.count()));
        }
        Ok(Self { readers, len, block_start: usize::MAX, block: vec![0.0; BLOCK], scratch: Vec::new(), failure: None })
    }

    /// Fills the block that starts at `start`: mean over channels per stem, summed over stems.
    fn fill(&mut self, start: usize) {
        self.block.fill(0.0);
        for (key, reader, channels) in &mut self.readers {
            self.scratch.resize(BLOCK * *channels, 0.0);
            match reader.read(FrameCount(start as u64), &mut self.scratch) {
                Ok(frames) => {
                    for (i, frame) in self.scratch[..frames * *channels].chunks_exact(*channels).enumerate() {
                        self.block[i] += frame.iter().sum::<f32>() / *channels as f32;
                    }
                }
                Err(error) => {
                    self.failure.get_or_insert_with(|| format!("{key}: {}", error.0));
                }
            }
        }
        self.block_start = start;
    }

    /// The first read error, if any.
    pub(crate) fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }
}

impl SampleSource for MixSource {
    fn len(&self) -> usize {
        self.len
    }

    fn read(&mut self, start: usize, out: &mut [f32]) {
        for (i, slot) in out.iter_mut().enumerate() {
            let at = start + i;
            if at >= self.len {
                *slot = 0.0;
                continue;
            }
            if at < self.block_start || at >= self.block_start.saturating_add(BLOCK) {
                // Blocks are aligned, so the overlapping STFT windows reuse them.
                self.fill(at - at % BLOCK);
            }
            *slot = self.block[at - self.block_start];
        }
    }
}

/// The tempo analysis over the stems' decoded audio in `cache/`.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileTempoAnalyzer;

impl FileTempoAnalyzer {
    /// An analyzer.
    pub fn new() -> Self {
        Self
    }
}

/// Where each stage sits in the overall progress.
fn overall(stage: Stage, fraction: f32) -> f32 {
    let (base, span) = match stage {
        Stage::Spectrum => (0.0, 0.2),
        Stage::Envelope => (0.2, 0.2),
        Stage::Tempo => (0.4, 0.4),
        Stage::Beats => (0.8, 0.2),
    };
    base + span * fraction.clamp(0.0, 1.0)
}

impl TempoAnalyzer for FileTempoAnalyzer {
    fn analyse(&self, request: &TempoRequest, cancel: &CancelToken, progress: &mut dyn FnMut(f32)) -> Result<TempoResult, PortError> {
        let mut source = MixSource::open(&request.cache_dir, &request.stems, request.sample_rate)?;
        let failed = source.failed_flag();
        let mut highest = 0.0_f32;
        let result = analyse(&mut source, request.sample_rate.0, request.factor.value(), &mut |stage, f| {
            // The tempogram runs twice (estimate and tracker): keep the bar from going back.
            highest = highest.max(overall(stage, f));
            progress(highest);
            !cancel.is_cancelled() && !failed.load(Ordering::Relaxed)
        });
        if let Some(failure) = source.failure() {
            return Err(PortError(failure.to_owned()));
        }
        let analysis = result.map_err(|_| PortError("the tempo analysis was cancelled".into()))?;
        progress(1.0);
        Ok(TempoResult {
            estimate_bpm: analysis.estimate_bpm,
            beats: analysis.beats.into_iter().map(FrameCount).collect(),
        })
    }
}
```

`MixSource` gets a `failed: Arc<AtomicBool>` set in `fill` next to `failure`, and
`fn failed_flag(&self) -> Arc<AtomicBool>` (a clone); the callback reads the flag, so a read error
stops the analysis at the next progress report (every 1 000 frames). Add
`use std::sync::Arc; use std::sync::atomic::{AtomicBool, Ordering};` to the imports.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-adapter-audio-files --release`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/adapters/audio-files
git commit -m "feat(audio-files): the tempo analysis over the decoded stems, mixed block by block"
```
