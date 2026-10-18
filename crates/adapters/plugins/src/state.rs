//! The catalog's persistent state: which plugins are enabled and the crash list.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Saved between runs in `plugins-state.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CatalogState {
    /// Ids of enabled plugins.
    #[serde(default)]
    pub enabled: BTreeSet<String>,
    /// Third-party plugins loaded right now; non-empty at start-up means a crash.
    #[serde(default)]
    pub active: BTreeSet<String>,
    /// Plugins that were active during a crash and need confirmation before loading again.
    #[serde(default)]
    pub suspects: BTreeSet<String>,
    /// The state file could not be read: nothing is known, so every third-party plugin
    /// needs confirmation again (see [`CatalogState::load`]). Cleared by a clean shutdown.
    #[serde(default)]
    pub unverified: bool,
}

impl CatalogState {
    /// Reads the state. A missing file starts empty — the first run, nothing to trust.
    /// Any other failure fails *closed* for the crash list: losing `enabled` is safe
    /// (every plugin simply comes back disabled and the user re-enables it), but losing
    /// `suspects` silently downgrades "was active during a crash, confirm before loading"
    /// to a plain `Disabled` that `set_enabled(id, true)` re-enables without any
    /// confirmation. So an unreadable or corrupt file marks the state `unverified`,
    /// which makes every third-party plugin `NeedsConfirmation` until the user enables
    /// it again. The flag is persisted (a crash during that session must not forget it)
    /// and cleared on the next clean shutdown, which rewrites the file in a known-good
    /// shape. Surfacing the corruption as a hard error was the alternative; it was
    /// rejected because it would make the whole app unstartable over a data file whose
    /// worst corruption is "forget what was enabled".
    pub fn load(path: &Path) -> Self {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::error!(
                    path = %path.display(),
                    %error,
                    "plugin state is corrupt; every third-party plugin needs confirmation again"
                );
                Self {
                    unverified: true,
                    ..Self::default()
                }
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                tracing::error!(
                    path = %path.display(),
                    %error,
                    "plugin state is unreadable; every third-party plugin needs confirmation again"
                );
                Self {
                    unverified: true,
                    ..Self::default()
                }
            }
        }
    }

    /// Writes the state to a temporary file and renames it, so a crash never leaves half a file.
    /// The temporary name carries this process's id: two processes writing the same state
    /// file (two CLI invocations at once) must not rename each other's temporary away.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension(format!("json.tmp.{}", std::process::id()));
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temporary, path)
    }

    /// Moves every active plugin to the suspects: the previous run did not end cleanly.
    pub fn recover_from_crash(&mut self) {
        let crashed = std::mem::take(&mut self.active);
        self.suspects.extend(crashed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_round_trips_through_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/plugins-state.json");
        let mut state = CatalogState::default();
        state.enabled.insert("a".into());
        state.save(&path).unwrap();
        assert_eq!(CatalogState::load(&path), state);
    }

    #[test]
    fn a_missing_file_starts_empty_and_a_corrupt_one_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        assert_eq!(CatalogState::load(&path), CatalogState::default());
        fs::write(&path, b"{ not json").unwrap();
        let loaded = CatalogState::load(&path);
        assert!(loaded.unverified);
        assert!(loaded.enabled.is_empty());
        assert!(loaded.suspects.is_empty());
    }

    #[test]
    fn active_plugins_become_suspects_after_a_crash() {
        let mut state = CatalogState::default();
        state.active.insert("x".into());
        state.recover_from_crash();
        assert!(state.active.is_empty());
        assert!(state.suspects.contains("x"));
    }
}
