//! Ports for project storage: what a repository must offer to open, save and close a project.

use std::path::{Path, PathBuf};

use infamous_domain::Project;

/// How a project folder is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
    /// The project may be edited and saved.
    ReadWrite,
    /// The project is only read; saving it is refused.
    ReadOnly,
}

/// A project as it was opened from its folder.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedProject {
    /// The project as it is stored.
    pub project: Project,
    /// The folder it lives in.
    pub path: PathBuf,
    /// Whether the folder may not be written.
    pub read_only: bool,
    /// Whether an autosave is newer than the stored project.
    pub autosave_newer: bool,
}

/// Why a storage operation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StorageError {
    /// Another instance holds the project's lock.
    #[error("the project at {path} is locked by another instance")]
    Locked {
        /// The folder that is locked.
        path: PathBuf,
    },
    /// There is no project at that path.
    #[error("no project at {path}")]
    NotFound {
        /// The folder that was asked for.
        path: PathBuf,
    },
    /// A project already exists at that path.
    #[error("a project already exists at {path}")]
    Exists {
        /// The folder that is in the way.
        path: PathBuf,
    },
    /// The file or folder cannot be read.
    #[error("{path} cannot be read: {reason}")]
    Unreadable {
        /// The file or folder that could not be read.
        path: PathBuf,
        /// Why it could not be read.
        reason: String,
    },
    /// The project was written by a newer version of the app.
    #[error(
        "the project uses format {found}, but only {supported} is supported (written by {written_by:?})"
    )]
    NewerFormat {
        /// The format version the file carries.
        found: u32,
        /// The newest format version this build understands.
        supported: u32,
        /// What wrote the file, when the file says.
        written_by: Option<String>,
    },
    /// A name read from a project file points outside the project folder.
    #[error("{name} points outside the project folder")]
    Escapes {
        /// The offending name.
        name: String,
    },
    /// There is no open project.
    #[error("no project is open")]
    NoProject,
    /// The file or folder cannot be written.
    #[error("{path} cannot be written: {reason}")]
    Io {
        /// The file or folder that could not be written.
        path: PathBuf,
        /// Why it could not be written.
        reason: String,
    },
}

/// What a project storage must offer the session.
///
/// A repository holds at most one open project at a time: `open` takes the new project's lock
/// first and releases the previous one only when it succeeded, so a failed open leaves the
/// project that was open before it untouched.
pub trait ProjectRepository {
    /// Creates a folder for `project` under `parent` and returns the folder's path.
    fn create(&self, parent: &Path, project: &Project) -> Result<PathBuf, StorageError>;

    /// Opens the project at `path`; `recover` asks for the autosave copy instead of the
    /// stored project.
    fn open(
        &self,
        path: &Path,
        mode: OpenMode,
        recover: bool,
    ) -> Result<OpenedProject, StorageError>;

    /// Writes `project` to the open folder, atomically, and removes the autosave.
    fn save(&self, project: &Project) -> Result<(), StorageError>;

    /// Writes the autosave copy of `project` to the open folder.
    ///
    /// The call does not wait for the write: a repository that was given a
    /// [`WriteQueue`] hands the write to it and returns, and the write is carried out
    /// on a thread of its own. An `fsync` on a slow or network file system takes
    /// hundreds of milliseconds, and the thread that owns the window must not wait for
    /// that (spec S12).
    fn autosave(&self, project: &Project) -> Result<(), StorageError>;

    /// Removes the autosave copy of the open project.
    ///
    /// The autosave holds the work that was not saved. When that work is thrown away, the
    /// autosave must not be offered for recovery again.
    fn discard_autosave(&self) -> Result<(), StorageError>;

    /// Releases the open project and its lock.
    fn close(&self);

    /// The `audio/` folder of the open project.
    fn audio_dir(&self) -> Result<PathBuf, StorageError>;

    /// The `cache/` folder of the open project, created when it is missing.
    fn cache_dir(&self) -> Result<PathBuf, StorageError>;

    /// The path of `relative` inside the open project, after the containment check.
    fn resolve_audio(&self, relative: &str) -> Result<PathBuf, StorageError>;

    /// Removes the file `relative` inside the project folder `root`.
    ///
    /// The folder is the one the project had while it was open: the audio of a stem that
    /// was removed from it is deleted when the project is left behind, and the project
    /// that replaces it may live somewhere else already. The name must stay inside the
    /// folder: a name that points outside it is refused.
    fn remove_audio(&self, root: &Path, relative: &str) -> Result<(), StorageError>;

    /// A path in the open project's `exports/` folder for `stem.extension` that is not taken
    /// yet: the name itself, or the first free `stem-N.extension` (N from 2). `stem` must be
    /// a slug ([`export_slug`]).
    fn export_path(&self, stem: &str, extension: &str) -> Result<PathBuf, StorageError>;
}

/// The longest slug [`export_slug`] makes.
const MAX_SLUG: usize = 48;

/// A file-name-safe form of `text`: lowercase ASCII letters and digits, every other run of
/// characters one `-`, no dash at either end, at most 48 characters; `export` when nothing is left.
pub fn export_slug(text: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            if dash && !slug.is_empty() {
                slug.push('-');
            }
            dash = false;
            slug.push(c.to_ascii_lowercase());
        } else {
            dash = true;
        }
        if slug.len() >= MAX_SLUG {
            break;
        }
    }
    slug.truncate(MAX_SLUG);
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "export".to_owned()
    } else {
        slug
    }
}

/// Tells the source store where the decoded audio of the open project lives.
///
/// The store lives in the engine's thread, so the location is shared: it is `Send + Sync`.
pub trait CacheLocation: Send + Sync {
    /// Points the store at `directory`; `None` when no project is open.
    fn use_directory(&self, directory: Option<PathBuf>);
}

/// A write that was prepared on one thread and is carried out on another.
///
/// Preparing a write must not touch the disk. Carrying it out may take a long time — an
/// `fsync` on a slow or network file system takes hundreds of milliseconds, and a big
/// project has a few files — so it must not run on the thread that keeps the window
/// alive.
pub trait PreparedWrite: Send {
    /// What the write is, for the log and for the status line.
    fn label(&self) -> &str;
    /// Carries the write out. It may block for as long as the disk needs.
    fn carry_out(&mut self) -> Result<(), StorageError>;
}

/// Hands prepared writes to a thread of its own.
///
/// The queue never waits: the caller prepares the write, hands it over and goes on.
pub trait WriteQueue: Send + Sync {
    /// Hands the write over. It never waits for the write.
    fn enqueue(&self, write: Box<dyn PreparedWrite>);

    /// The writes that failed since the last call.
    ///
    /// A write is carried out after the call that armed it, so its failure is only
    /// known later: the caller asks for them the next time round.
    fn take_failures(&self) -> Vec<WriteFailure> {
        Vec::new()
    }
}

/// A write that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteFailure {
    /// What the write was.
    pub label: String,
    /// Why it failed.
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slug_is_safe_ascii() {
        assert_eq!(export_slug("Song – Chorus 2"), "song-chorus-2");
        assert_eq!(export_slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(export_slug("  "), "export");
        assert_eq!(export_slug("Ärger"), "rger");
        assert_eq!(export_slug(&"a".repeat(100)).len(), 48);
    }

    #[test]
    fn a_slug_cut_at_the_limit_does_not_end_in_a_dash() {
        let text = format!("{}-b", "a".repeat(47));
        assert!(!export_slug(&text).ends_with('-'));
    }
}
