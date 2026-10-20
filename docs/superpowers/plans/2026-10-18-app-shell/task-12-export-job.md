# Task 12 — Export the mix as a job

> Task 12 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 11 · **Can run in parallel with:** 20, 21 · **Shared files (append conflicts possible):** application hot spots (command.rs, event.rs, error.rs, lib.rs, fakes.rs, session/mod.rs)

`ExportMix` renders the whole project to a WAV file in the background, with the finalise mode from the
settings (loudness or peak, spec §4 of the engine design). The session snapshots the graph **including
the live plugin state** (Task 8's `capture_states`) so the file sounds like what is playing, and hands
an owned `ExportJob` to a `MixExporter`. The exporter is implemented in the composition root
(Task 25): it builds its own `OfflineEngine`, so plugin instances for the export live and die on the
worker thread and are never shared with the live engine (shared-constraints, Threads).

**Files:**
- Create: `crates/application/src/session/export.rs`
- Modify: `crates/application/src/{lib.rs,command.rs,error.rs,fakes.rs}`,
  `crates/application/src/job_ports.rs`, `crates/application/src/session/mod.rs`

**Interfaces:**
- Consumes: Tasks 5, 9, 11 (`ExportMode`, `ExportFormat`, `JobSpec`, `JobOutput::Exported`, `SessionHandler::start`),
  existing `RenderOutcome`, `RenderError`, `OutputFormat`, `FinalizeMode` (`infamous_dsp`), `CancelToken`.
- Produces (`infamous_application`):
  - `ExportJob { pub spec: GraphSpec, pub cache_dir: PathBuf, pub start: FrameCount, pub end: FrameCount, pub path: PathBuf, pub format: OutputFormat, pub mode: FinalizeMode, pub target_lufs: f64, pub ceiling_db: f64, pub block_frames: u32 }` (`Debug, Clone`).
  - `trait MixExporter: Send + Sync { fn export(&self, job: &ExportJob, cancel: &CancelToken, progress: &mut dyn FnMut(f32)) -> Result<RenderOutcome, RenderError>; }`.
  - `ExportRequest { pub path: PathBuf, pub format: ExportFormat, pub mode: ExportMode, pub target_lufs: f64, pub ceiling_db: f64 }` (`Debug, Clone, PartialEq`);
    `Command::ExportMix(Box<ExportRequest>)`.
  - `AppError::NothingToExport`.
  - `SessionHandler::with_exporter(self, Arc<dyn MixExporter>) -> Self`.
  - `fakes::FakeMixExporter` (`new()`, `jobs() -> Vec<ExportJob>`, `fail_with(&str)`).

- [ ] **Step 1: Write the failing tests**

Append to the session tests (helpers from Tasks 9 and 11; add `FakeMixExporter` to the `with_jobs()`
helper via `.with_exporter(Arc::new(exporter.clone()))` — make a new helper `with_export()` returning
the handler plus `runner` and `exporter`):

```rust
    fn request() -> Box<crate::command::ExportRequest> {
        Box::new(crate::command::ExportRequest {
            path: PathBuf::from("/out/mix.wav"),
            format: infamous_domain::ExportFormat::Pcm24,
            mode: infamous_domain::ExportMode::Peak,
            target_lufs: -23.0,
            ceiling_db: -1.0,
        })
    }

    fn with_export() -> (SessionHandler<FakeEngine>, FakeJobRunner, FakeMixExporter) {
        let runner = FakeJobRunner::new();
        let exporter = FakeMixExporter::new();
        let h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(FakeProjectRepository::new()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()))
            .with_exporter(Arc::new(exporter.clone()));
        (h, runner, exporter)
    }

    fn project_with_a_stem(h: &mut SessionHandler<FakeEngine>, runner: &FakeJobRunner) {
        new_project(h);
        import(h, &["kick"]);
        finish_next(h, runner);
    }

    #[test]
    fn exporting_an_empty_project_is_refused() {
        let (mut h, runner, _) = with_export();
        new_project(&mut h);
        assert_eq!(
            run(&mut h, Command::ExportMix(request())),
            Err(AppError::NothingToExport)
        );
        assert!(runner.pending_labels().is_empty());
    }

    #[test]
    fn export_runs_as_a_job_with_the_current_graph_and_the_chosen_format() {
        let (mut h, runner, exporter) = with_export();
        project_with_a_stem(&mut h, &runner);
        let events = run(&mut h, Command::ExportMix(request())).unwrap();
        assert!(
            matches!(&events[0], Event::JobStarted { kind, label, .. } if *kind == JobKind::EXPORT_MIX && label == "Export mix.wav")
        );
        let done = runner.run_next().unwrap(); // runs the closure on this thread
        let job = exporter.jobs().pop().unwrap();
        assert_eq!(job.spec, h.project().unwrap().graph());
        assert_eq!(job.path, PathBuf::from("/out/mix.wav"));
        assert_eq!(job.format, crate::OutputFormat::Pcm24);
        assert_eq!(job.mode, infamous_dsp::FinalizeMode::Peak);
        assert_eq!((job.start, job.end), (FrameCount(0), FrameCount(1_000)));
        let events = run(&mut h, Command::JobUpdate(done)).unwrap();
        assert!(events.iter().any(|e| matches!(e, Event::ExportFinished { path, .. } if path == &PathBuf::from("/out/mix.wav"))));
    }

    #[test]
    fn an_export_failure_is_reported_with_its_label() {
        let (mut h, runner, exporter) = with_export();
        project_with_a_stem(&mut h, &runner);
        exporter.fail_with("disk full");
        run(&mut h, Command::ExportMix(request())).unwrap();
        let events = finish_next(&mut h, &runner);
        assert!(
            matches!(&events[0], Event::JobFailed { label, message, .. } if label == "Export mix.wav" && message.contains("disk full"))
        );
    }

    #[test]
    fn the_export_is_a_snapshot_not_a_live_view() {
        let (mut h, runner, exporter) = with_export();
        project_with_a_stem(&mut h, &runner);
        run(&mut h, Command::ExportMix(request())).unwrap();
        run(
            &mut h,
            Command::SetGain {
                stem: StemId(1),
                fader: Db(-12.0),
            },
        )
        .unwrap();
        runner.run_next().unwrap();
        assert_eq!(exporter.jobs()[0].spec.stems[0].mix.fader, Db(0.0));
    }
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-application --features fakes export` — Expected: FAIL to compile.

- [ ] **Step 3: Types, command, error, fake**

Add `ExportJob` and `MixExporter` to `job_ports.rs` (re-export from `lib.rs`), `ExportRequest` and
`Command::ExportMix` to `command.rs` (kind `"ExportMix"`), `AppError::NothingToExport`
("there is nothing to export: no stem has audio yet"). Fake:

```rust
/// `MixExporter` that records the jobs it was given; clones share state.
#[derive(Clone, Default)]
pub struct FakeMixExporter {
    jobs: Arc<Mutex<Vec<ExportJob>>>,
    failing: Arc<Mutex<Option<String>>>,
}

impl FakeMixExporter {
    /// An exporter that succeeds.
    pub fn new() -> Self { Self::default() }
    /// Jobs exported so far.
    pub fn jobs(&self) -> Vec<ExportJob> { locked(&self.jobs).clone() }
    /// Every export fails with `message`.
    pub fn fail_with(&self, message: &str) { *locked(&self.failing) = Some(message.to_owned()); }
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

- [ ] **Step 4: Implement `session/export.rs`**

Add field `exporter: Option<Arc<dyn MixExporter>>`, builder `with_exporter`, `mod export;`, dispatch arm
`Command::ExportMix(request) => self.export_mix(request)`.

```rust
//! Exporting the mix.
//!
//! The export never blocks the session (spec S12): the command takes a snapshot of the
//! graph and hands it to a job, and the result comes back later as a job event.
//!
//! The snapshot holds the live state of the plugins, so the file sounds like what is
//! playing. The job owns its data — a graph, paths and numbers — and nothing of the open
//! project crosses into the worker thread: the exporter builds its own offline engine
//! there, and its plugin instances live and die on that thread.

use infamous_domain::{ExportFormat, ExportMode};
use infamous_dsp::FinalizeMode;
use infamous_units::FrameCount;

use super::SessionHandler;
use crate::command::ExportRequest;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::job_ports::{ExportJob, JobFailure, JobKind, JobOutput, JobSpec};
use crate::render_mix::OutputFormat;

/// The block size the export renders in.
const EXPORT_BLOCK_FRAMES: u32 = 1_024;

impl<E: AudioEngine> SessionHandler<E> {
    /// Renders the mix to a file in the background.
    ///
    /// The graph is snapshotted now, with the live state of the plugins, and the job renders
    /// that snapshot: a project that changes while the export runs does not change the file.
    pub(super) fn export_mix(&mut self, request: &ExportRequest) -> Result<Vec<Event>, AppError> {
        let exporter = self.exporter.clone().ok_or(AppError::Port {
            port: "MixExporter",
            message: "no exporter is configured".into(),
        })?;
        let mut project = self.project.clone().ok_or(AppError::NoProject)?;
        // The live state of the plugins is captured first: the file holds what is audible.
        self.capture_states(&mut project);
        let spec = project.graph();
        let end = spec.length();
        if end == FrameCount(0) {
            return Err(AppError::NothingToExport);
        }
        let job = ExportJob {
            spec,
            cache_dir: self.repository.cache_dir()?,
            start: FrameCount(0),
            end,
            path: request.path.clone(),
            format: match request.format {
                ExportFormat::Float32 => OutputFormat::Float32,
                ExportFormat::Pcm24 => OutputFormat::Pcm24,
            },
            mode: match request.mode {
                ExportMode::Loudness => FinalizeMode::Loudness,
                ExportMode::Peak => FinalizeMode::Peak,
            },
            target_lufs: request.target_lufs,
            ceiling_db: request.ceiling_db,
            block_frames: EXPORT_BLOCK_FRAMES,
        };
        let path = request.path.clone();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("mix")
            .to_owned();
        // The job owns everything it needs: the session never crosses into the worker
        // thread.
        let spec = JobSpec {
            kind: JobKind::EXPORT_MIX,
            label: format!("Export {name}"),
            run: Box::new(move |ctx| {
                exporter
                    .export(&job, ctx.cancel(), &mut |f| ctx.report(f))
                    .map(|outcome| JobOutput::Exported { path, outcome })
                    .map_err(|e| JobFailure(e.to_string()))
            }),
        };
        Ok(vec![self.start(spec)?])
    }
}
```

(`start` is `pub(super)` in `import.rs` — it is visible in `session` and in every module
below it, so `export.rs` may call it without changing it; `FinalizeMode` has `Loudness` and
`Peak` variants in `infamous_dsp`.)

- [ ] **Step 5: Run to verify they pass**

Run: `cargo test -p infamous-application --features fakes` — Expected: all pass.

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A crates
git commit -m "feat(application): export the mix as a background job"
```

## Deviations from the plan (2026-10-20)

- **`start` needed no visibility change.** The plan says `start` is `pub(super)` in
  `import.rs` and asks for its visibility to be changed to `pub(super)`; it already was.
  `pub(super)` inside `session/import.rs` means *visible in `session`*, and `session/export.rs`
  is below `session`, so the sibling module may call it as it is.
- **`MixExporter` is not imported in `session/export.rs`.** The call goes through the trait
  object (`Arc<dyn MixExporter>` → `dyn MixExporter`), whose own methods resolve without the
  trait being in scope; the import is an unused-import warning, and the gate runs clippy with
  `-D warnings`.
- **`ExportRequest` and `ExportJob`/`MixExporter` are re-exported from `lib.rs`.** The
  "Produces (`infamous_application`)" list names them as public API, and the composition root
  (Task 25) builds the exporter from outside the crate.
- **`JobOutput::Exported` and `Event::ExportFinished` already existed** (Task 11 wrote them),
  so `session/import.rs` was not touched: a finished export already reports
  `Event::JobFinished` followed by `Event::ExportFinished`.
- **The domain's names are the plan's names.** `ExportMode`, `ExportFormat` and
  `ExportSettings` are in `crates/domain/src/settings.rs` under exactly those names, and
  `OutputFormat`, `RenderOutcome`, `RenderError` are in `crates/application/src/render_mix.rs`
  as the plan says. `FinalizeMode` is in `infamous_dsp` with `Loudness` and `Peak`.
- **"Nothing to export" is decided by the graph's length.** `Project::graph()` holds the
  prepared stems only, so `spec.length() == 0` covers both an empty project and a project
  whose stems have no decoded audio yet — the case the error message names.
- **`self.repository.cache_dir()?` keeps its `StorageError`** and becomes
  `AppError::Storage` through the existing `#[from]`, as the other storage calls do.
- The plan's snippets were not rustfmt-clean; the code and the snippets above are the
  rustfmt-clean form (`cargo fmt --all --check` is part of the gate).
