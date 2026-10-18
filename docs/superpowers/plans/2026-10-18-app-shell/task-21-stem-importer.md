# Task 21 — `adapters/audio-files`: `FileStemImporter`

> Task 21 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 11 · **Can run in parallel with:** 12, 20 · **Shared files (append conflicts possible):** none

The real `StemImporter` (Task 11). One call does what an import job needs, in this order: copy the
file into the project's `audio/` folder under a safe, unique name; hash it; decode, resample and cache
it with the existing `PrepareSource`. **Whatever happens, a failed or cancelled import leaves no file
behind** (Review Focus 4). It is stateless (the project's `cache/` folder arrives with each request), so it is `Send + Sync` and the
job closure can use it from any worker thread; it builds the cheap decoder and resampler objects per
call.

**Files:**
- Create: `crates/adapters/audio-files/src/importer.rs`, `crates/adapters/audio-files/tests/importer.rs`
- Modify: `crates/adapters/audio-files/src/lib.rs`

**Interfaces:**
- Consumes: `StemImporter`, `ImportRequest`, `ImportedStem`, `PrepareError`, `PreparedSource`,
  `PrepareSource`, `CancelToken` (Task 11 / existing), `FileSourceCache`, `RubatoFactory`, `SymphoniaDecoder`.
- Produces (`infamous_adapter_audio_files`): `FileStemImporter::new() -> Self` (unit-like, `Default`)
  implementing `StemImporter`; `SwitchableSourceStore::new() -> Self` (`Clone`, `Send + Sync`), a `SourceOpener` that reads
  from whichever project `cache/` it was last pointed at, and a `CacheLocation` (Task 9) to point it; `pub fn safe_audio_name(source: &Path, taken: &dyn Fn(&str) -> bool) -> String`.

Naming rule (`safe_audio_name`): take the file *name* (never any directory part), split at the last
`.`; the stem keeps ASCII letters and digits, space, `-` and `_` and turns everything else into `_`,
is trimmed of spaces, limited to 60 characters and falls back to `stem` when empty; the extension is
lower-cased, restricted to 1–5 ASCII alphanumerics and falls back to `wav`. When `taken(name)` is true
append `-2`, `-3`, … before the extension until it is free.

- [ ] **Step 1: Write the failing name tests**

`src/importer.rs`, tests for the pure function first (declare `mod importer; pub use importer::{FileStemImporter, safe_audio_name};`):

```rust
#[cfg(test)]
mod name_tests {
    use super::*;
    use std::path::Path;

    fn free(_: &str) -> bool { false }

    #[test]
    fn ordinary_names_are_kept() {
        assert_eq!(safe_audio_name(Path::new("/in/Kick Drum-1.WAV"), &free), "Kick Drum-1.wav");
    }

    #[test]
    fn path_syntax_and_odd_characters_are_neutralised() {
        assert_eq!(safe_audio_name(Path::new("/in/Bäss:live?.flac"), &free), "B_ss_live_.flac");
        assert_eq!(safe_audio_name(Path::new("../../evil.wav"), &free), "evil.wav");
        assert_eq!(safe_audio_name(Path::new("/in/.hidden"), &free), "_hidden.wav");
        assert_eq!(safe_audio_name(Path::new("/in/noext"), &free), "noext.wav");
        assert_eq!(safe_audio_name(Path::new("/in/a.thisisnotanext"), &free), "a.wav");
        assert_eq!(safe_audio_name(Path::new("/in/   .wav"), &free), "stem.wav");
    }

    #[test]
    fn long_names_are_cut() {
        let long = format!("/in/{}.wav", "x".repeat(200));
        assert_eq!(safe_audio_name(Path::new(&long), &free).len(), 60 + ".wav".len());
    }

    #[test]
    fn collisions_get_a_counter_before_the_extension() {
        let taken = |n: &str| matches!(n, "kick.wav" | "kick-2.wav");
        assert_eq!(safe_audio_name(Path::new("/in/kick.wav"), &taken), "kick-3.wav");
    }
}
```

- [ ] **Step 2: Run to verify they fail** — `cargo test -p infamous-adapter-audio-files name_tests` (FAIL: compile).

- [ ] **Step 3: Implement the name function**

```rust
//! The real stem importer: copy into the project, hash, decode, resample, cache.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use infamous_application::{
    CancelToken, ImportRequest, ImportedStem, PrepareError, PrepareSource, PreparedSource, PortError,
    SourceCache, StemImporter,
};
use infamous_units::SampleRate;

use crate::{FileSourceCache, RubatoFactory, SymphoniaDecoder};

const MAX_STEM_CHARS: usize = 60;

/// A file name for `source` that is safe inside `audio/` and not `taken`.
pub fn safe_audio_name(source: &Path, taken: &dyn Fn(&str) -> bool) -> String {
    let file = source.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let (stem, ext) = match file.rfind('.') {
        Some(0) | None => (file, ""),
        Some(at) => (&file[..at], &file[at + 1..]),
    };
    let cleaned: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '_' })
        .collect();
    let mut stem: String = cleaned.trim().chars().take(MAX_STEM_CHARS).collect();
    if stem.is_empty() {
        stem = "stem".into();
    }
    let ext = ext.to_ascii_lowercase();
    let ext = if (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) { ext } else { "wav".into() };
    let mut name = format!("{stem}.{ext}");
    let mut n = 2;
    while taken(&name) {
        name = format!("{stem}-{n}.{ext}");
        n += 1;
    }
    name
}
```

Run: `cargo test -p infamous-adapter-audio-files name_tests` — Expected: 4 passed. 
- [ ] **Step 4: Write the failing integration tests**

`tests/importer.rs`:

```rust
//! The importer against real files: a 44.1 kHz mono WAV becomes a 48 kHz cached stem inside the project.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use infamous_adapter_audio_files::FileStemImporter;
use infamous_application::{CancelToken, ImportRequest, PrepareError, StemImporter};
use infamous_units::{FrameCount, SampleRate};

fn tone(path: &Path, rate: u32, frames: u32) {
    let spec = hound::WavSpec { channels: 1, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..frames {
        let v = (2.0 * std::f32::consts::PI * 440.0 * n as f32 / rate as f32).sin() * 0.5;
        w.write_sample((v * 32_767.0) as i16).unwrap();
    }
    w.finalize().unwrap();
}

struct Setup {
    _root: tempfile::TempDir,
    inputs: PathBuf,
    audio: PathBuf,
    cache: PathBuf,
    importer: FileStemImporter,
}

fn setup() -> Setup {
    let root = tempfile::tempdir().unwrap();
    let inputs = root.path().join("in");
    let audio = root.path().join("Song.infamous/audio");
    std::fs::create_dir_all(&inputs).unwrap();
    std::fs::create_dir_all(&audio).unwrap();
    let cache = root.path().join("Song.infamous/cache");
    std::fs::create_dir_all(&cache).unwrap();
    Setup { _root: root, inputs, audio, cache, importer: FileStemImporter::new() }
}

fn request(s: &Setup, name: &str) -> ImportRequest {
    ImportRequest { source: s.inputs.join(name), audio_dir: s.audio.clone(), cache_dir: s.cache.clone(), rate: SampleRate(48_000) }
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[test]
fn an_import_copies_hashes_and_prepares() {
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 44_100, 44_100);
    let mut seen = Vec::new();
    let imported = s.importer.import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |f| seen.push(f)).unwrap();
    assert_eq!(imported.audio_file, "audio/kick.wav");
    assert_eq!(imported.display_name, "kick");
    assert_eq!(imported.prepared.info.frames, FrameCount(48_000));
    assert_eq!(imported.content_hash.len(), 64, "a blake3 hex digest");
    assert_eq!(files_in(&s.audio), ["kick.wav"]);
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "progress never goes backwards: {seen:?}");
    assert_eq!(seen.last().copied(), Some(1.0));
    // the copy is byte-identical to the original
    assert_eq!(std::fs::read(s.audio.join("kick.wav")).unwrap(), std::fs::read(s.inputs.join("kick.wav")).unwrap());
}

#[test]
fn importing_the_same_name_twice_keeps_both_copies() {
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 48_000, 4_800);
    let a = s.importer.import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {}).unwrap();
    let b = s.importer.import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {}).unwrap();
    assert_eq!((a.audio_file.as_str(), b.audio_file.as_str()), ("audio/kick.wav", "audio/kick-2.wav"));
    assert!(b.prepared.from_cache, "identical content reuses the cache entry");
}

#[test]
fn a_file_that_cannot_be_decoded_leaves_nothing_behind() {
    let s = setup();
    std::fs::write(s.inputs.join("notes.wav"), b"this is not audio at all").unwrap();
    let err = s.importer.import(&request(&s, "notes.wav"), &CancelToken::new(), &mut |_| {}).unwrap_err();
    assert!(matches!(err, PrepareError::Port(_)), "{err:?}");
    assert!(files_in(&s.audio).is_empty(), "{:?}", files_in(&s.audio));
}

#[test]
fn a_cancelled_import_leaves_nothing_behind() {
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 44_100, 44_100);
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = s.importer.import(&request(&s, "kick.wav"), &cancel, &mut |_| {}).unwrap_err();
    assert_eq!(err, PrepareError::Cancelled);
    assert!(files_in(&s.audio).is_empty());
}

#[test]
fn a_missing_source_is_an_error_not_a_panic() {
    let s = setup();
    assert!(s.importer.import(&request(&s, "nope.wav"), &CancelToken::new(), &mut |_| {}).is_err());
    assert!(files_in(&s.audio).is_empty());
}

#[test]
fn hostile_names_cannot_leave_the_audio_folder() {
    let s = setup();
    // a file literally named with spaces and odd characters
    tone(&s.inputs.join("Bäss: live?.wav"), 48_000, 4_800);
    let imported = s.importer.import(&request(&s, "Bäss: live?.wav"), &CancelToken::new(), &mut |_| {}).unwrap();
    assert_eq!(imported.audio_file, "audio/B_ss_ live_.wav");
    assert_eq!(files_in(&s.audio), ["B_ss_ live_.wav"]);
}

#[test]
fn preparing_an_existing_project_file_returns_its_cache_entry() {
    let s = setup();
    tone(&s.audio.join("kick.wav"), 44_100, 44_100);
    let prepared = s.importer.prepare(&s.audio.join("kick.wav"), &s.cache, SampleRate(48_000), &CancelToken::new(), &mut |_| {}).unwrap();
    assert_eq!(prepared.info.frames, FrameCount(48_000));
    let again = s.importer.prepare(&s.audio.join("kick.wav"), &s.cache, SampleRate(48_000), &CancelToken::new(), &mut |_| {}).unwrap();
    assert!(again.from_cache);
}
```

(`dev-dependencies` of the audio-files crate already include `tempfile` and `hound` is a normal
dependency; `hound` must be usable from the integration test — it is, as a dependency of the package.)

- [ ] **Step 5: Run to verify they fail** — `cargo test -p infamous-adapter-audio-files --test importer` (FAIL: `FileStemImporter` missing).

- [ ] **Step 6: Implement `FileStemImporter`**

Append to `src/importer.rs`:

```rust
/// Imports stems into a project folder and prepares them in that project's `cache/`.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileStemImporter;

impl FileStemImporter {
    /// An importer.
    pub fn new() -> Self {
        Self
    }

    fn cache(cache_dir: &Path) -> FileSourceCache {
        FileSourceCache::new(cache_dir)
    }

    fn run_prepare(
        &self,
        path: &Path,
        cache_dir: &Path,
        rate: SampleRate,
        cancel: &CancelToken,
        from: f32,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PreparedSource, PrepareError> {
        let (cache, factory) = (Self::cache(cache_dir), RubatoFactory);
        let span = 1.0 - from;
        let mut decoded_seconds = |frames: u64| {
            // The decoder does not know the length: approach 1.0 smoothly (half way at two minutes).
            let seconds = frames as f32 / rate.0.max(1) as f32;
            progress(from + span * (1.0 - 1.0 / (1.0 + seconds / 120.0)));
        };
        let prepared = PrepareSource::new(&SymphoniaDecoder, &factory, &cache).run(path, rate, cancel, &mut decoded_seconds)?;
        progress(1.0);
        Ok(prepared)
    }
}

/// Copies `source` to `target` through a temporary name, checking `cancel` every megabyte.
fn copy_atomically(source: &Path, target: &Path, cancel: &CancelToken, progress: &mut dyn FnMut(f32)) -> Result<(), PrepareError> {
    let port = |e: std::io::Error, path: &Path| PrepareError::Port(PortError(format!("{}: {e}", path.display())));
    let mut input = File::open(source).map_err(|e| port(e, source))?;
    let total = input.metadata().map_or(0, |m| m.len()).max(1);
    let mut temp_name = target.file_name().map(std::ffi::OsString::from).unwrap_or_default();
    temp_name.push(".importing");
    let temp = target.with_file_name(temp_name);
    let result = (|| {
        let mut output = File::create(&temp).map_err(|e| port(e, &temp))?;
        let mut buffer = vec![0_u8; 1 << 20];
        let mut done = 0_u64;
        loop {
            if cancel.is_cancelled() {
                return Err(PrepareError::Cancelled);
            }
            let n = input.read(&mut buffer).map_err(|e| port(e, source))?;
            if n == 0 {
                break;
            }
            output.write_all(&buffer[..n]).map_err(|e| port(e, &temp))?;
            done += n as u64;
            progress(0.3 * (done as f32 / total as f32).min(1.0));
        }
        output.sync_all().map_err(|e| port(e, &temp))?;
        fs::rename(&temp, target).map_err(|e| port(e, target))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

impl StemImporter for FileStemImporter {
    fn import(
        &self,
        request: &ImportRequest,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<ImportedStem, PrepareError> {
        if cancel.is_cancelled() {
            return Err(PrepareError::Cancelled);
        }
        let name = safe_audio_name(&request.source, &|n| request.audio_dir.join(n).exists());
        let target = request.audio_dir.join(&name);
        copy_atomically(&request.source, &target, cancel, progress)?;
        let outcome = (|| {
            let hash = Self::cache(&request.cache_dir).fingerprint(&target)?;
            let prepared = self.run_prepare(&target, &request.cache_dir, request.rate, cancel, 0.3, progress)?;
            Ok(ImportedStem {
                audio_file: format!("audio/{name}"),
                content_hash: hash.0,
                display_name: request.source.file_stem().and_then(|s| s.to_str()).unwrap_or("stem").to_owned(),
                prepared,
            })
        })();
        if outcome.is_err() {
            let _ = fs::remove_file(&target);
        }
        outcome
    }

    fn prepare(
        &self,
        audio_file: &Path,
        cache_dir: &Path,
        rate: SampleRate,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PreparedSource, PrepareError> {
        self.run_prepare(audio_file, cache_dir, rate, cancel, 0.0, progress)
    }
}
```

`SourceCache::fingerprint` returns a `ContentHash(String)` of blake3 hex (64 chars; if the cache
adapter uses a shorter digest, change the length assertion in the test to match, not the adapter).
`FileStemImporter` holds only a `PathBuf`, so it is `Send + Sync` and `Arc<dyn StemImporter>` works.
`display_name` is the *original* stem (`Bäss: live?`); only the file name on disk is sanitised.

- [ ] **Step 7: `SwitchableSourceStore` — failing test, then implementation**

The engine takes one `SourceOpener` when it is built, but each project has its own `cache/`. The store
is that one opener; the session points it at the open project's `cache/` (Task 9's `CacheLocation`).
Append to `tests/importer.rs`:

```rust
#[test]
fn the_switchable_store_reads_from_whichever_project_it_points_at() {
    use infamous_application::{CacheLocation, SourceOpener};
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 48_000, 4_800);
    let imported = s.importer.import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {}).unwrap();
    let store = SwitchableSourceStore::new();
    assert!(store.open(&imported.prepared.key).is_err(), "nothing is open yet");
    store.use_directory(Some(s.cache.clone()));
    let mut reader = store.open(&imported.prepared.key).unwrap();
    let mut out = vec![0.0_f32; 4_800];
    assert_eq!(reader.read(FrameCount(0), &mut out).unwrap(), 4_800);
    store.use_directory(Some(s.cache.join("elsewhere")));
    assert!(store.open(&imported.prepared.key).is_err(), "another project's cache does not have it");
    store.use_directory(None);
    assert!(store.open(&imported.prepared.key).is_err());
}

#[test]
fn a_copied_project_folder_plays_without_preparing_again() {
    use infamous_application::{CacheLocation, SourceOpener};
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 44_100, 44_100);
    let imported = s.importer.import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {}).unwrap();
    let copy = s._root.path().join("Copy.infamous");
    copy_dir(&s._root.path().join("Song.infamous"), &copy);
    let store = SwitchableSourceStore::new();
    store.use_directory(Some(copy.join("cache")));
    assert!(store.open(&imported.prepared.key).is_ok(), "the key is the same in the copy, the file travelled with it");
    let again = s.importer.prepare(&copy.join("audio/kick.wav"), &copy.join("cache"), SampleRate(48_000), &CancelToken::new(), &mut |_| {}).unwrap();
    assert!(again.from_cache);
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}
```

(add `SwitchableSourceStore` to the `use infamous_adapter_audio_files::…` line). Run it: FAIL
(`SwitchableSourceStore` missing). Implement in `src/switchable.rs` (`mod switchable;` and the re-export
in `lib.rs`):

```rust
//! One source opener for the engine that follows the open project's `cache/` folder.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use infamous_application::{CacheKey, CacheLocation, PortError, SourceOpener, SourceReader};

use crate::FileSourceCache;

/// Opens prepared sources from the directory it was last pointed at.
#[derive(Debug, Clone, Default)]
pub struct SwitchableSourceStore {
    directory: Arc<Mutex<Option<PathBuf>>>,
}

impl SwitchableSourceStore {
    /// A store pointing nowhere.
    pub fn new() -> Self {
        Self::default()
    }
}

impl CacheLocation for SwitchableSourceStore {
    fn use_directory(&self, directory: Option<PathBuf>) {
        *self.directory.lock().unwrap_or_else(PoisonError::into_inner) = directory;
    }
}

impl SourceOpener for SwitchableSourceStore {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        let directory = self.directory.lock().unwrap_or_else(PoisonError::into_inner).clone();
        match directory {
            Some(dir) => FileSourceCache::new(dir).open(key),
            None => Err(PortError("no project is open".into())),
        }
    }
}
```

(`CacheKey` is `infamous_domain::CacheKey`; import it from there.)

- [ ] **Step 8: Run to verify they pass** — `cargo test -p infamous-adapter-audio-files` — Expected: all pass (existing tests included).

- [ ] **Step 9: Gate and commit**

```bash
mise run rs-check
git add -A crates/adapters/audio-files
git commit -m "feat(audio-files): stem importer that copies into the project and cleans up after failures"
```
