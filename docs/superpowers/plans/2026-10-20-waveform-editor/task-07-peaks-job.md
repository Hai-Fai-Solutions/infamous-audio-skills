# Task 7 — `application`: `PeakStore` port and the peaks job

> Task 7 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 3 (and 6 merged before, for the schedule) · **Can run in parallel with:** none (application chain) · **Shared files:** **A** (`event.rs`, `fakes.rs`, `lib.rs`, `session/mod.rs`), `job_ports.rs`, `session/import.rs`

Whenever a stem becomes ready — an import landed, a prepare finished (which is also what happens on
open) — the session starts **one peaks job per cache entry** (spec section 4, W7). The job asks the
`PeakStore` for the peaks: the adapter (Task 12) loads the file, or builds and writes it when it is
missing or damaged. The result reaches the UI as `PeaksReady { key, peaks }`, keyed by `CacheKey`, so
an undo that brings a stem back finds its peaks again.

**Files:**
- Create: `crates/application/src/peak_ports.rs`
- Create: `crates/application/src/session/peaks.rs`
- Modify: `crates/application/src/lib.rs` (`mod peak_ports; pub use peak_ports::PeakStore;`)
- Modify: `crates/application/src/job_ports.rs` (`JobKind::PEAKS`, `JobOutput::Peaks`)
- Modify: `crates/application/src/event.rs` (`PeaksReady`, `PeaksFailed`)
- Modify: `crates/application/src/session/mod.rs` (`peaks` field, `with_peaks`, `peaks_requested`,
  `InFlight.peaks`, `mod peaks;`)
- Modify: `crates/application/src/session/import.rs` (start the job after `StemAdded` and after
  `StemReady`; the `Failed` arm adds `PeaksFailed`; `finish` handles `JobOutput::Peaks`)
- Modify: `crates/application/src/session/lifecycle.rs` (clear `peaks_requested` wherever the epoch
  is bumped — open, create, close)
- Modify: `crates/application/src/session/mix.rs` (clear `peaks_requested` when `LoadGraph` bumps
  the epoch — the epoch lives in two files, not only in `lifecycle.rs`)
- Modify: `crates/application/src/fakes.rs` (`FakePeakStore`)

**Interfaces:**
- Consumes: Task 3's `infamous_dsp::PeakPyramid`; `JobSpec`, `JobRunner`, `CancelToken`,
  `SessionHandler::{start, runner}`, `ProjectRepository::cache_dir`.
- Produces:
  - `pub trait PeakStore: Send + Sync { fn peaks(&self, cache_dir: &Path, key: &CacheKey, cancel: &CancelToken, progress: &mut dyn FnMut(f32)) -> Result<PeakPyramid, PortError>; }`
  - `JobKind::PEAKS = JobKind("peaks")`
  - `JobOutput::Peaks { key: CacheKey, peaks: Arc<PeakPyramid> }`
  - `Event::PeaksReady { key: CacheKey, peaks: Arc<PeakPyramid> }`, `Event::PeaksFailed { key: CacheKey, reason: String }`
  - `SessionHandler::with_peaks(self, store: Arc<dyn PeakStore>) -> Self`
  - `FakePeakStore::new()`, `fail_with(&str)`, `requested() -> Vec<CacheKey>`; it returns a pyramid
    of 1 000 frames of 0.5 for any key

**Rules:**
- No store, no runner or no `cache_dir` (an anonymous project) → no peaks job, no error.
- A key already requested in this epoch is not requested again (two stems sharing one file, or
  `StemReady` after `StemAdded` for the same key).
- The job's label is `Waveform <stem name>`.

- [ ] **Step 1: Write the failing tests**

Create `crates/application/src/session/peaks.rs` with the tests:

```rust
//! The peaks job: one per cache entry, started when a stem becomes ready (spec section 4).

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;

    use infamous_domain::{CacheKey, ProjectName};
    use infamous_units::SampleRate;

    use crate::command::{Command, CommandId};
    use crate::error::AppError;
    use crate::event::Event;
    use crate::fakes::{FakeEngine, FakeJobRunner, FakePeakStore, FakeProjectRepository, FakeStemImporter};
    use crate::job_ports::JobKind;
    use crate::pipeline::CommandHandler;
    use crate::session::SessionHandler;

    struct Rig {
        h: SessionHandler<FakeEngine>,
        runner: FakeJobRunner,
        store: FakePeakStore,
    }

    fn rig() -> Rig {
        let runner = FakeJobRunner::new();
        let store = FakePeakStore::new();
        let mut h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(FakeProjectRepository::new()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()))
            .with_peaks(Arc::new(store.clone()));
        run(&mut h, Command::NewProject {
            name: ProjectName::new("Song").unwrap(),
            parent: PathBuf::from("/music"),
            sample_rate: SampleRate(48_000),
        })
        .unwrap();
        Rig { h, runner, store }
    }

    fn run(h: &mut SessionHandler<FakeEngine>, c: Command) -> Result<Vec<Event>, AppError> {
        h.handle(CommandId(1), &c)
    }

    /// Runs the oldest waiting job and hands its result to the session.
    fn finish_next(rig: &mut Rig) -> Vec<Event> {
        let event = rig.runner.run_next().unwrap();
        run(&mut rig.h, Command::JobUpdate(event)).unwrap()
    }

    fn import(rig: &mut Rig, name: &str) {
        run(&mut rig.h, Command::ImportStems(vec![PathBuf::from(format!("/in/{name}.wav"))])).unwrap();
        finish_next(rig);
    }

    #[test]
    fn an_imported_stem_gets_a_peaks_job_and_its_peaks() {
        let mut rig = rig();
        import(&mut rig, "kick");
        assert_eq!(rig.runner.pending_kinds(), vec![JobKind::PEAKS]);
        assert_eq!(rig.runner.pending_labels(), vec!["Waveform kick".to_owned()]);
        let events = finish_next(&mut rig);
        let ready = events.iter().find_map(|e| match e {
            Event::PeaksReady { key, peaks } => Some((key.clone(), peaks.frames())),
            _ => None,
        });
        assert_eq!(ready, Some((CacheKey("key-kick".into()), 1_000)));
        assert_eq!(rig.store.requested(), vec![CacheKey("key-kick".into())]);
    }

    #[test]
    fn a_key_is_requested_once_per_project() {
        let mut rig = rig();
        import(&mut rig, "kick");
        finish_next(&mut rig);
        // The same file again: same cache key, no second job.
        import(&mut rig, "kick");
        assert!(rig.runner.pending_kinds().is_empty());
    }

    #[test]
    fn a_failed_peaks_job_reports_the_key() {
        let mut rig = rig();
        rig.store.fail_with("disk full");
        import(&mut rig, "kick");
        let events = finish_next(&mut rig);
        assert!(events.contains(&Event::PeaksFailed {
            key: CacheKey("key-kick".into()),
            reason: "disk full".into(),
        }));
    }

    #[test]
    fn peaks_of_a_closed_project_are_dropped() {
        let mut rig = rig();
        import(&mut rig, "kick");
        run(&mut rig.h, Command::CloseProject { discard_changes: true }).unwrap();
        let events = finish_next(&mut rig);
        assert!(events.is_empty(), "a result from an older epoch is dropped: {events:?}");
    }

    #[test]
    fn without_a_store_no_peaks_job_is_started() {
        let runner = FakeJobRunner::new();
        let mut h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(FakeProjectRepository::new()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()));
        run(&mut h, Command::NewProject {
            name: ProjectName::new("Song").unwrap(),
            parent: PathBuf::from("/music"),
            sample_rate: SampleRate(48_000),
        })
        .unwrap();
        run(&mut h, Command::ImportStems(vec![PathBuf::from("/in/kick.wav")])).unwrap();
        let event = runner.run_next().unwrap();
        run(&mut h, Command::JobUpdate(event)).unwrap();
        assert!(runner.pending_kinds().is_empty());
    }

    #[test]
    fn a_stem_prepared_on_open_gets_its_peaks_job() {
        // Opening a project prepares its stems (PREPARE_STEM jobs); each StemReady starts peaks.
        let runner = FakeJobRunner::new();
        let repo = FakeProjectRepository::new();
        let mut project = Project::new(ProjectName::new("Old").unwrap(), SampleRate(48_000));
        project
            .add_stem(
                "kick".into(),
                StemSource { audio_file: Some("audio/kick.wav".into()), content_hash: None },
            )
            .unwrap();
        repo.will_open(OpenedProject {
            project,
            path: PathBuf::from("/music/Old.infamous"),
            read_only: false,
            autosave_newer: false,
        });
        let mut h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(repo))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()))
            .with_peaks(Arc::new(FakePeakStore::new()));
        run(&mut h, Command::OpenProject { path: PathBuf::from("/music/Old.infamous"), read_only: false }).unwrap();
        assert_eq!(runner.pending_kinds(), vec![JobKind::PREPARE_STEM]);
        let prepared = runner.run_next().unwrap();
        run(&mut h, Command::JobUpdate(prepared)).unwrap();
        assert_eq!(runner.pending_kinds(), vec![JobKind::PEAKS]);
    }
}
```

Add `Project, StemSource` to the `infamous_domain` import and `crate::storage_ports::OpenedProject`.
If opening also starts other jobs in the current code, compare only the last pending kind.

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-application --features fakes session::peaks`
Expected: FAIL to compile — `with_peaks`, `FakePeakStore`, `JobKind::PEAKS`, `Event::PeaksReady`
not found.

- [ ] **Step 3: Implement**

`peak_ports.rs`:

```rust
//! The port for waveform peaks (spec section 4).

use std::path::Path;

use infamous_domain::CacheKey;
use infamous_dsp::PeakPyramid;

use crate::ports::PortError;
use crate::source_ports::CancelToken;

/// Hands out the peaks of a cache entry, building and storing them when needed.
///
/// It runs inside a job on a worker thread, so it is `Send + Sync` and gets the project's
/// `cache/` folder with every call (one store serves every project).
pub trait PeakStore: Send + Sync {
    /// The peaks of `key` in `cache_dir`: read from the peak file, or built from the cache
    /// entry and written when the file is missing or damaged.
    fn peaks(
        &self,
        cache_dir: &Path,
        key: &CacheKey,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PeakPyramid, PortError>;
}
```

`session/mod.rs`: fields `peaks: Option<Arc<dyn PeakStore>>` and
`peaks_requested: HashSet<CacheKey>`; `InFlight` gains `peaks: Option<CacheKey>` (set `None` in
`start_for`'s existing callers); `with_peaks` mirrors `with_exporter`.

`session/peaks.rs`, above the tests:

```rust
use std::sync::Arc;

use infamous_domain::StemId;

use super::SessionHandler;
use crate::engine_ports::AudioEngine;
use crate::event::Event;
use crate::job_ports::{JobFailure, JobKind, JobOutput, JobSpec};

impl<E: AudioEngine> SessionHandler<E> {
    /// Starts the peaks job of `stem`'s cache entry, once per key and epoch.
    ///
    /// Returns the `JobStarted` event, or nothing when there is no store, no runner, no
    /// folder, no audio, or the key was already asked for.
    pub(super) fn request_peaks(&mut self, stem: StemId) -> Option<Event> {
        let store = self.peaks.clone()?;
        let project = self.project.as_ref()?;
        let entry = project.stem(stem)?;
        let key = entry.prepared.as_ref()?.key.clone();
        let label = format!("Waveform {}", entry.name);
        if self.peaks_requested.contains(&key) {
            return None;
        }
        let cache_dir = self.repository.cache_dir().ok()?;
        self.runner().ok()?;
        let job_key = key.clone();
        let spec = JobSpec {
            kind: JobKind::PEAKS,
            label,
            run: Box::new(move |ctx| {
                store
                    .peaks(&cache_dir, &job_key, ctx.cancel(), &mut |f| ctx.report(f))
                    .map(|peaks| JobOutput::Peaks { key: job_key.clone(), peaks: Arc::new(peaks) })
                    .map_err(|e| JobFailure(e.0))
            }),
        };
        match self.start_for(spec, None, Some(key.clone())) {
            Ok(event) => {
                self.peaks_requested.insert(key);
                Some(event)
            }
            Err(error) => {
                tracing::warn!(%error, "the peaks job could not be started");
                None
            }
        }
    }
}
```

`start_for` (in `session/import.rs`) gains a `peaks: Option<CacheKey>` parameter instead of being
copied: it becomes `pub(super)` — a plain `fn start_for` is private to `session/import.rs` and
invisible to its sibling `session/peaks.rs` — and `request_peaks` calls
`self.start_for(spec, None, Some(key))` directly (no `start_for_peaks` wrapper). Keep
`start(spec)` calling `start_for(spec, None, None)` and the prepare jobs calling
`start_for(spec, Some(stem), None)`.

`session/import.rs`:
- after `add_imported` succeeds (the `StemAdded { stem }` it reports) and after the `StemReady`
  branch of `StemPrepared`, `events.extend(self.request_peaks(stem));`
- `finish` gets the arm
  `JobOutput::Peaks { key, peaks } => Ok(vec![Event::JobFinished(id), Event::PeaksReady { key: key.clone(), peaks: Arc::clone(peaks) }]),`
- the `Failed` arm reads `info.peaks` (taken with the others before the `in_flight.remove`; it is
  cloned — `Option<CacheKey>` is not `Copy`, unlike `info.stem` and `info.kind`) and
  pushes `Event::PeaksFailed { key, reason: message.clone() }` when it is `Some`.

`lifecycle.rs` and `mix.rs`: next to every `self.epoch += 1` add `self.peaks_requested.clear();` —
in `install` (open/create), `detach` (close) **and** `load_graph`, which bumps the epoch in
`mix.rs`.

`fakes.rs`:

```rust
/// `PeakStore` handing out a fixed pyramid; clones share state.
#[derive(Clone, Default)]
pub struct FakePeakStore {
    requested: Arc<Mutex<Vec<CacheKey>>>,
    failing: Arc<Mutex<Option<String>>>,
}

impl FakePeakStore {
    /// A store that succeeds.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every request fails with `message`.
    pub fn fail_with(&self, message: &str) {
        *locked(&self.failing) = Some(message.to_owned());
    }

    /// The keys asked for so far.
    pub fn requested(&self) -> Vec<CacheKey> {
        locked(&self.requested).clone()
    }
}

impl PeakStore for FakePeakStore {
    fn peaks(
        &self,
        _cache_dir: &Path,
        key: &CacheKey,
        _cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PeakPyramid, PortError> {
        locked(&self.requested).push(key.clone());
        if let Some(message) = locked(&self.failing).clone() {
            return Err(PortError(message));
        }
        progress(1.0);
        let mut builder = PeakBuilder::new(1);
        builder.push(&[0.5; 1_000]);
        Ok(builder.finish())
    }
}
```

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-application --features fakes`
Expected: PASS. Existing import tests that assert the exact list of pending jobs or events still
pass, because no test of sub-project 4 configures a peak store.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/application
git commit -m "feat(application): a peaks job for every stem that becomes ready, keyed by its cache entry"
```
