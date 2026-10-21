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
- Consumes: Tasks 3, 6–9 (`Project`, `SessionHandler`, `apply_project`, `ProjectRepository::{audio_dir,cache_dir,resolve_audio}`),
  existing `CancelToken`, `PreparedSource`, `PrepareError`, `SourceInfo`.
- Produces (`infamous_application`):
  - `JobId(pub u64)` (`Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord`);
    `JobKind(pub &'static str)` with consts `JobKind::IMPORT_STEM = "import-stem"`, `PREPARE_STEM = "prepare-stem"`, `EXPORT_MIX = "export-mix"`.
  - `JobContext` — `JobContext::new(cancel: CancelToken, progress: impl Fn(f32) + Send + Sync + 'static)`,
    `cancel(&self) -> &CancelToken`, `report(&self, fraction: f32)` (clamps to 0…1).
  - `JobFailure(pub String)` (a `thiserror` type); `JobOutput::{StemImported(ImportedStem), StemPrepared { stem: StemId, prepared: PreparedSource }, Exported { path: PathBuf, outcome: RenderOutcome }}` (`Debug, Clone, PartialEq`).
  - `JobRun = Box<dyn FnOnce(&JobContext) -> Result<JobOutput, JobFailure> + Send>` (a type alias:
    clippy denies `type_complexity`, and the raw type in the field is too complex for it);
    `JobSpec { pub kind: JobKind, pub label: String, pub run: JobRun }`.
  - `JobEvent::{Progress { id, fraction: f32 }, Finished { id, output: JobOutput }, Failed { id, message: String }, Cancelled { id }}` (`Debug, Clone, PartialEq`).
  - `trait JobRunner { fn submit(&self, spec: JobSpec) -> JobId; fn cancel(&self, id: JobId); fn poll(&self) -> Vec<JobEvent>; }` (all `&self`, non-blocking).
  - `ImportRequest { pub source: PathBuf, pub audio_dir: PathBuf, pub cache_dir: PathBuf, pub rate: SampleRate }`;
    `ImportedStem { pub audio_file: String, pub content_hash: String, pub display_name: String, pub prepared: PreparedSource }`;
    `trait StemImporter: Send + Sync { fn import(&self, request: &ImportRequest, cancel: &CancelToken, progress: &mut dyn FnMut(f32)) -> Result<ImportedStem, PrepareError>; fn prepare(&self, audio_file: &Path, cache_dir: &Path, rate: SampleRate, cancel: &CancelToken, progress: &mut dyn FnMut(f32)) -> Result<PreparedSource, PrepareError>; }`.
  - `Command::{ImportStems(Vec<PathBuf>), RemoveStem(StemId), RenameStem { stem: StemId, name: String }, JobUpdate(JobEvent), CancelJob(JobId)}`.
  - `Event::{JobStarted { id: JobId, kind: JobKind, label: String }, JobProgress { id: JobId, fraction: f32 }, JobFinished(JobId), JobFailed { id: JobId, label: String, message: String }, JobCancelled(JobId), StemAdded { stem: StemId }, StemReady { stem: StemId }, StemRemoved(StemId), StemRenamed { stem: StemId, name: String }, StemUnavailable { stem: StemId, reason: String }, ExportFinished { path: PathBuf, outcome: RenderOutcome }}`.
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
        Self {
            cancel,
            progress: Box::new(progress),
        }
    }

    /// Cooperative cancellation.
    pub fn cancel(&self) -> &CancelToken {
        &self.cancel
    }

    /// Reports progress as a fraction; clamped to 0…1.
    pub fn report(&self, fraction: f32) {
        (self.progress)(fraction.clamp(0.0, 1.0));
    }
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
    pub fn new() -> Self {
        Self::default()
    }

    /// Labels of the jobs waiting to run, oldest first.
    pub fn pending_labels(&self) -> Vec<String> {
        self.pending
            .borrow()
            .iter()
            .map(|(_, s)| s.label.clone())
            .collect()
    }

    /// Kinds of the jobs waiting to run.
    pub fn pending_kinds(&self) -> Vec<JobKind> {
        self.pending.borrow().iter().map(|(_, s)| s.kind).collect()
    }

    /// Jobs `cancel` was called for.
    pub fn cancelled(&self) -> Vec<JobId> {
        self.cancelled.borrow().clone()
    }

    /// Runs the oldest waiting job on this thread and returns its terminal event
    /// (`Finished` or `Failed`); `None` when nothing waits.
    pub fn run_next(&self) -> Option<JobEvent> {
        let (id, spec) = {
            let mut pending = self.pending.borrow_mut();
            if pending.is_empty() {
                return None;
            }
            pending.remove(0)
        };
        let ctx = JobContext::new(CancelToken::new(), |_| {});
        Some(match (spec.run)(&ctx) {
            Ok(output) => JobEvent::Finished { id, output },
            Err(JobFailure(message)) => JobEvent::Failed { id, message },
        })
    }

    /// Queues an event for the next `poll`.
    pub fn emit(&self, event: JobEvent) {
        self.events.borrow_mut().push(event);
    }
}

impl JobRunner for FakeJobRunner {
    fn submit(&self, spec: JobSpec) -> JobId {
        let mut next = self.next.borrow_mut();
        *next += 1;
        let id = JobId(*next);
        self.pending.borrow_mut().push((id, spec));
        id
    }

    fn cancel(&self, id: JobId) {
        self.cancelled.borrow_mut().push(id);
    }

    fn poll(&self) -> Vec<JobEvent> {
        std::mem::take(&mut *self.events.borrow_mut())
    }
}

/// `StemImporter` over canned results; clones share state.
#[derive(Clone, Default)]
pub struct FakeStemImporter {
    imported: Arc<Mutex<Vec<PathBuf>>>,
    failing: Arc<Mutex<Option<String>>>,
}

impl FakeStemImporter {
    /// An importer that succeeds, naming the stem after the file.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every import and prepare fails with `message`.
    pub fn fail_with(&self, message: &str) {
        *locked(&self.failing) = Some(message.to_owned());
    }

    /// Stops failing.
    pub fn clear_failure(&self) {
        *locked(&self.failing) = None;
    }

    /// Source paths imported so far.
    pub fn imported(&self) -> Vec<PathBuf> {
        locked(&self.imported).clone()
    }

    /// The prepared source the fake produces for any file: 1000 stereo frames.
    pub fn prepared(name: &str) -> PreparedSource {
        PreparedSource {
            key: CacheKey(format!("key-{name}")),
            info: SourceInfo {
                frames: FrameCount(1_000),
                channels: Channels::Stereo,
                sample_rate: SampleRate(48_000),
            },
            from_cache: false,
        }
    }
}

impl StemImporter for FakeStemImporter {
    fn import(
        &self,
        request: &ImportRequest,
        _cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<ImportedStem, PrepareError> {
        if let Some(message) = locked(&self.failing).clone() {
            return Err(PrepareError::Port(PortError(message)));
        }
        progress(0.5);
        locked(&self.imported).push(request.source.clone());
        let name = request
            .source
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("stem")
            .to_owned();
        Ok(ImportedStem {
            audio_file: format!("audio/{name}.wav"),
            content_hash: format!("hash-{name}"),
            prepared: Self::prepared(&name),
            display_name: name,
        })
    }

    fn prepare(
        &self,
        audio_file: &Path,
        _cache_dir: &Path,
        _rate: SampleRate,
        _cancel: &CancelToken,
        _progress: &mut dyn FnMut(f32),
    ) -> Result<PreparedSource, PrepareError> {
        if let Some(message) = locked(&self.failing).clone() {
            return Err(PrepareError::Port(PortError(message)));
        }
        let name = audio_file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("stem");
        Ok(Self::prepared(name))
    }
}

/// `MixExporter` that records the jobs it was given; clones share state.
#[derive(Clone, Default)]
pub struct FakeMixExporter {
    jobs: Arc<Mutex<Vec<ExportJob>>>,
    failing: Arc<Mutex<Option<String>>>,
}

impl FakeMixExporter {
    /// An exporter that succeeds.
    pub fn new() -> Self {
        Self::default()
    }

    /// Jobs exported so far.
    pub fn jobs(&self) -> Vec<ExportJob> {
        locked(&self.jobs).clone()
    }

    /// Every export fails with `message`.
    pub fn fail_with(&self, message: &str) {
        *locked(&self.failing) = Some(message.to_owned());
    }
}

impl MixExporter for FakeMixExporter {
    fn export(
        &self,
        job: &ExportJob,
        _cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<RenderOutcome, RenderError> {
        if let Some(message) = locked(&self.failing).clone() {
            return Err(RenderError::Port(PortError(message)));
        }
        progress(1.0);
        locked(&self.jobs).push(job.clone());
        Ok(RenderOutcome {
            frames: job.end,
            integrated_lufs: Some(-23.0),
            true_peak_db: -1.0,
            gain_db: 0.0,
        })
    }
}
```

Run `cargo build -p infamous-application --features fakes` — Expected: compiles.

- [ ] **Step 2: Write the failing tests**

Append to the session test module (reuse `session()` from Task 9; add
`use crate::fakes::{FakeJobRunner, FakeStemImporter}; use crate::job_ports::{JobEvent, JobId, JobKind}; use std::rc::Rc;`):

The nine tests of the first round are
`importing_submits_jobs_and_returns_at_once`,
`a_finished_import_adds_a_prepared_stem_and_loads_it`, `adding_a_stem_is_undoable`,
`a_failed_import_removes_the_copied_file_and_changes_nothing`,
`a_result_from_a_closed_project_is_dropped`, `importing_needs_a_project`,
`progress_failure_and_cancel_become_events`,
`opening_a_project_prepares_the_stems_that_have_audio_but_no_cache` and
`a_stem_can_be_renamed_and_removed_with_undo`.

The review of wave A added six more:
`a_failed_preparation_reports_the_stem_as_unavailable` (a failed preparation must flag the
stem), `a_failed_preparation_is_reported_as_a_job_failure` (a preparation that cannot be
applied is a failed job, not a command error),
`a_failed_import_and_a_failed_preparation_are_reported_the_same_way`,
`a_result_with_a_stale_epoch_is_dropped_even_while_the_job_is_in_flight` (the epoch
comparison is the guard), `a_removed_stem_keeps_its_file_while_an_undo_can_bring_it_back`
and `closing_a_project_deletes_the_audio_of_a_removed_stem` (the audio of a removed stem is
removed when the project is closed).

```rust
    /// A handler that has a job runner and an importer.
    fn with_jobs() -> (
        SessionHandler<FakeEngine>,
        FakeEngine,
        FakeProjectRepository,
        FakeJobRunner,
        FakeStemImporter,
    ) {
        let engine = FakeEngine::new();
        let repo = FakeProjectRepository::new();
        let runner = FakeJobRunner::new();
        let importer = FakeStemImporter::new();
        let h = SessionHandler::new(engine.clone())
            .with_repository(Box::new(repo.clone()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(importer.clone()));
        (h, engine, repo, runner, importer)
    }

    /// Asks the session to import the named files.
    fn import(h: &mut SessionHandler<FakeEngine>, names: &[&str]) -> Vec<Event> {
        let paths = names
            .iter()
            .map(|n| PathBuf::from(format!("/in/{n}.wav")))
            .collect();
        run(h, Command::ImportStems(paths)).unwrap()
    }

    /// Runs the oldest waiting job and hands its result to the session.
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
        assert!(
            matches!(&events[0], Event::JobStarted { kind, label, .. } if *kind == JobKind::IMPORT_STEM && label == "Import kick.wav")
        );
        assert_eq!(
            runner.pending_labels(),
            ["Import kick.wav", "Import snare.wav"]
        );
        assert!(
            importer.imported().is_empty(),
            "nothing ran on the calling thread"
        );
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
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ProjectChanged(p) if p.stems().len() == 1)),
            "the UI rebuilds from this"
        );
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
        assert!(
            matches!(&events[0], Event::JobFailed { label, message, .. } if label == "Import broken.wav" && message.contains("unsupported format"))
        );
        assert!(h.project().unwrap().stems().is_empty());
        assert_eq!(engine.calls().len(), calls);
        // the importer itself removes what it copied (Task 21); the session must not remove
        // a file it never knew
    }

    #[test]
    fn a_result_from_a_closed_project_is_dropped() {
        let (mut h, engine, _, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["kick"]);
        let late = runner.run_next().unwrap();
        run(
            &mut h,
            Command::CloseProject {
                discard_changes: true,
            },
        )
        .unwrap();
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
        assert_eq!(
            run(
                &mut h,
                Command::ImportStems(vec![PathBuf::from("/in/a.wav")])
            ),
            Err(AppError::NoProject)
        );
    }

    #[test]
    fn progress_failure_and_cancel_become_events() {
        let (mut h, _, _, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["a"]);
        let id = JobId(1);
        assert_eq!(
            run(
                &mut h,
                Command::JobUpdate(JobEvent::Progress { id, fraction: 0.25 })
            )
            .unwrap(),
            vec![Event::JobProgress { id, fraction: 0.25 }]
        );
        assert_eq!(
            run(&mut h, Command::JobUpdate(JobEvent::Cancelled { id })).unwrap(),
            vec![Event::JobCancelled(id)]
        );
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
        let events = run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: false,
            },
        )
        .unwrap();
        assert!(events.iter().any(
            |e| matches!(e, Event::JobStarted { kind, .. } if *kind == JobKind::PREPARE_STEM)
        ));
        let done = finish_next(&mut h, &runner);
        assert!(done.contains(&Event::StemReady { stem: id }));
        assert!(matches!(engine.calls().last(), Some(EngineCall::Load(g)) if g.stems.len() == 1));
        // preparing is not a user edit
        assert!(
            run(&mut h, Command::Undo)
                .unwrap()
                .contains(&Event::HistoryChanged {
                    can_undo: false,
                    can_redo: false
                })
        );
    }

    // … the export tests of Task 12 sit in between in the source file …

    #[test]
    fn a_stem_can_be_renamed_and_removed_with_undo() {
        let (mut h, _, _, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["kick"]);
        finish_next(&mut h, &runner);
        let renamed = run(
            &mut h,
            Command::RenameStem {
                stem: StemId(1),
                name: "Kick 2".into(),
            },
        )
        .unwrap();
        assert_eq!(
            renamed[0],
            Event::StemRenamed {
                stem: StemId(1),
                name: "Kick 2".into()
            }
        );
        let removed = run(&mut h, Command::RemoveStem(StemId(1))).unwrap();
        assert_eq!(removed[0], Event::StemRemoved(StemId(1)));
        assert!(h.project().unwrap().stems().is_empty());
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(h.project().unwrap().stem(StemId(1)).unwrap().name, "Kick 2");
        assert_eq!(
            run(&mut h, Command::RemoveStem(StemId(9))),
            Err(AppError::UnknownStem(StemId(9)))
        );
    }

    /// A project whose only stem has a stored audio file; it has to be prepared.
    fn opened_with_audio(repo: &FakeProjectRepository) -> StemId {
        let mut opened = opened(false, false);
        let mut project = opened.project.clone();
        let id = project.stems()[0].id;
        project.rename_stem(id, "kick".into()).unwrap();
        // give the stem a stored audio file
        let mut parts = project.parts();
        parts.stems[0].source.audio_file = Some("audio/kick.wav".into());
        opened.project = Project::restore(parts).unwrap();
        repo.will_open(opened);
        id
    }

    /// Opens the project of [`opened_with_audio`]; its stem is prepared in the background.
    fn open_with_audio(
        h: &mut SessionHandler<FakeEngine>,
        repo: &FakeProjectRepository,
    ) -> (StemId, Vec<Event>) {
        let id = opened_with_audio(repo);
        let events = run(
            h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: false,
            },
        )
        .unwrap();
        (id, events)
    }

    #[test]
    fn a_failed_preparation_reports_the_stem_as_unavailable() {
        let (mut h, _, repo, runner, importer) = with_jobs();
        let (id, _) = open_with_audio(&mut h, &repo);
        importer.fail_with("unsupported format");
        let events = finish_next(&mut h, &runner);
        // the job failed ...
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::JobFailed { message, .. } if message.contains("unsupported format")))
        );
        // ... and the stem is reported as unavailable, so it is not a silent row
        assert!(events.contains(&Event::StemUnavailable {
            stem: id,
            reason: "unsupported format".into()
        }));
        // the stem stays in the project, but it is not in the graph: it is not playable
        assert!(h.project().unwrap().stem(id).is_some());
        assert!(h.project().unwrap().graph().stems.is_empty());
    }

    #[test]
    fn a_failed_preparation_is_reported_as_a_job_failure() {
        let (mut h, engine, repo, runner, _) = with_jobs();
        let (id, _) = open_with_audio(&mut h, &repo);
        // the engine refuses the graph the prepared stem would bring
        engine.fail_with("device lost");
        let events = finish_next(&mut h, &runner);
        // the command does not fail: the job failed, and that is an event
        assert!(events.iter().any(
            |e| matches!(e, Event::JobFailed { message, .. } if message.contains("device lost"))
        ));
        // and the stem is reported as unavailable
        assert!(events.contains(&Event::StemUnavailable {
            stem: id,
            reason: "AudioEngine failed: device lost".into()
        }));
    }

    #[test]
    fn a_failed_import_and_a_failed_preparation_are_reported_the_same_way() {
        // the import fails
        let (mut h, _, _, runner, importer) = with_jobs();
        new_project(&mut h);
        importer.fail_with("unsupported format");
        import(&mut h, &["broken"]);
        let imported = finish_next(&mut h, &runner);
        // the preparation fails
        let (mut h, _, repo, runner, importer) = with_jobs();
        open_with_audio(&mut h, &repo);
        importer.fail_with("unsupported format");
        let prepared = finish_next(&mut h, &runner);
        // the preparation cannot be applied
        let (mut h, engine, repo, runner, _) = with_jobs();
        open_with_audio(&mut h, &repo);
        engine.fail_with("device lost");
        let unapplied = finish_next(&mut h, &runner);
        // all three are a failed job, and none of them fails the command: `finish_next`
        // unwraps the result of the command, so a command error would panic here.
        for events in [&imported, &prepared, &unapplied] {
            assert!(events.iter().any(|e| matches!(e, Event::JobFailed { .. })));
            assert!(!events.iter().any(|e| matches!(e, Event::JobFinished(_))));
        }
    }

    #[test]
    fn a_result_with_a_stale_epoch_is_dropped_even_while_the_job_is_in_flight() {
        let (mut h, engine, _, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["kick"]);
        let late = runner.run_next().unwrap();
        // the epoch moves on while the job is still in the in-flight map: the epoch is the
        // guard that drops the result, not the map.
        h.epoch += 1;
        assert!(h.in_flight.contains_key(&JobId(1)));
        let calls = engine.calls().len();
        let events = run(&mut h, Command::JobUpdate(late)).unwrap();
        assert!(events.is_empty());
        assert!(h.project().unwrap().stems().is_empty());
        assert_eq!(engine.calls().len(), calls);
    }

    #[test]
    fn a_removed_stem_keeps_its_file_while_an_undo_can_bring_it_back() {
        let (mut h, _, repo, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["kick"]);
        finish_next(&mut h, &runner);
        run(&mut h, Command::RemoveStem(StemId(1))).unwrap();
        // the file stays: an undo needs it
        assert!(!removed_audio_calls(&repo).contains(&"audio/kick.wav".to_owned()));
        run(&mut h, Command::Undo).unwrap();
        assert!(h.project().unwrap().stem(StemId(1)).is_some());
        run(
            &mut h,
            Command::CloseProject {
                discard_changes: true,
            },
        )
        .unwrap();
        // the stem is part of the project again, so its file is not removed
        assert!(!removed_audio_calls(&repo).contains(&"audio/kick.wav".to_owned()));
    }

    #[test]
    fn closing_a_project_deletes_the_audio_of_a_removed_stem() {
        let (mut h, _, repo, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["kick"]);
        finish_next(&mut h, &runner);
        run(&mut h, Command::RemoveStem(StemId(1))).unwrap();
        // the file stays while the project is open: an undo could bring the stem back
        assert!(!removed_audio_calls(&repo).contains(&"audio/kick.wav".to_owned()));
        run(
            &mut h,
            Command::CloseProject {
                discard_changes: true,
            },
        )
        .unwrap();
        // the history is gone now, so the file of the removed stem is removed
        assert!(removed_audio_calls(&repo).contains(&"audio/kick.wav".to_owned()));
    }

    /// The audio files the repository was asked to remove.
    fn removed_audio_calls(repo: &FakeProjectRepository) -> Vec<String> {
        repo.calls()
            .into_iter()
            .filter_map(|call| match call {
                RepositoryCall::RemoveAudio(relative) => Some(relative),
                _ => None,
            })
            .collect()
    }
```

- [ ] **Step 3: Run to verify they fail**

Run: `cargo test -p infamous-application --features fakes session::` — Expected: FAIL to compile.

- [ ] **Step 4: Commands and events**

Add the commands/events from Interfaces (documented; `kind()` = variant names; all target `Session`).

- [ ] **Step 5: Implement `session/import.rs`**

In `session/mod.rs` add fields `jobs: Option<Rc<dyn JobRunner>>`, `importer: Option<Arc<dyn StemImporter>>`,
`epoch: u64`, `in_flight: HashMap<JobId, InFlight>` where
`struct InFlight { epoch: u64, label: String, kind: JobKind, stem: Option<StemId> }`, and
`removed_audio: BTreeSet<String>` (the audio files of the stems that were taken out of the
open project). Add the builder `with_jobs`, `mod import;`, the dispatch arms
for `ImportStems`, `RemoveStem`, `RenameStem`, `JobUpdate`, `CancelJob` → `self.handle_import(command)`.
A missing runner/importer is an error `AppError::Port { port: "JobRunner", message: "no job runner is configured" }`.

**Epochs (the review of wave A).** Every open, close and `LoadGraph` bumps `epoch` — and
**nothing else**: the epoch comparison in `job_update` is the *only* guard that drops the
result of a job that belongs to a project that is gone. The running jobs of an older epoch
are forgotten when the next job starts (`in_flight.retain(..)` in `start_for`), not when the
epoch moves on: a result that arrives with a stale epoch is dropped even while its job is
still in the in-flight map.

**Failures (the review of wave A).** A failed job is always an `Event::JobFailed`, whatever
it was doing: the import path, the preparation that cannot be applied, and the job that
failed by itself. A preparation that fails also reports `Event::StemUnavailable` for the
stem it was preparing, so a stem without audio is never a silent row in the stem list.

**The audio of a removed stem (the review of wave A).** `RemoveStem` keeps the copied file:
an undo brings the stem back, and its audio has to be there. The file is removed when the
project is left behind — closed, replaced by another project or by a graph — because the
history that could undo the removal is gone then. `forget_removed_audio` removes the files
that the open project does not use any more, and never a name that points outside the
project folder.

```rust
//! Importing stems, preparing them and applying job results.
//!
//! Importing never blocks the session (spec S12): the command submits one job per file and
//! returns, and the result comes back later as a job event. A result that belongs to an
//! older epoch — a project that was closed or replaced in the meantime — is dropped, so a
//! late import can never add a stem to the wrong project.

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use infamous_domain::{PreparedStem, StemId, StemSource};

use super::{InFlight, SessionHandler};
use crate::command::Command;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::job_ports::{
    ImportRequest, ImportedStem, JobEvent, JobFailure, JobId, JobKind, JobOutput, JobRunner,
    JobSpec,
};
use crate::prepare_source::PreparedSource;

/// The label a job carries: what the user sees while it runs.
fn file_label(prefix: &str, path: &Path) -> String {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    format!("{prefix} {name}")
}

/// The prepared audio as the project holds it.
fn prepared_stem(prepared: &PreparedSource) -> PreparedStem {
    PreparedStem {
        key: prepared.key.clone(),
        channels: prepared.info.channels,
        frames: prepared.info.frames,
    }
}

/// Whether `relative` names a file inside the project folder.
///
/// A name that points outside the folder is never removed: the storage checks the
/// containment as well (spec: `resolve_inside`), but the session does not hand such a name
/// to it in the first place.
fn inside_folder(relative: &str) -> bool {
    let path = Path::new(relative);
    !path.is_absolute()
        && !path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

impl<E: AudioEngine> SessionHandler<E> {
    /// The commands that import stems, rename them, remove them and report job results.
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

    /// The runner the jobs go to.
    ///
    /// The sibling modules of the session (the export job) submit their jobs the same way.
    pub(super) fn runner(&self) -> Result<&Rc<dyn JobRunner>, AppError> {
        self.jobs.as_ref().ok_or(AppError::Port {
            port: "JobRunner",
            message: "no job runner is configured".into(),
        })
    }

    /// Hands a job to the runner and remembers it as running.
    pub(super) fn start(&mut self, spec: JobSpec) -> Result<Event, AppError> {
        self.start_for(spec, None)
    }

    /// Hands a job to the runner and remembers it as running, and which stem it prepares.
    ///
    /// The jobs of an older epoch will never report: they are forgotten here.
    fn start_for(&mut self, spec: JobSpec, stem: Option<StemId>) -> Result<Event, AppError> {
        self.in_flight.retain(|_, info| info.epoch == self.epoch);
        let kind = spec.kind;
        let label = spec.label.clone();
        let id = self.runner()?.submit(spec);
        self.in_flight.insert(
            id,
            InFlight {
                epoch: self.epoch,
                label: label.clone(),
                kind,
                stem,
            },
        );
        Ok(Event::JobStarted { id, kind, label })
    }

    /// Submits one import job per file and returns at once.
    fn import_stems(&mut self, paths: &[PathBuf]) -> Result<Vec<Event>, AppError> {
        let rate = self
            .project
            .as_ref()
            .ok_or(AppError::NoProject)?
            .sample_rate();
        let audio_dir = self.repository.audio_dir()?;
        let cache_dir = self.repository.cache_dir()?;
        let importer = self.importer.clone().ok_or(AppError::Port {
            port: "StemImporter",
            message: "no importer is configured".into(),
        })?;
        let mut events = Vec::new();
        for source in paths {
            let request = ImportRequest {
                source: source.clone(),
                audio_dir: audio_dir.clone(),
                cache_dir: cache_dir.clone(),
                rate,
            };
            // The job owns everything it needs: the session never crosses into the worker
            // thread.
            let importer = importer.clone();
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
        let Some(project) = self.project.as_ref() else {
            return Vec::new();
        };
        let rate = project.sample_rate();
        let Ok(cache_dir) = self.repository.cache_dir() else {
            return Vec::new();
        };
        let wanted: Vec<(StemId, String)> = project
            .stems()
            .iter()
            .filter(|s| s.prepared.is_none())
            .filter_map(|s| s.source.audio_file.clone().map(|f| (s.id, f)))
            .collect();
        let (Some(importer), true) = (self.importer.clone(), self.jobs.is_some()) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        for (stem, relative) in wanted {
            let path = match self.repository.resolve_audio(&relative) {
                Ok(path) => path,
                Err(error) => {
                    events.push(Event::StemUnavailable {
                        stem,
                        reason: error.to_string(),
                    });
                    continue;
                }
            };
            let importer = importer.clone();
            let cache_dir = cache_dir.clone();
            let spec = JobSpec {
                kind: JobKind::PREPARE_STEM,
                label: file_label("Prepare", &path),
                run: Box::new(move |ctx| {
                    importer
                        .prepare(&path, &cache_dir, rate, ctx.cancel(), &mut |f| {
                            ctx.report(f)
                        })
                        .map(|prepared| JobOutput::StemPrepared { stem, prepared })
                        .map_err(|e| JobFailure(e.to_string()))
                }),
            };
            match self.start_for(spec, Some(stem)) {
                Ok(event) => events.push(event),
                Err(error) => events.push(Event::StemUnavailable {
                    stem,
                    reason: error.to_string(),
                }),
            }
        }
        events
    }

    /// Takes a job's report and turns it into events.
    fn job_update(&mut self, event: &JobEvent) -> Result<Vec<Event>, AppError> {
        let id = match event {
            JobEvent::Progress { id, .. }
            | JobEvent::Finished { id, .. }
            | JobEvent::Failed { id, .. }
            | JobEvent::Cancelled { id } => *id,
        };
        let Some(info) = self.in_flight.get(&id) else {
            // A job the session does not know: it belongs to a project that is gone.
            return Ok(Vec::new());
        };
        let (epoch, kind, label, stem) = (info.epoch, info.kind, info.label.clone(), info.stem);
        if epoch != self.epoch {
            // The project was closed or replaced while the job ran: its result belongs to a
            // project that is not open any more.
            self.in_flight.remove(&id);
            return Ok(Vec::new());
        }
        match event {
            JobEvent::Progress { fraction, .. } => Ok(vec![Event::JobProgress {
                id,
                fraction: *fraction,
            }]),
            JobEvent::Cancelled { .. } => {
                self.in_flight.remove(&id);
                Ok(vec![Event::JobCancelled(id)])
            }
            JobEvent::Failed { message, .. } => {
                self.in_flight.remove(&id);
                tracing::warn!(job = id.0, kind = kind.0, %message, "a job failed");
                let mut events = vec![Event::JobFailed {
                    id,
                    label,
                    message: message.clone(),
                }];
                if let Some(stem) = stem {
                    // The stem the job was preparing has no audio: the user must see that it
                    // is not playable, and not an empty row in the stem list.
                    events.push(Event::StemUnavailable {
                        stem,
                        reason: message.clone(),
                    });
                }
                Ok(events)
            }
            JobEvent::Finished { output, .. } => {
                self.in_flight.remove(&id);
                self.finish(id, &label, output)
            }
        }
    }

    /// Applies what a finished job produced.
    fn finish(
        &mut self,
        id: JobId,
        label: &str,
        output: &JobOutput,
    ) -> Result<Vec<Event>, AppError> {
        match output {
            JobOutput::StemImported(imported) => match self.add_imported(imported) {
                Ok(mut events) => {
                    events.insert(0, Event::JobFinished(id));
                    Ok(events)
                }
                Err(error) => Ok(vec![Event::JobFailed {
                    id,
                    label: label.to_owned(),
                    message: error.to_string(),
                }]),
            },
            JobOutput::StemPrepared { stem, prepared } => {
                if self.project.as_ref().and_then(|p| p.stem(*stem)).is_none() {
                    // The stem is gone: there is nothing to prepare it for.
                    return Ok(vec![Event::JobFinished(id)]);
                }
                let applied = match self.project.clone() {
                    Some(mut next) => match next.set_prepared(*stem, prepared_stem(prepared)) {
                        Ok(()) => self.apply_project(next),
                        Err(error) => Err(AppError::from(error)),
                    },
                    None => Err(AppError::NoProject),
                };
                match applied {
                    Ok(_) => {
                        // Preparing is not a user edit: it is not a step in the history.
                        let mut events =
                            vec![Event::JobFinished(id), Event::StemReady { stem: *stem }];
                        events.extend(self.project_changed());
                        Ok(events)
                    }
                    Err(error) => {
                        // The preparation could not be applied. The job failed, so it is
                        // reported like every other failed job, and the stem is reported as
                        // unavailable: it stays in the project, but it has no audio.
                        tracing::warn!(
                            job = id.0,
                            stem = stem.0,
                            %error,
                            "could not apply a prepared stem"
                        );
                        Ok(vec![
                            Event::JobFailed {
                                id,
                                label: label.to_owned(),
                                message: error.to_string(),
                            },
                            Event::StemUnavailable {
                                stem: *stem,
                                reason: error.to_string(),
                            },
                        ])
                    }
                }
            }
            JobOutput::Exported { path, outcome } => Ok(vec![
                Event::JobFinished(id),
                Event::ExportFinished {
                    path: path.clone(),
                    outcome: *outcome,
                },
            ]),
        }
    }

    /// Adds an imported stem to the project; the stem is prepared before it is in the graph.
    fn add_imported(&mut self, imported: &ImportedStem) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::NoProject)?;
        let stem = next.add_stem(
            imported.display_name.clone(),
            StemSource {
                audio_file: Some(imported.audio_file.clone()),
                content_hash: Some(imported.content_hash.clone()),
            },
        )?;
        next.set_prepared(stem, prepared_stem(&imported.prepared))?;
        self.apply_project(next)?;
        let mut events = vec![Event::StemAdded { stem }];
        events.extend(self.project_changed());
        Ok(self.commit_edit(before, events))
    }

    /// Takes a stem out of the project.
    ///
    /// The copied file stays in the project folder: an undo brings the stem back, and its
    /// audio must still be there. The file is removed when the project is left behind and
    /// the undo that could have brought the stem back is gone (see
    /// [`SessionHandler::forget_removed_audio`]).
    fn remove_stem(&mut self, stem: StemId) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::NoProject)?;
        let removed = next.remove_stem(stem)?;
        if let Some(relative) = &removed.source.audio_file {
            self.removed_audio.insert(relative.clone());
        }
        self.apply_project(next)?;
        let mut events = vec![Event::StemRemoved(stem)];
        events.extend(self.project_changed());
        Ok(self.commit_edit(before, events))
    }

    /// Gives a stem another name.
    fn rename_stem(&mut self, stem: StemId, name: &str) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::NoProject)?;
        next.rename_stem(stem, name.to_owned())?;
        self.apply_project(next)?;
        let mut events = vec![Event::StemRenamed {
            stem,
            name: name.to_owned(),
        }];
        events.extend(self.project_changed());
        Ok(self.commit_edit(before, events))
    }

    /// Removes the audio files of the stems that were taken out of the open project.
    ///
    /// The history that could undo a removal lives in memory only, and it is gone when the
    /// project is closed or replaced: the files of the stems that were taken out are
    /// removed then, so they do not stay in the project folder forever.
    ///
    /// The file of a stem that an undo brought back is kept: that stem is part of the
    /// project again.
    pub(super) fn forget_removed_audio(&mut self) {
        let Some(project) = self.project.as_ref() else {
            self.removed_audio.clear();
            return;
        };
        let still_used: Vec<&str> = project
            .stems()
            .iter()
            .filter_map(|stem| stem.source.audio_file.as_deref())
            .collect();
        let removed = std::mem::take(&mut self.removed_audio);
        for relative in removed {
            if still_used.contains(&relative.as_str()) {
                // An undo brought the stem back: its audio is part of the project again.
                continue;
            }
            if !inside_folder(&relative) {
                // A name that points outside the project folder is never removed here. The
                // storage checks the containment again, but such a name is not handed to it.
                tracing::warn!(
                    %relative,
                    "the audio of a removed stem points outside the project folder"
                );
                continue;
            }
            if let Err(error) = self.repository.remove_audio(&relative) {
                tracing::warn!(%relative, %error, "could not remove the audio of a removed stem");
            }
        }
    }
}
```

The `Project` import is dropped (clippy reports it unused). `Event::ExportFinished { path: PathBuf, outcome: RenderOutcome }`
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
git add -A crates docs
git commit -m "feat(application): background stem import and preparation through a job runner"
```

## Deviations from the plan (as of the commit that implemented this task)

The plan was written against an older idea of the code; the code that was found is the
authority. Every difference is listed here.

1. **`CancelToken` lives in `crates/application/src/source_ports.rs`** (re-exported at the
   crate root as `infamous_application::CancelToken`), not in a job module. It is
   `Clone + Send + Sync` (`Arc<AtomicBool>`), so it can be handed to a worker thread.
2. **`PreparedSource` and `PrepareError` live in `crates/application/src/prepare_source.rs`**
   (a private module, re-exported at the crate root). `PreparedSource` is
   `{ key: CacheKey, info: SourceInfo, from_cache: bool }` and `PrepareError` is
   `{ Port(PortError), Cancelled, Empty }` — the plan's `PrepareError::Port(PortError(...))` is
   what the fake importer returns, and its `Display` is the adapter's message, so the job
   failure carries it verbatim.
3. **`ProjectRepository` has four audio methods**: `audio_dir`, `cache_dir`, `resolve_audio`
   and `remove_audio`. The plan's "Consumes" list named only two of them; `cache_dir` is
   needed for the `ImportRequest` and for the prepare jobs.
4. **`JobSpec::run` needed a type alias.** The raw type
   `Box<dyn FnOnce(&JobContext) -> Result<JobOutput, JobFailure> + Send>` in the struct field
   trips clippy's `type_complexity`, which the workspace denies. The field is now
   `pub run: JobRun` with `pub type JobRun = Box<dyn FnOnce(&JobContext) -> ... + Send>;`.
5. **`JobFailure` is a `thiserror` type** (`#[error("{0}")]`), so a job failure can be
   reported like every other error of the crate. It is still `JobFailure(pub String)`.
6. **A missing project is `AppError::NoProject`, not `AppError::UnknownStem`.** The plan's
   `remove_stem` used `self.project.clone().ok_or(AppError::UnknownStem(stem))?`, which
   blamed the stem for a missing project. The unknown stem is still reported as
   `AppError::UnknownStem` — it comes from `Project::remove_stem` and the `From<ProjectError>`
   mapping.
7. **`InFlight::kind` is read** (in the `tracing::warn!` that reports a failed job). An
   unread field is dead code, and the gate runs clippy with `-D warnings`.
8. **`Event::ExportFinished` is declared in this task**, as the plan said; `JobOutput::Exported`
   already carried it.
9. **The fake importer got a `clear_failure()`** (like every other fake in `fakes.rs`); the
   plan did not list it.
10. **`RemoveStem` does not remove the copied file.** The plan's snippet does not, and it
    should not: an undo brings the stem back, and its audio file has to be there. The
    importer removes what it copied when it fails (Task 21) — the session never removes a
    file it does not know. (Wave A gave the file an owner: it is removed when the project
    is left behind — see 14.)
11. **The epoch guard is the epoch comparison alone.** `install`, `detach` and `load_graph`
    bump `epoch` and nothing else; the comparison in `job_update` drops the result of a job
    that belongs to a project that is gone. The running jobs of an older epoch are
    forgotten when the next job starts (`in_flight.retain(..)`), not when the epoch moves
    on. The first round had two layers (the epoch comparison *and* `in_flight.clear()` on
    every epoch bump), which made the comparison unreachable; the review of wave A removed
    the clear, and `a_result_from_a_closed_project_is_dropped` now exercises the comparison
    itself.
12. **The plan's snippets were not rustfmt-clean**; the task file now carries the code as it
    was written (spliced in from the sources).
13. **`SessionHandler::runner` and `SessionHandler::start` are `pub(super)`** (inside
    `session`), not private to `session::import.rs`: the export job of Task 12 submits its
    job the same way, and `JobOutput::Exported` is already turned into
    `Event::ExportFinished` by the job result path of this task.

## The review of wave A (what the fix changed)

The review found four defects in the code above. The fix commit
(`fix(application): a failed preparation must not leave a silent stem`) changes this:

14. **A failed preparation flags the stem.** `InFlight` carries the stem the job prepares
    (`stem: Option<StemId>`), and a failed prepare job reports
    `Event::StemUnavailable { stem, reason }` next to the `Event::JobFailed`. A stem whose
    preparation failed stays in the project (the user may want to try again) but it is not
    in the graph, so it was never playable — now it is at least flagged.
15. **A failed job is a `JobFailed` event, whatever it was doing.** The `StemPrepared` path
    used to let the error of `apply_project` escape as a command error (`Err(AppError)`),
    so the job list never learned that the job failed. It is now an `Event::JobFailed` (and
    an `Event::StemUnavailable`), like the import path.
16. **`start` grew a sibling.** `start(spec)` (used by the export job of Task 12) submits a
    job; `start_for(spec, stem)` also remembers which stem the job prepares. The epoch
    comparison is the only guard now, so the jobs of an older epoch are forgotten when the
    next job starts.
17. **`ProjectRepository::remove_audio` has a caller.** The session remembers the audio files
    of the stems it removed (`removed_audio`) and removes the ones that are not needed any
    more when the project is left behind: closed, replaced by another project, or replaced
    by a graph. The history that could undo the removal is gone then, so the file is
    garbage. The file of a stem that an undo brought back is kept, and a name that points
    outside the project folder is never removed (the storage checks the containment as
    well, but such a name is not handed to it).

