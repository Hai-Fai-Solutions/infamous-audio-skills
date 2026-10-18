# Task 18 — `adapters/storage`: the folder repository

> Task 18 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 17 · **Can run in parallel with:** 11, 19, 24 · **Shared files (append conflicts possible):** none

`FolderRepository` implements `ProjectRepository` (Task 9) on real folders, using the format of
Task 17. Layout (spec S6, with one deviation noted below):

```
Song.infamous/
  project.json          written atomically
  project.lock          held with File::try_lock while the project is open for writing
  audio/                imported originals
  cache/                decoded audio at the project rate; derived, safe to delete, travels with a copied project
  plugin-state/<slot>.bin
  exports/
  autosave/             same layout as the project (project.json + plugin-state/), only while unsaved work exists
```

**Deviation from the spec text:** the autosave is a *folder* `autosave/` with the project's own layout,
not a single `project.autosave.json`, because plugin state lives in separate blobs and the autosave
must carry the live state too. Update spec S8 and section 3 in this commit.

The `cache/` folder is part of the layout so a project folder can be copied or moved as it is and
plays at once; nothing reads it as authoritative, and `cache_dir()` recreates it when it is missing.

Safety rules this task implements and tests: every write is temp-file-then-rename; every path that comes
out of a project file is resolved with `resolve_inside` (no `..`, no absolute path, no symlink leaving the
folder); opening takes the new lock *before* releasing the old one; a read-only open never locks and
never writes.

**Files:**
- Create: `crates/adapters/storage/src/{atomic.rs,paths.rs,repository.rs}`
- Modify: `crates/adapters/storage/src/lib.rs`, `docs/superpowers/specs/2026-10-18-app-shell-design.md`

**Interfaces:**
- Consumes: Task 17 (`to_file`, `from_file`, `peek_version`, `check_supported`, `FormatError`, `StateBlob`),
  `ProjectRepository`, `OpenMode`, `OpenedProject`, `StorageError` (Task 9).
- Produces (`infamous_adapter_storage`): `FolderRepository::new(app_version: impl Into<String>) -> Self`
  implementing `ProjectRepository`. Crate-private: `atomic::write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()>`,
  `atomic::read_limited(path: &Path, max: u64) -> std::io::Result<Vec<u8>>`,
  `paths::resolve_inside(root: &Path, relative: &str) -> Result<PathBuf, StorageError>`.

- [ ] **Step 1: Write the failing tests for `atomic` and `paths`**

`src/atomic.rs` (tests only first):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_replaces_the_file_and_leaves_no_temporary_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("a.json")]);
    }

    #[test]
    fn a_write_into_a_missing_directory_fails_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        assert!(write_atomic(&dir.path().join("no/such/dir/a.json"), b"x").is_err());
    }

    #[test]
    fn reading_refuses_files_over_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big");
        std::fs::write(&path, vec![0_u8; 100]).unwrap();
        assert!(read_limited(&path, 50).is_err());
        assert_eq!(read_limited(&path, 100).unwrap().len(), 100);
    }
}
```

`src/paths.rs` (tests only first):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_relative_paths_resolve_inside_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let p = resolve_inside(dir.path(), "audio/kick.wav").unwrap();
        assert_eq!(p, dir.path().join("audio/kick.wav"));
    }

    #[test]
    fn parent_references_absolute_paths_and_empty_names_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["../x", "audio/../../x", "/etc/passwd", "", ".", "audio//..//..", "C:\\x", "a\0b"] {
            assert!(
                matches!(resolve_inside(dir.path(), bad), Err(StorageError::Escapes { .. })),
                "{bad:?} was accepted"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_that_leaves_the_folder_is_rejected() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), b"x").unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("audio")).unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("audio/out")).unwrap();
        assert!(matches!(
            resolve_inside(dir.path(), "audio/out/secret"),
            Err(StorageError::Escapes { .. })
        ));
        // a symlink that stays inside is fine
        std::fs::write(dir.path().join("audio/real.wav"), b"x").unwrap();
        std::os::unix::fs::symlink(dir.path().join("audio/real.wav"), dir.path().join("audio/link.wav")).unwrap();
        assert!(resolve_inside(dir.path(), "audio/link.wav").is_ok());
    }

    #[test]
    fn a_not_yet_existing_target_is_allowed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(resolve_inside(dir.path(), "audio/new.wav").is_ok());
    }
}
```

Declare `mod atomic; mod paths;` in `lib.rs`. Run `cargo test -p infamous-adapter-storage atomic paths`
— Expected: FAIL to compile (functions missing).

- [ ] **Step 2: Implement `atomic.rs` and `paths.rs`**

```rust
//! Crash-safe file writes.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_name(path: &Path) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().map(std::ffi::OsString::from).unwrap_or_default();
    name.push(format!(".tmp-{}-{n}", std::process::id()));
    path.with_file_name(name)
}

/// Writes `bytes` to a temporary file next to `path`, syncs it and renames it over `path`.
/// On any failure the temporary file is removed and `path` is untouched.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temp = temp_name(path);
    let result = (|| {
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Reads a whole file, refusing one larger than `max` bytes.
pub(crate) fn read_limited(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    let file = File::open(path)?;
    if file.metadata()?.len() > max {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("larger than {max} bytes")));
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}
```

```rust
//! Resolving paths that came out of a project file.

use std::path::{Component, Path, PathBuf};

use infamous_application::StorageError;

fn escapes(name: &str) -> StorageError {
    StorageError::Escapes { name: name.to_owned() }
}

/// `root/relative`, provided `relative` is a plain relative path that stays inside `root`, also
/// after following symlinks of the part that exists. Names with a NUL or a backslash are rejected.
pub(crate) fn resolve_inside(root: &Path, relative: &str) -> Result<PathBuf, StorageError> {
    if relative.is_empty() || relative.contains('\0') || relative.contains('\\') {
        return Err(escapes(relative));
    }
    let mut cleaned = PathBuf::new();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(part) => cleaned.push(part),
            Component::CurDir => {}
            _ => return Err(escapes(relative)),
        }
    }
    if cleaned.as_os_str().is_empty() {
        return Err(escapes(relative));
    }
    let joined = root.join(&cleaned);
    // Follow symlinks of the longest existing prefix and require it to stay under the root.
    let real_root = root.canonicalize().map_err(|_| escapes(relative))?;
    let mut probe = joined.clone();
    loop {
        if let Ok(real) = probe.canonicalize() {
            return if real.starts_with(&real_root) { Ok(joined) } else { Err(escapes(relative)) };
        }
        if !probe.pop() {
            return Err(escapes(relative));
        }
    }
}
```

Run: `cargo test -p infamous-adapter-storage atomic paths` — Expected: 7 passed.

- [ ] **Step 3: Write the failing repository tests**

`src/repository.rs`, tests only first (add `mod repository; pub use repository::FolderRepository;` to
`lib.rs`):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_domain::{ChainSection, ChainTarget, EffectKind, EffectState, Project, ProjectName, StemSource};
    use infamous_units::SampleRate;

    fn repo() -> FolderRepository {
        FolderRepository::new("0.11.0")
    }

    fn project(name: &str) -> Project {
        Project::new(ProjectName::new(name).unwrap(), SampleRate(48_000))
    }

    fn with_stem_and_state() -> Project {
        let mut p = project("Song");
        let s = p.add_stem("kick".into(), StemSource { audio_file: Some("audio/kick.wav".into()), content_hash: Some("h".into()) }).unwrap();
        let slot = p.add_slot(ChainTarget::Stem(s, ChainSection::Insert), EffectKind("clap:x".into()), None).unwrap();
        p.set_slot_state(slot, Some(EffectState::new(vec![9, 8, 7]))).unwrap();
        p
    }

    #[test]
    fn create_makes_the_folder_layout_and_the_project_can_be_reopened() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        assert_eq!(path, parent.path().join("Song.infamous"));
        for part in ["project.json", "project.lock", "audio", "cache", "plugin-state", "exports"] {
            assert!(path.join(part).exists(), "{part} is missing");
        }
        r.close();
        let opened = repo().open(&path, OpenMode::ReadWrite, false).unwrap();
        assert_eq!(opened.project.name().as_str(), "Song");
        assert!(!opened.autosave_newer && !opened.read_only);
        assert_eq!(opened.path, path);
    }

    #[test]
    fn the_cache_folder_is_recreated_when_it_is_missing() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        std::fs::remove_dir_all(path.join("cache")).unwrap();
        assert_eq!(r.cache_dir().unwrap(), path.join("cache"));
        assert!(path.join("cache").is_dir());
        r.close();
        assert!(matches!(r.cache_dir(), Err(StorageError::NoProject)));
    }

    #[test]
    fn creating_over_an_existing_folder_is_refused() {
        let parent = tempfile::tempdir().unwrap();
        repo().create(parent.path(), &project("Song")).unwrap();
        let err = repo().create(parent.path(), &project("Song")).unwrap_err();
        assert!(matches!(err, StorageError::Exists { .. }), "{err:?}");
    }

    #[test]
    fn save_and_open_round_trip_including_plugin_state() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        let p = with_stem_and_state();
        r.save(&p).unwrap();
        assert_eq!(std::fs::read(path.join("plugin-state/1.bin")).unwrap(), vec![9, 8, 7]);
        r.close();
        let opened = repo().open(&path, OpenMode::ReadWrite, false).unwrap();
        assert_eq!(opened.project, p);
    }

    #[test]
    fn a_state_blob_of_a_removed_slot_is_deleted_on_save() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        let mut p = with_stem_and_state();
        r.save(&p).unwrap();
        p.remove_slot(infamous_domain::SlotId(1)).unwrap();
        r.save(&p).unwrap();
        assert!(!path.join("plugin-state/1.bin").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_save_keeps_the_old_file() {
        use std::os::unix::fs::PermissionsExt;
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        let mut p = project("Song");
        p.add_stem("a".into(), StemSource::default()).unwrap();
        r.save(&p).unwrap();
        let before = std::fs::read(path.join("project.json")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o555)).unwrap();
        let mut changed = p.clone();
        changed.add_stem("b".into(), StemSource::default()).unwrap();
        let result = r.save(&changed);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        if std::fs::File::create(path.join("probe")).is_ok() && result.is_ok() {
            return; // running as root: permissions do not apply, nothing to prove here
        }
        assert!(matches!(result, Err(StorageError::Io { .. })));
        assert_eq!(std::fs::read(path.join("project.json")).unwrap(), before);
        let leftovers: Vec<_> = std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".tmp-")).collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn a_second_writer_gets_a_locked_error() {
        let parent = tempfile::tempdir().unwrap();
        let first = repo();
        let path = first.create(parent.path(), &project("Song")).unwrap();
        let err = repo().open(&path, OpenMode::ReadWrite, false).unwrap_err();
        assert!(matches!(err, StorageError::Locked { .. }), "{err:?}");
        // a reader is still welcome, and writes nothing
        let reader = repo().open(&path, OpenMode::ReadOnly, false).unwrap();
        assert!(reader.read_only);
        assert!(matches!(repo().save(&project("x")), Err(StorageError::NoProject)));
        first.close();
        repo().open(&path, OpenMode::ReadWrite, false).unwrap();
    }

    #[test]
    fn a_read_only_open_refuses_to_save_or_autosave() {
        let parent = tempfile::tempdir().unwrap();
        let path = { let r = repo(); let p = r.create(parent.path(), &project("Song")).unwrap(); r.close(); p };
        let r = repo();
        r.open(&path, OpenMode::ReadOnly, false).unwrap();
        assert!(matches!(r.save(&project("Song")), Err(StorageError::Io { .. })));
        assert!(matches!(r.autosave(&project("Song")), Err(StorageError::Io { .. })));
        assert!(!path.join("autosave").exists());
    }

    #[test]
    fn a_failed_open_leaves_the_open_project_locked() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        let err = r.open(&parent.path().join("Nope.infamous"), OpenMode::ReadWrite, false).unwrap_err();
        assert!(matches!(err, StorageError::NotFound { .. }));
        assert!(matches!(repo().open(&path, OpenMode::ReadWrite, false), Err(StorageError::Locked { .. })));
    }

    #[test]
    fn a_newer_format_is_rejected_with_its_version() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.close();
        std::fs::write(path.join("project.json"), br#"{"format_version": 9, "app_version": "2.0.0"}"#).unwrap();
        let err = repo().open(&path, OpenMode::ReadWrite, false).unwrap_err();
        assert!(matches!(err, StorageError::NewerFormat { found: 9, supported: 1, written_by: Some(ref v) } if v == "2.0.0"), "{err:?}");
    }

    #[test]
    fn damaged_json_is_unreadable_and_names_the_file() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.close();
        std::fs::write(path.join("project.json"), b"{\"format_version\": 1, \"na").unwrap();
        match repo().open(&path, OpenMode::ReadWrite, false).unwrap_err() {
            StorageError::Unreadable { path: p, .. } => assert!(p.ends_with("project.json")),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn a_folder_without_a_project_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(repo().open(dir.path(), OpenMode::ReadWrite, false), Err(StorageError::NotFound { .. })));
    }

    #[test]
    fn a_state_file_that_points_outside_the_folder_is_rejected() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.save(&with_stem_and_state()).unwrap();
        r.close();
        let json = std::fs::read_to_string(path.join("project.json")).unwrap().replace("plugin-state/1.bin", "../../etc/passwd");
        std::fs::write(path.join("project.json"), json).unwrap();
        let err = repo().open(&path, OpenMode::ReadWrite, false).unwrap_err();
        assert!(matches!(err, StorageError::Escapes { .. }), "{err:?}");
    }

    #[test]
    fn a_stem_path_escaping_the_project_is_rejected() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        r.create(parent.path(), &project("Song")).unwrap();
        for bad in ["../../etc/passwd", "/etc/passwd", "audio/../../x"] {
            assert!(matches!(r.resolve_audio(bad), Err(StorageError::Escapes { .. })), "{bad}");
            assert!(matches!(r.remove_audio(bad), Err(StorageError::Escapes { .. })), "{bad}");
        }
        std::fs::write(parent.path().join("Song.infamous/audio/a.wav"), b"x").unwrap();
        r.remove_audio("audio/a.wav").unwrap();
        assert!(!parent.path().join("Song.infamous/audio/a.wav").exists());
    }

    #[test]
    fn a_newer_autosave_is_offered_for_recovery_and_a_save_clears_it() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        let unsaved = with_stem_and_state();
        std::thread::sleep(std::time::Duration::from_millis(20)); // mtime granularity
        r.autosave(&unsaved).unwrap();
        r.close();

        let r = repo();
        let opened = r.open(&path, OpenMode::ReadWrite, false).unwrap();
        assert!(opened.autosave_newer);
        assert!(opened.project.stems().is_empty(), "the saved version opens by default");

        // recovering re-opens the very project that is open: the repository releases its own lock first
        let recovered = r.open(&path, OpenMode::ReadWrite, true).unwrap();
        assert_eq!(recovered.project, unsaved);

        r.save(&recovered.project).unwrap();
        assert!(!path.join("autosave").exists());
        r.close();
        assert!(!repo().open(&path, OpenMode::ReadWrite, false).unwrap().autosave_newer);
    }

    #[test]
    fn an_older_autosave_is_not_offered() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.autosave(&project("Song")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        r.save(&with_stem_and_state()).unwrap(); // a save removes the autosave, but even a stale one must not win
        std::fs::create_dir_all(path.join("autosave")).unwrap();
        std::fs::copy(path.join("project.json"), path.join("autosave/project.json")).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(path.join("autosave/project.json")).unwrap().set_modified(old).unwrap();
        r.close();
        assert!(!repo().open(&path, OpenMode::ReadWrite, false).unwrap().autosave_newer);
    }
}
```

- [ ] **Step 4: Run to verify they fail** — `cargo test -p infamous-adapter-storage repository` (FAIL: `FolderRepository` missing).

- [ ] **Step 5: Implement `repository.rs`**

```rust
//! `ProjectRepository` over real folders.

use std::cell::RefCell;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use infamous_application::{OpenMode, OpenedProject, ProjectRepository, StorageError};
use infamous_domain::Project;

use crate::atomic::{read_limited, write_atomic};
use crate::convert::{FormatError, check_supported, from_file, peek_version, to_file};
use crate::paths::resolve_inside;

const PROJECT_FILE: &str = "project.json";
const LOCK_FILE: &str = "project.lock";
const AUTOSAVE_DIR: &str = "autosave";
const MAX_PROJECT_JSON: u64 = 64 * 1024 * 1024;
const MAX_STATE: u64 = 256 * 1024 * 1024;

/// The project that is currently open.
struct Open {
    root: PathBuf,
    /// Held for its lock; `None` for a read-only open.
    lock: Option<File>,
}

/// Stores projects as folders. At most one project is open at a time.
pub struct FolderRepository {
    app_version: String,
    open: RefCell<Option<Open>>,
}

fn io(path: &Path, error: &std::io::Error) -> StorageError {
    StorageError::Io { path: path.to_path_buf(), reason: error.to_string() }
}

fn format(path: &Path, error: FormatError) -> StorageError {
    match error {
        FormatError::NewerFormat { found, supported, written_by } => StorageError::NewerFormat { found, supported, written_by },
        FormatError::State(inner) => inner,
        FormatError::Invalid(reason) => StorageError::Unreadable { path: path.to_path_buf(), reason },
    }
}

impl FolderRepository {
    /// A repository that stamps saved files with `app_version`.
    pub fn new(app_version: impl Into<String>) -> Self {
        Self { app_version: app_version.into(), open: RefCell::new(None) }
    }

    fn take_lock(root: &Path) -> Result<File, StorageError> {
        let path = root.join(LOCK_FILE);
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(&path).map_err(|e| io(&path, &e))?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(StorageError::Locked { path: root.to_path_buf() }),
            Err(TryLockError::Error(e)) => Err(io(&path, &e)),
        }
    }

    /// Writes `project` (json and state blobs) under `dir`, which must exist.
    fn write_project(&self, dir: &Path, project: &Project) -> Result<(), StorageError> {
        let (file, blobs) = to_file(project, &self.app_version);
        let state_dir = dir.join("plugin-state");
        fs::create_dir_all(&state_dir).map_err(|e| io(&state_dir, &e))?;
        for blob in &blobs {
            let target = dir.join(&blob.path);
            write_atomic(&target, &blob.bytes).map_err(|e| io(&target, &e))?;
        }
        let json = serde_json::to_vec_pretty(&file).map_err(|e| StorageError::Io { path: dir.to_path_buf(), reason: e.to_string() })?;
        let target = dir.join(PROJECT_FILE);
        write_atomic(&target, &json).map_err(|e| io(&target, &e))?;
        // blobs of slots that no longer exist
        if let Ok(entries) = fs::read_dir(&state_dir) {
            for entry in entries.flatten() {
                let name = format!("plugin-state/{}", entry.file_name().to_string_lossy());
                if !blobs.iter().any(|b| b.path == name) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        Ok(())
    }

    fn read_project(dir: &Path) -> Result<Project, StorageError> {
        let json_path = dir.join(PROJECT_FILE);
        let bytes = match read_limited(&json_path, MAX_PROJECT_JSON) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(StorageError::NotFound { path: dir.to_path_buf() }),
            Err(e) => return Err(StorageError::Unreadable { path: json_path, reason: e.to_string() }),
        };
        let text = String::from_utf8(bytes).map_err(|e| StorageError::Unreadable { path: json_path.clone(), reason: e.to_string() })?;
        let version = peek_version(&text).map_err(|e| format(&json_path, e))?;
        let written_by = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("app_version").and_then(|a| a.as_str().map(str::to_owned)));
        check_supported(version, written_by).map_err(|e| format(&json_path, e))?;
        let file = serde_json::from_str(&text).map_err(|e| StorageError::Unreadable { path: json_path.clone(), reason: e.to_string() })?;
        from_file(file, &mut |relative| {
            let path = resolve_inside(dir, relative)?;
            read_limited(&path, MAX_STATE).map_err(|e| io(&path, &e))
        })
        .map_err(|e| format(&json_path, e))
    }

    fn newer_autosave(root: &Path) -> bool {
        let modified = |p: PathBuf| fs::metadata(p).and_then(|m| m.modified()).ok();
        match (modified(root.join(AUTOSAVE_DIR).join(PROJECT_FILE)), modified(root.join(PROJECT_FILE))) {
            (Some(auto), Some(saved)) => auto > saved,
            (Some(_), None) => true,
            _ => false,
        }
    }

    fn open_root(&self) -> Result<PathBuf, StorageError> {
        self.open.borrow().as_ref().map(|o| o.root.clone()).ok_or(StorageError::NoProject)
    }

    fn writable_root(&self) -> Result<PathBuf, StorageError> {
        let open = self.open.borrow();
        let open = open.as_ref().ok_or(StorageError::NoProject)?;
        if open.lock.is_none() {
            return Err(StorageError::Io { path: open.root.clone(), reason: "the project is open read-only".into() });
        }
        Ok(open.root.clone())
    }
}

impl ProjectRepository for FolderRepository {
    fn create(&self, parent: &Path, project: &Project) -> Result<PathBuf, StorageError> {
        let root = parent.join(project.name().folder_name());
        if root.exists() {
            return Err(StorageError::Exists { path: root });
        }
        for dir in ["audio", "cache", "plugin-state", "exports"] {
            fs::create_dir_all(root.join(dir)).map_err(|e| io(&root.join(dir), &e))?;
        }
        let lock = Self::take_lock(&root)?;
        self.write_project(&root, project)?;
        *self.open.borrow_mut() = Some(Open { root: root.clone(), lock: Some(lock) });
        Ok(root)
    }

    fn open(&self, path: &Path, mode: OpenMode, recover: bool) -> Result<OpenedProject, StorageError> {
        if !path.join(PROJECT_FILE).is_file() {
            return Err(StorageError::NotFound { path: path.to_path_buf() });
        }
        // Re-opening the open project (recovery) must not collide with our own lock.
        if self.open.borrow().as_ref().is_some_and(|o| o.root == path) {
            self.close();
        }
        let lock = match mode {
            OpenMode::ReadWrite => Some(Self::take_lock(path)?),
            OpenMode::ReadOnly => None,
        };
        let autosave_newer = Self::newer_autosave(path);
        let source = if recover { path.join(AUTOSAVE_DIR) } else { path.to_path_buf() };
        let project = Self::read_project(&source)?; // on error `lock` drops here
        // Only now release the previously open project.
        *self.open.borrow_mut() = Some(Open { root: path.to_path_buf(), lock });
        Ok(OpenedProject { project, path: path.to_path_buf(), read_only: matches!(mode, OpenMode::ReadOnly), autosave_newer })
    }

    fn save(&self, project: &Project) -> Result<(), StorageError> {
        let root = self.writable_root()?;
        self.write_project(&root, project)?;
        let _ = fs::remove_dir_all(root.join(AUTOSAVE_DIR));
        Ok(())
    }

    fn autosave(&self, project: &Project) -> Result<(), StorageError> {
        let root = self.writable_root()?;
        let dir = root.join(AUTOSAVE_DIR);
        fs::create_dir_all(&dir).map_err(|e| io(&dir, &e))?;
        self.write_project(&dir, project)
    }

    fn close(&self) {
        if let Some(open) = self.open.borrow_mut().take()
            && let Some(lock) = open.lock
        {
            let _ = lock.unlock();
        }
    }

    fn audio_dir(&self) -> Result<PathBuf, StorageError> {
        Ok(self.open_root()?.join("audio"))
    }

    fn cache_dir(&self) -> Result<PathBuf, StorageError> {
        let dir = self.open_root()?.join("cache");
        // the cache is derived data: a project copied without it, or one whose cache was deleted, still opens
        fs::create_dir_all(&dir).map_err(|e| io(&dir, &e))?;
        Ok(dir)
    }

    fn resolve_audio(&self, relative: &str) -> Result<PathBuf, StorageError> {
        resolve_inside(&self.open_root()?, relative)
    }

    fn remove_audio(&self, relative: &str) -> Result<(), StorageError> {
        let path = self.resolve_audio(relative)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io(&path, &e)),
        }
    }
}
```

Notes: `read_project` on the autosave directory reads `autosave/project.json` and its
`plugin-state/` the same way (the blob names inside it are relative to `autosave/`). The
`a_newer_autosave…` test must `close()` before every re-open of the same folder in one process
(`flock` conflicts between open file descriptions even within a process). Update spec S8/section 3 for
the `autosave/` folder.

- [ ] **Step 6: Run to verify they pass** — `cargo test -p infamous-adapter-storage` — Expected: all pass.

- [ ] **Step 7: Gate and commit**

```bash
mise run rs-check
git add -A crates/adapters/storage docs/superpowers/specs
git commit -m "feat(storage): folder repository with atomic saves, locking, autosave and path containment"
```
