//! Crash-safe file writes.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Numbers the temporary files, so two writes in a row never share a name.
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// The name of the temporary file that stands in for `path` while it is written.
fn temp_name(path: &Path) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut name = path
        .file_name()
        .map(std::ffi::OsString::from)
        .unwrap_or_default();
    name.push(format!(".tmp-{}-{n}", std::process::id()));
    path.with_file_name(name)
}

/// Writes `bytes` to a temporary file next to `path`, syncs it and renames it over `path`.
///
/// The write is given up when `still_wanted` says so, and the question is asked right
/// before the rename: a write that was cancelled in the meantime — the project was
/// saved while the autosave was on its way — must not land, or it would be newer than
/// the project that replaced it.
///
/// On any failure the temporary file is removed and `path` is untouched: a save that fails
/// never destroys what was there before.
pub(crate) fn write_atomic(
    path: &Path,
    bytes: &[u8],
    still_wanted: impl Fn() -> bool,
) -> std::io::Result<()> {
    let temp = temp_name(path);
    let result = (|| {
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        if !still_wanted() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "the write was cancelled",
            ));
        }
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
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("larger than {max} bytes"),
        ));
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_replaces_the_file_and_leaves_no_temporary_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        write_atomic(&path, b"one", || true).unwrap();
        write_atomic(&path, b"two", || true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("a.json")]);
    }

    /// A write that is cancelled in the meantime does not land.
    #[test]
    fn a_cancelled_write_leaves_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        write_atomic(&path, b"one", || true).unwrap();
        assert!(write_atomic(&path, b"two", || false).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"one");
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("a.json")]);
    }

    #[test]
    fn a_write_into_a_missing_directory_fails_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        assert!(write_atomic(&dir.path().join("no/such/dir/a.json"), b"x", || true).is_err());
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
