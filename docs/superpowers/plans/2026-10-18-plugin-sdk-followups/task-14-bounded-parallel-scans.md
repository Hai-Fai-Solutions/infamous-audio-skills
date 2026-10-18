# Task 14 — M5: startup scans run in parallel with a bound

> Task 14 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 13 (its `refresh`; this task rewrites the same function) · **Can run in parallel with:** nothing that touches `catalog.rs` (Tasks 3, 13, 16, 21); free of everything else · **Shared files (append conflicts possible):** `crates/adapters/plugins/src/catalog.rs`, `lib.rs`
> **Gates sub-project 4:** no

**The gap (review M5, Review Focus 4).** `FolderCatalog::open` scans every `.clap` bundle one after the other,
each through a helper process with a 10 s timeout, while holding the catalog lock. A single hung bundle costs
10 s of start-up; N hung bundles cost N × 10 s, and the desktop app calls `open` before its window exists.

**The fix.** Collect the bundles first, then run the scans in parallel — at most `SCAN_PARALLELISM` (4) at a
time — and assemble the entries in the original order. The helpers run in parallel *processes*; the plugin
code still never loads inside the app (shared constraint on the main thread). The worst case becomes
⌈N ÷ 4⌉ × 10 s. Nothing else about `refresh` changes: the same entries, the same statuses, the same order.

**Decision recorded here (the README asks the user to confirm):** the limit is a constant of 4. A scan is a
mostly-waiting child process, but each loads a plugin library, so memory rather than CPU bounds it; 4 is
conservative. It is `pub` so the tests, and a later settings screen, can refer to it.

**Files:**
- Modify: `crates/adapters/plugins/src/catalog.rs` (`SCAN_PARALLELISM`, `scan_all`, `Candidate`, `first_party` → `first_party_candidates`, `third_party` → `third_party_candidates`, `entries_from`, `refresh`)
- Modify: `crates/adapters/plugins/src/lib.rs` (`pub use catalog::SCAN_PARALLELISM`)
- Test: `catalog.rs` `mod tests`, `crates/adapters/plugins/tests/catalog.rs`

**Interfaces:**
- Consumes: `BundleScanner: Send + Sync` (`fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError>`), Task 13's `Inner.bundled` / `update_available` logic.
- Produces: `pub const SCAN_PARALLELISM: usize = 4`; private `fn scan_all(scanner: &dyn BundleScanner, bundles: &[PathBuf], parallelism: usize) -> Vec<ScanAnswer>` with `type ScanAnswer = Result<Vec<ScannedPlugin>, ScanError>` (answers in input order).

- [ ] **Step 1: Write the failing tests**

`catalog.rs` `mod tests` (unit):

```rust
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
        let bundles: Vec<PathBuf> = (0..10).map(|n| PathBuf::from(format!("b{n}.clap"))).collect();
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
        assert_eq!(scan_all(&Echo, &one, 0).len(), 1, "a limit of 0 still scans");
    }
```

`tests/catalog.rs` (integration; imports `std::sync::{Condvar, Mutex}`, `std::sync::atomic::{AtomicUsize, Ordering}`,
`std::time::Duration`, and `SCAN_PARALLELISM` from the crate):

```rust
/// A scanner whose calls wait for each other: a scan returns only when `SCAN_PARALLELISM - 1`
/// others are inside `scan` at the same time. It records the peak number of concurrent scans.
/// A serial catalog gets no peers and every scan fails after the (generous) deadline; a catalog
/// without a bound is not caught here (the first group drains before later threads start; an
/// unbounded mutation passed 7 of 7 runs): `no_more_scans_run_at_once_than_the_limit` owns the upper bound.
struct Rendezvous {
    gate: Mutex<(usize, u64)>, // (waiting, generation)
    changed: Condvar,
    in_flight: AtomicUsize,
    peak: AtomicUsize,
}

impl Rendezvous {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            gate: Mutex::new((0, 0)),
            changed: Condvar::new(),
            in_flight: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        })
    }
}

struct Shared(Arc<Rendezvous>);

impl BundleScanner for Shared {
    fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError> {
        let me = &self.0;
        let now = me.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        me.peak.fetch_max(now, Ordering::SeqCst);
        let released = {
            let mut gate = me.gate.lock().unwrap();
            gate.0 += 1;
            if gate.0 == SCAN_PARALLELISM {
                gate.0 = 0;
                gate.1 += 1;
                me.changed.notify_all();
                true
            } else {
                let generation = gate.1;
                let (_gate, timeout) = me
                    .changed
                    .wait_timeout_while(gate, Duration::from_secs(3), |g| g.1 == generation)
                    .unwrap();
                !timeout.timed_out()
            }
        };
        me.in_flight.fetch_sub(1, Ordering::SeqCst);
        if released {
            let stem = bundle.file_stem().unwrap().to_string_lossy().into_owned();
            Ok(vec![plugin(&stem)])
        } else {
            Err(ScanError("no other scan ran at the same time".into()))
        }
    }
}

/// Review finding M5 / Review Focus 4: many bundles must not be scanned one after the other.
#[test]
fn scans_run_in_parallel_up_to_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let third = dir.path().join("third");
    fs::create_dir_all(&third).unwrap();
    for n in 0..(2 * SCAN_PARALLELISM) {
        fs::write(third.join(format!("p{n}.clap")), b"x").unwrap();
    }
    let config = CatalogConfig {
        bundled_dir: dir.path().join("bundled"),
        dirs: PluginDirs {
            managed: dir.path().join("managed"),
            state_file: dir.path().join("state/plugins-state.json"),
            third_party: vec![third],
        },
        allow_third_party: true,
    };
    let scanner = Rendezvous::new();
    let catalog = FolderCatalog::open(config, Box::new(Shared(Arc::clone(&scanner)))).unwrap();

    let list = catalog.list();
    assert_eq!(list.len(), 2 * SCAN_PARALLELISM, "{list:?}");
    assert!(
        list.iter().all(|p| p.status == PluginStatus::Disabled),
        "a scan failed because no peer was running beside it: {list:?}"
    );
    assert_eq!(
        scanner.peak.load(Ordering::SeqCst),
        SCAN_PARALLELISM,
        "more (or fewer) scans ran at once than the limit"
    );
}
```

Second integration test, owning the *upper* bound (same file and imports):

```rust
/// Counts the scans that overlap. Each scan stays in flight for a short fixed time so that
/// scans started together really are concurrent; the test asserts on the counter, not on time.
struct Overlap {
    in_flight: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
}

impl BundleScanner for Overlap {
    fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError> {
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        let stem = bundle.file_stem().unwrap().to_string_lossy().into_owned();
        Ok(vec![plugin(&stem)])
    }
}

/// Review finding M5: N hung bundles must not start N helper processes at once.
#[test]
fn no_more_scans_run_at_once_than_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let third = dir.path().join("third");
    fs::create_dir_all(&third).unwrap();
    for n in 0..16 {
        fs::write(third.join(format!("p{n}.clap")), b"x").unwrap();
    }
    let config = CatalogConfig {
        bundled_dir: dir.path().join("bundled"),
        dirs: PluginDirs {
            managed: dir.path().join("managed"),
            state_file: dir.path().join("state/plugins-state.json"),
            third_party: vec![third],
        },
        allow_third_party: true,
    };
    let in_flight = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let scanner = Overlap {
        in_flight: Arc::clone(&in_flight),
        peak: Arc::clone(&peak),
    };
    let catalog = FolderCatalog::open(config, Box::new(scanner)).unwrap();

    assert_eq!(catalog.list().len(), 16);
    let peak = peak.load(Ordering::SeqCst);
    assert!(peak <= SCAN_PARALLELISM, "{peak} scans ran at once");
    assert!(peak >= 2, "the scans did not overlap at all (peak {peak})");
}
```

Mutation check: replace `parallelism.clamp(1, bundles.len().max(1))` in `scan_all` by `bundles.len().max(1)`
(restore from a backup copy). Observed: `no_more_scans_run_at_once_than_the_limit` FAILS with
`16 scans ran at once`; the rendezvous test alone still passes.

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-adapter-plugins`
Expected: FAIL to compile (`scan_all`, `SCAN_PARALLELISM`). Add only the constant, its re-export and `scan_all`
(Step 3, first block) and run again: the unit tests pass, and `scans_run_in_parallel_up_to_the_limit` FAILS
after about 3 s per bundle with `a scan failed because no peer was running beside it` — the serial catalog.
(The failure takes up to 24 s; that is the cost of proving the negative. The passing run takes milliseconds.)

- [ ] **Step 3: Implement**

`catalog.rs` imports: `use std::sync::atomic::{AtomicUsize, Ordering};`, `use std::thread;`, and `ScanError` next to `BundleScanner, ScannedPlugin` in the `crate::scanner` import. Add:

```rust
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
```

Then replace `first_party`, `third_party` and the front of `refresh` (keep Task 13's `update_available` and
`inner.bundled` logic exactly):

```rust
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

impl FolderCatalog {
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
}

/// The catalog entries of one scanned candidate.
fn entries_from(
    candidate: &Candidate,
    answer: ScanAnswer,
    state: &CatalogState,
) -> Vec<Entry> {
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
```

and `refresh` becomes (whole function, including Task 13's upgrade bookkeeping):

```rust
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
```

Re-export: `pub use catalog::{CatalogConfig, FolderCatalog, SCAN_PARALLELISM};`.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-plugins`
Expected: PASS, quickly. Every earlier catalog test is the regression net for "same entries, statuses and
order" — including `a_bundle_that_cannot_be_scanned_is_listed_as_broken` and the crash-suspect tests.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/plugins
git commit -m "perf(plugins): scan plugin bundles in parallel with a bound"
```
