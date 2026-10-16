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
}

impl CatalogState {
    /// Reads the state; a missing or unreadable file gives the empty state.
    pub fn load(path: &Path) -> Self {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::warn!(
                    path = %path.display(),
                    %error,
                    "plugin state is unreadable, starting empty"
                );
                Self::default()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "cannot read the plugin state");
                Self::default()
            }
        }
    }

    /// Writes the state to a temporary file and renames it, so a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("json.tmp");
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
    fn missing_and_corrupt_files_give_the_empty_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        assert_eq!(CatalogState::load(&path), CatalogState::default());
        fs::write(&path, b"{ not json").unwrap();
        assert_eq!(CatalogState::load(&path), CatalogState::default());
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
