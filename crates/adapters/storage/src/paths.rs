//! Resolving paths that came out of a project file.

use std::path::{Component, Path, PathBuf};

use infamous_application::StorageError;

/// The error of a name that points outside the project folder.
fn escapes(name: &str) -> StorageError {
    StorageError::Escapes {
        name: name.to_owned(),
    }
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
}
