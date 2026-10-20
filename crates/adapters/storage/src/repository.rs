//! `ProjectRepository` over real folders.
//!
//! A project is a folder that holds `project.json`, the audio that was imported into it, the
//! state of its plugin effects and the files it exports. This module is the only place that
//! touches those files, and it is careful about three things:
//!
//! * **nothing outside the folder is read or written.** Every path that comes out of a project
//!   file goes through [`resolve_inside`], which refuses `..`, an absolute path and a symlink
//!   that leaves the folder;
//! * **a failed write never destroys what was there.** Every file is written to a temporary
//!   name, synced and renamed over the old one, and the temporary file is removed when the
//!   write fails;
//! * **one writer at a time.** The folder's `project.lock` is held for as long as the project
//!   is open for writing; a second writer gets [`StorageError::Locked`].

use std::cell::RefCell;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use infamous_application::{OpenMode, OpenedProject, ProjectRepository, StorageError};
use infamous_domain::Project;

use crate::atomic::{read_limited, write_atomic};
use crate::convert::{FormatError, check_supported, from_file, peek_header, to_file};
use crate::paths::resolve_inside;

/// The file that holds the project.
const PROJECT_FILE: &str = "project.json";
/// The file that is locked while the project is open for writing.
const LOCK_FILE: &str = "project.lock";
/// The folder that holds the autosave copy of the project.
const AUTOSAVE_DIR: &str = "autosave";
/// The folder that holds the imported audio.
const AUDIO_DIR: &str = "audio";
/// The folder that holds the decoded audio (derived data).
const CACHE_DIR: &str = "cache";
/// The folder that holds the state of the plugin effects.
const STATE_DIR: &str = "plugin-state";
/// The folder that holds the exported mixes.
const EXPORTS_DIR: &str = "exports";
/// The largest `project.json` that is read.
const MAX_PROJECT_JSON: u64 = 64 * 1024 * 1024;
/// The largest state blob that is read.
const MAX_STATE: u64 = 256 * 1024 * 1024;

/// The project that is currently open.
struct Open {
    /// The folder of the project, as it was asked for.
    root: PathBuf,
    /// The lock, held for as long as the project is open; `None` for a read-only open.
    lock: Option<File>,
}

impl Open {
    /// A second handle on the lock, when this is the folder that is asked for.
    ///
    /// The lock is duplicated, not taken again: a second lock on the same file would collide
    /// with our own, and the copy keeps the lock held while the old handle is dropped.
    fn duplicate_lock(&self, path: &Path) -> Result<Option<File>, StorageError> {
        if !same_folder(&self.root, path) {
            return Ok(None);
        }
        match self.lock.as_ref() {
            Some(lock) => lock.try_clone().map(Some).map_err(|e| io(path, &e)),
            None => Ok(None),
        }
    }
}

/// Stores projects as folders. At most one project is open at a time.
pub struct FolderRepository {
    /// The version of the app that is written into every file it saves.
    app_version: String,
    /// The project that is open.
    open: RefCell<Option<Open>>,
}

/// The error of a file that cannot be read or written.
fn io(path: &Path, error: &std::io::Error) -> StorageError {
    StorageError::Io {
        path: path.to_path_buf(),
        reason: error.to_string(),
    }
}

/// The error of a file that is missing.
fn missing(path: &Path) -> StorageError {
    StorageError::NotFound {
        path: path.to_path_buf(),
    }
}

/// The error of a file that cannot be understood.
fn unreadable(path: &Path, reason: impl Into<String>) -> StorageError {
    StorageError::Unreadable {
        path: path.to_path_buf(),
        reason: reason.into(),
    }
}

/// The error of a file of a newer format.
fn format(path: &Path, error: FormatError) -> StorageError {
    match error {
        FormatError::NewerFormat {
            found,
            supported,
            written_by,
        } => StorageError::NewerFormat {
            found,
            supported,
            written_by,
        },
        FormatError::State(inner) => inner,
        FormatError::Invalid(reason) => unreadable(path, reason),
    }
}

/// Whether two paths name the same folder, however they are spelled.
fn same_folder(one: &Path, other: &Path) -> bool {
    match (one.canonicalize(), other.canonicalize()) {
        (Ok(one), Ok(other)) => one == other,
        _ => one == other,
    }
}

impl FolderRepository {
    /// A repository that stamps every file it saves with `app_version`.
    pub fn new(app_version: impl Into<String>) -> Self {
        Self {
            app_version: app_version.into(),
            open: RefCell::new(None),
        }
    }

    /// Locks the folder of a project for writing.
    fn take_lock(root: &Path) -> Result<File, StorageError> {
        let path = root.join(LOCK_FILE);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|e| io(&path, &e))?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => {
                tracing::warn!(
                    path = %root.display(),
                    "the project folder is locked by another instance"
                );
                Err(StorageError::Locked {
                    path: root.to_path_buf(),
                })
            }
            Err(TryLockError::Error(e)) => Err(io(&path, &e)),
        }
    }

    /// The lock of the project that is opened for writing.
    ///
    /// The lock of the project that is already open is duplicated when it is the same folder,
    /// so re-opening it (to recover the autosave) does not collide with our own lock.
    fn take_write_lock(previous: &Option<Open>, path: &Path) -> Result<Option<File>, StorageError> {
        if let Some(open) = previous.as_ref()
            && let Some(lock) = open.duplicate_lock(path)?
        {
            return Ok(Some(lock));
        }
        Self::take_lock(path).map(Some)
    }

    /// Writes `project` (its json and its state blobs) under `dir`, which must exist.
    ///
    /// The state blobs are written first, so a failure leaves the old `project.json` and the
    /// project it describes untouched.
    fn write_project(&self, dir: &Path, project: &Project) -> Result<(), StorageError> {
        let (file, blobs) = to_file(project, &self.app_version);
        let state_dir = dir.join(STATE_DIR);
        fs::create_dir_all(&state_dir).map_err(|e| io(&state_dir, &e))?;
        for blob in &blobs {
            let target = resolve_inside(dir, &blob.path)?;
            write_atomic(&target, &blob.bytes).map_err(|e| io(&target, &e))?;
        }
        let json = serde_json::to_vec_pretty(&file).map_err(|e| StorageError::Io {
            path: dir.to_path_buf(),
            reason: e.to_string(),
        })?;
        let target = dir.join(PROJECT_FILE);
        write_atomic(&target, &json).map_err(|e| io(&target, &e))?;
        // The state of a slot that no longer exists is not kept.
        if let Ok(entries) = fs::read_dir(&state_dir) {
            for entry in entries.flatten() {
                let name = format!("{STATE_DIR}/{}", entry.file_name().to_string_lossy());
                if !blobs.iter().any(|b| b.path == name) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        Ok(())
    }

    /// Reads the project in `dir`, with its state blobs.
    ///
    /// The format version is checked before anything else is read, so a file of a newer format
    /// never leads to a single state file being read.
    fn read_project(dir: &Path) -> Result<Project, StorageError> {
        let json_path = dir.join(PROJECT_FILE);
        // The project file itself must not be a symlink out of the folder.
        if let (Ok(real_dir), Ok(real_json)) = (dir.canonicalize(), json_path.canonicalize())
            && !real_json.starts_with(&real_dir)
        {
            return Err(StorageError::Escapes {
                name: PROJECT_FILE.to_owned(),
            });
        }
        let bytes = match read_limited(&json_path, MAX_PROJECT_JSON) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(missing(dir));
            }
            Err(e) => return Err(unreadable(&json_path, e.to_string())),
        };
        let text = String::from_utf8(bytes).map_err(|e| unreadable(&json_path, e.to_string()))?;
        let header = peek_header(&text).map_err(|e| format(&json_path, e))?;
        check_supported(header.format_version, header.app_version.clone())
            .map_err(|e| format(&json_path, e))?;
        let file: crate::format::ProjectFile =
            serde_json::from_str(&text).map_err(|e| unreadable(&json_path, e.to_string()))?;
        // Every path the file names is checked before it is used.
        for stem in &file.stems {
            if let Some(audio) = &stem.audio {
                resolve_inside(dir, audio)?;
            }
        }
        from_file(file, &mut |relative| {
            let path = resolve_inside(dir, relative)?;
            read_limited(&path, MAX_STATE).map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    missing(&path)
                } else {
                    io(&path, &e)
                }
            })
        })
        .map_err(|e| {
            tracing::warn!(
                path = %json_path.display(),
                error = %e,
                "the project file was refused"
            );
            format(&json_path, e)
        })
    }

    /// Whether the autosave of the project is newer than the project itself.
    fn newer_autosave(root: &Path) -> bool {
        let modified = |p: PathBuf| fs::metadata(p).and_then(|m| m.modified()).ok();
        match (
            modified(root.join(AUTOSAVE_DIR).join(PROJECT_FILE)),
            modified(root.join(PROJECT_FILE)),
        ) {
            (Some(auto), Some(saved)) => auto > saved,
            (Some(_), None) => true,
            _ => false,
        }
    }

    /// The folder of the open project.
    fn open_root(&self) -> Result<PathBuf, StorageError> {
        self.open
            .borrow()
            .as_ref()
            .map(|o| o.root.clone())
            .ok_or(StorageError::NoProject)
    }

    /// The folder of the open project, when it may be written.
    fn writable_root(&self) -> Result<PathBuf, StorageError> {
        let open = self.open.borrow();
        let open = open.as_ref().ok_or(StorageError::NoProject)?;
        if open.lock.is_none() {
            return Err(StorageError::Io {
                path: open.root.clone(),
                reason: "the project is open read-only".into(),
            });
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
        for dir in [AUDIO_DIR, CACHE_DIR, STATE_DIR, EXPORTS_DIR] {
            fs::create_dir_all(root.join(dir)).map_err(|e| io(&root.join(dir), &e))?;
        }
        let lock = Self::take_lock(&root)?;
        // When the write fails the lock is released here: the folder stays, but it holds no
        // project.
        self.write_project(&root, project)?;
        *self.open.borrow_mut() = Some(Open {
            root: root.clone(),
            lock: Some(lock),
        });
        Ok(root)
    }

    fn open(
        &self,
        path: &Path,
        mode: OpenMode,
        recover: bool,
    ) -> Result<OpenedProject, StorageError> {
        if !path.join(PROJECT_FILE).is_file() {
            return Err(missing(path));
        }
        // The lock of the new project is taken before the old one is released, so a failed
        // open leaves the project that was open before it locked and untouched.
        let previous = self.open.borrow_mut().take();
        let lock = match mode {
            OpenMode::ReadWrite => match Self::take_write_lock(&previous, path) {
                Ok(lock) => lock,
                Err(error) => {
                    // The project that was open before it stays open and locked.
                    *self.open.borrow_mut() = previous;
                    return Err(error);
                }
            },
            OpenMode::ReadOnly => None,
        };
        let autosave_newer = Self::newer_autosave(path);
        let source = if recover {
            path.join(AUTOSAVE_DIR)
        } else {
            path.to_path_buf()
        };
        let project = match Self::read_project(&source) {
            Ok(project) => project,
            Err(error) => {
                // The new lock is dropped here; the project that was open before it stays.
                *self.open.borrow_mut() = previous;
                return Err(error);
            }
        };
        *self.open.borrow_mut() = Some(Open {
            root: path.to_path_buf(),
            lock,
        });
        Ok(OpenedProject {
            project,
            path: path.to_path_buf(),
            read_only: matches!(mode, OpenMode::ReadOnly),
            autosave_newer,
        })
    }

    fn save(&self, project: &Project) -> Result<(), StorageError> {
        let root = self.writable_root()?;
        self.write_project(&root, project)?;
        // The autosave is the copy of unsaved work: a save replaces it.
        let _ = fs::remove_dir_all(root.join(AUTOSAVE_DIR));
        Ok(())
    }

    fn autosave(&self, project: &Project) -> Result<(), StorageError> {
        let root = self.writable_root()?;
        let dir = root.join(AUTOSAVE_DIR);
        fs::create_dir_all(&dir).map_err(|e| io(&dir, &e))?;
        // The autosave has the layout of the project: the json and the state blobs.
        self.write_project(&dir, project)
    }

    fn close(&self) {
        // Dropping the lock file releases the lock.
        self.open.borrow_mut().take();
    }

    fn audio_dir(&self) -> Result<PathBuf, StorageError> {
        Ok(self.open_root()?.join(AUDIO_DIR))
    }

    fn cache_dir(&self) -> Result<PathBuf, StorageError> {
        let dir = self.open_root()?.join(CACHE_DIR);
        // The cache is derived data: a project copied without it, or one whose cache was
        // deleted, still opens.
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

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{OpenMode, StorageError};
    use infamous_domain::{
        ChainSection, ChainTarget, EffectKind, EffectState, Project, ProjectName, SlotId,
        StemSource,
    };
    use infamous_units::SampleRate;

    fn repo() -> FolderRepository {
        FolderRepository::new("0.11.0")
    }

    fn project(name: &str) -> Project {
        Project::new(ProjectName::new(name).unwrap(), SampleRate(48_000))
    }

    fn with_stem_and_state() -> Project {
        let mut p = project("Song");
        let s = p
            .add_stem(
                "kick".into(),
                StemSource {
                    audio_file: Some("audio/kick.wav".into()),
                    content_hash: Some("h".into()),
                },
            )
            .unwrap();
        let slot = p
            .add_slot(
                ChainTarget::Stem(s, ChainSection::Insert),
                EffectKind("clap:x".into()),
                None,
            )
            .unwrap();
        p.set_slot_state(slot, Some(EffectState::new(vec![9, 8, 7])))
            .unwrap();
        p
    }

    #[test]
    fn create_makes_the_folder_layout_and_the_project_can_be_reopened() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        assert_eq!(path, parent.path().join("Song.infamous"));
        for part in [
            "project.json",
            "project.lock",
            "audio",
            "cache",
            "plugin-state",
            "exports",
        ] {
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
        assert_eq!(
            std::fs::read(path.join("plugin-state/1.bin")).unwrap(),
            vec![9, 8, 7]
        );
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
        p.remove_slot(SlotId(1)).unwrap();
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
        assert!(matches!(result, Err(StorageError::Io { .. })), "{result:?}");
        assert_eq!(std::fs::read(path.join("project.json")).unwrap(), before);
        let leftovers: Vec<_> = std::fs::read_dir(&path)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".tmp-"))
            .collect();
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
        assert!(matches!(
            repo().save(&project("x")),
            Err(StorageError::NoProject)
        ));
        first.close();
        repo().open(&path, OpenMode::ReadWrite, false).unwrap();
    }

    #[test]
    fn a_read_only_open_refuses_to_save_or_autosave() {
        let parent = tempfile::tempdir().unwrap();
        let path = {
            let r = repo();
            let p = r.create(parent.path(), &project("Song")).unwrap();
            r.close();
            p
        };
        let r = repo();
        r.open(&path, OpenMode::ReadOnly, false).unwrap();
        assert!(matches!(
            r.save(&project("Song")),
            Err(StorageError::Io { .. })
        ));
        assert!(matches!(
            r.autosave(&project("Song")),
            Err(StorageError::Io { .. })
        ));
        assert!(!path.join("autosave").exists());
    }

    #[test]
    fn a_failed_open_leaves_the_open_project_locked() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        let err = r
            .open(
                &parent.path().join("Nope.infamous"),
                OpenMode::ReadWrite,
                false,
            )
            .unwrap_err();
        assert!(matches!(err, StorageError::NotFound { .. }), "{err:?}");
        assert!(matches!(
            repo().open(&path, OpenMode::ReadWrite, false),
            Err(StorageError::Locked { .. })
        ));
    }

    #[test]
    fn a_failed_open_of_another_project_leaves_the_open_project_locked() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        // Another project, with a damaged file.
        let other = parent.path().join("Other.infamous");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("project.json"), b"{\"format_version\": 1, \"na").unwrap();
        let err = r.open(&other, OpenMode::ReadWrite, false).unwrap_err();
        assert!(matches!(err, StorageError::Unreadable { .. }), "{err:?}");
        // The project that was open before it is still open and still locked.
        assert!(matches!(
            repo().open(&path, OpenMode::ReadWrite, false),
            Err(StorageError::Locked { .. })
        ));
        r.save(&project("Song")).unwrap();
    }

    #[test]
    fn a_newer_format_is_rejected_with_its_version() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.close();
        std::fs::write(
            path.join("project.json"),
            br#"{"format_version": 9, "app_version": "2.0.0"}"#,
        )
        .unwrap();
        let err = repo().open(&path, OpenMode::ReadWrite, false).unwrap_err();
        assert!(
            matches!(err, StorageError::NewerFormat { found: 9, supported: 1, written_by: Some(ref v) } if v == "2.0.0"),
            "{err:?}"
        );
    }

    /// A file of format zero predates this format and is not read.
    #[test]
    fn a_format_version_of_zero_is_rejected() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.close();
        std::fs::write(
            path.join("project.json"),
            br#"{"format_version": 0, "app_version": "0.10.0"}"#,
        )
        .unwrap();
        let err = repo().open(&path, OpenMode::ReadWrite, false).unwrap_err();
        assert!(
            matches!(err, StorageError::NewerFormat { found: 0, supported: 1, written_by: Some(ref v) } if v == "0.10.0"),
            "{err:?}"
        );
    }

    /// A parameter that is not a finite number never reaches the engine.
    #[test]
    fn a_parameter_that_overflows_into_an_infinity_makes_the_file_unreadable() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        let mut p = with_stem_and_state();
        p.set_slot_param(SlotId(1), "Threshold".into(), -18.0)
            .unwrap();
        r.save(&p).unwrap();
        r.close();
        // 1e39 is a finite number in JSON and an infinity in f32.
        let json = std::fs::read_to_string(path.join("project.json"))
            .unwrap()
            .replace("\"Threshold\": -18.0", "\"Threshold\": 1e39");
        std::fs::write(path.join("project.json"), json).unwrap();
        match repo().open(&path, OpenMode::ReadWrite, false).unwrap_err() {
            StorageError::Unreadable { path: p, reason } => {
                assert!(p.ends_with("project.json"));
                assert!(reason.contains("Threshold"), "{reason}");
            }
            other => panic!("unexpected {other:?}"),
        }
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
        assert!(matches!(
            repo().open(dir.path(), OpenMode::ReadWrite, false),
            Err(StorageError::NotFound { .. })
        ));
    }

    #[test]
    fn a_state_file_that_points_outside_the_folder_is_rejected() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.save(&with_stem_and_state()).unwrap();
        r.close();
        let json = std::fs::read_to_string(path.join("project.json"))
            .unwrap()
            .replace("plugin-state/1.bin", "../../etc/passwd");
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
            assert!(
                matches!(r.resolve_audio(bad), Err(StorageError::Escapes { .. })),
                "{bad}"
            );
            assert!(
                matches!(r.remove_audio(bad), Err(StorageError::Escapes { .. })),
                "{bad}"
            );
        }
        std::fs::write(parent.path().join("Song.infamous/audio/a.wav"), b"x").unwrap();
        r.remove_audio("audio/a.wav").unwrap();
        assert!(!parent.path().join("Song.infamous/audio/a.wav").exists());
    }

    #[test]
    fn a_stem_path_in_the_project_file_that_escapes_is_rejected() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.save(&with_stem_and_state()).unwrap();
        r.close();
        let json = std::fs::read_to_string(path.join("project.json"))
            .unwrap()
            .replace("audio/kick.wav", "../../etc/passwd");
        std::fs::write(path.join("project.json"), json).unwrap();
        let err = repo().open(&path, OpenMode::ReadWrite, false).unwrap_err();
        assert!(matches!(err, StorageError::Escapes { .. }), "{err:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_out_of_the_folder_is_refused() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.wav"), b"x").unwrap();
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        std::fs::remove_dir(path.join("audio")).unwrap();
        std::os::unix::fs::symlink(outside.path(), path.join("audio")).unwrap();
        assert!(
            matches!(
                r.resolve_audio("audio/secret.wav"),
                Err(StorageError::Escapes { .. })
            ),
            "a symlink out of the folder must not be followed"
        );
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
        assert!(
            opened.project.stems().is_empty(),
            "the saved version opens by default"
        );

        // recovering re-opens the very project that is open: the repository keeps its own lock
        let recovered = r.open(&path, OpenMode::ReadWrite, true).unwrap();
        assert_eq!(recovered.project, unsaved);

        r.save(&recovered.project).unwrap();
        assert!(!path.join("autosave").exists());
        r.close();
        assert!(
            !repo()
                .open(&path, OpenMode::ReadWrite, false)
                .unwrap()
                .autosave_newer
        );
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
        std::fs::copy(
            path.join("project.json"),
            path.join("autosave/project.json"),
        )
        .unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(path.join("autosave/project.json"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        r.close();
        assert!(
            !repo()
                .open(&path, OpenMode::ReadWrite, false)
                .unwrap()
                .autosave_newer
        );
    }
}
