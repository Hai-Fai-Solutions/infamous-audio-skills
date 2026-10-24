# Task 9 — `application`: `ExportRegion`

> Task 9 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 4, 5, 8 (and 7 merged before, for the schedule) · **Can run in parallel with:** 12 · **Shared files:** **A** (`command.rs`, `event.rs`, `error.rs`, `fakes.rs`, `session/mod.rs`), `job_ports.rs`, `session/export.rs`, `session/import.rs` (`finish`), `apps/desktop/src/export.rs`

Exports one region as a mixdown or as one file per stem, repeated 1–16 times (spec section 7, W3,
W4, W10). It reuses the export job of sub-project 4: the graph is snapshotted with the live plugin
state, and the exporter renders it on a worker thread with its own offline engine.

- **Mixdown:** the whole graph, master chain and limiter, the export settings' finalise mode.
- **Stems:** per stem in the region's set (empty = every prepared stem), a graph holding only that
  stem, the master chain emptied and the limiter off, `FinalizeMode::Unity`.
- **Repetitions N > 1:** `end = start + N · len` and `loop_region = Some(span)` (Task 4).
- **Names:** `export_path(export_slug("<project> <region>"), "wav")`, per stem
  `export_slug("<project> <region> <stem>")`; two stems with the same slug get `-<stem id>` appended
  before asking for the path, so the job never writes one file twice.
- **Failure:** when one file fails, the files already written by this job are discarded
  (`MixExporter::discard`), and the job fails naming the path.

**Files:**
- Modify: `crates/application/src/command.rs` (`ExportRegion`, `RegionExportRequest`, `RegionExportKind`)
- Modify: `crates/application/src/job_ports.rs` (`JobKind::EXPORT_REGION`, `JobOutput::RegionExported`,
  `MixExporter::discard`)
- Modify: `crates/application/src/event.rs` (`RegionExported`)
- Modify: `crates/application/src/error.rs` (`InvalidRepetitions`)
- Modify: `crates/application/src/session/export.rs` (`export_region`, tests)
- Modify: `crates/application/src/session/mod.rs` (dispatch)
- Modify: `crates/application/src/session/import.rs` (`finish` arm for `RegionExported`)
- Modify: `crates/application/src/fakes.rs` (`FakeMixExporter::{fail_on_call, discarded}`, `discard`)
- Modify: `apps/desktop/src/export.rs` (`OfflineMixExporter::discard` removes the file)

**Interfaces:**
- Consumes: Task 4 (`ExportJob.loop_region`, `FinalizeMode::Unity`), Task 5 (`Project::region`),
  Task 8 (`ProjectRepository::export_path`, `export_slug`).
- Produces:
  - `pub enum RegionExportKind { Mixdown, Stems }` — `Copy, PartialEq, Eq, Debug`
  - `pub struct RegionExportRequest { pub region: RegionId, pub kind: RegionExportKind, pub repetitions: u8, pub format: ExportFormat, pub mode: ExportMode, pub target_lufs: f64, pub ceiling_db: f64 }`
  - `Command::ExportRegion(Box<RegionExportRequest>)` — `kind() == "ExportRegion"`
  - `pub const MAX_REPETITIONS: u8 = 16`
  - `AppError::InvalidRepetitions(u8)` — outside 1…16
  - `JobKind::EXPORT_REGION = JobKind("export-region")`
  - `JobOutput::RegionExported { region: RegionId, paths: Vec<PathBuf> }`
  - `Event::RegionExported { region: RegionId, paths: Vec<PathBuf> }` (after `JobFinished`)
  - `MixExporter::discard(&self, path: &Path)` — removes a file this exporter wrote; errors are logged, not returned
  - `FakeMixExporter::fail_on_call(&self, n: usize)` (the n-th export, counting from 1, fails) and `discarded(&self) -> Vec<PathBuf>`
  - **(added, round 2)** `ExportJob.create_exclusive: bool` — the mechanism of the
    round-2 review note below. `export_region` sets it `true`; `export_mix` keeps `false`
    (the mix export overwrites the path the user chose in the save dialog, so it must
    keep working on an existing file).

- [ ] **Step 1: Write the failing tests**

Add to `crates/application/src/session/export.rs`:

```rust
#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;

    use infamous_domain::{
        BusId, CacheKey, Channels, ExportFormat, ExportMode, GraphSpec, RegionId, StemId, StemMix,
        StemSpec, TimeMap,
    };
    use infamous_dsp::FinalizeMode;
    use infamous_units::{FrameCount, SampleRate};

    use crate::command::{Command, CommandId, RegionExportKind, RegionExportRequest};
    use crate::error::AppError;
    use crate::event::Event;
    use crate::fakes::{FakeEngine, FakeJobRunner, FakeMixExporter, FakeProjectRepository, FakeStemImporter};
    use crate::pipeline::CommandHandler;
    use crate::session::SessionHandler;

    struct Rig {
        h: SessionHandler<FakeEngine>,
        runner: FakeJobRunner,
        exporter: FakeMixExporter,
        repo: FakeProjectRepository,
    }

    fn stem(id: u32, frames: u64) -> StemSpec {
        StemSpec {
            id: StemId(id),
            name: format!("stem{id}"),
            source: CacheKey(format!("k{id}")),
            channels: Channels::Mono,
            frames: FrameCount(frames),
            output: BusId::Master,
            mix: StemMix::default(),
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        }
    }

    /// Two stems (1 000 and 500 frames) and one region over frames 100..300.
    fn rig() -> Rig {
        let runner = FakeJobRunner::new();
        let exporter = FakeMixExporter::new();
        let repo = FakeProjectRepository::new();
        let mut h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(repo.clone()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()))
            .with_exporter(Arc::new(exporter.clone()));
        let mut spec = GraphSpec::new(SampleRate(48_000));
        spec.stems = vec![stem(1, 1_000), stem(2, 500)];
        run(&mut h, Command::LoadGraph(spec)).unwrap();
        run(&mut h, Command::AddRegion { start: FrameCount(100), end: FrameCount(300) }).unwrap();
        Rig { h, runner, exporter, repo }
    }

    fn run(h: &mut SessionHandler<FakeEngine>, c: Command) -> Result<Vec<Event>, AppError> {
        h.handle(CommandId(1), &c)
    }

    fn request(kind: RegionExportKind, repetitions: u8) -> Command {
        Command::ExportRegion(Box::new(RegionExportRequest {
            region: RegionId(1),
            kind,
            repetitions,
            format: ExportFormat::Float32,
            mode: ExportMode::Loudness,
            target_lufs: -14.0,
            ceiling_db: -1.0,
        }))
    }

    fn export(rig: &mut Rig, kind: RegionExportKind, repetitions: u8) -> Vec<Event> {
        run(&mut rig.h, request(kind, repetitions)).unwrap();
        let done = rig.runner.run_next().unwrap();
        run(&mut rig.h, Command::JobUpdate(done)).unwrap()
    }

    fn names(paths: &[PathBuf]) -> Vec<String> {
        paths.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn a_mixdown_renders_the_region_once_through_the_master() {
        let mut rig = rig();
        let events = export(&mut rig, RegionExportKind::Mixdown, 1);
        let jobs = rig.exporter.jobs();
        assert_eq!(jobs.len(), 1);
        assert_eq!((jobs[0].start, jobs[0].end), (FrameCount(100), FrameCount(300)));
        assert_eq!(jobs[0].loop_region, None);
        assert_eq!(jobs[0].mode, FinalizeMode::Loudness);
        assert_eq!(jobs[0].spec.stems.len(), 2);
        assert!(names(&[jobs[0].path.clone()])[0].ends_with("region-1.wav"));
        assert!(events.iter().any(|e| matches!(e, Event::RegionExported { region: RegionId(1), paths } if paths.len() == 1)));
    }

    #[test]
    fn repetitions_loop_the_region_in_one_render() {
        let mut rig = rig();
        export(&mut rig, RegionExportKind::Mixdown, 4);
        let job = &rig.exporter.jobs()[0];
        assert_eq!((job.start, job.end), (FrameCount(100), FrameCount(900)));
        let looped = job.loop_region.unwrap();
        assert_eq!((looped.start(), looped.end()), (FrameCount(100), FrameCount(300)));
    }

    #[test]
    fn stems_export_one_file_per_ticked_stem_without_the_master() {
        let mut rig = rig();
        run(&mut rig.h, Command::SetRegionStems { region: RegionId(1), stems: BTreeSet::from([StemId(2)]) }).unwrap();
        export(&mut rig, RegionExportKind::Stems, 1);
        let jobs = rig.exporter.jobs();
        assert_eq!(jobs.len(), 1);
        let only: Vec<StemId> = jobs[0].spec.stems.iter().map(|s| s.id).collect();
        assert_eq!(only, vec![StemId(2)]);
        assert!(jobs[0].spec.master.slots.is_empty());
        assert!(!jobs[0].spec.master.safety_limiter);
        assert_eq!(jobs[0].mode, FinalizeMode::Unity);
        assert!(names(&[jobs[0].path.clone()])[0].ends_with("region-1-stem2.wav"));
    }

    #[test]
    fn an_empty_stem_set_exports_every_prepared_stem() {
        let mut rig = rig();
        let events = export(&mut rig, RegionExportKind::Stems, 1);
        assert_eq!(rig.exporter.jobs().len(), 2);
        assert!(events.iter().any(|e| matches!(e, Event::RegionExported { paths, .. } if paths.len() == 2)));
    }

    #[test]
    fn a_failed_stem_removes_the_files_already_written() {
        let mut rig = rig();
        rig.exporter.fail_on_call(2);
        run(&mut rig.h, request(RegionExportKind::Stems, 1)).unwrap();
        let failed = rig.runner.run_next().unwrap();
        let events = run(&mut rig.h, Command::JobUpdate(failed)).unwrap();
        assert!(events.iter().any(|e| matches!(e, Event::JobFailed { .. })));
        let written = rig.exporter.jobs();
        assert_eq!(rig.exporter.discarded(), vec![written[0].path.clone()]);
    }

    #[test]
    fn a_taken_name_is_not_overwritten() {
        let mut rig = rig();
        let first = export(&mut rig, RegionExportKind::Mixdown, 1);
        let first_path = first.iter().find_map(|e| match e {
            Event::RegionExported { paths, .. } => Some(paths[0].clone()),
            _ => None,
        }).unwrap();
        rig.repo.take_export(&first_path.file_name().unwrap().to_string_lossy());
        export(&mut rig, RegionExportKind::Mixdown, 1);
        let second = rig.exporter.jobs()[1].path.clone();
        assert_ne!(second, first_path);
        assert!(names(&[second])[0].ends_with("region-1-2.wav"));
    }

    #[test]
    fn a_region_past_the_end_still_exports() {
        let mut rig = rig();
        run(&mut rig.h, Command::AddRegion { start: FrameCount(400), end: FrameCount(1_000) }).unwrap();
        run(&mut rig.h, Command::RemoveStem(StemId(1))).unwrap();
        // The project is now 500 frames long; region 2 reaches 1 000 and renders silence there.
        let req = Command::ExportRegion(Box::new(RegionExportRequest {
            region: RegionId(2),
            kind: RegionExportKind::Mixdown,
            repetitions: 1,
            format: ExportFormat::Float32,
            mode: ExportMode::Peak,
            target_lufs: -14.0,
            ceiling_db: -1.0,
        }));
        run(&mut rig.h, req).unwrap();
        let done = rig.runner.run_next().unwrap();
        run(&mut rig.h, Command::JobUpdate(done)).unwrap();
        assert_eq!(rig.exporter.jobs()[0].end, FrameCount(1_000));
    }

    #[test]
    fn bad_requests_are_refused_before_a_job_starts() {
        let mut rig = rig();
        assert_eq!(run(&mut rig.h, request(RegionExportKind::Mixdown, 0)), Err(AppError::InvalidRepetitions(0)));
        assert_eq!(run(&mut rig.h, request(RegionExportKind::Mixdown, 17)), Err(AppError::InvalidRepetitions(17)));
        run(&mut rig.h, Command::RemoveRegion(RegionId(1))).unwrap();
        assert!(matches!(run(&mut rig.h, request(RegionExportKind::Mixdown, 1)), Err(AppError::Project(_))));
        assert!(rig.runner.pending_kinds().is_empty());
    }
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-application --features fakes session::export`
Expected: FAIL to compile — `RegionExportRequest`, `Command::ExportRegion`, `fail_on_call` not found.

- [ ] **Step 3: Implement**

`command.rs`: the two types and the variant, documented; `pub const MAX_REPETITIONS: u8 = 16;`
re-exported from `lib.rs` with the types.

`job_ports.rs`: the kind, the output, and in `MixExporter`:

```rust
    /// Removes a file this exporter wrote, after a later file of the same job failed.
    /// A failure to remove is logged by the adapter, not returned.
    fn discard(&self, path: &Path);
```

`session/export.rs` — factor the `ExportJob` construction of `export_mix` into
`fn export_job(&self, spec: GraphSpec, start, end, loop_region, path, format, mode, target_lufs, ceiling_db) -> Result<ExportJob, AppError>`
(it reads `self.repository.cache_dir()`), keep `export_mix` behaving exactly as before, and add:

```rust
    /// Renders one region in the background: a mixdown, or one file per stem.
    pub(super) fn export_region(&mut self, request: &RegionExportRequest) -> Result<Vec<Event>, AppError> {
        if !(1..=MAX_REPETITIONS).contains(&request.repetitions) {
            return Err(AppError::InvalidRepetitions(request.repetitions));
        }
        let exporter = self.exporter.clone().ok_or(AppError::Port {
            port: "MixExporter",
            message: "no exporter is configured".into(),
        })?;
        let mut project = self.project.clone().ok_or(AppError::NoProject)?;
        let region = project
            .region(request.region)
            .cloned()
            .ok_or(ProjectError::UnknownRegion(request.region))?;
        self.capture_states(&mut project);
        let full = project.graph();
        if full.stems.is_empty() {
            return Err(AppError::NothingToExport);
        }
        let start = region.span.start();
        let length = region.span.len();
        let end = FrameCount(
            start.0.saturating_add(length.saturating_mul(u64::from(request.repetitions))),
        );
        let looped = (request.repetitions > 1)
            .then(|| LoopRegion::new(start, region.span.end()))
            .transpose()
            .map_err(|_| AppError::NothingToExport)?;
        let format = match request.format {
            ExportFormat::Float32 => OutputFormat::Float32,
            ExportFormat::Pcm24 => OutputFormat::Pcm24,
        };
        let base = format!("{} {}", project.name().as_str(), region.name.as_str());
        let mut jobs = Vec::new();
        match request.kind {
            RegionExportKind::Mixdown => {
                let path = self.repository.export_path(&export_slug(&base), "wav")?;
                let mode = match request.mode {
                    ExportMode::Loudness => FinalizeMode::Loudness,
                    ExportMode::Peak => FinalizeMode::Peak,
                };
                jobs.push(self.export_job(full, start, end, looped, path, format, mode, request.target_lufs, request.ceiling_db)?);
            }
            RegionExportKind::Stems => {
                let mut slugs = BTreeSet::new();
                for stem in full.stems.iter().filter(|s| region.stems.is_empty() || region.stems.contains(&s.id)) {
                    let mut slug = export_slug(&format!("{base} {}", stem.name));
                    if !slugs.insert(slug.clone()) {
                        slug = format!("{slug}-{}", stem.id.0);
                        slugs.insert(slug.clone());
                    }
                    let mut one = full.clone();
                    one.stems.retain(|s| s.id == stem.id);
                    one.master.slots.clear();
                    one.master.safety_limiter = false;
                    let path = self.repository.export_path(&slug, "wav")?;
                    jobs.push(self.export_job(one, start, end, looped, path, format, FinalizeMode::Unity, request.target_lufs, request.ceiling_db)?);
                }
                if jobs.is_empty() {
                    return Err(AppError::NothingToExport);
                }
            }
        }
        let id = region.id;
        let count = jobs.len() as f32;
        let spec = JobSpec {
            kind: JobKind::EXPORT_REGION,
            label: format!("Export {}", region.name.as_str()),
            run: Box::new(move |ctx| {
                let mut written: Vec<PathBuf> = Vec::new();
                for (n, job) in jobs.iter().enumerate() {
                    let base = n as f32 / count;
                    let result = exporter.export(job, ctx.cancel(), &mut |f| ctx.report(base + f / count));
                    if let Err(error) = result {
                        for path in &written {
                            exporter.discard(path);
                        }
                        return Err(JobFailure(format!("{}: {error}", job.path.display())));
                    }
                    written.push(job.path.clone());
                }
                Ok(JobOutput::RegionExported { region: id, paths: written })
            }),
        };
        Ok(vec![self.start(spec)?])
    }
```

`clippy::too_many_arguments` fires on `export_job`: pass a small private struct
`JobSettings { format, mode, target_lufs, ceiling_db, create_exclusive }` instead of four of
the arguments (the `create_exclusive` flag rides along to keep the argument count inside the
lint's limit), or allow the lint on that one function with a comment saying why.

`session/import.rs` `finish`:
`JobOutput::RegionExported { region, paths } => Ok(vec![Event::JobFinished(id), Event::RegionExported { region: *region, paths: paths.clone() }]),`

`FakeMixExporter`: a call counter, `fail_on_call`, a `discarded` list; `export` fails on the chosen
call **without** recording the job (it was not written). `discard` pushes the path.

`apps/desktop/src/export.rs`:

```rust
    fn discard(&self, path: &Path) {
        if let Err(error) = std::fs::remove_file(path) {
            tracing::warn!(path = %path.display(), %error, "could not remove a partial export");
        }
    }
```

> **Review note (round 2)** — Two things the step above does not cover:
> - **`export_path` is check-then-use.** The repository hands out a free name, but "the job never
>   overwrites a file" only holds at that instant: a file can appear at the returned path before the
>   job writes it. The export job must therefore create the **final** file exclusively (e.g.
>   `OpenOptions::new().create_new(true)`), not write a temp file and `rename` over the target —
>   `rename` silently clobbers a file that appeared meanwhile. (`MixExporter::discard` still removes
>   this job's own partial file on a later failure.)
> - **The fake `export_path` (`crates/application/src/fakes.rs`) is too weak for Review Focus 5.**
>   It records no call in `calls` and ignores the failure-injection lever (`self.failure`), so "the
>   export folder is not writable" cannot be tested through it as written. Task 9 must either make
>   the fake's `export_path` consult `self.failure` (like the other repository methods) or add its
>   own failing-repository wrapper around the port to cover that case.
>
> **Resolved in the same commit.**
> - The exclusive claim rides on the new `ExportJob.create_exclusive` flag: `export_region`
>   sets it, and `OfflineMixExporter` (the only real `MixExporter`) claims the **final**
>   path with `OpenOptions::create_new(true)` before the render, releasing the claim again
>   when the render fails or is cancelled (the `WavFileFactory`'s temp+rename still
>   publishes atomically *over the name this job owns*). `ExportMix` keeps `false` and its
>   old overwrite behaviour. Tests: `session::export::tests::
>   a_region_export_claims_its_file_exclusively` and
>   `a_file_that_appeared_at_an_exclusive_export_path_is_not_clobbered` (desktop adapter,
>   with a real file on disk).
> - The fake's `export_path` now consults `self.failure`, still recording no call. Tests:
>   `fakes::export_path_tests::a_failing_repository_hands_out_no_export_path` and
>   `session::export::tests::an_unwritable_exports_folder_is_reported_before_a_job_starts`
>   (the command fails naming the path before any job starts).

> **Review note (round 7)** — The repetition span `end = start + N · len`
> (`crates/application/src/session/export.rs:165-169`) is computed with
> `saturating_mul`/`saturating_add`, so a hand-edited `project.json` region with
> `end = u64::MAX` renders 16 repetitions until the disk fills or the user cancels. The
> blast is bounded: a hound write error fails the job naming the path, the `.part` file
> and the exclusive claim are cleaned, and `CancelJob` works. **Decision needed (low
> urgency):** reject the overflow with a typed error at command time, or clamp region
> spans when the project is loaded.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-application --features fakes && cargo test -p infamous-desktop --no-default-features`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/application apps/desktop
git commit -m "feat(application): export a region as a mixdown or as stems, repeated up to 16 times"
```
