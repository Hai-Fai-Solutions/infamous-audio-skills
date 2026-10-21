# Task 9 — `application`: `TempoAnalyzer` port and the analysis job

> Task 9 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 8 · **Can run in parallel with:** 4 · **Shared files:** **A** (`command.rs`, `event.rs`, `fakes.rs`, `lib.rs`, `session/mod.rs`), `job_ports.rs`, `session/import.rs`, `session/lifecycle.rs`

`Command::AnalyseTempo` compares the project's analysis key with the grid's and starts, skips or
replaces the background job (spec section 3). The result is installed only if its key is still the
project's key; it is not an undo step but makes the project dirty (T12).

**Files:**
- Create: `crates/application/src/tempo_ports.rs`
- Modify: `crates/application/src/lib.rs` (`mod tempo_ports; pub use tempo_ports::{TempoAnalyzer, TempoRequest, TempoResult};`)
- Modify: `crates/application/src/session/tempo.rs` (`analyse_tempo`, `finish_tempo`, tests)
- Modify: `crates/application/src/session/mod.rs` (fields `tempo: Option<Arc<dyn TempoAnalyzer>>`,
  `tempo_job: Option<(JobId, AnalysisKey)>`, `unavailable: BTreeSet<StemId>`; `with_tempo`; dispatch)
- Modify: `crates/application/src/session/import.rs` (the `Failed` arm records an unavailable stem and,
  for a `TEMPO` job, reports `TempoFailed`; `StemPrepared` removes it from `unavailable`; `finish`
  hands `TempoAnalysed` output to `finish_tempo`)
- Modify: `crates/application/src/session/lifecycle.rs` (clear `tempo_job` and `unavailable` with every epoch bump)
- Modify: `crates/application/src/job_ports.rs` (`JobKind::TEMPO`, `JobOutput::TempoAnalysed`)
- Modify: `crates/application/src/command.rs`, `event.rs`, `fakes.rs`, `Cargo.toml` (`infamous-mir` if missing)

**Interfaces:**
- Consumes: Task 5 (`infamous_mir::beats::ALGORITHM_VERSION`), Task 7 (`tempo_inputs`, `analysis_key`, `set_beat_grid`), Task 8.
- Produces:
  - `pub struct TempoRequest { pub cache_dir: PathBuf, pub stems: Vec<CacheKey>, pub factor: TempoFactor, pub sample_rate: SampleRate }`
  - `pub struct TempoResult { pub estimate_bpm: f64, pub beats: Vec<FrameCount> }`
  - `pub trait TempoAnalyzer: Send + Sync { fn analyse(&self, request: &TempoRequest, cancel: &CancelToken, progress: &mut dyn FnMut(f32)) -> Result<TempoResult, PortError>; }`
  - `SessionHandler::with_tempo(self, analyzer: Arc<dyn TempoAnalyzer>) -> Self`
  - `Command::AnalyseTempo` (not undoable)
  - `JobKind::TEMPO = JobKind("tempo")`, `JobOutput::TempoAnalysed { key: AnalysisKey, result: TempoResult }`
  - `Event::TempoAnalysing { key: AnalysisKey }`,
    `Event::TempoAnalysed { grid: Box<BeatGrid>, used: usize, included: usize }` (stems heard / stems included),
    `Event::TempoFailed { reason: String }`
  - `FakeTempoAnalyzer::new()` (beats every 24 000 frames over 480 000 frames, estimate 120),
    `fail_with(&str)`, `requests() -> Vec<TempoRequest>`
  - `pub const NO_STEMS_REASON: &str = "No stems for the tempo"`

**Decision table of `AnalyseTempo`:**

| State | Result |
|---|---|
| no project, no analyzer, no runner | `Ok(vec![])` |
| an included stem is waiting (no audio yet and not unavailable) | `Ok(vec![])` |
| no ready input (`analysis_key` is `None`) | grid cleared; `TempoFailed { NO_STEMS_REASON }` (only when a grid existed or the reason is new) |
| `key == grid.key` or `key == running job's key` | `Ok(vec![])` |
| otherwise | cancel the running tempo job; start a new one; `[JobStarted, TempoAnalysing { key }]` |

- [ ] **Step 1: Write the failing tests**

Add to `session/tempo.rs` tests (a second rig with storage, jobs and the fake analyzer):

```rust
    mod job {
        use std::path::PathBuf;
        use std::rc::Rc;
        use std::sync::Arc;

        use infamous_domain::{ProjectName, StemId};
        use infamous_units::SampleRate;

        use crate::command::{Command, CommandId};
        use crate::error::AppError;
        use crate::event::Event;
        use crate::fakes::{FakeEngine, FakeJobRunner, FakeProjectRepository, FakeStemImporter, FakeTempoAnalyzer};
        use crate::job_ports::JobKind;
        use crate::pipeline::CommandHandler;
        use crate::session::SessionHandler;

        struct Rig {
            h: SessionHandler<FakeEngine>,
            runner: FakeJobRunner,
            analyzer: FakeTempoAnalyzer,
        }

        fn run(h: &mut SessionHandler<FakeEngine>, c: Command) -> Result<Vec<Event>, AppError> {
            h.handle(CommandId(1), &c)
        }

        /// A saved project with two imported stems (`a`, `b`), all import jobs landed.
        fn rig() -> Rig {
            let runner = FakeJobRunner::new();
            let analyzer = FakeTempoAnalyzer::new();
            let mut h = SessionHandler::new(FakeEngine::new())
                .with_repository(Box::new(FakeProjectRepository::new()))
                .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()))
                .with_tempo(Arc::new(analyzer.clone()));
            run(&mut h, Command::NewProject {
                name: ProjectName::new("Song").unwrap(),
                parent: PathBuf::from("/music"),
                sample_rate: SampleRate(48_000),
            })
            .unwrap();
            run(&mut h, Command::ImportStems(vec![PathBuf::from("/in/a.wav"), PathBuf::from("/in/b.wav")])).unwrap();
            while let Some(e) = runner.run_next() {
                run(&mut h, Command::JobUpdate(e)).unwrap();
            }
            Rig { h, runner, analyzer }
        }

        fn analyse(rig: &mut Rig) -> Vec<Event> {
            run(&mut rig.h, Command::AnalyseTempo).unwrap()
        }

        fn land(rig: &mut Rig) -> Vec<Event> {
            let e = rig.runner.run_next().unwrap();
            run(&mut rig.h, Command::JobUpdate(e)).unwrap()
        }

        #[test]
        fn a_new_key_starts_one_job_and_its_result_becomes_the_grid() {
            let mut rig = rig();
            let started = analyse(&mut rig);
            assert!(started.iter().any(|e| matches!(e, Event::TempoAnalysing { .. })));
            assert_eq!(rig.runner.pending_kinds(), vec![JobKind::TEMPO]);
            let done = land(&mut rig);
            assert!(done.iter().any(|e| matches!(e, Event::TempoAnalysed { used: 2, included: 2, .. })));
            assert_eq!(rig.h.project().unwrap().beat_grid().unwrap().beats().len(), 20);
            assert_eq!(rig.analyzer.requests()[0].stems.len(), 2);
        }

        #[test]
        fn an_unchanged_key_starts_nothing() {
            let mut rig = rig();
            analyse(&mut rig);
            assert!(analyse(&mut rig).is_empty(), "the same key is already running");
            land(&mut rig);
            assert!(analyse(&mut rig).is_empty(), "the grid has this key");
            assert!(rig.runner.pending_kinds().is_empty());
        }

        #[test]
        fn a_running_job_is_cancelled_by_a_new_key() {
            let mut rig = rig();
            let first = analyse(&mut rig).iter().find_map(|e| match e {
                Event::JobStarted { id, .. } => Some(*id),
                _ => None,
            }).unwrap();
            run(&mut rig.h, Command::SetTempoFactor(1)).unwrap();
            analyse(&mut rig);
            assert_eq!(rig.runner.cancelled(), vec![first]);
        }

        #[test]
        fn a_result_whose_key_is_stale_is_dropped() {
            let mut rig = rig();
            analyse(&mut rig);
            run(&mut rig.h, Command::SetTempoExcluded { stem: StemId(2), excluded: true }).unwrap();
            let done = land(&mut rig);
            assert!(!done.iter().any(|e| matches!(e, Event::TempoAnalysed { .. })));
            assert!(rig.h.project().unwrap().beat_grid().is_none());
        }

        #[test]
        fn a_factor_change_makes_the_key_stale_and_runs_again() {
            let mut rig = rig();
            analyse(&mut rig);
            land(&mut rig);
            run(&mut rig.h, Command::SetTempoFactor(1)).unwrap();
            assert!(analyse(&mut rig).iter().any(|e| matches!(e, Event::TempoAnalysing { .. })));
            assert_eq!(rig.analyzer.requests().last().unwrap().factor.value(), 1);
        }

        #[test]
        fn undoing_the_factor_brings_back_the_grid_that_belonged_to_it() {
            let mut rig = rig();
            analyse(&mut rig);
            land(&mut rig);
            let grid = rig.h.project().unwrap().beat_grid().cloned();
            run(&mut rig.h, Command::SetTempoFactor(1)).unwrap();
            analyse(&mut rig);
            land(&mut rig);
            run(&mut rig.h, Command::Undo).unwrap();
            assert_eq!(rig.h.project().unwrap().beat_grid().cloned(), grid);
            assert!(analyse(&mut rig).is_empty(), "its key matches again");
        }

        #[test]
        fn excluding_every_stem_clears_the_grid() {
            let mut rig = rig();
            analyse(&mut rig);
            land(&mut rig);
            run(&mut rig.h, Command::SetTempoExcluded { stem: StemId(1), excluded: true }).unwrap();
            run(&mut rig.h, Command::SetTempoExcluded { stem: StemId(2), excluded: true }).unwrap();
            let events = analyse(&mut rig);
            assert!(events.contains(&Event::TempoFailed { reason: super::super::NO_STEMS_REASON.into() }));
            assert!(rig.h.project().unwrap().beat_grid().is_none());
            run(&mut rig.h, Command::SetTempoExcluded { stem: StemId(2), excluded: false }).unwrap();
            assert!(analyse(&mut rig).iter().any(|e| matches!(e, Event::TempoAnalysing { .. })));
        }

        #[test]
        fn a_result_makes_the_project_dirty_but_is_no_undo_step() {
            let mut rig = rig();
            run(&mut rig.h, Command::SaveProject).unwrap();
            analyse(&mut rig);
            let done = land(&mut rig);
            assert!(done.contains(&Event::DirtyChanged(true)));
            // No step was recorded: an undo step always reports the history.
            assert!(!done.iter().any(|e| matches!(e, Event::HistoryChanged { .. })));
        }

        #[test]
        fn a_failed_analysis_keeps_the_old_grid() {
            let mut rig = rig();
            analyse(&mut rig);
            land(&mut rig);
            rig.analyzer.fail_with("disk");
            run(&mut rig.h, Command::SetTempoFactor(-1)).unwrap();
            analyse(&mut rig);
            let events = land(&mut rig);
            assert!(events.contains(&Event::TempoFailed { reason: "disk".into() }));
            assert!(rig.h.project().unwrap().beat_grid().is_some());
        }

        #[test]
        fn an_unavailable_stem_is_left_out_and_counted() {
            // Stem b's prepare failed on reopen: it is unavailable, not waiting.
            let mut rig = rig();
            rig.h.mark_unavailable_for_test(StemId(2));
            analyse(&mut rig);
            let done = land(&mut rig);
            assert!(done.iter().any(|e| matches!(e, Event::TempoAnalysed { used: 1, included: 2, .. })));
        }
    }
```

`mark_unavailable_for_test` is a `#[cfg(test)] pub(crate)` helper on `SessionHandler` that inserts
into `unavailable` (the real path — a failed prepare job — is covered by the import tests; this test
only checks how the analysis counts). If driving a real failed prepare is easy with the fakes
(`FakeStemImporter::fail_with` before a reopen), prefer that and drop the helper.

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-application --features fakes session::tempo`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`tempo_ports.rs`: the two structs (documented; `Clone, Debug, PartialEq`) and the trait.

`session/tempo.rs`:

```rust
use std::sync::Arc;

use infamous_domain::{AnalysisKey, BeatGrid};
use infamous_mir::beats::ALGORITHM_VERSION;

use crate::job_ports::{JobFailure, JobKind, JobOutput, JobSpec};
use crate::tempo_ports::{TempoRequest, TempoResult};

/// Why there is no tempo when no stem can be heard.
pub const NO_STEMS_REASON: &str = "No stems for the tempo";

impl<E: AudioEngine> SessionHandler<E> {
    /// Starts, skips or replaces the tempo analysis (the decision table of the plan).
    pub(super) fn analyse_tempo(&mut self) -> Result<Vec<Event>, AppError> {
        let (Some(analyzer), Some(project)) = (self.tempo.clone(), self.project.as_ref()) else {
            return Ok(Vec::new());
        };
        if self.runner().is_err() {
            return Ok(Vec::new());
        }
        let inputs = project.tempo_inputs();
        if inputs.waiting.iter().any(|s| !self.unavailable.contains(s)) {
            return Ok(Vec::new());
        }
        let Some(key) = project.analysis_key(ALGORITHM_VERSION) else {
            let had_grid = project.beat_grid().is_some();
            if let Some(next) = self.project.as_mut() {
                next.set_beat_grid(None);
            }
            self.cancel_tempo_job();
            return Ok(if had_grid || self.tempo_job.is_none() {
                vec![Event::TempoFailed { reason: NO_STEMS_REASON.into() }]
            } else {
                Vec::new()
            });
        };
        if project.beat_grid().map(BeatGrid::key) == Some(&key)
            || self.tempo_job.as_ref().map(|(_, k)| k) == Some(&key)
        {
            return Ok(Vec::new());
        }
        self.cancel_tempo_job();
        let request = TempoRequest {
            cache_dir: self.repository.cache_dir()?,
            stems: inputs.ready,
            factor: project.tempo().factor,
            sample_rate: project.sample_rate(),
        };
        let job_key = key.clone();
        let spec = JobSpec {
            kind: JobKind::TEMPO,
            label: "Analysing tempo".into(),
            run: Box::new(move |ctx| {
                analyzer
                    .analyse(&request, ctx.cancel(), &mut |f| ctx.report(f))
                    .map(|result| JobOutput::TempoAnalysed { key: job_key.clone(), result })
                    .map_err(|e| JobFailure(e.0))
            }),
        };
        let started = self.start(spec)?;
        if let Event::JobStarted { id, .. } = &started {
            self.tempo_job = Some((*id, key.clone()));
        }
        Ok(vec![started, Event::TempoAnalysing { key }])
    }

    fn cancel_tempo_job(&mut self) {
        if let Some((id, _)) = self.tempo_job.take()
            && let Ok(runner) = self.runner()
        {
            runner.cancel(id);
        }
    }

    /// Installs a finished analysis when its key is still the project's.
    pub(super) fn finish_tempo(&mut self, id: JobId, key: &AnalysisKey, result: &TempoResult) -> Vec<Event> {
        if self.tempo_job.as_ref().map(|(j, _)| *j) == Some(id) {
            self.tempo_job = None;
        }
        let mut events = vec![Event::JobFinished(id)];
        let Some(project) = self.project.as_mut() else { return events };
        if project.analysis_key(ALGORITHM_VERSION).as_ref() != Some(key) {
            return events; // stale: a newer run follows
        }
        let inputs = project.tempo_inputs();
        let included = inputs.ready.len() + inputs.waiting.len();
        match BeatGrid::new(key.clone(), result.beats.clone(), result.estimate_bpm) {
            Ok(grid) => {
                project.set_beat_grid(Some(grid.clone()));
                events.push(Event::TempoAnalysed { grid: Box::new(grid), used: inputs.ready.len(), included });
            }
            Err(error) => events.push(Event::TempoFailed { reason: error.to_string() }),
        }
        events
    }
}
```

(Imports at the top of the file: `JobId`, `AudioEngine`, `AppError`, `Event` as in Task 8. The
`(had_grid || tempo_job.is_none())` condition reports the reason once per change rather than on every
2-second tick; simplify it if your tests show the pump only sends `AnalyseTempo` after a change.)

`session/import.rs`: in `finish`, `JobOutput::TempoAnalysed { key, result } => Ok(self.finish_tempo(id, key, result)),`;
in the `Failed` arm, `if kind == JobKind::TEMPO { self.tempo_job = None; events.push(Event::TempoFailed { reason: message.clone() }); }`
and `if let Some(stem) = stem { self.unavailable.insert(stem); }`; in the `StemPrepared` success path
`self.unavailable.remove(stem)`.

The dirty flag needs nothing: `handle` already compares the project with the saved copy after every
command, and the grid is part of the project.

`fakes.rs` — `FakeTempoAnalyzer` (`Arc<Mutex<…>>` like the other `Send + Sync` fakes): returns
`TempoResult { estimate_bpm: 120.0, beats: (0..20).map(|i| FrameCount(i * 24_000)).collect() }`
and records every request.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-application --features fakes`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/application
git commit -m "feat(application): the tempo analysis job — started, skipped or replaced by its key, stale results dropped"
```
