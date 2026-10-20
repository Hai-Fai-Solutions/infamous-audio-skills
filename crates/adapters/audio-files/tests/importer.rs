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

// --- a folder of the project that is a symlink is never written through.

#[cfg(unix)]
#[test]
fn a_symlinked_audio_folder_is_refused_and_nothing_is_written_outside() {
    let s = setup();
    let outside = tempfile::tempdir().unwrap();
    std::fs::remove_dir_all(&s.audio).unwrap();
    std::os::unix::fs::symlink(outside.path(), &s.audio).unwrap();
    tone(&s.inputs.join("kick.wav"), 48_000, 4_800);
    let err = s
        .importer
        .import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap_err();
    assert!(
        matches!(&err, PrepareError::Port(m) if m.0.contains("kick.wav")),
        "{err:?}"
    );
    assert!(
        files_in(outside.path()).is_empty(),
        "nothing may be written outside the project folder: {:?}",
        files_in(outside.path())
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_cache_folder_is_refused_and_nothing_is_written_outside() {
    let s = setup();
    let outside = tempfile::tempdir().unwrap();
    std::fs::remove_dir_all(&s.cache).unwrap();
    std::os::unix::fs::symlink(outside.path(), &s.cache).unwrap();
    tone(&s.inputs.join("kick.wav"), 48_000, 4_800);
    let err = s
        .importer
        .import(&request(&s, "kick.wav"), &CancelToken::new(), &mut |_| {})
        .unwrap_err();
    assert!(
        matches!(&err, PrepareError::Port(m) if m.0.contains("kick.wav")),
        "{err:?}"
    );
    assert!(
        files_in(outside.path()).is_empty(),
        "nothing may be written outside the project folder: {:?}",
        files_in(outside.path())
    );
    assert!(
        files_in(&s.audio).is_empty(),
        "the copy is not left behind either: {:?}",
        files_in(&s.audio)
    );
}

#[cfg(unix)]
#[test]
fn a_prepared_stem_is_not_cached_through_a_symlinked_cache_folder() {
    let s = setup();
    let outside = tempfile::tempdir().unwrap();
    tone(&s.audio.join("kick.wav"), 48_000, 4_800);
    std::fs::remove_dir_all(&s.cache).unwrap();
    std::os::unix::fs::symlink(outside.path(), &s.cache).unwrap();
    let err = s
        .importer
        .prepare(
            &s.audio.join("kick.wav"),
            &s.cache,
            SampleRate(48_000),
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap_err();
    assert!(matches!(err, PrepareError::Port(_)), "{err:?}");
    assert!(
        files_in(outside.path()).is_empty(),
        "nothing may be written outside the project folder: {:?}",
        files_in(outside.path())
    );
}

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
