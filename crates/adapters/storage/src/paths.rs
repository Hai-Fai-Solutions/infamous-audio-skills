//! Resolving paths that came out of a project file, and the folders of a project.

use std::fs;
use std::path::{Component, Path, PathBuf};

use infamous_application::StorageError;

/// The error of a name that points outside the project folder.
fn escapes(name: &str) -> StorageError {
    StorageError::Escapes {
        name: name.to_owned(),
    }
}

/// The error of a folder that cannot be read.
fn unreadable(path: &Path, error: &std::io::Error) -> StorageError {
    StorageError::Unreadable {
        path: path.to_path_buf(),
        reason: error.to_string(),
    }
}

/// The relative path `relative`, provided it is a plain path that stays where it is.
///
/// Names with a NUL or a backslash are rejected, and so are `..` and absolute paths.
fn plain(relative: &str) -> Result<PathBuf, StorageError> {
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
    Ok(cleaned)
}

/// `root/relative`, provided `relative` is a plain relative path that stays inside `root`, also
/// after following symlinks of the part that exists. Names with a NUL or a backslash are rejected.
pub(crate) fn resolve_inside(root: &Path, relative: &str) -> Result<PathBuf, StorageError> {
    let cleaned = plain(relative)?;
    let joined = root.join(&cleaned);
    // Follow symlinks of the longest existing prefix and require it to stay under the root.
    let real_root = root.canonicalize().map_err(|_| escapes(relative))?;
    let mut probe = joined.clone();
    loop {
        if let Ok(real) = probe.canonicalize() {
            return if real.starts_with(&real_root) {
                Ok(joined)
            } else {
                Err(escapes(relative))
            };
        }
        if !probe.pop() {
            return Err(escapes(relative));
        }
    }
}

/// The folder `dir`, provided it stays inside `root`.
///
/// The folder may not exist yet: the longest part of it that does exist is checked, and the
/// caller creates the folder inside `root`. A folder that points out of `root` — a symlink
/// out of the project, for instance — is refused.
pub(crate) fn contained(root: &Path, dir: &Path, name: &str) -> Result<PathBuf, StorageError> {
    let real_root = root.canonicalize().map_err(|e| unreadable(root, &e))?;
    let mut probe = dir.to_path_buf();
    loop {
        match probe.canonicalize() {
            Ok(real) => {
                return if real.starts_with(&real_root) {
                    Ok(dir.to_path_buf())
                } else {
                    Err(escapes(name))
                };
            }
            Err(_) => {
                if !probe.pop() {
                    return Err(escapes(name));
                }
            }
        }
    }
}

/// The folder `root/relative`, provided it stays inside `root`.
///
/// The folder may not exist yet; the caller creates it, inside `root`.
pub(crate) fn dir_inside(root: &Path, relative: &str) -> Result<PathBuf, StorageError> {
    let cleaned = plain(relative)?;
    let joined = root.join(&cleaned);
    contained(root, &joined, relative)
}

/// The folder `root/name`, provided it is a real folder of the project.
///
/// A symlink is never followed, not even one that points inside the project: the folders of
/// a project are real folders of that project, so that nothing is ever written through a
/// link. The folder may not exist yet; the caller creates it, inside `root`.
pub(crate) fn own_dir_inside(root: &Path, name: &str) -> Result<PathBuf, StorageError> {
    let joined = root.join(name);
    match fs::symlink_metadata(&joined) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(escapes(name)),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(unreadable(&joined, &e)),
    }
    dir_inside(root, name)
}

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
        for bad in [
            "../x",
            "audio/../../x",
            "/etc/passwd",
            "",
            ".",
            "audio//..//..",
            "C:\\x",
            "a\0b",
        ] {
            assert!(
                matches!(
                    resolve_inside(dir.path(), bad),
                    Err(StorageError::Escapes { .. })
                ),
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
        std::os::unix::fs::symlink(
            dir.path().join("audio/real.wav"),
            dir.path().join("audio/link.wav"),
        )
        .unwrap();
        assert!(resolve_inside(dir.path(), "audio/link.wav").is_ok());
    }

    #[test]
    fn a_not_yet_existing_target_is_allowed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(resolve_inside(dir.path(), "audio/new.wav").is_ok());
    }

    // --- the folders of a project.

    #[test]
    fn a_folder_that_is_not_there_yet_is_allowed() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            own_dir_inside(dir.path(), "audio").unwrap(),
            dir.path().join("audio")
        );
        assert_eq!(
            dir_inside(dir.path(), "cache").unwrap(),
            dir.path().join("cache")
        );
    }

    #[test]
    fn a_folder_of_the_project_is_allowed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("audio")).unwrap();
        assert!(own_dir_inside(dir.path(), "audio").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_folder_is_refused_even_when_it_points_inside() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("inside")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("inside"), dir.path().join("audio")).unwrap();
        assert!(matches!(
            own_dir_inside(dir.path(), "audio"),
            Err(StorageError::Escapes { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_folder_out_of_the_project_is_refused() {
        let outside = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("audio")).unwrap();
        assert!(matches!(
            own_dir_inside(dir.path(), "audio"),
            Err(StorageError::Escapes { .. })
        ));
        assert!(matches!(
            dir_inside(dir.path(), "audio"),
            Err(StorageError::Escapes { .. })
        ));
    }
}
