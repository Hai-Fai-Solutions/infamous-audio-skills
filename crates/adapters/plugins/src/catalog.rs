//! The folder-based plugin catalog.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;

use infamous_application::{
    LocateError, PluginCatalog, PluginInfo, PluginLocation, PluginLocator, PluginOrigin,
    PluginStatus, PortError,
};
use infamous_domain::PluginId;

use crate::layout::PluginDirs;
use crate::ledger::{self, Lease};
use crate::manifest::{MANIFEST_FILE, MAX_BUNDLE_DEPTH, Manifest, ManifestEntry, hash_bundle};
use crate::scanner::{BundleScanner, ScanError, ScannedPlugin};
use crate::state::CatalogState;

/// Where the catalog looks and what it may use.
#[derive(Debug, Clone)]
pub struct CatalogConfig {
    /// Read-only folder with the first-party bundles that ship with the app, and their manifest.
    pub bundled_dir: PathBuf,
    /// Installed-plugin folder, state file and third-party folders.
    pub dirs: PluginDirs,
    /// The experimental setting: list and load third-party plugins.
    pub allow_third_party: bool,
}

/// How many scan helpers run at once. A scan is a child process that loads a plugin library, so
/// memory rather than CPU is the limit; four keeps start-up short without a burst of libraries.
pub const SCAN_PARALLELISM: usize = 4;

/// What scanning one bundle answers.
type ScanAnswer = Result<Vec<ScannedPlugin>, ScanError>;

/// Scans every bundle, at most `parallelism` at a time, and returns the answers in input order.
/// The scanner is `Sync`; the work is only waiting for helper processes.
fn scan_all(
    scanner: &dyn BundleScanner,
    bundles: &[PathBuf],
    parallelism: usize,
) -> Vec<ScanAnswer> {
    let next = AtomicUsize::new(0);
    let answers: Mutex<Vec<Option<ScanAnswer>>> = Mutex::new(vec![None; bundles.len()]);
    let workers = parallelism.clamp(1, bundles.len().max(1));
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(bundle) = bundles.get(index) else {
                        break;
                    };
                    let answer = scanner.scan(bundle);
                    answers.lock().unwrap_or_else(PoisonError::into_inner)[index] = Some(answer);
                }
            });
        }
    });
    answers
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
        .into_iter()
        .map(|answer| answer.unwrap_or_else(|| Err(ScanError("the scan did not finish".into()))))
        .collect()
}

#[derive(Clone)]
struct Entry {
    info: PluginInfo,
    path: PathBuf,
}

struct Inner {
    entries: Vec<Entry>,
    /// The bundled (not installed) first-party entries of the last refresh: where an upgrade
    /// copies from, even though the installed twin shadows them in `entries`.
    bundled: Vec<Entry>,
    state: CatalogState,
}

/// The catalog over the bundled, installed and (optionally) third-party plugin folders.
pub struct FolderCatalog {
    config: CatalogConfig,
    scanner: Box<dyn BundleScanner>,
    /// True when opened read-only: it then never touches the state file (no crash
    /// recovery, no save, no shutdown write) and refuses every mutation.
    read_only: bool,
    /// True when this catalog answers scans: it refreshes the entries from the folders at
    /// open and on `rescan`, which spawns the scan helpers but still never writes the
    /// state file. Only the inert read-only view for diagnostics commands sets this false.
    scans: bool,
    /// Proof that this process is alive; `None` for the read-only catalogs, which own nothing.
    lease: Option<Lease>,
    inner: Mutex<Inner>,
}

/// A bundle found in a plugin folder, before it is scanned. `verdict` is the result of the
/// check that happens before any code of the bundle runs (the manifest hash of a first-party
/// bundle); a bundle that fails it is listed as broken and never scanned.
struct Candidate {
    bundle: PathBuf,
    origin: PluginOrigin,
    /// Found in the app-managed folder (as opposed to the bundled one).
    installed: bool,
    verdict: Result<(), String>,
}

/// The catalog entries of one scanned candidate.
fn entries_from(candidate: &Candidate, answer: ScanAnswer, state: &CatalogState) -> Vec<Entry> {
    let scanned = match answer {
        Ok(scanned) => scanned,
        Err(error) => return vec![broken(&candidate.bundle, candidate.origin, error.0)],
    };
    scanned
        .into_iter()
        .map(|scanned| {
            let enabled = state.enabled.contains(&scanned.id);
            let status = match candidate.origin {
                PluginOrigin::FirstParty => match (candidate.installed, enabled) {
                    (false, _) => PluginStatus::Available,
                    (true, true) => PluginStatus::Enabled,
                    (true, false) => PluginStatus::Disabled,
                },
                // Fail closed on a corrupt state file (`unverified`): the lost file may have
                // held suspects, so everything the user has not explicitly re-enabled needs
                // confirmation again.
                PluginOrigin::ThirdParty => {
                    if state.suspects.contains(&scanned.id) || (state.unverified && !enabled) {
                        PluginStatus::NeedsConfirmation
                    } else if enabled {
                        PluginStatus::Enabled
                    } else {
                        PluginStatus::Disabled
                    }
                }
            };
            Entry {
                info: info_from(scanned, candidate.origin, status),
                path: candidate.bundle.clone(),
            }
        })
        .collect()
}

fn port(message: impl Into<String>) -> PortError {
    PortError(message.into())
}

fn io_error(context: &str, error: io::Error) -> PortError {
    port(format!("{context}: {error}"))
}

/// The `.clap` files and directories in `dir`, sorted by name; a missing folder has none.
fn bundles_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = read
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "clap"))
        .collect();
    found.sort();
    found
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Checks a first-party bundle against the manifest of its folder.
fn verify(bundle: &Path, manifest: Option<&Manifest>) -> Result<(), String> {
    let manifest = manifest.ok_or("the folder has no manifest")?;
    let entry = manifest
        .entry_for_file(&file_name(bundle))
        .ok_or("the manifest does not list this file")?;
    let hash = hash_bundle(bundle).map_err(|e| format!("cannot read the file: {e}"))?;
    if hash == entry.sha256 {
        Ok(())
    } else {
        Err("the file does not match the manifest (changed or damaged)".to_owned())
    }
}

/// Re-checks the bundle's bytes against the manifest of its folder, right before they are
/// handed to the loader. `refresh` verified them once, but `locate` returns a path that
/// the host loads in the application process some time later; nothing ties those bytes to
/// the ones that were hashed back then. This call closes that gap.
///
/// Cost: one read plus a SHA-256 of the bundle — a few milliseconds for a typical plugin,
/// far below the `dlopen` the caller is about to do — so it is cheap enough for every
/// effect creation. It runs while the catalog lock is held, like the scans in `refresh`.
///
/// The bytes can still change between this re-hash and the loader's `dlopen` (time of check to
/// time of use); see the trust notes in `manifest.rs`.
fn verify_at_load(entry: &Entry) -> Result<(), String> {
    let bundle = &entry.path;
    let folder = bundle
        .parent()
        .ok_or_else(|| "the bundle has no containing folder".to_owned())?;
    let manifest = Manifest::read(folder).map_err(|e| format!("cannot read the manifest: {e}"))?;
    if entry.info.origin == PluginOrigin::FirstParty {
        // Fail closed: first-party means "verified by hash", so a missing manifest or
        // entry, an unreadable manifest, or a mismatch all make the bundle unusable.
        return verify(bundle, manifest.as_ref());
    }
    // Trust model for third-party bundles (D6): they are gated behind the experimental
    // opt-in and the scan, and there is no hash pinned for them — a system plugin folder
    // ships no manifest, and its contents belong to other software. When such a folder
    // does list the file in a manifest, we honour that pin; when it does not, the user's
    // opt-in is the only trust anchor and re-hashing would verify nothing.
    match manifest {
        Some(manifest) if manifest.entry_for_file(&file_name(bundle)).is_some() => {
            verify(bundle, Some(&manifest))
        }
        _ => Ok(()),
    }
}

fn info_from(scanned: ScannedPlugin, origin: PluginOrigin, status: PluginStatus) -> PluginInfo {
    PluginInfo {
        id: PluginId(scanned.id),
        name: scanned.name,
        vendor: scanned.vendor,
        version: scanned.version,
        description: scanned.description,
        features: scanned.features,
        origin,
        status,
        update_available: None,
    }
}

fn broken(bundle: &Path, origin: PluginOrigin, reason: String) -> Entry {
    Entry {
        info: PluginInfo {
            id: PluginId(stem(bundle)),
            name: file_name(bundle),
            vendor: String::new(),
            version: String::new(),
            description: None,
            features: Vec::new(),
            origin,
            status: PluginStatus::Broken { reason },
            update_available: None,
        },
        path: bundle.to_path_buf(),
    }
}

fn copy_tree(from: &Path, to: &Path, depth: usize) -> io::Result<()> {
    if depth > MAX_BUNDLE_DEPTH {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{} is nested more than {MAX_BUNDLE_DEPTH} levels deep",
                from.display()
            ),
        ));
    }
    let kind = fs::symlink_metadata(from)?.file_type();
    if kind.is_symlink() {
        copy_symlink(from, to)
    } else if kind.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()), depth + 1)?;
        }
        Ok(())
    } else {
        fs::copy(from, to).map(|_| ())
    }
}

/// Recreates a symlink with the same link text; never follows it.
#[cfg(unix)]
fn copy_symlink(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(from)?, to)
}

#[cfg(not(unix))]
fn copy_symlink(from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!(
            "{} is a symbolic link, which this platform cannot copy",
            from.display()
        ),
    ))
}

fn remove_tree(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// The name a bundle is parked under while its replacement moves in.
fn backup_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    target.with_file_name(name)
}

/// Puts the verified copy at `partial` in place of `target` without ever leaving the user
/// without a plugin: the old bundle is renamed aside first and removed only after the new one
/// is in place; when moving the new one fails the old one is put back (review finding M7).
/// A crash between the two renames leaves `<name>.old` and no `<name>` — the plugin reads as
/// available again and installing it once more repairs that.
fn replace_bundle(partial: &Path, target: &Path) -> io::Result<()> {
    let backup = backup_path(target);
    let _ = remove_tree(&backup); // a leftover of an earlier interrupted install
    let had_old = target.exists();
    if had_old {
        fs::rename(target, &backup)?;
    }
    match fs::rename(partial, target) {
        Ok(()) => {
            if had_old {
                let _ = remove_tree(&backup);
            }
            Ok(())
        }
        Err(error) => {
            if had_old {
                let _ = fs::rename(&backup, target);
            }
            Err(error)
        }
    }
}

/// The numeric parts of a dotted version; anything after `-` or `+` is ignored.
fn version_parts(version: &str) -> Option<Vec<u64>> {
    let core = version.split(['-', '+']).next()?;
    core.split('.').map(|part| part.parse().ok()).collect()
}

/// True when `candidate` is a strictly newer dotted-number version than `installed`; a version
/// that cannot be read never wins (no spurious upgrade offers).
fn version_is_newer(candidate: &str, installed: &str) -> bool {
    let (Some(mut new), Some(mut old)) = (version_parts(candidate), version_parts(installed))
    else {
        return false;
    };
    let length = new.len().max(old.len());
    new.resize(length, 0);
    old.resize(length, 0);
    new > old
}

/// The temporary file [`FolderCatalog::write_installed_manifest`] renames into place.
///
/// The name carries this process's id: two concurrent install or uninstall operations
/// (two CLI invocations at once) must not rename each other's temporary file away —
/// the same pattern as `CatalogState::save` (review finding M6).
///
/// The unique name fixes the collision, not the read-modify-write race underneath: each
/// concurrent install builds the whole manifest from its own read of the previous one, so
/// of two simultaneous installs the last rename wins and the loser's entry is missing
/// from the final document (final review L-4). That fails closed — the bundle left on disk
/// without its entry is listed Broken ("the manifest does not list this file") and can
/// never be loaded — and reinstalling the plugin re-adds the entry, so the catalog heals.
fn temporary_manifest(dir: &Path) -> PathBuf {
    dir.join(format!("{MANIFEST_FILE}.tmp.{}", std::process::id()))
}

impl FolderCatalog {
    /// Opens the catalog: reads the saved state, treats plugins that were active at the last
    /// (unclean) exit as crash suspects, and scans the folders.
    pub fn open(config: CatalogConfig, scanner: Box<dyn BundleScanner>) -> Result<Self, PortError> {
        let state_file = config.dirs.state_file.clone();
        // The lease comes first: nothing is claimed before it exists, and once it is locked
        // every other process sees this one as alive.
        let lease = Lease::acquire(&state_file)
            .map_err(|e| io_error("cannot take the plugin ledger lease", e))?;
        // Only entries whose owner is dead are crashes; a running app's entries stay (I2).
        let (state, ()) = ledger::update(&state_file, |state| {
            state.recover_from_crash(&|lease_id| ledger::owner_is_alive(&state_file, lease_id));
            // Leases of processes that died before claiming anything are in no entry.
            ledger::sweep_stale_leases(&state_file, lease.id());
        })
        .map_err(|e| io_error("cannot save the plugin state", e))?;
        let catalog = Self {
            config,
            scanner,
            read_only: false,
            scans: true,
            lease: Some(lease),
            inner: Mutex::new(Inner {
                entries: Vec::new(),
                bundled: Vec::new(),
                state,
            }),
        };
        catalog.refresh(&mut catalog.lock());
        Ok(catalog)
    }

    /// Opens the catalog for reading only: no crash recovery, no state write, no scan.
    ///
    /// Commands that do not manage plugins must not mutate the crash ledger. [`Self::open`]
    /// moves every plugin that was active at the last unclean exit to the suspects and
    /// rewrites the state file — correct for the process that manages plugins, but
    /// corruptive for any other process running beside the application: a `logs query`
    /// would wipe the *running* app's `active` list and with it the crash detection that
    /// gates third-party plugins (review finding M5). A read-only catalog therefore loads
    /// no state, scans no folders (no scan helpers are spawned) and lists nothing; every
    /// mutation is refused, and dropping it writes nothing.
    pub fn open_read_only(config: CatalogConfig, scanner: Box<dyn BundleScanner>) -> Self {
        Self {
            config,
            scanner,
            read_only: true,
            scans: false,
            lease: None,
            inner: Mutex::new(Inner {
                entries: Vec::new(),
                bundled: Vec::new(),
                state: CatalogState::default(),
            }),
        }
    }

    /// Opens the catalog read-only for the commands that only *look*: `plugin list` and
    /// `plugin scan`.
    ///
    /// The difference to [`Self::open_read_only`] is the scan: these commands must show
    /// the real entries, so the folders are read (and scan helpers spawned, as a scan must
    /// do), but the crash ledger is only *loaded* — never recovered or rewritten. Crash
    /// recovery belongs to the process that manages plugins (`install`, `uninstall`,
    /// `enable`, `disable`), which is what keeps a `plugin list` run beside the running
    /// application from wiping that application's `active` list and disarming the D6
    /// confirmation gate (final review Fix 2). Mutations stay refused and dropping the
    /// catalog writes nothing.
    pub fn open_read_only_scanning(config: CatalogConfig, scanner: Box<dyn BundleScanner>) -> Self {
        let state = CatalogState::load(&config.dirs.state_file);
        let catalog = Self {
            config,
            scanner,
            read_only: true,
            scans: true,
            lease: None,
            inner: Mutex::new(Inner {
                entries: Vec::new(),
                bundled: Vec::new(),
                state,
            }),
        };
        catalog.refresh(&mut catalog.lock());
        catalog
    }

    /// Records a clean exit: this process no longer has any plugin loaded, and the state file is
    /// rewritten in a known-good shape, so a corrupt file's fail-closed flag is cleared. Other
    /// processes' claims are left alone. Also done on drop; the lease file goes last (when the
    /// field drops), so no claim ever outlives its lease by design.
    pub fn shutdown(&self) {
        let Some(lease) = &self.lease else {
            return;
        };
        let lease_id = lease.id().to_owned();
        let mut inner = self.lock();
        let released = self.update_state(&mut inner, |state| {
            state.release(&lease_id);
            state.unverified = false;
        });
        if let Err(error) = released {
            tracing::warn!(%error, "cannot save the plugin state at shutdown");
        }
    }

    /// Test support: behaves like a process that died. The lease lock is released but nothing
    /// is cleaned up — the ledger keeps this catalog's claims, the lease file stays.
    ///
    /// # Warning
    ///
    /// This abandons the lease without any cleanup. It exists only for tests that simulate a
    /// crash; never call it from production code.
    #[doc(hidden)]
    pub fn crash(mut self) {
        if let Some(lease) = self.lease.take() {
            lease.abandon();
        }
        // `Drop` runs `shutdown`, which does nothing without a lease.
    }

    /// The error every mutating operation fails with on a read-only catalog.
    fn refuse_mutation(&self) -> Result<(), PortError> {
        if self.read_only {
            Err(port(
                "the catalog was opened read-only; plugin commands manage the catalog",
            ))
        } else {
            Ok(())
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `change` on the state file as it is now, under the ledger lock, and adopts the
    /// result as this catalog's view of the state.
    fn update_state<R>(
        &self,
        inner: &mut Inner,
        change: impl FnOnce(&mut CatalogState) -> R,
    ) -> Result<R, PortError> {
        let (state, result) = ledger::update(&self.config.dirs.state_file, change)
            .map_err(|e| io_error("cannot save the plugin state", e))?;
        inner.state = state;
        Ok(result)
    }

    /// Rebuilds the entry list from the folders.
    fn refresh(&self, inner: &mut Inner) {
        let mut candidates = self.first_party_candidates(&self.config.dirs.managed, true);
        candidates.extend(self.first_party_candidates(&self.config.bundled_dir, false));
        if self.config.allow_third_party {
            candidates.extend(self.third_party_candidates());
        }
        // One parallel pass over every bundle that passed its pre-check (M5).
        let to_scan: Vec<PathBuf> = candidates
            .iter()
            .filter(|candidate| candidate.verdict.is_ok())
            .map(|candidate| candidate.bundle.clone())
            .collect();
        let mut answers = scan_all(&*self.scanner, &to_scan, SCAN_PARALLELISM).into_iter();
        let (mut installed, mut available, mut third_party) = (Vec::new(), Vec::new(), Vec::new());
        for candidate in &candidates {
            let found = match &candidate.verdict {
                Err(reason) => vec![broken(&candidate.bundle, candidate.origin, reason.clone())],
                Ok(()) => {
                    let answer = answers
                        .next()
                        .unwrap_or_else(|| Err(ScanError("the scan did not finish".into())));
                    entries_from(candidate, answer, &inner.state)
                }
            };
            match (candidate.origin, candidate.installed) {
                (PluginOrigin::FirstParty, true) => installed.extend(found),
                (PluginOrigin::FirstParty, false) => available.extend(found),
                (PluginOrigin::ThirdParty, _) => third_party.extend(found),
            }
        }
        // An installed plugin whose bundled twin is newer is not hidden by it, but says so.
        for entry in &mut installed {
            entry.info.update_available = available
                .iter()
                .find(|bundled| {
                    bundled.info.id == entry.info.id
                        && bundled.info.status == PluginStatus::Available
                        && version_is_newer(&bundled.info.version, &entry.info.version)
                })
                .map(|bundled| bundled.info.version.clone());
        }
        let mut entries: Vec<Entry> = Vec::new();
        for entry in installed
            .into_iter()
            .chain(available.iter().cloned())
            .chain(third_party)
        {
            if entries.iter().any(|e| e.info.id == entry.info.id) {
                tracing::debug!(id = %entry.info.id.0, "ignoring a second plugin with the same id");
            } else {
                entries.push(entry);
            }
        }
        entries.sort_by(|a, b| a.info.name.cmp(&b.info.name));
        inner.entries = entries;
        inner.bundled = available;
    }

    fn first_party_candidates(&self, dir: &Path, installed: bool) -> Vec<Candidate> {
        let manifest = match Manifest::read(dir) {
            Ok(manifest) => manifest,
            Err(error) => {
                tracing::warn!(dir = %dir.display(), %error, "unreadable plugin manifest");
                None
            }
        };
        bundles_in(dir)
            .into_iter()
            .map(|bundle| Candidate {
                verdict: verify(&bundle, manifest.as_ref()),
                bundle,
                origin: PluginOrigin::FirstParty,
                installed,
            })
            .collect()
    }

    fn third_party_candidates(&self) -> Vec<Candidate> {
        self.config
            .dirs
            .third_party
            .iter()
            .flat_map(|dir| bundles_in(dir))
            .map(|bundle| Candidate {
                bundle,
                origin: PluginOrigin::ThirdParty,
                installed: false,
                verdict: Ok(()),
            })
            .collect()
    }

    fn write_installed_manifest(&self, manifest: &Manifest) -> Result<(), PortError> {
        let dir = &self.config.dirs.managed;
        fs::create_dir_all(dir).map_err(|e| io_error("cannot create the plugin folder", e))?;
        let json = serde_json::to_vec_pretty(manifest).map_err(|e| port(e.to_string()))?;
        let temporary = temporary_manifest(dir);
        fs::write(&temporary, json).map_err(|e| io_error("cannot write the manifest", e))?;
        fs::rename(temporary, dir.join(MANIFEST_FILE))
            .map_err(|e| io_error("cannot write the manifest", e))
    }

    fn installed_manifest(&self) -> Manifest {
        Manifest::read(&self.config.dirs.managed)
            .ok()
            .flatten()
            .unwrap_or(Manifest {
                schema: Manifest::SCHEMA,
                plugins: Vec::new(),
            })
    }
}

impl Drop for FolderCatalog {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn find<'a>(inner: &'a Inner, id: &PluginId) -> Result<&'a Entry, PortError> {
    inner
        .entries
        .iter()
        .find(|e| &e.info.id == id)
        .ok_or_else(|| port(format!("unknown plugin {}", id.0)))
}

impl PluginLocator for FolderCatalog {
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
        // A read-only catalog never records an active plugin (that would write the state
        // file), so it cannot be used as a loader at all — reporting NotInstalled keeps
        // both the inert view and the `list`/`scan` view from loading anything.
        if self.read_only {
            return Err(LocateError::NotInstalled(id.clone()));
        }
        let mut inner = self.lock();
        let entry = inner
            .entries
            .iter()
            .find(|e| &e.info.id == id)
            .ok_or_else(|| LocateError::NotInstalled(id.clone()))?;
        let location = PluginLocation {
            path: entry.path.clone(),
            version: entry.info.version.clone(),
        };
        let third_party = entry.info.origin == PluginOrigin::ThirdParty;
        match &entry.info.status {
            PluginStatus::Enabled => {}
            PluginStatus::Available => return Err(LocateError::NotInstalled(id.clone())),
            PluginStatus::Disabled => return Err(LocateError::Disabled(id.clone())),
            PluginStatus::Broken { reason } => {
                return Err(LocateError::Unusable {
                    id: id.clone(),
                    reason: reason.clone(),
                });
            }
            PluginStatus::NeedsConfirmation => {
                return Err(LocateError::Unusable {
                    id: id.clone(),
                    reason: "it was active during a crash; confirm it before loading it again"
                        .to_owned(),
                });
            }
        }
        // The catalog verified this bundle when it scanned the folder; the host loads the
        // bytes at `path` some time later, so refuse if the file changed in between.
        if let Err(reason) = verify_at_load(entry) {
            return Err(LocateError::Unusable {
                id: id.clone(),
                reason,
            });
        }
        if third_party && let Some(lease) = &self.lease {
            let mine = inner
                .state
                .owners
                .get(&id.0)
                .is_some_and(|owners| owners.contains(lease.id()));
            if !mine {
                let (plugin, lease_id) = (id.0.clone(), lease.id().to_owned());
                // Fail closed: without the claim a crash in this plugin would go unnoticed.
                if let Err(error) =
                    self.update_state(&mut inner, |state| state.claim(&plugin, &lease_id))
                {
                    tracing::warn!(%error, plugin = %plugin, "cannot record the active plugin for crash detection");
                    return Err(LocateError::Unusable {
                        id: id.clone(),
                        reason: format!(
                            "it cannot be recorded for crash detection, so it is not loaded: {}",
                            error.0
                        ),
                    });
                }
            }
        }
        Ok(location)
    }
}

impl PluginCatalog for FolderCatalog {
    fn list(&self) -> Vec<PluginInfo> {
        self.lock().entries.iter().map(|e| e.info.clone()).collect()
    }

    fn rescan(&self) -> Result<Vec<PluginInfo>, PortError> {
        // Rescanning only re-reads the folders — it never writes the state file — so the
        // read-only scanning catalog answers it; the inert view (no scan ever) refuses.
        if !self.scans {
            return Err(port(
                "the catalog was opened without scanning; plugin commands manage the catalog",
            ));
        }
        let mut inner = self.lock();
        // Another process may have changed the state since this catalog last looked.
        inner.state = CatalogState::load(&self.config.dirs.state_file);
        self.refresh(&mut inner);
        Ok(inner.entries.iter().map(|e| e.info.clone()).collect())
    }

    fn install(&self, id: &PluginId) -> Result<(), PortError> {
        self.refuse_mutation()?;
        let mut inner = self.lock();
        let entry = find(&inner, id)?;
        let upgrade = entry.info.update_available.is_some();
        let installable = entry.info.origin == PluginOrigin::FirstParty
            && (entry.info.status == PluginStatus::Available || upgrade);
        if !installable {
            return Err(port(format!("{} is not available for installation", id.0)));
        }
        // An upgrade copies from the bundled twin; the installed entry shadows it in the list.
        let source = if upgrade {
            inner
                .bundled
                .iter()
                .find(|bundled| &bundled.info.id == id)
                .map(|bundled| bundled.path.clone())
                .ok_or_else(|| port("the bundled copy is gone; scan again"))?
        } else {
            entry.path.clone()
        };
        let name = file_name(&source);
        let bundled = Manifest::read(&self.config.bundled_dir)
            .map_err(|e| io_error("cannot read the bundled manifest", e))?
            .and_then(|m| m.entry_for_file(&name).cloned())
            .ok_or_else(|| port("the bundled manifest does not list this plugin"))?;

        let managed = &self.config.dirs.managed;
        fs::create_dir_all(managed).map_err(|e| io_error("cannot create the plugin folder", e))?;
        let partial = managed.join(format!("{name}.partial"));
        let target = managed.join(&name);
        let _ = remove_tree(&partial);
        // The bundle itself may be reached through a link: copy the real content.
        let resolved =
            fs::canonicalize(&source).map_err(|e| io_error("cannot resolve the bundle", e))?;
        if let Err(error) = copy_tree(&resolved, &partial, 0) {
            let _ = remove_tree(&partial);
            return Err(io_error("cannot copy the plugin", error));
        }
        let copied = hash_bundle(&partial).map_err(|e| io_error("cannot read the copy", e))?;
        if copied != bundled.sha256 {
            let _ = remove_tree(&partial);
            return Err(port(
                "the copy does not match the manifest; nothing was installed",
            ));
        }
        if let Err(error) = replace_bundle(&partial, &target) {
            let _ = remove_tree(&partial);
            return Err(io_error("cannot install the plugin", error));
        }

        let mut manifest = self.installed_manifest();
        manifest.plugins.retain(|e| e.file != name);
        manifest.plugins.push(ManifestEntry { ..bundled });
        self.write_installed_manifest(&manifest)?;
        self.refresh(&mut inner);
        Ok(())
    }

    fn uninstall(&self, id: &PluginId) -> Result<(), PortError> {
        self.refuse_mutation()?;
        let mut inner = self.lock();
        let entry = find(&inner, id)?;
        let managed = &self.config.dirs.managed;
        if entry.info.origin != PluginOrigin::FirstParty || !entry.path.starts_with(managed) {
            return Err(port(format!("{} is not an installed plugin", id.0)));
        }
        let name = file_name(&entry.path);
        remove_tree(&entry.path).map_err(|e| io_error("cannot remove the plugin", e))?;
        let mut manifest = self.installed_manifest();
        manifest.plugins.retain(|e| e.file != name);
        self.write_installed_manifest(&manifest)?;
        let plugin = id.0.clone();
        self.update_state(&mut inner, |state| {
            state.enabled.remove(&plugin);
        })?;
        self.refresh(&mut inner);
        Ok(())
    }

    fn set_enabled(&self, id: &PluginId, enabled: bool) -> Result<(), PortError> {
        self.refuse_mutation()?;
        let mut inner = self.lock();
        match &find(&inner, id)?.info.status {
            PluginStatus::Available => {
                return Err(port(format!("{} is not installed", id.0)));
            }
            PluginStatus::Broken { reason } => {
                return Err(port(format!("{} cannot be used: {reason}", id.0)));
            }
            _ => {}
        }
        let plugin = id.0.clone();
        let lease_id = self.lease.as_ref().map(|lease| lease.id().to_owned());
        self.update_state(&mut inner, |state| {
            if enabled {
                state.enabled.insert(plugin.clone());
                state.suspects.remove(&plugin);
            } else {
                state.enabled.remove(&plugin);
                // Only this process's own claim: a plugin the running app has loaded stays
                // armed until the app exits.
                if let Some(lease_id) = &lease_id {
                    state.release_plugin(&plugin, lease_id);
                }
            }
        })?;
        let status = if enabled {
            PluginStatus::Enabled
        } else {
            PluginStatus::Disabled
        };
        if let Some(entry) = inner.entries.iter_mut().find(|e| &e.info.id == id) {
            entry.info.status = status;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers with the bundle's own name, so a test can see which answer belongs to which bundle.
    struct Echo;

    impl BundleScanner for Echo {
        fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError> {
            Ok(vec![ScannedPlugin {
                id: file_name(bundle),
                name: String::new(),
                vendor: String::new(),
                version: String::new(),
                description: None,
                features: Vec::new(),
            }])
        }
    }

    #[test]
    fn scan_all_keeps_the_input_order_whatever_finishes_first() {
        let bundles: Vec<PathBuf> = (0..10)
            .map(|n| PathBuf::from(format!("b{n}.clap")))
            .collect();
        let answers = scan_all(&Echo, &bundles, 3);
        let ids: Vec<String> = answers
            .into_iter()
            .map(|answer| answer.unwrap().remove(0).id)
            .collect();
        let expected: Vec<String> = (0..10).map(|n| format!("b{n}.clap")).collect();
        assert_eq!(ids, expected);
    }

    #[test]
    fn scan_all_handles_nothing_to_scan_and_a_zero_limit() {
        assert!(scan_all(&Echo, &[], 4).is_empty());
        let one = [PathBuf::from("only.clap")];
        assert_eq!(
            scan_all(&Echo, &one, 0).len(),
            1,
            "a limit of 0 still scans"
        );
    }

    /// The manifest's temporary file is renamed into place; with a fixed name two
    /// concurrent install or uninstall operations (two CLI invocations) could rename
    /// each other's temporary away, leaving a half-written manifest. The name must
    /// therefore carry the process id, the same way `CatalogState::save` does
    /// (review finding M6).
    #[test]
    fn the_manifest_temporary_name_carries_the_process_id() {
        let dir = Path::new("/plugins");
        assert_eq!(
            temporary_manifest(dir),
            dir.join(format!("{MANIFEST_FILE}.tmp.{}", std::process::id()))
        );
        assert_ne!(
            temporary_manifest(dir),
            dir.join(format!("{MANIFEST_FILE}.tmp"))
        );
    }

    #[test]
    fn replacing_a_bundle_swaps_it_and_leaves_no_backup() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("p.clap");
        let partial = dir.path().join("p.clap.partial");
        fs::write(&target, b"old").unwrap();
        fs::write(&partial, b"new").unwrap();
        replace_bundle(&partial, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert!(!partial.exists());
        assert!(
            !dir.path().join("p.clap.old").exists(),
            "the backup must go"
        );
    }

    #[test]
    fn replacing_a_directory_bundle_swaps_the_whole_tree() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("p.clap");
        let partial = dir.path().join("p.clap.partial");
        fs::create_dir_all(target.join("Contents")).unwrap();
        fs::write(target.join("Contents/old"), b"old").unwrap();
        fs::create_dir_all(partial.join("Contents")).unwrap();
        fs::write(partial.join("Contents/new"), b"new").unwrap();
        replace_bundle(&partial, &target).unwrap();
        assert!(target.join("Contents/new").exists());
        assert!(!target.join("Contents/old").exists());
        assert!(!dir.path().join("p.clap.old").exists());
    }

    /// Review finding M7: the old plugin must survive an install that fails half way. The new
    /// bundle is missing here, so moving it into place fails *after* the old one was set aside.
    #[test]
    fn a_failing_replace_keeps_the_old_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("p.clap");
        fs::write(&target, b"old").unwrap();
        let missing = dir.path().join("p.clap.partial");
        assert!(replace_bundle(&missing, &target).is_err());
        assert_eq!(
            fs::read(&target).unwrap(),
            b"old",
            "the installed plugin was lost"
        );
        assert!(!dir.path().join("p.clap.old").exists());
    }

    #[test]
    fn versions_compare_numerically_and_unreadable_ones_never_win() {
        assert!(version_is_newer("1.10.0", "1.9.0"));
        assert!(version_is_newer("2.0.0", "1.99.99"));
        assert!(version_is_newer("1.0.1", "1.0"));
        assert!(
            !version_is_newer("1.0", "1.0.0"),
            "missing parts count as zero"
        );
        assert!(!version_is_newer("1.0.0", "1.0.0"));
        assert!(!version_is_newer("0.9.0", "1.0.0"));
        assert!(
            version_is_newer("1.2.0-beta", "1.1.0"),
            "a suffix after - or + is ignored"
        );
        assert!(!version_is_newer("garbage", "1.0.0"));
        assert!(!version_is_newer("1.0.0", ""));
    }

    #[cfg(unix)]
    #[test]
    fn copying_keeps_a_symlink_a_symlink_and_the_copy_hashes_like_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, b"not part of the bundle").unwrap();
        let source = dir.path().join("p.clap");
        fs::create_dir_all(source.join("Contents")).unwrap();
        fs::write(source.join("Contents/lib"), b"code").unwrap();
        std::os::unix::fs::symlink(".", source.join("loop")).unwrap();
        std::os::unix::fs::symlink(&outside, source.join("out")).unwrap();

        let copy = dir.path().join("copy.clap");
        copy_tree(&source, &copy, 0).expect("a cycle must not break the copy");

        assert!(
            fs::symlink_metadata(copy.join("loop"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(
            fs::symlink_metadata(copy.join("out"))
                .unwrap()
                .file_type()
                .is_symlink(),
            "what the link points at outside the bundle was copied into the plugin folder"
        );
        assert_eq!(fs::read_link(copy.join("loop")).unwrap(), Path::new("."));
        assert_eq!(hash_bundle(&copy).unwrap(), hash_bundle(&source).unwrap());
    }

    #[test]
    fn copying_a_plain_bundle_still_copies_content() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("p.clap");
        fs::write(&source, b"flat file").unwrap();
        let copy = dir.path().join("copy.clap");
        copy_tree(&source, &copy, 0).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), b"flat file");
    }
}
