//! The catalog's persistent state: which plugins are enabled and the crash list.

use std::collections::{BTreeMap, BTreeSet};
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
    /// Which processes loaded which of the `active` plugins: plugin id → the lease ids of the
    /// processes that have it loaded (see `ledger::Lease`). An `active` plugin without an entry
    /// here comes from a state file written before owners were recorded; nobody can vouch for it.
    #[serde(default)]
    pub owners: BTreeMap<String, BTreeSet<String>>,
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
}

// Used by the catalog from Task 3 on; until then only the tests call the claim/release half.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the catalog starts claiming plugins in the next task"
    )
)]
impl CatalogState {
    /// Records that the process holding `lease` has `plugin` loaded.
    pub fn claim(&mut self, plugin: &str, lease: &str) {
        self.active.insert(plugin.to_owned());
        self.owners
            .entry(plugin.to_owned())
            .or_default()
            .insert(lease.to_owned());
    }

    /// Removes every claim of `lease`. A plugin nobody else holds is no longer active; an
    /// `active` entry of unknown owner is left alone — it is not this lease's to remove.
    pub fn release(&mut self, lease: &str) {
        let emptied: Vec<String> = self
            .owners
            .iter_mut()
            .filter_map(|(plugin, leases)| {
                (leases.remove(lease) && leases.is_empty()).then(|| plugin.clone())
            })
            .collect();
        for plugin in emptied {
            self.owners.remove(&plugin);
            self.active.remove(&plugin);
        }
    }

    /// Removes `lease`'s claim on one plugin (it was disabled by the process that loaded it).
    pub fn release_plugin(&mut self, plugin: &str, lease: &str) {
        let Some(leases) = self.owners.get_mut(plugin) else {
            return;
        };
        leases.remove(lease);
        if leases.is_empty() {
            self.owners.remove(plugin);
            self.active.remove(plugin);
        }
    }

    /// Looks at every `active` plugin after a possible crash. `owner_alive` answers, for a lease
    /// id, whether the process that holds it still runs.
    ///
    /// A plugin with a dead owner — or with no owner at all, which nobody can vouch for — is a
    /// crash suspect. A plugin whose owners are all alive stays active and untouched: it belongs
    /// to a running process, and taking it away would disarm that process's crash detection.
    pub fn recover_from_crash(&mut self, owner_alive: &dyn Fn(&str) -> bool) {
        let active: Vec<String> = self.active.iter().cloned().collect();
        for plugin in active {
            let leases = self.owners.remove(&plugin).unwrap_or_default();
            let (alive, dead): (BTreeSet<String>, BTreeSet<String>) =
                leases.into_iter().partition(|lease| owner_alive(lease));
            if !dead.is_empty() || alive.is_empty() {
                self.suspects.insert(plugin.clone());
            }
            if alive.is_empty() {
                self.active.remove(&plugin);
            } else {
                self.owners.insert(plugin, alive);
            }
        }
        // Claims on plugins that are not active are stale leftovers of a hand-edited file.
        self.owners.retain(|plugin, _| self.active.contains(plugin));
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
    fn an_entry_nobody_vouches_for_becomes_a_suspect() {
        // An `active` entry without an owner is what a state file from before owners were
        // recorded looks like: it is recovered like a dead owner's.
        let mut state = CatalogState::default();
        state.active.insert("x".into());
        state.recover_from_crash(&|_| panic!("an ownerless entry has no lease to ask about"));
        assert!(state.active.is_empty());
        assert!(state.suspects.contains("x"));
    }

    #[test]
    fn a_live_owner_is_not_recovered() {
        let mut state = CatalogState::default();
        state.claim("x", "app");
        state.recover_from_crash(&|lease| lease == "app");
        assert!(
            state.active.contains("x"),
            "the running app's plugin was taken away"
        );
        assert_eq!(state.owners["x"], BTreeSet::from(["app".to_owned()]));
        assert!(
            state.suspects.is_empty(),
            "a healthy plugin became a crash suspect"
        );
    }

    #[test]
    fn a_dead_owner_is_recovered() {
        let mut state = CatalogState::default();
        state.claim("x", "gone");
        state.recover_from_crash(&|_| false);
        assert!(state.active.is_empty());
        assert!(state.owners.is_empty());
        assert!(state.suspects.contains("x"));
    }

    #[test]
    fn a_plugin_held_by_a_dead_and_a_live_owner_is_a_suspect_and_stays_active() {
        // Two processes had it loaded; one of them died. The dead one may have crashed in the
        // plugin, so it is a suspect; the live one is still running it, so it stays active.
        let mut state = CatalogState::default();
        state.claim("x", "gone");
        state.claim("x", "app");
        state.recover_from_crash(&|lease| lease == "app");
        assert!(state.suspects.contains("x"));
        assert!(state.active.contains("x"));
        assert_eq!(state.owners["x"], BTreeSet::from(["app".to_owned()]));
    }

    #[test]
    fn releasing_a_lease_removes_only_its_own_claims() {
        let mut state = CatalogState::default();
        state.claim("x", "me");
        state.claim("y", "me");
        state.claim("y", "app");
        state.active.insert("legacy".into());
        state.release("me");
        assert!(!state.active.contains("x"), "nobody holds x any more");
        assert!(state.active.contains("y"), "the app still holds y");
        assert!(
            state.active.contains("legacy"),
            "an entry of unknown owner is not ours to remove"
        );
        state.release_plugin("y", "app");
        assert!(!state.active.contains("y"));
        assert!(state.owners.is_empty());
    }

    #[test]
    fn a_state_file_from_before_owners_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        fs::write(&path, br#"{"active": ["a"], "enabled": ["a"]}"#).unwrap();
        let loaded = CatalogState::load(&path);
        assert!(!loaded.unverified);
        assert!(loaded.active.contains("a"));
        assert!(loaded.owners.is_empty());
    }
}
