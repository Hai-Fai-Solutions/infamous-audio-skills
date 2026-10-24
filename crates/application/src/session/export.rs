//! Exporting the mix.
//!
//! The export never blocks the session (spec S12): the command takes a snapshot of the
//! graph and hands it to a job, and the result comes back later as a job event.
//!
//! The snapshot holds the live state of the plugins, so the file sounds like what is
//! playing. The job owns its data — a graph, paths and numbers — and nothing of the open
//! project crosses into the worker thread: the exporter builds its own offline engine
//! there, and its plugin instances live and die on that thread.

use std::collections::BTreeSet;
use std::path::PathBuf;

use infamous_domain::{ExportFormat, ExportMode, GraphSpec, LoopRegion, ProjectError};
use infamous_dsp::FinalizeMode;
use infamous_units::FrameCount;

use super::SessionHandler;
use crate::command::{ExportRequest, MAX_REPETITIONS, RegionExportKind, RegionExportRequest};
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::job_ports::{ExportJob, JobFailure, JobKind, JobOutput, JobSpec};
use crate::render_mix::OutputFormat;
use crate::storage_ports::export_slug;

/// The block size the export renders in.
const EXPORT_BLOCK_FRAMES: u32 = 1_024;

/// The settings one file of an export is rendered with.
struct JobSettings {
    format: OutputFormat,
    mode: FinalizeMode,
    target_lufs: f64,
    ceiling_db: f64,
    create_exclusive: bool,
}

impl<E: AudioEngine> SessionHandler<E> {
    /// The [`ExportJob`] for one file of an export.
    ///
    /// With `settings.create_exclusive` the job claims the final file's name when the
    /// render starts, so a file that appeared at the path after the repository handed
    /// the name out fails the export instead of being clobbered.
    fn export_job(
        &self,
        spec: GraphSpec,
        start: FrameCount,
        end: FrameCount,
        loop_region: Option<LoopRegion>,
        path: PathBuf,
        settings: &JobSettings,
    ) -> Result<ExportJob, AppError> {
        Ok(ExportJob {
            spec,
            cache_dir: self.repository.cache_dir()?,
            start,
            end,
            path,
            format: settings.format,
            mode: settings.mode,
            target_lufs: settings.target_lufs,
            ceiling_db: settings.ceiling_db,
            block_frames: EXPORT_BLOCK_FRAMES,
            loop_region,
            create_exclusive: settings.create_exclusive,
        })
    }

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
        let settings = JobSettings {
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
            // A plain mix export overwrites the path the user chose in the save dialog.
            create_exclusive: false,
        };
        let job = self.export_job(
            spec,
            FrameCount(0),
            end,
            None,
            request.path.clone(),
            &settings,
        )?;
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

    /// Renders one region in the background: a mixdown, or one file per stem.
    ///
    /// Repetitions are one continuous render: `end` is stretched to `start + N · len`
    /// and the voices loop over the region, so effect tails carry across the joins
    /// (Task 4). A region that reaches past the project end renders silence there.
    ///
    /// Every file is created exclusively by the job (see [`ExportJob::create_exclusive`]):
    /// the name `export_path` handed out can be taken in the meantime, and a taken name
    /// must fail this export, not overwrite the file that took it. When one file of the
    /// job fails, the files already written by the job are discarded and the job fails
    /// naming the path.
    pub(super) fn export_region(
        &mut self,
        request: &RegionExportRequest,
    ) -> Result<Vec<Event>, AppError> {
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
        // The live state of the plugins is captured first: the files hold what is audible.
        self.capture_states(&mut project);
        let full = project.graph();
        if full.stems.is_empty() {
            return Err(AppError::NothingToExport);
        }
        let start = region.span.start();
        let length = region.span.len();
        let end = FrameCount(
            start
                .0
                .saturating_add(length.saturating_mul(u64::from(request.repetitions))),
        );
        // More than one repetition loops the voices over the region inside the one
        // continuous render, so the joins carry the effect tails.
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
                let settings = JobSettings {
                    format,
                    mode,
                    target_lufs: request.target_lufs,
                    ceiling_db: request.ceiling_db,
                    create_exclusive: true,
                };
                jobs.push(self.export_job(full, start, end, looped, path, &settings)?);
            }
            RegionExportKind::Stems => {
                // Two stems whose names slugify the same get the stem id appended, and a
                // counter appended to that until the name is truly free — the suffix can
                // itself land on a slug another stem already owns (`"chorus 3"` next to a
                // second `"chorus"` slugs to the same `…-chorus-3`), so the job never
                // writes one file twice (round 7 review).
                let mut slugs = BTreeSet::new();
                for stem in full
                    .stems
                    .iter()
                    .filter(|s| region.stems.is_empty() || region.stems.contains(&s.id))
                {
                    let natural = export_slug(&format!("{base} {}", stem.name));
                    let mut slug = natural.clone();
                    let mut n = 0_u32;
                    while !slugs.insert(slug.clone()) {
                        n += 1;
                        slug = if n == 1 {
                            format!("{natural}-{}", stem.id.0)
                        } else {
                            format!("{natural}-{}-{n}", stem.id.0)
                        };
                    }
                    let path = self.repository.export_path(&slug, "wav")?;
                    // One graph per stem: only that stem, its own chain and fader, and
                    // no master section — finalised at unity so the files line up when
                    // stacked (W10).
                    let mut one = full.clone();
                    one.stems.retain(|s| s.id == stem.id);
                    one.master.slots.clear();
                    one.master.safety_limiter = false;
                    let settings = JobSettings {
                        format,
                        mode: FinalizeMode::Unity,
                        target_lufs: request.target_lufs,
                        ceiling_db: request.ceiling_db,
                        create_exclusive: true,
                    };
                    jobs.push(self.export_job(one, start, end, looped, path, &settings)?);
                }
                if jobs.is_empty() {
                    return Err(AppError::NothingToExport);
                }
            }
        }
        let id = region.id;
        let count = jobs.len() as f32;
        let label = format!("Export {}", region.name.as_str());
        // The job owns everything it needs: the session never crosses into the worker
        // thread.
        let spec = JobSpec {
            kind: JobKind::EXPORT_REGION,
            label,
            run: Box::new(move |ctx| {
                let mut written: Vec<PathBuf> = Vec::new();
                for (n, job) in jobs.iter().enumerate() {
                    let base = n as f32 / count;
                    let result =
                        exporter.export(job, ctx.cancel(), &mut |f| ctx.report(base + f / count));
                    if let Err(error) = result {
                        // One file failed: the files this job already wrote are
                        // discarded, so a stems export never leaves half of itself
                        // behind.
                        for path in &written {
                            exporter.discard(path);
                        }
                        return Err(JobFailure(format!("{}: {error}", job.path.display())));
                    }
                    written.push(job.path.clone());
                }
                Ok(JobOutput::RegionExported {
                    region: id,
                    paths: written,
                })
            }),
        };
        Ok(vec![self.start(spec)?])
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::Arc;

    use infamous_domain::{
        BusId, CacheKey, Channels, EffectKind, EffectSlot, ExportFormat, ExportMode, GraphSpec,
        RegionId, SlotId, StemId, StemMix, StemSpec, TimeMap,
    };
    use infamous_dsp::FinalizeMode;
    use infamous_units::{FrameCount, SampleRate};

    use crate::command::{Command, CommandId, RegionExportKind, RegionExportRequest};
    use crate::error::AppError;
    use crate::event::Event;
    use crate::fakes::{
        FakeEngine, FakeJobRunner, FakeMixExporter, FakeProjectRepository, FakeStemImporter,
    };
    use crate::pipeline::CommandHandler;
    use crate::session::SessionHandler;
    use crate::storage_ports::StorageError;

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

    /// A stem called `name` (there is no stem-name uniqueness rule).
    fn named(id: u32, name: &str) -> StemSpec {
        StemSpec {
            name: name.to_owned(),
            ..stem(id, 500)
        }
    }

    /// Two stems (1 000 and 500 frames) and one region over frames 100..300.
    fn rig() -> Rig {
        rig_with(vec![stem(1, 1_000), stem(2, 500)])
    }

    /// `stems` in the graph and one region over frames 100..300. The master chain holds
    /// one effect, so "the mixdown renders through the master, the stems do not" is
    /// observable (round 7 review).
    fn rig_with(stems: Vec<StemSpec>) -> Rig {
        let runner = FakeJobRunner::new();
        let exporter = FakeMixExporter::new();
        let repo = FakeProjectRepository::new();
        let mut h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(repo.clone()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()))
            .with_exporter(Arc::new(exporter.clone()));
        let mut spec = GraphSpec::new(SampleRate(48_000));
        spec.stems = stems;
        spec.master.slots = vec![EffectSlot {
            id: SlotId(90),
            kind: EffectKind("gain".into()),
            bypassed: false,
            params: BTreeMap::new(),
            state: None,
        }];
        run(&mut h, Command::LoadGraph(spec)).unwrap();
        run(
            &mut h,
            Command::AddRegion {
                start: FrameCount(100),
                end: FrameCount(300),
            },
        )
        .unwrap();
        Rig {
            h,
            runner,
            exporter,
            repo,
        }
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
        paths
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_mixdown_renders_the_region_once_through_the_master() {
        let mut rig = rig();
        let events = export(&mut rig, RegionExportKind::Mixdown, 1);
        let jobs = rig.exporter.jobs();
        assert_eq!(jobs.len(), 1);
        assert_eq!(
            (jobs[0].start, jobs[0].end),
            (FrameCount(100), FrameCount(300))
        );
        assert_eq!(jobs[0].loop_region, None);
        assert_eq!(jobs[0].mode, FinalizeMode::Loudness);
        assert_eq!(jobs[0].spec.stems.len(), 2);
        // The mixdown renders through the master chain, safety limiter included (spec §7).
        // A copy of the stems branch (clear the slots, drop the limiter) must fail here.
        assert_eq!(
            jobs[0].spec.master.slots.len(),
            1,
            "the master chain must survive into a mixdown"
        );
        assert!(jobs[0].spec.master.safety_limiter);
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
        assert_eq!(
            (looped.start(), looped.end()),
            (FrameCount(100), FrameCount(300))
        );
    }

    #[test]
    fn stems_export_one_file_per_ticked_stem_without_the_master() {
        let mut rig = rig();
        run(
            &mut rig.h,
            Command::SetRegionStems {
                region: RegionId(1),
                stems: BTreeSet::from([StemId(2)]),
            },
        )
        .unwrap();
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
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::RegionExported { paths, .. } if paths.len() == 2))
        );
    }

    /// Legal data (there is no stem-name uniqueness rule): `"chorus 3"` slugs to
    /// `…-chorus-3`, exactly the suffix the second `"chorus"` earns for its stem id —
    /// and the suffixed slug is kept even though the first stem already owns it. Two
    /// stems handed the same path would both claim it exclusively and fail the whole
    /// export (round 7 review).
    #[test]
    fn stems_whose_names_collide_all_get_distinct_paths() {
        let mut rig = rig_with(vec![
            named(1, "chorus 3"),
            named(2, "chorus"),
            named(3, "chorus"),
        ]);
        export(&mut rig, RegionExportKind::Stems, 1);
        let jobs = rig.exporter.jobs();
        assert_eq!(jobs.len(), 3);
        let paths: BTreeSet<PathBuf> = jobs.iter().map(|j| j.path.clone()).collect();
        assert_eq!(
            paths.len(),
            3,
            "two stems were handed the same path: {paths:?}"
        );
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
        assert_eq!(written.len(), 1, "the failed export was not written");
        assert_eq!(rig.exporter.discarded(), vec![written[0].path.clone()]);
    }

    #[test]
    fn a_taken_name_is_not_overwritten() {
        let mut rig = rig();
        let first = export(&mut rig, RegionExportKind::Mixdown, 1);
        let first_path = first
            .iter()
            .find_map(|e| match e {
                Event::RegionExported { paths, .. } => Some(paths[0].clone()),
                _ => None,
            })
            .unwrap();
        rig.repo
            .take_export(&first_path.file_name().unwrap().to_string_lossy());
        export(&mut rig, RegionExportKind::Mixdown, 1);
        let second = rig.exporter.jobs()[1].path.clone();
        assert_ne!(second, first_path);
        assert!(names(&[second])[0].ends_with("region-1-2.wav"));
    }

    /// `export_path` only holds the name free at hand-out time: the final file is created
    /// exclusively by the job, so a file that appeared at the path in the meantime fails
    /// the export instead of being clobbered (review note, round 2).
    #[test]
    fn a_region_export_claims_its_file_exclusively() {
        let mut rig = rig();
        export(&mut rig, RegionExportKind::Mixdown, 1);
        assert!(rig.exporter.jobs()[0].create_exclusive);
    }

    /// An export renders in the background and records no undo step of its own:
    /// undo goes straight past it to the region edit (round 7 review).
    #[test]
    fn an_export_records_no_undo_step() {
        let mut rig = rig();
        export(&mut rig, RegionExportKind::Mixdown, 1);
        run(&mut rig.h, Command::Undo).unwrap();
        assert!(matches!(
            run(&mut rig.h, request(RegionExportKind::Mixdown, 1)),
            Err(AppError::Project(_))
        ));
    }

    /// The export folder is not writable: `export_path` fails and the command reports it
    /// naming the path, before any job starts (review focus 5).
    #[test]
    fn an_unwritable_exports_folder_is_reported_before_a_job_starts() {
        let mut rig = rig();
        rig.repo.fail_with(StorageError::Io {
            path: PathBuf::from("/project/exports"),
            reason: "permission denied".into(),
        });
        let error = run(&mut rig.h, request(RegionExportKind::Mixdown, 1)).unwrap_err();
        assert!(matches!(
            error,
            AppError::Storage(StorageError::Io { path, reason })
                if path == Path::new("/project/exports") && reason == "permission denied"
        ));
        assert!(rig.runner.pending_kinds().is_empty());
    }

    #[test]
    fn a_region_past_the_end_still_exports() {
        let mut rig = rig();
        run(
            &mut rig.h,
            Command::AddRegion {
                start: FrameCount(400),
                end: FrameCount(1_000),
            },
        )
        .unwrap();
        run(&mut rig.h, Command::RemoveStem(StemId(1))).unwrap();
        // The project is now 500 frames long; region 2 reaches 1 000 and renders silence
        // there.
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
        assert_eq!(
            run(&mut rig.h, request(RegionExportKind::Mixdown, 0)),
            Err(AppError::InvalidRepetitions(0))
        );
        assert_eq!(
            run(&mut rig.h, request(RegionExportKind::Mixdown, 17)),
            Err(AppError::InvalidRepetitions(17))
        );
        run(&mut rig.h, Command::RemoveRegion(RegionId(1))).unwrap();
        assert!(matches!(
            run(&mut rig.h, request(RegionExportKind::Mixdown, 1)),
            Err(AppError::Project(_))
        ));
        assert!(rig.runner.pending_kinds().is_empty());
    }
}
