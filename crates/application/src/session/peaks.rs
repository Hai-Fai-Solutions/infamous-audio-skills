//! The peaks job: one per cache entry, started when a stem becomes ready (spec section 4).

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
    /// cache folder, no prepared audio, or the key was already asked for in this epoch.
    ///
    /// The job owns everything it needs — the store, the folder and the key — so it only
    /// ever runs on a worker thread; the key is the `CacheKey`, not the `StemId`, so an
    /// undo that brings a stem back finds the peaks of its cache entry again.
    pub(super) fn request_peaks(&mut self, stem: StemId) -> Option<Event> {
        let store = self.peaks.clone()?;
        let project = self.project.as_ref()?;
        let entry = project.stem(stem)?;
        let key = entry.prepared.as_ref()?.key.clone();
        let label = format!("Waveform {}", entry.name);
        if self.peaks_requested.contains(&key) {
            // One job per cache entry: two stems sharing a file, or `StemReady` after
            // `StemAdded`, must not build the same peaks twice.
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
                    .map(|peaks| JobOutput::Peaks {
                        key: job_key.clone(),
                        peaks: Arc::new(peaks),
                    })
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;

    use infamous_domain::{CacheKey, Project, ProjectName, StemSource};
    use infamous_units::SampleRate;

    use crate::command::{Command, CommandId};
    use crate::error::AppError;
    use crate::event::Event;
    use crate::fakes::{
        FakeEngine, FakeJobRunner, FakePeakStore, FakeProjectRepository, FakeStemImporter,
    };
    use crate::job_ports::JobKind;
    use crate::pipeline::CommandHandler;
    use crate::session::SessionHandler;
    use crate::storage_ports::OpenedProject;

    struct Rig {
        h: SessionHandler<FakeEngine>,
        runner: FakeJobRunner,
        store: FakePeakStore,
        repo: FakeProjectRepository,
        importer: FakeStemImporter,
    }

    fn rig() -> Rig {
        let runner = FakeJobRunner::new();
        let store = FakePeakStore::new();
        let repo = FakeProjectRepository::new();
        let importer = FakeStemImporter::new();
        let mut h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(repo.clone()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(importer.clone()))
            .with_peaks(Arc::new(store.clone()));
        run(
            &mut h,
            Command::NewProject {
                name: ProjectName::new("Song").unwrap(),
                parent: PathBuf::from("/music"),
                sample_rate: SampleRate(48_000),
            },
        )
        .unwrap();
        Rig {
            h,
            runner,
            store,
            repo,
            importer,
        }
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
        run(
            &mut rig.h,
            Command::ImportStems(vec![PathBuf::from(format!("/in/{name}.wav"))]),
        )
        .unwrap();
        finish_next(rig);
    }

    #[test]
    fn an_imported_stem_gets_a_peaks_job_and_its_peaks() {
        let mut rig = rig();
        import(&mut rig, "kick");
        assert_eq!(rig.runner.pending_kinds(), vec![JobKind::PEAKS]);
        assert_eq!(
            rig.runner.pending_labels(),
            vec!["Waveform kick".to_owned()]
        );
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
        run(
            &mut rig.h,
            Command::CloseProject {
                discard_changes: true,
            },
        )
        .unwrap();
        // Closing bumps the epoch: the keys the closed project asked for must go with it,
        // or the next project in this session would be denied them.
        assert!(rig.h.peaks_requested.is_empty());
        let events = finish_next(&mut rig);
        assert!(
            events.is_empty(),
            "a result from an older epoch is dropped: {events:?}"
        );
    }

    #[test]
    fn without_a_store_no_peaks_job_is_started() {
        let runner = FakeJobRunner::new();
        let mut h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(FakeProjectRepository::new()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()));
        run(
            &mut h,
            Command::NewProject {
                name: ProjectName::new("Song").unwrap(),
                parent: PathBuf::from("/music"),
                sample_rate: SampleRate(48_000),
            },
        )
        .unwrap();
        run(
            &mut h,
            Command::ImportStems(vec![PathBuf::from("/in/kick.wav")]),
        )
        .unwrap();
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
                StemSource {
                    audio_file: Some("audio/kick.wav".into()),
                    content_hash: None,
                },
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
        run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: false,
            },
        )
        .unwrap();
        assert_eq!(runner.pending_kinds(), vec![JobKind::PREPARE_STEM]);
        let prepared = runner.run_next().unwrap();
        run(&mut h, Command::JobUpdate(prepared)).unwrap();
        assert_eq!(runner.pending_kinds(), vec![JobKind::PEAKS]);
    }

    /// Opening bumps the epoch, so the keys the previous project asked for go with it.
    /// Without that clear the opened project's stem — whose audio decodes to a key the
    /// predecessor already used — would be denied its peaks job in silence: no waveform,
    /// no error, no failing test.
    #[test]
    fn an_unprepared_stem_of_a_newly_opened_project_gets_its_peaks_job() {
        let mut rig = rig();
        // The session already asked for key-kick: one import of kick.wav into the project
        // that is open now, and its peaks job ran.
        import(&mut rig, "kick");
        assert_eq!(rig.runner.pending_kinds(), vec![JobKind::PEAKS]);
        finish_next(&mut rig);
        run(&mut rig.h, Command::SaveProject).unwrap();
        // The project that opens next holds the same file, unprepared: preparing it asks
        // for the same cache key the previous project already asked for.
        let mut project = Project::new(ProjectName::new("Old").unwrap(), SampleRate(48_000));
        project
            .add_stem(
                "kick".into(),
                StemSource {
                    audio_file: Some("audio/kick.wav".into()),
                    content_hash: None,
                },
            )
            .unwrap();
        rig.repo.will_open(OpenedProject {
            project,
            path: PathBuf::from("/music/Old.infamous"),
            read_only: false,
            autosave_newer: false,
        });
        run(
            &mut rig.h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: false,
            },
        )
        .unwrap();
        assert_eq!(rig.runner.pending_kinds(), vec![JobKind::PREPARE_STEM]);
        let prepared = rig.runner.run_next().unwrap();
        run(&mut rig.h, Command::JobUpdate(prepared)).unwrap();
        assert_eq!(
            rig.runner.pending_kinds(),
            vec![JobKind::PEAKS],
            "the key the previous project asked for must not deny this one"
        );
    }

    /// `LoadGraph` bumps the epoch too: the keys of the project it replaces go with it,
    /// or the graph project would silently never get a waveform for a key it shares with
    /// its predecessor.
    #[test]
    fn load_graph_forgets_the_peaks_keys_of_the_project_it_replaces() {
        let mut rig = rig();
        import(&mut rig, "kick");
        finish_next(&mut rig); // key-kick was requested for the project that is open now
        run(&mut rig.h, Command::SaveProject).unwrap(); // the import made it dirty
        let spec = rig.h.project().unwrap().graph();
        run(&mut rig.h, Command::LoadGraph(spec)).unwrap();
        // The graph plays key-kick as well; the same file imports into it again.
        import(&mut rig, "kick");
        assert_eq!(
            rig.runner.pending_kinds(),
            vec![JobKind::PEAKS],
            "the replaced project's key must not deny the graph project's peaks"
        );
    }

    /// One job per cache entry, not per stem: two files that prepare to the same key get
    /// one peaks job, even though their display names differ.
    #[test]
    fn two_names_sharing_one_cache_key_get_one_peaks_job() {
        let mut rig = rig();
        rig.importer.key_for("kick", "key-shared");
        rig.importer.key_for("snare", "key-shared");
        import(&mut rig, "kick");
        assert_eq!(rig.runner.pending_kinds(), vec![JobKind::PEAKS]);
        finish_next(&mut rig); // the peaks of key-shared are built
        import(&mut rig, "snare");
        assert!(
            rig.runner.pending_kinds().is_empty(),
            "a second name for the same cache entry must not start a second job"
        );
    }
}
