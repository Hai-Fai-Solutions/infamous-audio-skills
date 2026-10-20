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
- Create: `crates/adapters/audio-files/src/importer.rs`, `crates/adapters/audio-files/src/switchable.rs`,
  `crates/adapters/audio-files/tests/importer.rs`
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
append `-2`, `-3`, … before the extension until it is free. The stem is trimmed **again** after it is
cut to 60 characters, so a cut can never leave a trailing space in the name.

- [x] **Step 1: Write the failing name tests**

`src/importer.rs`, tests for the pure function first (declare `mod importer; pub use importer::{FileStemImporter, safe_audio_name};`):

```rust
#[cfg(test)]
mod name_tests {
    use super::*;
    use std::path::Path;

    fn free(_: &str) -> bool {
        false
    }

    #[test]
    fn ordinary_names_are_kept() {
        assert_eq!(
            safe_audio_name(Path::new("/in/Kick Drum-1.WAV"), &free),
            "Kick Drum-1.wav"
        );
    }

    #[test]
    fn path_syntax_and_odd_characters_are_neutralised() {
        assert_eq!(
            safe_audio_name(Path::new("/in/Bäss:live?.flac"), &free),
            "B_ss_live_.flac"
        );
        assert_eq!(
            safe_audio_name(Path::new("../../evil.wav"), &free),
            "evil.wav"
        );
        assert_eq!(
            safe_audio_name(Path::new("/in/.hidden"), &free),
            "_hidden.wav"
        );
        assert_eq!(safe_audio_name(Path::new("/in/noext"), &free), "noext.wav");
        assert_eq!(
            safe_audio_name(Path::new("/in/a.thisisnotanext"), &free),
            "a.wav"
        );
        assert_eq!(safe_audio_name(Path::new("/in/   .wav"), &free), "stem.wav");
    }

    #[test]
    fn long_names_are_cut() {
        let long = format!("/in/{}.wav", "x".repeat(200));
        assert_eq!(
            safe_audio_name(Path::new(&long), &free).len(),
            60 + ".wav".len()
        );
    }

    #[test]
    fn collisions_get_a_counter_before_the_extension() {
        let taken = |n: &str| matches!(n, "kick.wav" | "kick-2.wav");
        assert_eq!(
            safe_audio_name(Path::new("/in/kick.wav"), &taken),
            "kick-3.wav"
        );
    }

    // --- the hostile names: a name must never carry a path out of `audio/`.

    #[test]
    fn a_directory_path_is_never_part_of_the_name() {
        assert_eq!(
            safe_audio_name(Path::new("/in/../../etc/passwd"), &free),
            "passwd.wav"
        );
        assert_eq!(
            safe_audio_name(Path::new("/in/sub/dir/deep.wav"), &free),
            "deep.wav"
        );
    }

    #[test]
    fn a_name_with_a_path_separator_cannot_escape_the_audio_folder() {
        let nasty = [
            "/in/../../etc/passwd",
            "/in/..\\..\\windows\\system32\\config.wav",
            "/in/a/b.wav",
        ];
        for path in nasty {
            let name = safe_audio_name(Path::new(path), &free);
            assert!(!name.contains('/'), "{path} -> {name}");
            assert!(!name.contains('\\'), "{path} -> {name}");
            let joined = Path::new("/project/audio").join(&name);
            assert_eq!(joined.parent(), Some(Path::new("/project/audio")));
        }
    }

    #[test]
    fn a_name_with_a_nul_byte_is_neutralised() {
        let name = safe_audio_name(Path::new("bad\0name.wav"), &free);
        assert!(!name.contains('\0'), "{name:?}");
        assert_eq!(name, "bad_name.wav");
    }

    #[test]
    fn a_name_of_only_dots_is_neutralised() {
        for path in [".", "..", "...", "...."] {
            let name = safe_audio_name(Path::new(path), &free);
            assert!(!name.starts_with('.'), "{path} -> {name}");
            assert!(!name.contains(".."), "{path} -> {name}");
            assert!(name.ends_with(".wav"), "{path} -> {name}");
        }
        assert_eq!(safe_audio_name(Path::new("..."), &free), "__.wav");
    }

    #[test]
    fn a_unicode_name_is_neutralised() {
        let name = safe_audio_name(Path::new("/in/日本語の曲.wav"), &free);
        assert!(name.is_ascii(), "{name}");
        assert_eq!(name, "_____.wav");
    }

    #[test]
    fn every_made_name_is_a_plain_file_name() {
        let nasty = [
            "/in/../../etc/passwd",
            "/in/Bäss: live?.wav",
            "/in/..\\evil.wav",
            "/in/日本語.wav",
            "/in/...",
            "/in/trailing space .wav",
        ];
        for path in nasty {
            let name = safe_audio_name(Path::new(path), &free);
            assert!(!name.is_empty(), "{path}");
            assert!(name.is_ascii(), "{path} -> {name}");
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.')),
                "{path} -> {name}"
            );
            assert!(!name.starts_with('.'), "{path} -> {name}");
            assert!(!name.ends_with(' '), "{path} -> {name}");
            assert!(!name.ends_with('.'), "{path} -> {name}");
        }
    }
}
```

- [x] **Step 2: Run to verify they fail** — `cargo test -p infamous-adapter-audio-files name_tests` (FAIL: compile).

- [x] **Step 3: Implement the name function**

```rust
//! The real stem importer: copy into the project, hash, decode, resample, cache.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use infamous_application::{
    CancelToken, ImportRequest, ImportedStem, PortError, PrepareError, PrepareSource,
    PreparedSource, SourceCache, StemImporter,
};
use infamous_units::SampleRate;

use crate::{FileSourceCache, RubatoFactory, SymphoniaDecoder};

/// The longest stem a file under `audio/` may have.
const MAX_STEM_CHARS: usize = 60;

/// A file name for `source` that is safe inside `audio/` and not `taken`.
///
/// The name is made from the *file name* of `source` only: no directory part of the path
/// can reach it. Everything that is not an ASCII letter, a digit, a space, `-` or `_`
/// becomes `_`, so the result can never contain a path separator, a `..` or a NUL byte.
/// The extension is lower-cased and must be 1–5 ASCII alphanumerics; anything else falls
/// back to `wav`. When `taken` says the name is in use, `-2`, `-3`, … are added before
/// the extension until it is free.
pub fn safe_audio_name(source: &Path, taken: &dyn Fn(&str) -> bool) -> String {
    let file = source.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let (stem, ext) = match file.rfind('.') {
        Some(0) | None => (file, ""),
        Some(at) => (&file[..at], &file[at + 1..]),
    };
    let cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    // Trim, cut to the limit, and trim again: cutting can leave a trailing space.
    let mut stem: String = cleaned
        .trim()
        .chars()
        .take(MAX_STEM_CHARS)
        .collect::<String>()
        .trim()
        .to_owned();
    if stem.is_empty() {
        stem = "stem".into();
    }
    let ext = ext.to_ascii_lowercase();
    let ext = if (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        ext
    } else {
        "wav".into()
    };
    let mut name = format!("{stem}.{ext}");
    let mut n = 2;
    while taken(&name) {
        name = format!("{stem}-{n}.{ext}");
        n += 1;
    }
    name
}
```

Run: `cargo test -p infamous-adapter-audio-files name_tests` — Expected: 10 passed.

- [x] **Step 4: Write the failing integration tests**

`tests/importer.rs`:

```rust
//! The importer against real files: a 44.1 kHz mono WAV becomes a 48 kHz cached stem inside the
//! project, and every failure leaves the project folder exactly as it was.

// The helpers below are not `#[test]` functions, so `clippy.toml` does not exempt their `unwrap`.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use infamous_adapter_audio_files::{FileStemImporter, SwitchableSourceStore};
use infamous_application::{CancelToken, ImportRequest, PrepareError, StemImporter};
use infamous_units::{FrameCount, SampleRate};

fn tone(path: &Path, rate: u32, frames: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for n in 0..frames {
        let v = (2.0 * std::f32::consts::PI * 440.0 * n as f32 / rate as f32).sin() * 0.5;
        w.write_sample((v * 32_767.0) as i16).unwrap();
    }
    w.finalize().unwrap();
}

struct Setup {
    root: tempfile::TempDir,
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
    Setup {
        root,
        inputs,
        audio,
        cache,
        importer: FileStemImporter::new(),
    }
}

fn request(s: &Setup, name: &str) -> ImportRequest {
    ImportRequest {
        source: s.inputs.join(name),
        audio_dir: s.audio.clone(),
        cache_dir: s.cache.clone(),
        rate: SampleRate(48_000),
    }
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn an_import_copies_hashes_and_prepares() {
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 44_100, 44_100);
    let mut seen = Vec::new();
    let imported = s
        .importer
        .import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |f| {
            seen.push(f)
        })
        .unwrap();
    assert_eq!(imported.audio_file, "audio/kick.wav");
    assert_eq!(imported.display_name, "kick");
    assert_eq!(imported.prepared.info.frames, FrameCount(48_000));
    // The cache adapter hashes with blake3 and keeps the first 32 hex characters.
    assert_eq!(imported.content_hash.len(), 32, "a blake3 hex digest");
    assert_eq!(files_in(&s.audio), ["kick.wav"]);
    assert!(
        seen.windows(2).all(|w| w[0] <= w[1]),
        "progress never goes backwards: {seen:?}"
    );
    assert_eq!(seen.last().copied(), Some(1.0));
    // The copy is byte-identical to the original.
    assert_eq!(
        std::fs::read(s.audio.join("kick.wav")).unwrap(),
        std::fs::read(s.inputs.join("kick.wav")).unwrap()
    );
}

#[test]
fn importing_the_same_name_twice_keeps_both_copies() {
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 48_000, 4_800);
    let a = s
        .importer
        .import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap();
    let b = s
        .importer
        .import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap();
    assert_eq!(
        (a.audio_file.as_str(), b.audio_file.as_str()),
        ("audio/kick.wav", "audio/kick-2.wav")
    );
    assert!(
        b.prepared.from_cache,
        "identical content reuses the cache entry"
    );
}

#[test]
fn a_file_that_cannot_be_decoded_leaves_nothing_behind() {
    let s = setup();
    std::fs::write(s.inputs.join("notes.wav"), b"this is not audio at all").unwrap();
    let err = s
        .importer
        .import(&request(&s, "notes.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap_err();
    assert!(matches!(err, PrepareError::Port(_)), "{err:?}");
    assert!(files_in(&s.audio).is_empty(), "{:?}", files_in(&s.audio));
}

#[test]
fn a_failed_import_says_which_file_failed() {
    let s = setup();
    std::fs::write(s.inputs.join("notes.wav"), b"this is not audio at all").unwrap();
    let err = s
        .importer
        .import(&request(&s, "notes.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap_err();
    assert!(
        matches!(&err, PrepareError::Port(m) if m.0.contains("notes.wav")),
        "{err:?}"
    );
}

#[test]
fn a_cancelled_import_leaves_nothing_behind() {
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 44_100, 44_100);
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = s
        .importer
        .import(&request(&s, "kick.wav"), &cancel, &mut |_| {})
        .unwrap_err();
    assert_eq!(err, PrepareError::Cancelled);
    assert!(files_in(&s.audio).is_empty());
}

#[test]
fn a_missing_source_is_an_error_not_a_panic() {
    let s = setup();
    let err = s
        .importer
        .import(&request(&s, "nope.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap_err();
    assert!(matches!(err, PrepareError::Port(_)), "{err:?}");
    assert!(files_in(&s.audio).is_empty());
}

#[test]
fn hostile_names_cannot_leave_the_audio_folder() {
    let s = setup();
    // A file literally named with spaces and odd characters.
    tone(&s.inputs.join("Bäss: live?.wav"), 48_000, 4_800);
    let imported = s
        .importer
        .import(
            &request(&s, "Bäss: live?.wav"),
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(imported.audio_file, "audio/B_ss_ live_.wav");
    assert_eq!(files_in(&s.audio), ["B_ss_ live_.wav"]);
}

#[test]
fn preparing_an_existing_project_file_returns_its_cache_entry() {
    let s = setup();
    tone(&s.audio.join("kick.wav"), 44_100, 44_100);
    let prepared = s
        .importer
        .prepare(
            &s.audio.join("kick.wav"),
            &s.cache,
            SampleRate(48_000),
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(prepared.info.frames, FrameCount(48_000));
    let again = s
        .importer
        .prepare(
            &s.audio.join("kick.wav"),
            &s.cache,
            SampleRate(48_000),
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap();
    assert!(again.from_cache);
}

// --- Review Focus 4: whatever happens, a failed or cancelled import leaves no file behind.

#[test]
fn a_cancelled_copy_leaves_no_temporary_file_behind() {
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 44_100, 44_100);
    let cancel = CancelToken::new();
    let token = cancel.clone();
    // The copy reports progress while it runs: cancelling there must abort it.
    let err = s
        .importer
        .import(&request(&s, "kick.wav"), &cancel, &mut |_| token.cancel())
        .unwrap_err();
    assert_eq!(err, PrepareError::Cancelled);
    assert!(files_in(&s.audio).is_empty(), "{:?}", files_in(&s.audio));
}

#[test]
fn a_cancelled_prepare_removes_the_copied_file() {
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 44_100, 44_100);
    let cancel = CancelToken::new();
    let token = cancel.clone();
    // The copy is done when the progress passes 0.3; cancelling after that must remove it.
    let err = s
        .importer
        .import(&request(&s, "kick.wav"), &cancel, &mut |f| {
            if f > 0.3 {
                token.cancel();
            }
        })
        .unwrap_err();
    assert_eq!(err, PrepareError::Cancelled);
    assert!(files_in(&s.audio).is_empty(), "{:?}", files_in(&s.audio));
    assert!(
        files_in(&s.cache).is_empty(),
        "no cache entry is left behind either: {:?}",
        files_in(&s.cache)
    );
}

#[test]
fn a_cache_that_cannot_be_used_removes_the_copied_file() {
    let s = setup();
    // The `cache/` folder is a file: the preparation stage fails after the copy.
    std::fs::remove_dir_all(&s.cache).unwrap();
    std::fs::write(&s.cache, b"not a directory").unwrap();
    tone(&s.inputs.join("kick.wav"), 44_100, 44_100);
    let err = s
        .importer
        .import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap_err();
    assert!(matches!(err, PrepareError::Port(_)), "{err:?}");
    assert!(files_in(&s.audio).is_empty(), "{:?}", files_in(&s.audio));
}

#[test]
fn an_audio_folder_that_cannot_be_written_is_an_error() {
    let s = setup();
    // The `audio/` folder is a file: nothing may be written into it.
    std::fs::remove_dir_all(&s.audio).unwrap();
    std::fs::write(&s.audio, b"not a directory").unwrap();
    tone(&s.inputs.join("kick.wav"), 44_100, 44_100);
    let err = s
        .importer
        .import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap_err();
    assert!(matches!(err, PrepareError::Port(_)), "{err:?}");
    assert_eq!(
        std::fs::read(&s.audio).unwrap(),
        b"not a directory",
        "the file that is in the way is untouched"
    );
}

#[test]
fn a_source_that_is_a_directory_is_an_error() {
    let s = setup();
    std::fs::create_dir_all(s.inputs.join("folder.wav")).unwrap();
    let err = s
        .importer
        .import(&request(&s, "folder.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap_err();
    assert!(matches!(err, PrepareError::Port(_)), "{err:?}");
    assert!(files_in(&s.audio).is_empty(), "{:?}", files_in(&s.audio));
}
```

(`dev-dependencies` of the audio-files crate already include `tempfile` and `hound` is a normal
dependency; `hound` must be usable from the integration test — it is, as a dependency of the package.)

- [x] **Step 5: Run to verify they fail** — `cargo test -p infamous-adapter-audio-files --test importer` (FAIL: `FileStemImporter` missing).

- [x] **Step 6: Implement `FileStemImporter`**

Append to `src/importer.rs`:

```rust
/// Imports stems into a project folder and prepares them in that project's `cache/`.
///
/// The importer is stateless: the project's folders arrive with every request, so one
/// importer serves every project and can be used from any worker thread.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileStemImporter;

impl FileStemImporter {
    /// An importer.
    pub fn new() -> Self {
        Self
    }

    /// The content hash of `path` (blake3, hex).
    fn content_hash(cache_dir: &Path, path: &Path) -> Result<String, PrepareError> {
        let cache = FileSourceCache::new(cache_dir);
        Ok(cache.fingerprint(path)?.0)
    }

    /// Decodes, resamples and caches `path`; `progress` runs from `from` to 1.0.
    fn run_prepare(
        &self,
        path: &Path,
        cache_dir: &Path,
        rate: SampleRate,
        cancel: &CancelToken,
        from: f32,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PreparedSource, PrepareError> {
        let cache = FileSourceCache::new(cache_dir);
        let factory = RubatoFactory;
        let span = 1.0 - from;
        let rate_value = rate.0.max(1) as f32;
        let prepared = {
            let mut decoded = |frames: u64| {
                // The decoder does not know the length of the file: approach 1.0 smoothly
                // (half way at two minutes).
                let seconds = frames as f32 / rate_value;
                progress(from + span * (1.0 - 1.0 / (1.0 + seconds / 120.0)));
            };
            PrepareSource::new(&SymphoniaDecoder, &factory, &cache).run(
                path,
                rate,
                cancel,
                &mut decoded,
            )?
        };
        progress(1.0);
        Ok(prepared)
    }

    /// Hashes the copied file and prepares it; the caller removes the copy when this fails.
    fn finish_import(
        &self,
        request: &ImportRequest,
        name: &str,
        target: &Path,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<ImportedStem, PrepareError> {
        let hash = Self::content_hash(&request.cache_dir, target).map_err(|e| named(e, target))?;
        let prepared = self
            .run_prepare(
                target,
                &request.cache_dir,
                request.rate,
                cancel,
                0.3,
                progress,
            )
            .map_err(|e| named(e, target))?;
        Ok(ImportedStem {
            audio_file: format!("audio/{name}"),
            content_hash: hash,
            display_name: request
                .source
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("stem")
                .to_owned(),
            prepared,
        })
    }
}

/// Names the file in an error, so that a failed job says which file failed.
fn named(error: PrepareError, file: &Path) -> PrepareError {
    match error {
        PrepareError::Port(port) => {
            let name = file
                .file_name()
                .unwrap_or(file.as_os_str())
                .to_string_lossy()
                .into_owned();
            PrepareError::Port(PortError(format!("{name}: {port}")))
        }
        other => other,
    }
}

/// Copies `source` to `target` through a temporary name, checking `cancel` every megabyte.
///
/// The copy is published with a rename, so `target` never holds half a file; a failure
/// removes the temporary file again.
fn copy_atomically(
    source: &Path,
    target: &Path,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(f32),
) -> Result<(), PrepareError> {
    let port = |e: std::io::Error, path: &Path| {
        PrepareError::Port(PortError(format!("{}: {e}", path.display())))
    };
    let mut input = File::open(source).map_err(|e| port(e, source))?;
    let total = input.metadata().map_or(0, |m| m.len()).max(1);
    let mut temp_name = target
        .file_name()
        .map(std::ffi::OsString::from)
        .unwrap_or_default();
    temp_name.push(std::ffi::OsStr::new(".importing"));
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
        let outcome = self.finish_import(request, &name, &target, cancel, progress);
        if outcome.is_err() {
            // Whatever went wrong after the copy, the project folder is left as it was.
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

`SourceCache::fingerprint` returns a `ContentHash(String)` of blake3 hex (32 characters; the cache
adapter keeps the first 32 of the 64 hex characters, so the test asserts 32, not the adapter).
`FileStemImporter` holds nothing, so it is `Send + Sync` and `Arc<dyn StemImporter>` works.
`display_name` is the *original* stem (`Bäss: live?`); only the file name on disk is sanitised.

- [x] **Step 7: `SwitchableSourceStore` — failing test, then implementation**

The engine takes one `SourceOpener` when it is built, but each project has its own `cache/`. The store
is that one opener; the session points it at the open project's `cache/` (Task 9's `CacheLocation`).
Append to `tests/importer.rs` (and add `SwitchableSourceStore` to the
`use infamous_adapter_audio_files::…` line):

```rust
// --- the store the engine reads through: it follows the open project's `cache/`.

#[test]
fn the_switchable_store_reads_from_whichever_project_it_points_at() {
    use infamous_application::{CacheLocation, SourceOpener};
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 48_000, 4_800);
    let imported = s
        .importer
        .import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap();
    let store = SwitchableSourceStore::new();
    assert!(
        store.open(&imported.prepared.key).is_err(),
        "nothing is open yet"
    );
    store.use_directory(Some(s.cache.clone()));
    let mut reader = store.open(&imported.prepared.key).unwrap();
    let mut out = vec![0.0_f32; 4_800];
    assert_eq!(reader.read(FrameCount(0), &mut out).unwrap(), 4_800);
    store.use_directory(Some(s.cache.join("elsewhere")));
    assert!(
        store.open(&imported.prepared.key).is_err(),
        "another project's cache does not have it"
    );
    store.use_directory(None);
    assert!(store.open(&imported.prepared.key).is_err());
}

#[test]
fn a_copied_project_folder_plays_without_preparing_again() {
    use infamous_application::{CacheLocation, SourceOpener};
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 44_100, 44_100);
    let imported = s
        .importer
        .import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap();
    let copy = s.root.path().join("Copy.infamous");
    copy_dir(&s.root.path().join("Song.infamous"), &copy);
    let store = SwitchableSourceStore::new();
    store.use_directory(Some(copy.join("cache")));
    assert!(
        store.open(&imported.prepared.key).is_ok(),
        "the key is the same in the copy, the file travelled with it"
    );
    let again = s
        .importer
        .prepare(
            &copy.join("audio/kick.wav"),
            &copy.join("cache"),
            SampleRate(48_000),
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap();
    assert!(again.from_cache);
}

#[test]
fn the_store_can_be_pointed_at_another_project_from_another_thread() {
    use infamous_application::{CacheLocation, SourceOpener};
    let s = setup();
    tone(&s.inputs.join("kick.wav"), 48_000, 4_800);
    let imported = s
        .importer
        .import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap();
    let store = SwitchableSourceStore::new();
    store.use_directory(Some(s.cache.clone()));
    let key = imported.prepared.key.clone();
    let handle = std::thread::spawn(move || {
        let mut reader = store.open(&key).unwrap();
        let mut out = vec![0.0_f32; 4_800];
        reader.read(FrameCount(0), &mut out).unwrap()
    });
    assert_eq!(handle.join().unwrap(), 4_800);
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

Run it: FAIL (`SwitchableSourceStore` missing). Implement in `src/switchable.rs` (`mod switchable;` and the re-export
in `lib.rs`):

```rust
//! One source opener for the engine that follows the open project's `cache/` folder.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use infamous_application::{CacheLocation, PortError, SourceOpener, SourceReader};
use infamous_domain::CacheKey;

use crate::FileSourceCache;

/// Opens prepared sources from the directory it was last pointed at.
///
/// The engine takes one opener when it is built, but every project has its own `cache/`
/// folder: the session points this store at the folder of the project that is open. The
/// directory is shared between the threads that own the engine and the session, so it
/// sits behind a lock.
#[derive(Debug, Clone, Default)]
pub struct SwitchableSourceStore {
    directory: Arc<Mutex<Option<PathBuf>>>,
}

impl SwitchableSourceStore {
    /// A store pointing nowhere.
    pub fn new() -> Self {
        Self::default()
    }

    /// The directory the store points at, if any.
    fn directory(&self) -> Option<PathBuf> {
        self.directory
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl CacheLocation for SwitchableSourceStore {
    fn use_directory(&self, directory: Option<PathBuf>) {
        *self
            .directory
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = directory;
    }
}

impl SourceOpener for SwitchableSourceStore {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        match self.directory() {
            Some(dir) => FileSourceCache::new(dir).open(key),
            None => Err(PortError("no project is open".into())),
        }
    }
}
```

(`CacheKey` is `infamous_domain::CacheKey`; import it from there.)

- [x] **Step 8: Run to verify they pass** — `cargo test -p infamous-adapter-audio-files` — Expected: all pass (existing tests included).

- [x] **Step 9: Gate and commit**

```bash
mise run rs-check
git add -A crates/adapters/audio-files
git commit -m "feat(audio-files): stem importer that copies into the project and cleans up after failures"
```

## Deviations from the plan (found while implementing, 2026-10-20)

1. **`PrepareSource::run` reports progress in frames, not in fractions.** The plan's
   `run_prepare` assumed `progress: &mut dyn FnMut(f32)`; the real signature
   (`crates/application/src/prepare_source.rs:65`) is
   `progress: &mut dyn FnMut(u64)` — the cumulative *decoded frames* of the input stream. The
   importer now converts those frames into a fraction itself (the decoder does not know the length
   of the file, so the fraction approaches 1.0 smoothly and is half way at two minutes). The
   importer's own `progress` stays `&mut dyn FnMut(f32)`, because that is what `StemImporter`
   takes.
2. **The content hash is 32 hex characters, not 64.** `FileSourceCache::fingerprint` keeps
   `hasher.finalize().to_hex()[..32]` (`crates/adapters/audio-files/src/cache.rs:147`). The task
   file says to change the *test* when the adapter uses a shorter digest, so the assertion is
   `content_hash.len() == 32`.
3. **The stem is trimmed after it is cut.** Cutting a 60-character limit can leave a trailing
   space (`"x" * 59 + " y"`); the name is trimmed once more so it never ends in a space.
4. **`safe_audio_name` is tested in the crate's unit tests, the importer in the integration
   test.** `src/importer.rs` holds `mod name_tests` (the pure function) and `mod hash_tests`; the
   `tests/importer.rs` file holds the importer against real files.
5. **The plan's `Setup` struct named the temporary directory `_root`;** it is named `root`,
   because the switchable-store test needs the path of the project folder it copies.
6. **`SwitchableSourceStore` reads its directory through a small private helper** instead of
   locking the mutex inside `open`, so the lock is never held while the cache is opened.
7. **The "hash error" cannot be produced by a file the importer has just written.** The hash is
   taken from the copy, so the only reachable failure of the stage *after* the copy is the
   preparation (decode, cache). The tests therefore cover the failure paths that can happen:
   a file that cannot be decoded, a cancelled import (before, during and after the copy), a
   missing source, a source that is a directory, an `audio/` folder that cannot be written, and a
   `cache/` folder that cannot be used — each of them asserts that **no file is left behind**.
   The hash step itself is covered by the unit test `a_file_that_cannot_be_hashed_is_an_error`.
8. **The failure names the file.** The decoder's own error only says *why* the file failed
   ("unsupported or damaged audio file: …"), so the importer prefixes the file name to every
   port error of the stage after the copy: a failed job says *which* file failed and *why*
   (Review Focus 4). The test `a_failed_import_says_which_file_failed` pins it.
