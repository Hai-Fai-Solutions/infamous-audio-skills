//! Coordination between the processes that share one plugin state file (review finding I2).
//!
//! * [`Lease`] says "this process is alive": a file that stays `flock`ed for as long as the
//!   process lives. The kernel releases the lock when the process dies, however it dies, which a
//!   pid cannot promise (pids are reused).
//! * [`update`] makes every write a read-modify-write under a lock, so two processes cannot
//!   overwrite each other's changes.
//!
//! Both fail closed: whatever cannot be established counts as "not alive".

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
    !id.is_empty() && id.len() <= 96 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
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
        Self::acquire_within(state_file, LOCK_PATIENCE)
    }

    /// [`Self::acquire`] with an explicit patience for the ledger lock.
    pub fn acquire_within(state_file: &Path, patience: Duration) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        // Create-and-lock happens under the ledger lock, which the stale-lease sweep also
        // holds: it can never see the file between "created" and "locked" and delete it.
        let _ledger = lock_ledger(state_file, patience)?;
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
        let lock = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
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

/// Deletes the lease files nobody holds, except `keep` (the caller's own lease).
///
/// A process killed before it claimed anything leaves its file behind, and no ledger entry
/// names it, so [`owner_is_alive`] never looks at it. A lock we can take means the owner is
/// gone; a held lock or any failure leaves the file alone. Call it under the ledger lock.
pub(crate) fn sweep_stale_leases(state_file: &Path, keep: &str) {
    let Ok(entries) = fs::read_dir(leases_dir(state_file)) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name() == keep {
            continue;
        }
        let path = entry.path();
        let Ok(file) = OpenOptions::new().write(true).open(&path) else {
            continue;
        };
        if file.try_lock().is_ok() {
            drop(file);
            let _ = fs::remove_file(&path);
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

/// Takes the ledger lock, waiting at most `patience`; dropping the returned file releases it.
///
/// Lock order, everywhere: the ledger lock first, then at most a *non-blocking* `try_lock` on a
/// lease file (or the fresh, uncontended lock of a lease being created). Nothing blocks on a
/// lease lock, and nothing takes the ledger lock while a lease is mid-creation, so the two
/// cannot deadlock.
fn lock_ledger(state_file: &Path, patience: Duration) -> io::Result<File> {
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
            Ok(()) => return Ok(guard),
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
}

/// [`update`] with an explicit patience, so a test can see the time-out without waiting.
pub(crate) fn update_within<R>(
    state_file: &Path,
    patience: Duration,
    change: impl FnOnce(&mut CatalogState) -> R,
) -> io::Result<(CatalogState, R)> {
    let _guard = lock_ledger(state_file, patience)?;
    let mut state = CatalogState::load(state_file);
    let result = change(&mut state);
    state.save(state_file)?;
    // `_guard` closes here, which releases the lock.
    Ok((state, result))
}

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
        assert!(
            owner_is_alive(&path, lease.id()),
            "a held lease must read as alive"
        );
        let id = lease.id().to_owned();
        lease.abandon();
        assert!(
            leases_dir(&path).join(&id).exists(),
            "a dead process leaves its lease file behind"
        );
        assert!(
            !owner_is_alive(&path, &id),
            "an unlocked lease must read as dead"
        );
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

    #[test]
    fn a_lease_is_only_created_while_the_ledger_lock_is_free() {
        let dir = tempfile::tempdir().unwrap();
        let path = state_file(&dir);
        // Whoever holds the ledger lock (a sweep, a recovery) must never see a lease file that
        // exists but is not yet locked, so creating one has to wait for that lock.
        let guard = lock_ledger(&path, Duration::from_millis(50)).unwrap();
        let error = Lease::acquire_within(&path, Duration::from_millis(50))
            .err()
            .expect("the lease must wait for the ledger lock");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
        let created = fs::read_dir(leases_dir(&path)).map_or(0, Iterator::count);
        assert_eq!(created, 0, "a lease file appeared under the ledger lock");
        drop(guard);
        assert!(Lease::acquire(&path).is_ok());
    }
}
