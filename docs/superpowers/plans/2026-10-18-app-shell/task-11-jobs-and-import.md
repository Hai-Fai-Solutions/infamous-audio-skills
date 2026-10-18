# Task 11 — Jobs port and the import flow

> Task 11 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 9 · **Can run in parallel with:** 18, 19, 24 · **Shared files (append conflicts possible):** application hot spots (command.rs, event.rs, error.rs, lib.rs, fakes.rs, session/mod.rs)

Spec S11/S12: importing never blocks. `ImportStems(paths)` submits one job per file and returns; the
job (on a worker thread) copies the file into the project's `audio/`, hashes it and prepares it
(decode, resample, cache); when it finishes the pump hands the result back as `Command::JobUpdate` and
the stem appears. Opening a project re-prepares stems whose cache entry is missing the same way.

Two things keep this safe: **epochs** (every open/close bumps a counter; a job result from an older
epoch is dropped) and **best-effort cleanup** (the importer removes its own half-copied file on
failure, Task 21).

**Files:**
- Create: `crates/application/src/job_ports.rs`, `crates/application/src/session/import.rs`
- Modify: `crates/application/src/{lib.rs,command.rs,event.rs,fakes.rs}`,
  `crates/application/src/session/{mod.rs,lifecycle.rs}`

**Interfaces:**
- Consumes: Tasks 3, 6–9 (`Project`, `SessionHandler`, `apply_project`, `ProjectRepository::{audio_dir,resolve_audio}`),
  existing `CancelToken`, `PreparedSource`, `PrepareError`, `SourceInfo`.
- Produces (`infamous_application`):
  - `JobId(pub u64)` (`Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord`);
    `JobKind(pub &'static str)` with consts `JobKind::IMPORT_STEM = "import-stem"`, `PREPARE_STEM = "prepare-stem"`, `EXPORT_MIX = "export-mix"`.
  - `JobContext` — `JobContext::new(cancel: CancelToken, progress: impl Fn(f32) + Send + Sync + 'static)`,
    `cancel(&self) -> &CancelToken`, `report(&self, fraction: f32)` (clamps to 0…1).
  - `JobFailure(pub String)`; `JobOutput::{StemImported(ImportedStem), StemPrepared { stem: StemId, prepared: PreparedSource }, Exported { path: PathBuf, outcome: RenderOutcome }}` (`Debug, Clone, PartialEq`).
  - `JobSpec { pub kind: JobKind, pub label: String, pub run: Box<dyn FnOnce(&JobContext) -> Result<JobOutput, JobFailure> + Send> }`.
  - `JobEvent::{Progress { id, fraction: f32 }, Finished { id, output: JobOutput }, Failed { id, message: String }, Cancelled { id }}` (`Debug, Clone, PartialEq`).
  - `trait JobRunner { fn submit(&self, spec: JobSpec) -> JobId; fn cancel(&self, id: JobId); fn poll(&self) -> Vec<JobEvent>; }` (all `&self`, non-blocking).
  - `ImportRequest { pub source: PathBuf, pub audio_dir: PathBuf, pub cache_dir: PathBuf, pub rate: SampleRate }`;
    `ImportedStem { pub audio_file: String, pub content_hash: String, pub display_name: String, pub prepared: PreparedSource }`;
    `trait StemImporter: Send + Sync { fn import(&self, request: &ImportRequest, cancel: &CancelToken, progress: &mut dyn FnMut(f32)) -> Result<ImportedStem, PrepareError>; fn prepare(&self, audio_file: &Path, cache_dir: &Path, rate: SampleRate, cancel: &CancelToken, progress: &mut dyn FnMut(f32)) -> Result<PreparedSource, PrepareError>; }`.
  - `Command::{ImportStems(Vec<PathBuf>), RemoveStem(StemId), RenameStem { stem: StemId, name: String }, JobUpdate(JobEvent), CancelJob(JobId)}`.
  - `Event::{JobStarted { id: JobId, kind: JobKind, label: String }, JobProgress { id: JobId, fraction: f32 }, JobFinished(JobId), JobFailed { id: JobId, label: String, message: String }, JobCancelled(JobId), StemAdded { stem: StemId }, StemReady { stem: StemId }, StemRemoved(StemId), StemRenamed { stem: StemId, name: String }, StemUnavailable { stem: StemId, reason: String }}`.
  - `SessionHandler::with_jobs(self, runner: Rc<dyn JobRunner>, importer: Arc<dyn StemImporter>) -> Self`.
  - `fakes::{FakeJobRunner, FakeStemImporter}`.

- [ ] **Step 1: Port types (compile-only) and fakes**

Create `job_ports.rs` with the types above (documented), `mod job_ports;` and the `pub use` line in
`lib.rs`. `JobContext`:

```rust
/// What a running job can see: its cancel token and a way to report progress.
pub struct JobContext {
    cancel: CancelToken,
    progress: Box<dyn Fn(f32) + Send + Sync>,
}

impl JobContext {
    /// A context reporting through `progress`.
    pub fn new(cancel: CancelToken, progress: impl Fn(f32) + Send + Sync + 'static) -> Self {
        Self { cancel, progress: Box::new(progress) }
    }
    /// Cooperative cancellation.
    pub fn cancel(&self) -> &CancelToken { &self.cancel }
    /// Reports progress as a fraction; clamped to 0…1.
    pub fn report(&self, fraction: f32) { (self.progress)(fraction.clamp(0.0, 1.0)); }
}
```

Fakes in `fakes.rs` (single-threaded, `Rc<RefCell<_>>`; the closure still has to be `Send`, which it is):

```rust
/// `JobRunner` that runs nothing until a test says so; clones share state.
#[derive(Clone, Default)]
pub struct FakeJobRunner {
    next: Rc<RefCell<u64>>,
    pending: Rc<RefCell<Vec<(JobId, JobSpec)>>>,
    events: Rc<RefCell<Vec<JobEvent>>>,
    cancelled: Rc<RefCell<Vec<JobId>>>,
}

impl FakeJobRunner {
    /// A runner with nothing queued.
    pub fn new() -> Self { Self::default() }
    /// Labels of the jobs waiting to run, oldest first.
    pub fn pending_labels(&self) -> Vec<String> {
        self.pending.borrow().iter().map(|(_, s)| s.label.clone()).collect()
    }
    /// Kinds of the jobs waiting to run.
    pub fn pending_kinds(&self) -> Vec<JobKind> {
        self.pending.borrow().iter().map(|(_, s)| s.kind).collect()
    }
    /// Jobs `cancel` was called for.
    pub fn cancelled(&self) -> Vec<JobId> { self.cancelled.borrow().clone() }
    /// Runs the oldest waiting job on this thread and returns its terminal event
    /// (`Finished` or `Failed`); `None` when nothing waits.
    pub fn run_next(&self) -> Option<JobEvent> {
        let (id, spec) = {
            let mut pending = self.pending.borrow_mut();
            if pending.is_empty() { return None; }
            pending.remove(0)
        };
        let ctx = JobContext::new(CancelToken::new(), |_| {});
        Some(match (spec.run)(&ctx) {
            Ok(output) => JobEvent::Finished { id, output },
            Err(JobFailure(message)) => JobEvent::Failed { id, message },
        })
    }
    /// Queues an event for the next `poll`.
    pub fn emit(&self, event: JobEvent) { self.events.borrow_mut().push(event); }
}

impl JobRunner for FakeJobRunner {
    fn submit(&self, spec: JobSpec) -> JobId {
        let mut next = self.next.borrow_mut();
        *next += 1;
        let id = JobId(*next);
        self.pending.borrow_mut().push((id, spec));
        id
    }
    fn cancel(&self, id: JobId) { self.cancelled.borrow_mut().push(id); }
    fn poll(&self) -> Vec<JobEvent> { std::mem::take(&mut *self.events.borrow_mut()) }
}

/// `StemImporter` over canned results; clones share state.
#[derive(Clone, Default)]
pub struct FakeStemImporter {
    imported: Arc<Mutex<Vec<PathBuf>>>,
    failing: Arc<Mutex<Option<String>>>,
}

impl FakeStemImporter {
    /// An importer that succeeds, naming the stem after the file.
    pub fn new() -> Self { Self::default() }
    /// Every import and prepare fails with `message`.
    pub fn fail_with(&self, message: &str) { *locked(&self.failing) = Some(message.to_owned()); }
    /// Source paths imported so far.
    pub fn imported(&self) -> Vec<PathBuf> { locked(&self.imported).clone() }

    /// The prepared source the fake produces for any file: 1000 stereo frames.
    pub fn prepared(name: &str) -> PreparedSource {
        PreparedSource {
            key: CacheKey(format!("key-{name}")),
            info: SourceInfo { frames: FrameCount(1_000), channels: Channels::Stereo, sample_rate: SampleRate(48_000) },
            from_cache: false,
        }
    }
}

impl StemImporter for FakeStemImporter {
    fn import(&self, request: &ImportRequest, _c: &CancelToken, progress: &mut dyn FnMut(f32)) -> Result<ImportedStem, PrepareError> {
        if let Some(message) = locked(&self.failing).clone() {
            return Err(PrepareError::Port(PortError(message)));
        }
        progress(0.5);
        locked(&self.imported).push(request.source.clone());
        let name = request.source.file_stem().and_then(|s| s.to_str()).unwrap_or("stem").to_owned();
        Ok(ImportedStem {
            audio_file: format!("audio/{name}.wav"),
            content_hash: format!("hash-{name}"),
            prepared: Self::prepared(&name),
            display_name: name,
        })
    }
    fn prepare(&self, audio_file: &Path, _cache: &Path, _r: SampleRate, _c: &CancelToken, _p: &mut dyn FnMut(f32)) -> Result<PreparedSource, PrepareError> {
        if let Some(message) = locked(&self.failing).clone() {
            return Err(PrepareError::Port(PortError(message)));
        }
        let name = audio_file.file_stem().and_then(|s| s.to_str()).unwrap_or("stem");
        Ok(Self::prepared(name))
    }
}
```

Run `cargo build -p infamous-application --features fakes` — Expected: compiles.

- [ ] **Step 2: Write the failing tests**

Append to the session test module (reuse `session()` from Task 9; add
`use crate::fakes::{FakeJobRunner, FakeStemImporter}; use crate::job_ports::{JobEvent, JobId, JobKind, JobOutput}; use std::rc::Rc; use std::sync::Arc;`):

```rust
    fn with_jobs() -> (SessionHandler<FakeEngine>, FakeEngine, FakeProjectRepository, FakeJobRunner, FakeStemImporter) {
        let engine = FakeEngine::new();
        let repo = FakeProjectRepository::new();
        let runner = FakeJobRunner::new();
        let importer = FakeStemImporter::new();
        let h = SessionHandler::new(engine.clone())
            .with_repository(Box::new(repo.clone()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(importer.clone()));
        (h, engine, repo, runner, importer)
    }

    fn import(h: &mut SessionHandler<FakeEngine>, names: &[&str]) -> Vec<Event> {
        let paths = names.iter().map(|n| PathBuf::from(format!("/in/{n}.wav"))).collect();
        run(h, Command::ImportStems(paths)).unwrap()
    }

    fn finish_next(h: &mut SessionHandler<FakeEngine>, runner: &FakeJobRunner) -> Vec<Event> {
        let event = runner.run_next().expect("a waiting job");
        run(h, Command::JobUpdate(event)).unwrap()
    }

    #[test]
    fn importing_submits_jobs_and_returns_at_once() {
        let (mut h, engine, _, runner, importer) = with_jobs();
        new_project(&mut h);
        let calls = engine.calls().len();
        let events = import(&mut h, &["kick", "snare"]);
        assert_eq!(events.len(), 2);
        assert!(matches!(&events[0], Event::JobStarted { kind, label, .. } if *kind == JobKind::IMPORT_STEM && label == "Import kick.wav"));
        assert_eq!(runner.pending_labels(), ["Import kick.wav", "Import snare.wav"]);
        assert!(importer.imported().is_empty(), "nothing ran on the calling thread");
        assert_eq!(engine.calls().len(), calls);
        assert!(h.project().unwrap().stems().is_empty());
    }

    #[test]
    fn a_finished_import_adds_a_prepared_stem_and_loads_it() {
        let (mut h, engine, _, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["kick"]);
        let events = finish_next(&mut h, &runner);
        assert!(events.iter().any(|e| matches!(e, Event::JobFinished(_))));
        assert!(events.contains(&Event::StemAdded { stem: StemId(1) }));
        assert!(events.iter().any(|e| matches!(e, Event::ProjectChanged(p) if p.stems().len() == 1)), "the UI rebuilds from this");
        let stem = h.project().unwrap().stem(StemId(1)).unwrap();
        assert_eq!(stem.name, "kick");
        assert_eq!(stem.source.audio_file.as_deref(), Some("audio/kick.wav"));
        assert_eq!(stem.source.content_hash.as_deref(), Some("hash-kick"));
        assert!(matches!(engine.calls().last(), Some(EngineCall::Load(g)) if g.stems.len() == 1));
    }

    #[test]
    fn adding_a_stem_is_undoable() {
        let (mut h, engine, _, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["kick"]);
        finish_next(&mut h, &runner);
        run(&mut h, Command::Undo).unwrap();
        assert!(h.project().unwrap().stems().is_empty());
        assert!(matches!(engine.calls().last(), Some(EngineCall::Load(g)) if g.stems.is_empty()));
    }

    #[test]
    fn a_failed_import_removes_the_copied_file_and_changes_nothing() {
        let (mut h, engine, _, runner, importer) = with_jobs();
        new_project(&mut h);
        importer.fail_with("unsupported format");
        import(&mut h, &["broken"]);
        let calls = engine.calls().len();
        let events = finish_next(&mut h, &runner);
        assert!(matches!(&events[0], Event::JobFailed { label, message, .. } if label == "Import broken.wav" && message.contains("unsupported format")));
        assert!(h.project().unwrap().stems().is_empty());
        assert_eq!(engine.calls().len(), calls);
        // the importer itself removes what it copied (Task 21); the session must not remove a file it never knew
    }

    #[test]
    fn a_result_from_a_closed_project_is_dropped() {
        let (mut h, engine, _, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["kick"]);
        let late = runner.run_next().unwrap();
        run(&mut h, Command::CloseProject { discard_changes: true }).unwrap();
        new_project(&mut h);
        let calls = engine.calls().len();
        let events = run(&mut h, Command::JobUpdate(late)).unwrap();
        assert!(events.is_empty());
        assert!(h.project().unwrap().stems().is_empty());
        assert_eq!(engine.calls().len(), calls);
    }

    #[test]
    fn importing_needs_a_project() {
        let (mut h, _, _, _, _) = with_jobs();
        assert_eq!(run(&mut h, Command::ImportStems(vec![PathBuf::from("/in/a.wav")])), Err(AppError::NoProject));
    }

    #[test]
    fn progress_failure_and_cancel_become_events() {
        let (mut h, _, _, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["a"]);
        let id = JobId(1);
        assert_eq!(
            run(&mut h, Command::JobUpdate(JobEvent::Progress { id, fraction: 0.25 })).unwrap(),
            vec![Event::JobProgress { id, fraction: 0.25 }]
        );
        assert_eq!(run(&mut h, Command::JobUpdate(JobEvent::Cancelled { id })).unwrap(), vec![Event::JobCancelled(id)]);
        run(&mut h, Command::CancelJob(id)).unwrap();
        assert_eq!(runner.cancelled(), vec![id]);
    }

    #[test]
    fn opening_a_project_prepares_the_stems_that_have_audio_but_no_cache() {
        let (mut h, engine, repo, runner, _) = with_jobs();
        let mut opened = opened(false, false);
        let mut project = opened.project.clone();
        let id = project.stems()[0].id;
        project.rename_stem(id, "kick".into()).unwrap();
        // give the stem a stored audio file
        let mut parts = project.parts();
        parts.stems[0].source.audio_file = Some("audio/kick.wav".into());
        opened.project = Project::restore(parts).unwrap();
        repo.will_open(opened);
        let events = run(&mut h, Command::OpenProject { path: PathBuf::from("/music/Old.infamous"), read_only: false }).unwrap();
        assert!(events.iter().any(|e| matches!(e, Event::JobStarted { kind, .. } if *kind == JobKind::PREPARE_STEM)));
        let done = finish_next(&mut h, &runner);
        assert!(done.contains(&Event::StemReady { stem: id }));
        assert!(matches!(engine.calls().last(), Some(EngineCall::Load(g)) if g.stems.len() == 1));
        // preparing is not a user edit
        assert!(run(&mut h, Command::Undo).unwrap().contains(&Event::HistoryChanged { can_undo: false, can_redo: false }));
    }

    #[test]
    fn a_stem_can_be_renamed_and_removed_with_undo() {
        let (mut h, _, _, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["kick"]);
        finish_next(&mut h, &runner);
        let renamed = run(&mut h, Command::RenameStem { stem: StemId(1), name: "Kick 2".into() }).unwrap();
        assert_eq!(renamed[0], Event::StemRenamed { stem: StemId(1), name: "Kick 2".into() });
        let removed = run(&mut h, Command::RemoveStem(StemId(1))).unwrap();
        assert_eq!(removed[0], Event::StemRemoved(StemId(1)));
        assert!(h.project().unwrap().stems().is_empty());
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(h.project().unwrap().stem(StemId(1)).unwrap().name, "Kick 2");
        assert_eq!(run(&mut h, Command::RemoveStem(StemId(9))), Err(AppError::UnknownStem(StemId(9))));
    }
```

- [ ] **Step 3: Run to verify they fail**

Run: `cargo test -p infamous-application --features fakes session::` — Expected: FAIL to compile.

- [ ] **Step 4: Commands and events**

Add the commands/events from Interfaces (documented; `kind()` = variant names; all target `Session`).

- [ ] **Step 5: Implement `session/import.rs`**

In `session/mod.rs` add fields `jobs: Option<Rc<dyn JobRunner>>`, `importer: Option<Arc<dyn StemImporter>>`,
`epoch: u64`, `in_flight: HashMap<JobId, InFlight>` where
`struct InFlight { epoch: u64, label: String, kind: JobKind }`, the builder `with_jobs`, `mod import;`,
`epoch += 1` in `install` and `detach` (Task 9) and `in_flight.clear()` there too, and dispatch arms
for `ImportStems`, `RemoveStem`, `RenameStem`, `JobUpdate`, `CancelJob` → `self.handle_import(command)`.
A missing runner/importer is an error `AppError::Port { port: "JobRunner", message: "no job runner is configured" }`.

```rust
//! Importing stems, preparing them and applying job results.

use std::path::{Path, PathBuf};

use infamous_domain::{PreparedStem, Project, StemId, StemSource};

use super::{InFlight, SessionHandler};
use crate::command::Command;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::job_ports::{ImportRequest, JobEvent, JobFailure, JobId, JobKind, JobOutput, JobSpec, ImportedStem};
use crate::prepare_source::PreparedSource;

fn file_label(prefix: &str, path: &Path) -> String {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    format!("{prefix} {name}")
}

impl<E: AudioEngine> SessionHandler<E> {
    pub(super) fn handle_import(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::ImportStems(paths) => self.import_stems(paths),
            Command::RemoveStem(stem) => self.remove_stem(*stem),
            Command::RenameStem { stem, name } => self.rename_stem(*stem, name),
            Command::JobUpdate(event) => self.job_update(event),
            Command::CancelJob(id) => {
                self.runner()?.cancel(*id);
                Ok(Vec::new())
            }
            other => Err(AppError::Port {
                port: "SessionHandler",
                message: format!("not an import command: {}", other.kind()),
            }),
        }
    }

    fn runner(&self) -> Result<&std::rc::Rc<dyn crate::job_ports::JobRunner>, AppError> {
        self.jobs.as_ref().ok_or(AppError::Port { port: "JobRunner", message: "no job runner is configured".into() })
    }

    fn start(&mut self, spec: JobSpec) -> Result<Event, AppError> {
        let (kind, label) = (spec.kind, spec.label.clone());
        let id = self.runner()?.submit(spec);
        self.in_flight.insert(id, InFlight { epoch: self.epoch, label: label.clone(), kind });
        Ok(Event::JobStarted { id, kind, label })
    }

    fn import_stems(&mut self, paths: &[PathBuf]) -> Result<Vec<Event>, AppError> {
        let rate = self.project.as_ref().ok_or(AppError::NoProject)?.sample_rate();
        let audio_dir = self.repository.audio_dir()?;
        let cache_dir = self.repository.cache_dir()?;
        let importer = self.importer.clone().ok_or(AppError::Port { port: "StemImporter", message: "no importer is configured".into() })?;
        let mut events = Vec::new();
        for source in paths {
            let (importer, request) = (importer.clone(), ImportRequest { source: source.clone(), audio_dir: audio_dir.clone(), cache_dir: cache_dir.clone(), rate });
            let spec = JobSpec {
                kind: JobKind::IMPORT_STEM,
                label: file_label("Import", source),
                run: Box::new(move |ctx| {
                    importer
                        .import(&request, ctx.cancel(), &mut |f| ctx.report(f))
                        .map(JobOutput::StemImported)
                        .map_err(|e| JobFailure(e.to_string()))
                }),
            };
            events.push(self.start(spec)?);
        }
        Ok(events)
    }

    /// Submits a prepare job for every stem that has an audio file but no decoded audio.
    pub(super) fn prepare_missing_stems(&mut self) -> Vec<Event> {
        let Some(project) = self.project.as_ref() else { return Vec::new() };
        let rate = project.sample_rate();
        let Ok(cache_dir) = self.repository.cache_dir() else { return Vec::new() };
        let wanted: Vec<(StemId, String)> = project
            .stems()
            .iter()
            .filter(|s| s.prepared.is_none())
            .filter_map(|s| s.source.audio_file.clone().map(|f| (s.id, f)))
            .collect();
        let (Some(importer), true) = (self.importer.clone(), self.jobs.is_some()) else { return Vec::new() };
        let mut events = Vec::new();
        for (stem, relative) in wanted {
            let path = match self.repository.resolve_audio(&relative) {
                Ok(path) => path,
                Err(error) => {
                    events.push(Event::StemUnavailable { stem, reason: error.to_string() });
                    continue;
                }
            };
            let importer = importer.clone();
            let cache_dir = cache_dir.clone();
            let label = file_label("Prepare", &path);
            let spec = JobSpec {
                kind: JobKind::PREPARE_STEM,
                label,
                run: Box::new(move |ctx| {
                    importer
                        .prepare(&path, &cache_dir, rate, ctx.cancel(), &mut |f| ctx.report(f))
                        .map(|prepared| JobOutput::StemPrepared { stem, prepared })
                        .map_err(|e| JobFailure(e.to_string()))
                }),
            };
            match self.start(spec) {
                Ok(event) => events.push(event),
                Err(error) => events.push(Event::StemUnavailable { stem, reason: error.to_string() }),
            }
        }
        events
    }

    fn job_update(&mut self, event: &JobEvent) -> Result<Vec<Event>, AppError> {
        let id = match event {
            JobEvent::Progress { id, .. } | JobEvent::Finished { id, .. } | JobEvent::Failed { id, .. } | JobEvent::Cancelled { id } => *id,
        };
        let Some(info) = self.in_flight.get(&id) else { return Ok(Vec::new()) };
        if info.epoch != self.epoch {
            self.in_flight.remove(&id);
            return Ok(Vec::new());
        }
        match event {
            JobEvent::Progress { fraction, .. } => Ok(vec![Event::JobProgress { id, fraction: *fraction }]),
            JobEvent::Cancelled { .. } => {
                self.in_flight.remove(&id);
                Ok(vec![Event::JobCancelled(id)])
            }
            JobEvent::Failed { message, .. } => {
                let label = self.in_flight.remove(&id).map(|i| i.label).unwrap_or_default();
                Ok(vec![Event::JobFailed { id, label, message: message.clone() }])
            }
            JobEvent::Finished { output, .. } => {
                let info = self.in_flight.remove(&id);
                let label = info.map(|i| i.label).unwrap_or_default();
                self.finish(id, &label, output)
            }
        }
    }

    fn finish(&mut self, id: JobId, label: &str, output: &JobOutput) -> Result<Vec<Event>, AppError> {
        match output {
            JobOutput::StemImported(imported) => match self.add_imported(imported) {
                Ok(mut events) => {
                    events.insert(0, Event::JobFinished(id));
                    Ok(events)
                }
                Err(error) => Ok(vec![Event::JobFailed { id, label: label.to_owned(), message: error.to_string() }]),
            },
            JobOutput::StemPrepared { stem, prepared } => {
                if self.project.as_ref().and_then(|p| p.stem(*stem)).is_none() {
                    return Ok(vec![Event::JobFinished(id)]);
                }
                let mut next = self.project.clone().ok_or(AppError::NoProject)?;
                next.set_prepared(*stem, prepared_stem(prepared))?;
                self.apply_project(next)?;
                let mut events = vec![Event::JobFinished(id), Event::StemReady { stem: *stem }];
                events.extend(self.project_changed());
                Ok(events)
            }
            JobOutput::Exported { path, outcome } => Ok(vec![
                Event::JobFinished(id),
                Event::ExportFinished { path: path.clone(), outcome: *outcome },
            ]),
        }
    }

    fn add_imported(&mut self, imported: &ImportedStem) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::NoProject)?;
        let stem = next.add_stem(
            imported.display_name.clone(),
            StemSource { audio_file: Some(imported.audio_file.clone()), content_hash: Some(imported.content_hash.clone()) },
        )?;
        next.set_prepared(stem, prepared_stem(&imported.prepared))?;
        self.apply_project(next)?;
        let mut events = vec![Event::StemAdded { stem }];
        events.extend(self.project_changed());
        Ok(self.commit_edit(before, events))
    }

    fn remove_stem(&mut self, stem: StemId) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::UnknownStem(stem))?;
        next.remove_stem(stem)?;
        self.apply_project(next)?;
        let mut events = vec![Event::StemRemoved(stem)];
        events.extend(self.project_changed());
        Ok(self.commit_edit(before, events))
    }

    fn rename_stem(&mut self, stem: StemId, name: &str) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::UnknownStem(stem))?;
        next.rename_stem(stem, name.to_owned())?;
        self.apply_project(next)?;
        let mut events = vec![Event::StemRenamed { stem, name: name.to_owned() }];
        events.extend(self.project_changed());
        Ok(self.commit_edit(before, events))
    }
}

fn prepared_stem(prepared: &PreparedSource) -> PreparedStem {
    PreparedStem { key: prepared.key.clone(), channels: prepared.info.channels, frames: prepared.info.frames }
}
```

(Drop the `Project` import if clippy reports it unused.) `Event::ExportFinished { path: PathBuf, outcome: RenderOutcome }`
is declared in this task's `event.rs` change (it is produced by Task 12 but the output enum already
carries it); `RenderOutcome` is `Copy`.

In `lifecycle.rs::install` append the prepare jobs to the returned events:
`events.extend(self.prepare_missing_stems());` after building the `ProjectOpened` event (bump
`epoch` before that call).

- [ ] **Step 6: Run to verify they pass**

Run: `cargo test -p infamous-application --features fakes` — Expected: all pass.

- [ ] **Step 7: Gate and commit**

```bash
mise run rs-check
git add -A crates
git commit -m "feat(application): background stem import and preparation through a job runner"
```
