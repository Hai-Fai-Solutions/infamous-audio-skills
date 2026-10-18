# Task 2 — I2 (part 1): the crash ledger knows who owns an entry, and writers take turns

> Task 2 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** 1, 6, 10 · **Shared files (append conflicts possible):** `crates/adapters/plugins/src/state.rs` (Task 3 edits it too, after this task); `crates/adapters/plugins/src/lib.rs` (one `mod` line here, one `pub use` line in Tasks 10 and 14)
> **Gates sub-project 4:** **yes** (the desktop app and the CLI run side by side from Task 25 on)

**The bug (review I2).** `plugins-state.json` lists the third-party plugins that are loaded right now
(`active`). A process that opens the catalog for *managing* (`FolderCatalog::open`) treats every `active`
entry as the leftover of a crash and moves it to `suspects`. When the desktop app is running with a
third-party plugin loaded, `infamous-audio plugin enable …` therefore turns the app's healthy plugin into
a crash suspect and clears the app's `active` entry. Separately, every process keeps the whole state in
memory and rewrites the whole file from it, so two processes overwrite each other's `enabled` changes.

**The design (decision taken in this plan; the review allowed "owner pid or lock file").** A *lease*, not a
pid. Each managing catalog creates a lease file `<state file stem>.leases/<lease id>` and holds an
exclusive `flock` (`std::fs::File::lock`) on it for as long as it lives. The ledger records, per active
plugin, the lease ids of the processes that loaded it (`owners`). An owner is **alive iff its lease file
exists and is still locked**. The OS drops the lock when the process dies, however it dies, so unlike a pid
there is no reuse window in which a dead owner looks alive (macOS has ~100 000 pids). Anything we cannot
establish — lease file missing, unreadable, lease id that is not a plain file name — counts as **dead**,
so the entry is recovered: the ledger still fails closed (D12).

All writes become *read-modify-write under a lock*: `ledger::update(state_file, |state| …)` takes an
exclusive lock on `<state file stem>.lock`, loads the file as it is **now**, applies the change, saves,
unlocks. That fixes the lost-update race for `enabled` as well as `active`.

This task adds the primitives and tests them in isolation; the catalog does not use them yet (Task 3).
The one catalog edit here keeps it compiling and behaving exactly as before.

On-disk format after this task (documented because the CLI test in Task 3 writes it by hand):

```json
{
  "enabled": ["com.example.a"],
  "active": ["com.example.a"],
  "owners": { "com.example.a": ["4242-18c3f0a1b2c-0"] },
  "suspects": [],
  "unverified": false
}
```

`active` without an `owners` entry (a file written before this task) is an entry nobody can vouch for: it
is recovered like a dead owner's.

**Files:**
- Create: `crates/adapters/plugins/src/ledger.rs`
- Modify: `crates/adapters/plugins/src/state.rs` (new `owners` field, `claim`, `release`, `release_plugin`, new `recover_from_crash` signature, tests)
- Modify: `crates/adapters/plugins/src/lib.rs` (`mod ledger;`)
- Modify: `crates/adapters/plugins/src/catalog.rs:~236` (one line: `recover_from_crash(&|_| false)`)

**Interfaces:**
- Consumes: `CatalogState` (`enabled`, `active`, `suspects`, `unverified`, `load`, `save`).
- Produces (all `pub(crate)`):
  - `CatalogState.owners: BTreeMap<String, BTreeSet<String>>` (plugin id → lease ids), `#[serde(default)]`.
  - `CatalogState::claim(&mut self, plugin: &str, lease: &str)`;
    `CatalogState::release(&mut self, lease: &str)` (every claim of that lease);
    `CatalogState::release_plugin(&mut self, plugin: &str, lease: &str)`;
    `CatalogState::recover_from_crash(&mut self, owner_alive: &dyn Fn(&str) -> bool)`.
  - `ledger::Lease { fn acquire(state_file: &Path) -> io::Result<Lease>; fn id(&self) -> &str; fn abandon(self) }`
    (drop = release + delete the lease file; `abandon` = release the lock but leave the file, which is what a
    dead process leaves behind).
  - `ledger::owner_is_alive(state_file: &Path, lease_id: &str) -> bool`.
  - `ledger::update<R>(state_file: &Path, change: impl FnOnce(&mut CatalogState) -> R) -> io::Result<(CatalogState, R)>`.

- [ ] **Step 1: Write the failing tests**

Replace the last test of `state.rs` (`active_plugins_become_suspects_after_a_crash`) and add the ownership
tests inside `mod tests` of `state.rs`:

```rust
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
        assert!(state.active.contains("x"), "the running app's plugin was taken away");
        assert_eq!(state.owners["x"], BTreeSet::from(["app".to_owned()]));
        assert!(state.suspects.is_empty(), "a healthy plugin became a crash suspect");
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
        assert!(state.active.contains("legacy"), "an entry of unknown owner is not ours to remove");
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
```

Create `crates/adapters/plugins/src/ledger.rs` with only the tests first (the module is empty above them,
so everything fails to compile — that is the red):

```rust
#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

    use std::fs::{self, OpenOptions};
    use std::sync::Arc;
    use std::thread;

    use super::*;

    fn state_file(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("config/plugins-state.json")
    }

    #[test]
    fn a_held_lease_is_alive_and_a_released_one_is_dead() {
        let dir = tempfile::tempdir().unwrap();
        let path = state_file(&dir);
        let lease = Lease::acquire(&path).unwrap();
        assert!(owner_is_alive(&path, lease.id()), "a held lease must read as alive");
        let id = lease.id().to_owned();
        lease.abandon();
        assert!(
            leases_dir(&path).join(&id).exists(),
            "a dead process leaves its lease file behind"
        );
        assert!(!owner_is_alive(&path, &id), "an unlocked lease must read as dead");
        assert!(
            !leases_dir(&path).join(&id).exists(),
            "asking about a dead lease cleans its file up"
        );
    }

    #[test]
    fn dropping_a_lease_removes_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = state_file(&dir);
        let lease = Lease::acquire(&path).unwrap();
        let file = leases_dir(&path).join(lease.id());
        assert!(file.exists());
        drop(lease);
        assert!(!file.exists());
    }

    #[test]
    fn a_missing_lease_file_is_dead() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!owner_is_alive(&state_file(&dir), "4242-0-0"));
    }

    #[test]
    fn two_leases_never_share_an_id() {
        let dir = tempfile::tempdir().unwrap();
        let path = state_file(&dir);
        let first = Lease::acquire(&path).unwrap();
        let second = Lease::acquire(&path).unwrap();
        assert_ne!(first.id(), second.id());
    }

    /// The lease id comes from a file anyone can edit. An id that climbs out of the lease
    /// folder must be read as dead without touching what it points at.
    #[test]
    fn a_lease_id_that_climbs_out_of_the_folder_is_dead_and_touches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = state_file(&dir);
        fs::create_dir_all(leases_dir(&path)).unwrap();
        let victim = dir.path().join("config/victim");
        fs::write(&victim, b"keep me").unwrap();
        assert!(!owner_is_alive(&path, "../victim"));
        assert!(!owner_is_alive(&path, "/etc/passwd"));
        assert!(!owner_is_alive(&path, ""));
        assert_eq!(fs::read(&victim).unwrap(), b"keep me");
    }

    #[test]
    fn an_update_sees_the_file_as_it_is_now_and_returns_the_new_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = state_file(&dir);
        let (state, ()) = update(&path, |s| {
            s.enabled.insert("a".into());
        })
        .unwrap();
        assert!(state.enabled.contains("a"));
        // A second writer that never saw the first one's in-memory state still keeps it.
        let (state, ()) = update(&path, |s| {
            s.enabled.insert("b".into());
        })
        .unwrap();
        assert_eq!(state.enabled.len(), 2);
        assert_eq!(CatalogState::load(&path), state);
    }

    /// The lost-update race of review finding I2: with load-modify-save and no lock, two
    /// writers that read the same file each write back only their own change. Every
    /// writer here adds its own names; all of them must be in the final file.
    #[test]
    fn concurrent_updates_do_not_lose_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = Arc::new(state_file(&dir));
        let workers: Vec<_> = (0..8)
            .map(|worker| {
                let path = Arc::clone(&path);
                thread::spawn(move || {
                    for round in 0..10 {
                        update(&path, |s| {
                            s.enabled.insert(format!("w{worker}-r{round}"));
                        })
                        .unwrap();
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        assert_eq!(CatalogState::load(&path).enabled.len(), 80);
    }

    #[test]
    fn an_update_that_cannot_get_the_lock_in_time_is_an_error_not_a_hang() {
        let dir = tempfile::tempdir().unwrap();
        let path = state_file(&dir);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let holder = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path(&path))
            .unwrap();
        holder.lock().unwrap();
        let error = update_within(&path, std::time::Duration::from_millis(50), |_| ()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
    }
}
```

Add `mod ledger;` to `lib.rs` (after `mod layout;`).

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-adapter-plugins --lib`
Expected: FAIL to compile — `cannot find type Lease`, `cannot find function update`, no method named
`claim`/`release` on `CatalogState`, `recover_from_crash` takes no argument. If it compiles, STOP: the
module already exists and this plan read a different tree.

- [ ] **Step 3: Implement the ledger primitives**

`state.rs` — add `BTreeMap` to the import (`use std::collections::{BTreeMap, BTreeSet};`), add the field
after `active`, and replace `recover_from_crash`:

```rust
    /// Which processes loaded which of the `active` plugins: plugin id → the lease ids of the
    /// processes that have it loaded (see `ledger::Lease`). An `active` plugin without an entry
    /// here comes from a state file written before owners were recorded; nobody can vouch for it.
    #[serde(default)]
    pub owners: BTreeMap<String, BTreeSet<String>>,
```

```rust
// Used by the catalog from Task 3 on; until then only the tests call the claim/release half.
#[cfg_attr(not(test), expect(dead_code, reason = "the catalog starts claiming plugins in the next task"))]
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
            .filter_map(|(plugin, leases)| (leases.remove(lease) && leases.is_empty()).then(|| plugin.clone()))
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
```

(The old `impl CatalogState { load, save, recover_from_crash }` block keeps `load` and `save`; remove only
its `recover_from_crash`.) In `catalog.rs`, inside `FolderCatalog::open`, change the one call to the
transitional, behaviour-preserving form:

```rust
        // Until Task 3 records owners, nobody can vouch for an `active` entry: recover all of them.
        state.recover_from_crash(&|_| false);
```

`ledger.rs` — put this above the `#[cfg(test)]` module you created:

```rust
//! Coordination between the processes that share one plugin state file (review finding I2).
//!
//! * [`Lease`] says "this process is alive": a file that stays `flock`ed for as long as the
//!   process lives. The kernel releases the lock when the process dies, however it dies, which a
//!   pid cannot promise (pids are reused).
//! * [`update`] makes every write a read-modify-write under a lock, so two processes cannot
//!   overwrite each other's changes.
//!
//! Both fail closed: whatever cannot be established counts as "not alive".

#![cfg_attr(not(test), expect(dead_code, reason = "the catalog starts using the ledger in the next task"))]

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::state::CatalogState;

/// How long [`update`] waits for another process's turn. A holder only reads and writes one
/// small file, so waiting this long means it is stuck; the caller then gets an error.
const LOCK_PATIENCE: Duration = Duration::from_secs(5);

/// How often a waiting writer tries the lock again.
const LOCK_POLL: Duration = Duration::from_millis(10);

/// The folder holding one lease file per live (or recently dead) process.
pub(crate) fn leases_dir(state_file: &Path) -> PathBuf {
    state_file.with_extension("leases")
}

/// The file whose lock serialises writers of `state_file`. It is not the state file itself
/// because that file is replaced by a rename on every save, which would drop the lock.
fn lock_path(state_file: &Path) -> PathBuf {
    state_file.with_extension("lock")
}

/// A lease id is a plain file name made of ASCII letters, digits and `-`: the ledger is a
/// user-writable file, and an id such as `../x` must never reach the filesystem.
fn is_plain_lease_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Proof that this process is alive, held until it is dropped.
pub(crate) struct Lease {
    id: String,
    path: PathBuf,
    /// Keeps the lock; closing the file (drop, or the process dying) releases it.
    _lock: File,
    remove_on_drop: bool,
}

impl Lease {
    /// Creates a lease file next to `state_file` and locks it. The id is
    /// `<pid>-<nanoseconds since the epoch in hex>-<counter>`, unique across processes that
    /// run at the same time and across catalogs of one process.
    pub fn acquire(state_file: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = leases_dir(state_file);
        fs::create_dir_all(&dir)?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let id = format!(
            "{}-{nanos:x}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = dir.join(&id);
        let lock = OpenOptions::new().write(true).create_new(true).open(&path)?;
        lock.lock()?;
        // For a person reading the folder; nothing parses it.
        let _ = writeln!(&lock, "pid {}", std::process::id());
        Ok(Self {
            id,
            path,
            _lock: lock,
            remove_on_drop: true,
        })
    }

    /// The id the ledger records for this process.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Releases the lock but leaves the file behind: what a process that died leaves. Only
    /// tests (through `FolderCatalog::crash`) need this.
    pub fn abandon(mut self) {
        self.remove_on_drop = false;
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.remove_on_drop {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Whether the process that took lease `lease_id` is still alive.
///
/// Dead leases are cleaned up on the way: a lock we could take is one nobody holds, and the
/// file is deleted. Anything unclear — an id that is not a plain file name, a missing or
/// unreadable file, a failing lock call — answers `false` (fail closed).
pub(crate) fn owner_is_alive(state_file: &Path, lease_id: &str) -> bool {
    if !is_plain_lease_id(lease_id) {
        return false;
    }
    let path = leases_dir(state_file).join(lease_id);
    let file = match OpenOptions::new().write(true).open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "cannot open a plugin lease; treating its owner as gone");
            return false;
        }
    };
    match file.try_lock() {
        Ok(()) => {
            drop(file);
            let _ = fs::remove_file(&path);
            false
        }
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(error)) => {
            tracing::warn!(path = %path.display(), %error, "cannot test a plugin lease; treating its owner as gone");
            false
        }
    }
}

/// Loads the state **as it is now**, applies `change`, saves, and returns the new state with
/// the closure's result — all under the ledger lock, waiting at most [`LOCK_PATIENCE`].
pub(crate) fn update<R>(
    state_file: &Path,
    change: impl FnOnce(&mut CatalogState) -> R,
) -> io::Result<(CatalogState, R)> {
    update_within(state_file, LOCK_PATIENCE, change)
}

/// [`update`] with an explicit patience, so a test can see the time-out without waiting.
pub(crate) fn update_within<R>(
    state_file: &Path,
    patience: Duration,
    change: impl FnOnce(&mut CatalogState) -> R,
) -> io::Result<(CatalogState, R)> {
    if let Some(parent) = state_file.parent() {
        fs::create_dir_all(parent)?;
    }
    let guard = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path(state_file))?;
    let deadline = Instant::now() + patience;
    loop {
        match guard.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => thread::sleep(LOCK_POLL),
            Err(TryLockError::WouldBlock) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the plugin state is locked by another process",
                ));
            }
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
    let mut state = CatalogState::load(state_file);
    let result = change(&mut state);
    state.save(state_file)?;
    // `guard` closes here, which releases the lock.
    Ok((state, result))
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-plugins`
Expected: PASS, including every pre-existing catalog test (the catalog still recovers all `active` entries,
exactly as before). Run `cargo test -p infamous-adapter-plugins concurrent_updates -- --test-threads=1` once
more to see it pass in isolation.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/plugins
git commit -m "feat(plugins): give the crash ledger owners and locked read-modify-write"
```

`rs-check` must be green with the two `expect(dead_code)` in place. They are `cfg_attr(not(test), …)` on
purpose: in a test build the unit tests use the items, so a plain `expect` would be *unfulfilled* there and
`clippy -D warnings --all-targets` would fail. Task 3 deletes them (in a normal build the compiler reports
an unfulfilled expectation if one is forgotten).
