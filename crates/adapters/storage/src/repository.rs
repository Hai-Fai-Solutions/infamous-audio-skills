//! `ProjectRepository` over real folders.
//!
//! A project is a folder that holds `project.json`, the audio that was imported into it, the
//! state of its plugin effects and the files it exports. This module is the only place that
//! touches those files, and it is careful about three things:
//!
//! * **nothing outside the folder is read or written.** Every path that comes out of a project
//!   file goes through [`resolve_inside`], which refuses `..`, an absolute path and a symlink
//!   that leaves the folder; the folders of the project — `audio/`, `cache/` and `autosave/` —
//!   are checked the same way, and a folder that is a symlink is never followed;
//! * **a failed write never destroys what was there.** Every file is written to a temporary
//!   name, synced and renamed over the old one, and the temporary file is removed when the
//!   write fails;
//! * **one writer at a time.** The folder's `project.lock` is held for as long as the project
//!   is open for writing; a second writer gets [`StorageError::Locked`].

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use infamous_application::{
    OpenMode, OpenedProject, PreparedWrite, ProjectRepository, StorageError, WriteQueue,
};
use infamous_domain::Project;

use crate::atomic::{read_limited, write_atomic};
use crate::convert::{FormatError, check_supported, from_file, peek_header, to_file};
use crate::paths::{contained, own_dir_inside, resolve_inside};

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
    ///
    /// A read-only open of the folder that is already open keeps the lock of that folder:
    /// the project is still open, and another instance must not write into it.
    lock: Option<File>,
    /// Whether the project may not be written.
    ///
    /// This is not the same as having no lock: a read-only open of the open folder holds
    /// the lock of that folder and may still not write into it.
    read_only: bool,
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
    /// The writer the autosave is handed to, when there is one.
    ///
    /// The autosave is written on a thread of its own: the `fsync` of a slow disk takes
    /// as long as it takes, and the thread that owns the window must not wait for it.
    writer: Option<Arc<dyn WriteQueue>>,
    /// Counts the saves of the project.
    ///
    /// An autosave that was prepared before a save must not land after it: it would be
    /// newer than the project that replaced it, and the app would offer to recover a
    /// copy of work that is already saved.
    generation: Arc<AtomicU64>,
}

/// The autosave copy of a project, prepared for writing.
struct AutosaveWrite {
    /// The folder of the project.
    root: PathBuf,
    /// The project as it is now.
    project: Project,
    /// The version of the app that is written into the file.
    app_version: String,
    /// The counter of the saves of the project.
    generation: Arc<AtomicU64>,
    /// The value the counter had when the autosave was prepared.
    mine: u64,
}

impl AutosaveWrite {
    /// Whether the project was saved after this autosave was prepared.
    fn cancelled(&self) -> bool {
        self.generation.load(Ordering::Relaxed) != self.mine
    }
}

impl PreparedWrite for AutosaveWrite {
    fn label(&self) -> &str {
        "Autosave"
    }

    fn carry_out(&mut self) -> Result<(), StorageError> {
        // The project was saved while the autosave was on its way: the copy would be
        // newer than the project itself, so it is dropped.
        if self.cancelled() {
            return Ok(());
        }
        // The autosave folder is checked against the project folder: a folder that
        // points out of the project is refused, and a folder that is not there yet is
        // created inside the project.
        let dir = ensure_dir(&self.root, AUTOSAVE_DIR)?;
        let result = write_project_into(&self.root, &dir, &self.project, &self.app_version, || {
            !self.cancelled()
        });
        match result {
            // A write that was cancelled is not a failure: the project it belonged to
            // was saved in the meantime.
            Err(_) if self.cancelled() => Ok(()),
            other => other,
        }
    }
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

/// Whether `name` is a file-name-safe slug: lowercase ASCII letters, digits and `-`.
///
/// The stem and the extension of an export come out of a project file: they are data,
/// and only a slug of them may take part in a path.
fn is_slug(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether two paths name the same folder, however they are spelled.
fn same_folder(one: &Path, other: &Path) -> bool {
    match (one.canonicalize(), other.canonicalize()) {
        (Ok(one), Ok(other)) => one == other,
        _ => one == other,
    }
}

/// The name of `dir` inside `root`, for the error messages.
fn relative_name(root: &Path, dir: &Path) -> String {
    let relative = dir.strip_prefix(root).unwrap_or(dir);
    let name = relative.to_string_lossy().into_owned();
    if name.is_empty() {
        dir.to_string_lossy().into_owned()
    } else {
        name
    }
}

/// The folder `root/name`, created when it is missing.
///
/// The folder must be a real folder of the project: a symlink is refused, and so is a
/// folder that points out of the project. A folder that is not there yet is created inside
/// the project, and never through a link.
fn ensure_dir(root: &Path, name: &str) -> Result<PathBuf, StorageError> {
    let dir = own_dir_inside(root, name)?;
    if !dir.is_dir() {
        fs::create_dir_all(&dir).map_err(|e| io(&dir, &e))?;
        // The folder is checked again: it must be a real folder of the project.
        own_dir_inside(root, name)?;
    }
    Ok(dir)
}

/// Removes the autosave folder of a project.
///
/// A symlink is removed as a link: the folder it points at is never touched.
fn remove_autosave(root: &Path) -> Result<(), StorageError> {
    let dir = root.join(AUTOSAVE_DIR);
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            fs::remove_file(&dir).map_err(|e| io(&dir, &e))
        }
        Ok(_) => fs::remove_dir_all(&dir).map_err(|e| io(&dir, &e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io(&dir, &e)),
    }
}

/// Writes `project` (its json and its state blobs) under `dir`, which must exist.
///
/// The state blobs are written first, so a failure leaves the old `project.json` and the
/// project it describes untouched. `root` is the folder of the project: `dir` is the
/// folder the files go into, and it must be inside `root` — that is what keeps the
/// autosave copy inside the project as well.
///
/// `still_wanted` is asked before every file is put in place: a write that was cancelled
/// in the meantime must not land.
fn write_project_into(
    root: &Path,
    dir: &Path,
    project: &Project,
    app_version: &str,
    still_wanted: impl Fn() -> bool,
) -> Result<(), StorageError> {
    // The folder the files go into must be inside the project folder.
    let name = relative_name(root, dir);
    contained(root, dir, &name)?;
    let (file, blobs) = to_file(project, app_version);
    let state_dir = dir.join(STATE_DIR);
    // The state folder is inside the project folder, also for the autosave copy.
    contained(root, &state_dir, &relative_name(root, &state_dir))?;
    fs::create_dir_all(&state_dir).map_err(|e| io(&state_dir, &e))?;
    for blob in &blobs {
        let target = resolve_inside(dir, &blob.path)?;
        write_atomic(&target, &blob.bytes, &still_wanted).map_err(|e| io(&target, &e))?;
    }
    let json = serde_json::to_vec_pretty(&file).map_err(|e| StorageError::Io {
        path: dir.to_path_buf(),
        reason: e.to_string(),
    })?;
    let target = dir.join(PROJECT_FILE);
    write_atomic(&target, &json, &still_wanted).map_err(|e| io(&target, &e))?;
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

/// Whether two files hold the same bytes.
///
/// The files are read in pieces: a state blob may be large, and the whole of it does not
/// have to fit in the memory.
fn same_content(one: &Path, other: &Path) -> bool {
    let (Ok(left), Ok(right)) = (File::open(one), File::open(other)) else {
        return false;
    };
    let mut left = BufReader::new(left);
    let mut right = BufReader::new(right);
    let mut a = [0_u8; 16 * 1024];
    let mut b = [0_u8; 16 * 1024];
    loop {
        let read_left = read_full(&mut left, &mut a);
        let read_right = read_full(&mut right, &mut b);
        match (read_left, read_right) {
            (Ok(left), Ok(right)) if left == right && a[..left] == b[..right] => {
                if left == 0 {
                    return true;
                }
            }
            _ => return false,
        }
    }
}

/// Fills `buffer` and returns how many bytes were read; `0` means the end of the file.
fn read_full(reader: &mut impl Read, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        let read = reader.read(&mut buffer[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}

/// Whether the state of the effects differs between the autosave and the saved project.
///
/// The state of a plugin is not in `project.json`: it lives in the blobs beside it, so two
/// projects with the same json may still hold a different plugin state.
fn states_differ(autosave: &Path, root: &Path) -> bool {
    let names = |dir: &Path| -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        if let Ok(entries) = fs::read_dir(dir.join(STATE_DIR)) {
            for entry in entries.flatten() {
                found.insert(entry.file_name().to_string_lossy().into_owned());
            }
        }
        found
    };
    let auto = names(autosave);
    let saved = names(root);
    // Only the blobs that both have are compared: a blob that is missing in one of them
    // is a blob the json of that project does not name either.
    auto.intersection(&saved).any(|name| {
        !same_content(
            &autosave.join(STATE_DIR).join(name),
            &root.join(STATE_DIR).join(name),
        )
    })
}

impl FolderRepository {
    /// A repository that stamps every file it saves with `app_version`.
    pub fn new(app_version: impl Into<String>) -> Self {
        Self {
            app_version: app_version.into(),
            open: RefCell::new(None),
            writer: None,
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    /// A repository that hands its autosaves to `writer`.
    ///
    /// The write is carried out on a thread of its own: the `fsync` of a slow disk
    /// takes as long as it takes, and the thread that owns the window must not wait for
    /// it.
    pub fn with_writer(mut self, writer: Arc<dyn WriteQueue>) -> Self {
        self.writer = Some(writer);
        self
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
    /// project it describes untouched. `root` is the folder of the project: `dir` is the
    /// folder the files go into, and it must be inside `root` — that is what keeps the
    /// autosave copy inside the project as well.
    fn write_project(
        &self,
        root: &Path,
        dir: &Path,
        project: &Project,
    ) -> Result<(), StorageError> {
        write_project_into(root, dir, project, &self.app_version, || true)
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

    /// Whether the autosave of the project holds work that the saved project does not.
    ///
    /// The content decides, not the timestamp: a file system with a coarse timestamp, a
    /// copy that keeps the timestamp, or a save that is followed by an autosave in the
    /// same tick must not hide the work that was not saved.
    ///
    /// An autosave folder that is not a real folder of the project is not read at all: it
    /// may be a link out of the project.
    fn newer_autosave(root: &Path) -> bool {
        if own_dir_inside(root, AUTOSAVE_DIR).is_err() {
            return false;
        }
        let autosave = root.join(AUTOSAVE_DIR);
        let Ok(auto) = read_limited(&autosave.join(PROJECT_FILE), MAX_PROJECT_JSON) else {
            // There is no autosave: there is nothing to offer.
            return false;
        };
        match read_limited(&root.join(PROJECT_FILE), MAX_PROJECT_JSON) {
            // The saved project cannot be read: the autosave is the only copy of the work,
            // so it is offered.
            Err(_) => true,
            Ok(saved) => auto != saved || states_differ(&autosave, root),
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
        // A reader writes nothing: it holds no lock of its own, and a read-only open of
        // the open folder holds the lock of that folder without being allowed to write.
        if open.lock.is_none() || open.read_only {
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
        self.write_project(&root, &root, project)?;
        *self.open.borrow_mut() = Some(Open {
            root: root.clone(),
            lock: Some(lock),
            read_only: false,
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
            OpenMode::ReadOnly => {
                // A reader takes no lock of its own — but it must not let go of the lock
                // of the project that is open either: the project is still open, and
                // another instance must not write into the folder this session holds.
                // A read-only open of another folder takes no lock, as before.
                match previous.as_ref() {
                    Some(open) => match open.duplicate_lock(path) {
                        Ok(lock) => lock,
                        Err(error) => {
                            // The project that was open before it stays open and locked.
                            *self.open.borrow_mut() = previous;
                            return Err(error);
                        }
                    },
                    None => None,
                }
            }
        };
        let autosave_newer = Self::newer_autosave(path);
        let source = if recover {
            // The autosave copy is read from the project's own folder: a folder that points
            // out of the project is refused.
            own_dir_inside(path, AUTOSAVE_DIR)?;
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
            read_only: matches!(mode, OpenMode::ReadOnly),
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
        // A save replaces the autosave: an autosave that is on its way must not land
        // after the save, or it would be newer than the project that replaced it.
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.write_project(&root, &root, project)?;
        // The autosave is the copy of unsaved work: a save replaces it. A folder that
        // cannot be removed is not a reason to fail the save: the project was written.
        let _ = remove_autosave(&root);
        Ok(())
    }

    fn autosave(&self, project: &Project) -> Result<(), StorageError> {
        let root = self.writable_root()?;
        let Some(writer) = &self.writer else {
            // The autosave folder is checked against the project folder: a folder that points out
            // of the project is refused, and a folder that is not there yet is created inside
            // the project.
            let dir = ensure_dir(&root, AUTOSAVE_DIR)?;
            // The autosave has the layout of the project: the json and the state blobs.
            return self.write_project(&root, &dir, project);
        };
        // The write is handed to the writer and carried out on a thread of its own: the
        // thread that owns the window must not wait for an `fsync`.
        let generation = self.generation.load(Ordering::Relaxed);
        writer.enqueue(Box::new(AutosaveWrite {
            root,
            project: project.clone(),
            app_version: self.app_version.clone(),
            generation: Arc::clone(&self.generation),
            mine: generation,
        }));
        Ok(())
    }

    fn discard_autosave(&self) -> Result<(), StorageError> {
        // The autosave holds work that was not saved. When that work is thrown away, the
        // autosave must not be offered for recovery again.
        let root = self.writable_root()?;
        remove_autosave(&root)
    }

    fn close(&self) {
        // An autosave that is on its way is dropped: the project is closed, and another
        // instance may open it — the copy must not land in a folder it owns.
        self.generation.fetch_add(1, Ordering::Relaxed);
        // Dropping the lock file releases the lock.
        self.open.borrow_mut().take();
    }

    fn audio_dir(&self) -> Result<PathBuf, StorageError> {
        // A reader writes nothing: the audio folder of a project that is open read-only is
        // not created.
        let root = self.writable_root()?;
        // The audio folder is a real folder of the project: a symlink is refused, and a
        // folder that is not there yet is created inside the project.
        ensure_dir(&root, AUDIO_DIR)
    }

    fn cache_dir(&self) -> Result<PathBuf, StorageError> {
        // A reader writes nothing: the cache of a project that is open read-only is not
        // created, and the reader is not given one.
        let root = self.writable_root()?;
        // The cache is derived data: a project copied without it, or one whose cache was
        // deleted, still opens. The folder is a real folder of the project, though.
        ensure_dir(&root, CACHE_DIR)
    }

    fn resolve_audio(&self, relative: &str) -> Result<PathBuf, StorageError> {
        resolve_inside(&self.open_root()?, relative)
    }

    fn remove_audio(&self, root: &Path, relative: &str) -> Result<(), StorageError> {
        // The file belongs to the project that lived in `root`: the name must stay inside
        // that folder.
        let path = resolve_inside(root, relative)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io(&path, &e)),
        }
    }

    fn export_path(&self, stem: &str, extension: &str) -> Result<PathBuf, StorageError> {
        // A name that came out of a project file is data, never a path: the stem and the
        // extension must be slugs, and every candidate is checked against the exports
        // folder, so no name can hand out a file outside it.
        if !is_slug(stem) || !is_slug(extension) {
            return Err(StorageError::Escapes {
                name: format!("{stem}.{extension}"),
            });
        }
        let root = self.open_root()?;
        // The exports folder is a real folder of the project: a symlink is refused, and a
        // folder that is not there yet is created inside the project.
        let dir = ensure_dir(&root, EXPORTS_DIR)?;
        // The first free name: the name itself, then `-2`, `-3`, … An export never
        // overwrites a file that is already in the folder.
        for n in 1..1_000_u32 {
            let name = if n == 1 {
                format!("{stem}.{extension}")
            } else {
                format!("{stem}-{n}.{extension}")
            };
            let candidate = resolve_inside(&dir, &name)?;
            if !candidate.exists() {
                return Ok(candidate);
            }
        }
        Err(StorageError::Io {
            path: dir,
            reason: format!("every name for {stem} is taken"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{OpenMode, PreparedWrite, StorageError, WriteFailure};
    use infamous_domain::{
        ChainSection, ChainTarget, EffectKind, EffectState, Project, ProjectName, SlotId,
        StemSource,
    };
    use infamous_units::SampleRate;

    /// A writer that keeps the writes until the test carries them out.
    #[derive(Default)]
    struct TestWriter {
        writes: std::sync::Mutex<Vec<Box<dyn PreparedWrite>>>,
    }

    impl TestWriter {
        /// The writes that are waiting, and the queue is empty afterwards.
        fn take_writes(&self) -> Vec<Box<dyn PreparedWrite>> {
            std::mem::take(&mut *self.writes.lock().unwrap())
        }
    }

    impl WriteQueue for TestWriter {
        fn enqueue(&self, write: Box<dyn PreparedWrite>) {
            self.writes.lock().unwrap().push(write);
        }

        fn take_failures(&self) -> Vec<WriteFailure> {
            Vec::new()
        }
    }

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

    /// A read-only open of the folder that is already open must not let go of its lock.
    ///
    /// The project is still open: another instance must not be able to write into it.
    #[test]
    fn a_read_only_open_of_the_open_folder_keeps_the_write_lock() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        // The very same folder is opened again, read-only.
        let opened = r.open(&path, OpenMode::ReadOnly, false).unwrap();
        assert!(opened.read_only);
        // The write lock of the project is still held: another writer is still refused.
        assert!(
            matches!(
                repo().open(&path, OpenMode::ReadWrite, false),
                Err(StorageError::Locked { .. })
            ),
            "a read-only open must not release the write lock"
        );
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
            matches!(err, StorageError::NewerFormat { found: 9, supported: 2, written_by: Some(ref v) } if v == "2.0.0"),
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
            matches!(err, StorageError::NewerFormat { found: 0, supported: 2, written_by: Some(ref v) } if v == "0.10.0"),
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

    /// The audio of a project that is not open any more can still be removed: the project
    /// that replaced it lives somewhere else, and the file belongs to the old folder.
    #[test]
    fn the_audio_of_a_project_that_is_not_open_can_be_removed() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        std::fs::write(path.join("audio/kick.wav"), b"x").unwrap();
        // Another project is opened: the folder of the first one is not the open project
        // any more, but the file still belongs to it.
        let other = r.create(parent.path(), &project("Other")).unwrap();
        r.remove_audio(&path, "audio/kick.wav").unwrap();
        assert!(!path.join("audio/kick.wav").exists());
        assert!(other.is_dir());
    }

    #[test]
    fn a_stem_path_escaping_the_project_is_rejected() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        for bad in ["../../etc/passwd", "/etc/passwd", "audio/../../x"] {
            assert!(
                matches!(r.resolve_audio(bad), Err(StorageError::Escapes { .. })),
                "{bad}"
            );
            assert!(
                matches!(
                    r.remove_audio(&path, bad),
                    Err(StorageError::Escapes { .. })
                ),
                "{bad}"
            );
        }
        std::fs::write(parent.path().join("Song.infamous/audio/a.wav"), b"x").unwrap();
        r.remove_audio(&path, "audio/a.wav").unwrap();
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

    /// The names of the entries of a folder, sorted.
    #[cfg(unix)]
    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// A project whose `audio/` is a symlink out of the project folder.
    #[cfg(unix)]
    fn project_with_symlinked_audio(outside: &Path) -> (tempfile::TempDir, PathBuf) {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.close();
        std::fs::remove_dir(path.join("audio")).unwrap();
        std::os::unix::fs::symlink(outside, path.join("audio")).unwrap();
        (parent, path)
    }

    /// The `audio/` folder is a symlink: it must not be handed out, and nothing may be
    /// written through it.
    #[cfg(unix)]
    #[test]
    fn a_symlinked_audio_folder_is_refused() {
        let outside = tempfile::tempdir().unwrap();
        let (_parent, path) = project_with_symlinked_audio(outside.path());
        let r = repo();
        r.open(&path, OpenMode::ReadWrite, false).unwrap();
        match r.audio_dir() {
            Err(StorageError::Escapes { ref name }) => assert_eq!(name, "audio"),
            other => panic!("unexpected {other:?}"),
        }
        assert!(
            entries(outside.path()).is_empty(),
            "nothing may be written outside the project folder"
        );
    }

    /// The `cache/` folder is a symlink: the cache must not be written through it.
    #[cfg(unix)]
    #[test]
    fn a_symlinked_cache_folder_is_refused() {
        let outside = tempfile::tempdir().unwrap();
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.close();
        std::fs::remove_dir(path.join("cache")).unwrap();
        std::os::unix::fs::symlink(outside.path(), path.join("cache")).unwrap();
        let r = repo();
        r.open(&path, OpenMode::ReadWrite, false).unwrap();
        match r.cache_dir() {
            Err(StorageError::Escapes { ref name }) => assert_eq!(name, "cache"),
            other => panic!("unexpected {other:?}"),
        }
        assert!(
            entries(outside.path()).is_empty(),
            "nothing may be written outside the project folder"
        );
    }

    /// The `autosave/` folder is a symlink: the autosave must not be written through it.
    ///
    /// The check is against the project folder, not against the autosave folder: a folder
    /// that points out of the project is out of bounds, whichever folder it is.
    #[cfg(unix)]
    #[test]
    fn a_symlinked_autosave_folder_is_refused() {
        let outside = tempfile::tempdir().unwrap();
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.close();
        std::os::unix::fs::symlink(outside.path(), path.join("autosave")).unwrap();
        let r = repo();
        r.open(&path, OpenMode::ReadWrite, false).unwrap();
        match r.autosave(&project("Song")) {
            Err(StorageError::Escapes { ref name }) => assert_eq!(name, "autosave"),
            other => panic!("unexpected {other:?}"),
        }
        assert!(
            entries(outside.path()).is_empty(),
            "nothing may be written outside the project folder"
        );
        assert!(!outside.path().join("project.json").exists());
    }

    /// A symlink is never followed, not even one that points inside the project folder: the
    /// folders of a project are real folders of that project.
    #[cfg(unix)]
    #[test]
    fn a_symlink_inside_the_project_is_refused_too() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.close();
        std::fs::create_dir(path.join("inside")).unwrap();
        std::fs::remove_dir(path.join("audio")).unwrap();
        std::os::unix::fs::symlink(path.join("inside"), path.join("audio")).unwrap();
        let r = repo();
        r.open(&path, OpenMode::ReadWrite, false).unwrap();
        assert!(
            matches!(r.audio_dir(), Err(StorageError::Escapes { .. })),
            "a symlink is never followed"
        );
    }

    /// A folder that is not there yet is created inside the project folder.
    #[test]
    fn a_missing_folder_is_created_inside_the_project() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        std::fs::remove_dir(path.join("audio")).unwrap();
        std::fs::remove_dir(path.join("cache")).unwrap();
        assert_eq!(r.audio_dir().unwrap(), path.join("audio"));
        assert_eq!(r.cache_dir().unwrap(), path.join("cache"));
        assert!(path.join("audio").is_dir());
        assert!(path.join("cache").is_dir());
        // The folders are real folders, not links.
        assert!(
            !std::fs::symlink_metadata(path.join("audio"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(
            !std::fs::symlink_metadata(path.join("cache"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    /// An ordinary project — no symlinks — still imports, autosaves and saves.
    #[test]
    fn an_ordinary_project_still_works() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        assert_eq!(r.audio_dir().unwrap(), path.join("audio"));
        assert_eq!(r.cache_dir().unwrap(), path.join("cache"));
        r.autosave(&with_stem_and_state()).unwrap();
        assert!(path.join("autosave/project.json").is_file());
        assert!(path.join("autosave/plugin-state/1.bin").is_file());
        r.save(&with_stem_and_state()).unwrap();
        assert!(path.join("project.json").is_file());
        assert!(!path.join("autosave").exists());
    }

    /// The autosave is handed to the writer: the call does not wait for the disk.
    #[test]
    fn the_autosave_is_handed_to_the_writer() {
        let parent = tempfile::tempdir().unwrap();
        let writer = Arc::new(TestWriter::default());
        let r = repo().with_writer(writer.clone());
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.autosave(&with_stem_and_state()).unwrap();
        // Nothing was written yet: the write waits for the writer.
        assert!(!path.join("autosave/project.json").exists());
        let mut writes = writer.take_writes();
        assert_eq!(writes.len(), 1, "the autosave was not handed over");
        writes[0].carry_out().unwrap();
        assert!(path.join("autosave/project.json").is_file());
        assert!(path.join("autosave/plugin-state/1.bin").is_file());
    }

    /// A save replaces the autosave: an autosave that is on its way must not land
    /// after the save, or it would be newer than the project that replaced it.
    #[test]
    fn a_save_cancels_an_autosave_that_is_on_its_way() {
        let parent = tempfile::tempdir().unwrap();
        let writer = Arc::new(TestWriter::default());
        let r = repo().with_writer(writer.clone());
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.autosave(&with_stem_and_state()).unwrap();
        r.save(&with_stem_and_state()).unwrap();
        let mut writes = writer.take_writes();
        assert_eq!(writes.len(), 1);
        writes[0].carry_out().unwrap();
        assert!(
            !path.join("autosave/project.json").exists(),
            "the cancelled autosave landed after the save"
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

    /// The work the user threw away must not be offered for recovery again: the autosave
    /// is gone after a discard.
    #[test]
    fn a_discard_removes_the_autosave_and_the_recovery_is_not_offered_again() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.autosave(&with_stem_and_state()).unwrap();
        assert!(path.join("autosave/project.json").is_file());
        r.discard_autosave().unwrap();
        assert!(
            !path.join("autosave").exists(),
            "the autosave of the discarded work must be gone"
        );
        r.close();
        assert!(
            !repo()
                .open(&path, OpenMode::ReadWrite, false)
                .unwrap()
                .autosave_newer,
            "the discarded work must not be offered again"
        );
    }

    /// A reader throws nothing away: it may not remove the autosave of the project.
    #[test]
    fn a_read_only_project_keeps_its_autosave() {
        let parent = tempfile::tempdir().unwrap();
        let path = {
            let r = repo();
            let p = r.create(parent.path(), &project("Song")).unwrap();
            r.autosave(&with_stem_and_state()).unwrap();
            r.close();
            p
        };
        let r = repo();
        r.open(&path, OpenMode::ReadOnly, false).unwrap();
        assert!(matches!(r.discard_autosave(), Err(StorageError::Io { .. })));
        assert!(path.join("autosave/project.json").is_file());
    }

    /// A reader writes nothing: the cache of a project that is open read-only is not
    /// created, and the reader is not asked for one.
    #[test]
    fn a_read_only_project_has_no_cache_folder() {
        let parent = tempfile::tempdir().unwrap();
        let path = {
            let r = repo();
            let p = r.create(parent.path(), &project("Song")).unwrap();
            r.close();
            p
        };
        // The cache folder is gone: a read-only open must not bring it back.
        std::fs::remove_dir_all(path.join("cache")).unwrap();
        let r = repo();
        r.open(&path, OpenMode::ReadOnly, false).unwrap();
        assert!(
            matches!(r.cache_dir(), Err(StorageError::Io { .. })),
            "a reader is not given a cache folder"
        );
        assert!(
            !path.join("cache").exists(),
            "a reader writes nothing into the project folder"
        );
    }

    /// A project file that claims more slots than a project may hold is refused before
    /// its state blobs are read: a crafted file must not make the app read gigabytes
    /// first.
    #[test]
    fn a_project_with_too_many_slots_is_refused_with_the_limit_error() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.close();
        // Nine insert slots that name a state file that is not there: the limit is eight.
        let slots: Vec<String> = (1..=9)
            .map(|id| {
                format!(
                    r#"{{"id": {id}, "kind": "gain", "params": {{}}, "state_file": "plugin-state/{id}.bin"}}"#
                )
            })
            .collect();
        let json = format!(
            r#"{{
                "format_version": 1,
                "app_version": "0.11.0",
                "name": "Song",
                "sample_rate": 48000,
                "next_stem_id": 2,
                "next_slot_id": 10,
                "master": {{"safety_limiter": true, "ceiling_db": -1.0, "slots": []}},
                "stems": [{{
                    "id": 1,
                    "name": "kick",
                    "mix": {{"trim_db": 0.0, "fader_db": 0.0, "pan": 0.0, "mute": false, "solo": false}},
                    "insert_slots": [{}]
                }}]
            }}"#,
            slots.join(",")
        );
        std::fs::write(path.join("project.json"), json).unwrap();
        match repo().open(&path, OpenMode::ReadWrite, false).unwrap_err() {
            StorageError::Unreadable { reason, .. } => {
                assert!(reason.contains("too many insert slots"), "{reason}");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// The offer of the recovery is decided by the content, not by the timestamp.
    ///
    /// A file system with a coarse timestamp, a copy that keeps the timestamp, or a save
    /// that is followed by an autosave in the same tick must not hide the work that was
    /// not saved.
    #[test]
    fn an_autosave_with_the_same_timestamp_is_offered() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.autosave(&with_stem_and_state()).unwrap();
        r.close();
        // The autosave and the saved project carry the same timestamp.
        let saved = std::fs::metadata(path.join("project.json"))
            .unwrap()
            .modified()
            .unwrap();
        std::fs::File::options()
            .write(true)
            .open(path.join("autosave/project.json"))
            .unwrap()
            .set_modified(saved)
            .unwrap();
        assert!(
            repo()
                .open(&path, OpenMode::ReadWrite, false)
                .unwrap()
                .autosave_newer,
            "the work that was not saved must be offered, whatever the timestamp says"
        );
    }

    /// The state of a plugin is not in the json: an autosave that holds a different state
    /// holds work that the saved project does not.
    #[test]
    fn an_autosave_with_a_different_plugin_state_is_offered() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        let mut other = with_stem_and_state();
        other
            .set_slot_state(SlotId(1), Some(EffectState::new(vec![1, 2, 3])))
            .unwrap();
        r.save(&with_stem_and_state()).unwrap();
        r.autosave(&other).unwrap();
        r.close();
        assert!(
            repo()
                .open(&path, OpenMode::ReadWrite, false)
                .unwrap()
                .autosave_newer,
            "the work that was not saved must be offered"
        );
    }

    /// An autosave that holds the very same project is nothing to recover.
    #[test]
    fn an_autosave_with_the_same_content_is_not_offered() {
        let parent = tempfile::tempdir().unwrap();
        let r = repo();
        let path = r.create(parent.path(), &project("Song")).unwrap();
        r.save(&with_stem_and_state()).unwrap();
        r.autosave(&with_stem_and_state()).unwrap();
        r.close();
        assert!(
            !repo()
                .open(&path, OpenMode::ReadWrite, false)
                .unwrap()
                .autosave_newer,
            "there is nothing to recover"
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

    // --- export_path: a name in the project's exports folder that is not taken yet.

    #[test]
    fn an_export_path_lies_in_the_exports_folder() {
        let dir = tempfile::tempdir().unwrap();
        let r = repo();
        let root = r.create(dir.path(), &project("Song")).unwrap();
        let path = r.export_path("song-chorus", "wav").unwrap();
        assert_eq!(path, root.join("exports/song-chorus.wav"));
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let dir = tempfile::tempdir().unwrap();
        let r = repo();
        let root = r.create(dir.path(), &project("Song")).unwrap();
        std::fs::write(root.join("exports/song.wav"), b"x").unwrap();
        std::fs::write(root.join("exports/song-2.wav"), b"x").unwrap();
        assert_eq!(
            r.export_path("song", "wav").unwrap(),
            root.join("exports/song-3.wav")
        );
    }

    #[test]
    fn a_missing_exports_folder_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let r = repo();
        let root = r.create(dir.path(), &project("Song")).unwrap();
        std::fs::remove_dir(root.join("exports")).unwrap();
        r.export_path("song", "wav").unwrap();
        assert!(root.join("exports").is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn an_exports_symlink_out_of_the_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let r = repo();
        let root = r.create(dir.path(), &project("Song")).unwrap();
        std::fs::remove_dir(root.join("exports")).unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("exports")).unwrap();
        assert!(matches!(
            r.export_path("song", "wav"),
            Err(StorageError::Escapes { .. })
        ));
    }

    #[test]
    fn an_export_path_needs_an_open_project() {
        assert!(matches!(
            repo().export_path("song", "wav"),
            Err(StorageError::NoProject)
        ));
    }

    #[test]
    fn a_hostile_stem_or_extension_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let r = repo();
        let root = r.create(dir.path(), &project("Song")).unwrap();
        // A name that came out of an old project is data, never a path: neither the stem
        // nor the extension may name a file outside `exports/`.
        for (stem, extension) in [
            ("../../outside/stolen", "wav"),
            ("song", "../../outside/stolen"),
            ("/etc/passwd", "wav"),
            ("song", "/etc/passwd"),
        ] {
            assert!(
                matches!(
                    r.export_path(stem, extension),
                    Err(StorageError::Escapes { .. })
                ),
                "{stem:?} {extension:?} was accepted"
            );
        }
        assert_eq!(
            r.export_path("song", "wav").unwrap(),
            root.join("exports/song.wav")
        );
    }
}
