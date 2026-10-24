//! The session: the open project, the engine and everything that edits them.
//!
//! One handler owns the [`Project`] (the source of truth, spec S1) and keeps the engine in step
//! with it. Later tasks add the undo history, effects, the project lifecycle, jobs and export as
//! sibling modules.

mod effects;
mod export;
mod history;
mod import;
mod legacy;
mod lifecycle;
mod mix;
mod peaks;
mod regions;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use infamous_domain::{CacheKey, Project, RegionId, StemId};

use crate::command::{Command, CommandId};
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::history::History;
use crate::job_ports::{JobId, JobKind, JobRunner, MixExporter, StemImporter};
use crate::legacy_ports::LegacyScanner;
use crate::peak_ports::PeakStore;
use crate::pipeline::CommandHandler;
use crate::ports::PortError;
use crate::storage_ports::{
    CacheLocation, OpenMode, OpenedProject, ProjectRepository, StorageError,
};

/// Holds the open project and drives the engine.
pub struct SessionHandler<E> {
    engine: E,
    project: Option<Project>,
    history: History,
    /// The storage the project folder lives in.
    repository: Box<dyn ProjectRepository>,
    /// Where the source store finds the audio of the open project.
    cache: Option<Arc<dyn CacheLocation>>,
    /// The folder of the open project; `None` for an anonymous project.
    path: Option<PathBuf>,
    /// The project as it was last written; `None` when it was never written.
    saved: Option<Project>,
    /// Whether the open project may not be written.
    read_only: bool,
    /// Whether the last command saw unsaved changes.
    last_dirty: bool,
    /// The runner that runs the background jobs.
    jobs: Option<Rc<dyn JobRunner>>,
    /// The importer that copies files into the project folder.
    importer: Option<Arc<dyn StemImporter>>,
    /// The exporter that renders the mix to a file.
    exporter: Option<Arc<dyn MixExporter>>,
    /// The store that loads and builds the waveform peaks of a cache entry.
    peaks: Option<Arc<dyn PeakStore>>,
    /// The cache keys a peaks job was already started for, in the current epoch: one job
    /// per cache entry, however many stems point at it.
    peaks_requested: HashSet<CacheKey>,
    /// The scanner that looks at an old project folder.
    legacy: Option<Box<dyn LegacyScanner>>,
    /// Bumped by every open and close; a job result from an older epoch is dropped.
    epoch: u64,
    /// The jobs that are running, and the epoch they belong to.
    in_flight: HashMap<JobId, InFlight>,
    /// The regions of a legacy import that wait for a stem, by the old file name.
    legacy_region_stems: HashMap<String, Vec<RegionId>>,
    /// The file name each running import job copies.
    import_files: HashMap<JobId, String>,
    /// The audio files of the stems that were removed from the open project.
    ///
    /// The files stay in the project folder as long as an undo can bring the stem back.
    /// When the project is left behind, the files that are not needed any more are removed.
    removed_audio: BTreeSet<String>,
}

/// A job that is running.
struct InFlight {
    /// The epoch the job was started in.
    epoch: u64,
    /// What the user sees while it runs.
    label: String,
    /// What kind of job it is.
    kind: JobKind,
    /// The stem the job prepares; `None` for the jobs that do not prepare one.
    stem: Option<StemId>,
    /// The cache entry whose peaks the job builds; `None` for the other jobs.
    peaks: Option<CacheKey>,
}

/// The storage of a session that has none: every call fails.
#[derive(Debug, Default)]
struct NoRepository;

impl NoRepository {
    /// The error every call reports.
    fn error() -> StorageError {
        StorageError::Io {
            path: PathBuf::new(),
            reason: "no project storage is configured".into(),
        }
    }
}

impl ProjectRepository for NoRepository {
    fn create(&self, _parent: &Path, _project: &Project) -> Result<PathBuf, StorageError> {
        Err(Self::error())
    }

    fn open(
        &self,
        _path: &Path,
        _mode: OpenMode,
        _recover: bool,
    ) -> Result<OpenedProject, StorageError> {
        Err(Self::error())
    }

    fn save(&self, _project: &Project) -> Result<(), StorageError> {
        Err(Self::error())
    }

    fn autosave(&self, _project: &Project) -> Result<(), StorageError> {
        Err(Self::error())
    }

    fn discard_autosave(&self) -> Result<(), StorageError> {
        Err(Self::error())
    }

    fn close(&self) {}

    fn audio_dir(&self) -> Result<PathBuf, StorageError> {
        Err(Self::error())
    }

    fn cache_dir(&self) -> Result<PathBuf, StorageError> {
        Err(Self::error())
    }

    fn resolve_audio(&self, _relative: &str) -> Result<PathBuf, StorageError> {
        Err(Self::error())
    }

    fn remove_audio(&self, _root: &Path, _relative: &str) -> Result<(), StorageError> {
        Err(Self::error())
    }

    fn export_path(&self, _stem: &str, _extension: &str) -> Result<PathBuf, StorageError> {
        Err(Self::error())
    }
}

/// Maps an engine failure to the error a command returns.
pub(super) fn port(error: PortError) -> AppError {
    AppError::Port {
        port: "AudioEngine",
        message: error.0,
    }
}

impl<E: AudioEngine> SessionHandler<E> {
    /// A handler driving `engine`, with no project open.
    pub fn new(engine: E) -> Self {
        Self {
            engine,
            project: None,
            history: History::new(),
            repository: Box::new(NoRepository),
            cache: None,
            path: None,
            saved: None,
            read_only: false,
            last_dirty: false,
            jobs: None,
            importer: None,
            exporter: None,
            peaks: None,
            peaks_requested: HashSet::new(),
            legacy: None,
            epoch: 0,
            in_flight: HashMap::new(),
            legacy_region_stems: HashMap::new(),
            import_files: HashMap::new(),
            removed_audio: BTreeSet::new(),
        }
    }

    /// A handler that keeps its projects in `repository`.
    pub fn with_repository(mut self, repository: Box<dyn ProjectRepository>) -> Self {
        self.repository = repository;
        self
    }

    /// A handler that runs its background jobs in `runner` and imports files with `importer`.
    ///
    /// The session itself never runs a job: it submits it and returns (spec S12), so the
    /// pump never waits for a file to be copied or decoded.
    pub fn with_jobs(mut self, runner: Rc<dyn JobRunner>, importer: Arc<dyn StemImporter>) -> Self {
        self.jobs = Some(runner);
        self.importer = Some(importer);
        self
    }

    /// A handler that tells the source store where the audio of the open project lives.
    pub fn with_cache_location(mut self, cache: Arc<dyn CacheLocation>) -> Self {
        self.cache = Some(cache);
        self
    }

    /// A handler that exports the mix with `exporter`.
    ///
    /// The exporter runs on a worker thread and builds its own offline engine there, so the
    /// plugin instances of an export are never shared with the live engine.
    pub fn with_exporter(mut self, exporter: Arc<dyn MixExporter>) -> Self {
        self.exporter = Some(exporter);
        self
    }

    /// A handler that loads and builds the waveform peaks with `store`.
    ///
    /// The store only ever runs inside peaks jobs on worker threads, so it is
    /// `Send + Sync` and receives the project's `cache/` folder with every call.
    pub fn with_peaks(mut self, store: Arc<dyn PeakStore>) -> Self {
        self.peaks = Some(store);
        self
    }

    /// A handler that imports old projects with `scanner`.
    ///
    /// The scanner only looks at the old project; the session creates the new project and
    /// copies the audio through the ordinary import jobs.
    pub fn with_legacy(mut self, scanner: Box<dyn LegacyScanner>) -> Self {
        self.legacy = Some(scanner);
        self
    }

    /// The open project, if any.
    pub fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }

    /// A folder is attached and the project differs from the last saved copy.
    pub fn is_dirty(&self) -> bool {
        self.path.is_some() && self.saved.as_ref() != self.project.as_ref()
    }

    /// The state to record if the coming edit succeeds; none while a gesture records for us.
    pub(super) fn snapshot(&self) -> Option<Project> {
        if self.history.in_gesture() {
            None
        } else {
            self.project.clone()
        }
    }

    /// Records `before` (when there is one) and appends the history state to `events`.
    pub(super) fn commit_edit(
        &mut self,
        before: Option<Project>,
        mut events: Vec<Event>,
    ) -> Vec<Event> {
        if let Some(before) = before {
            self.history.record(before);
        }
        events.push(self.history_event());
        events
    }

    /// The undo and redo availability, as the events report it.
    pub(super) fn history_event(&self) -> Event {
        Event::HistoryChanged {
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
        }
    }
}

impl<E: AudioEngine> CommandHandler for SessionHandler<E> {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        let mut events = self.dispatch(command)?;
        // The dirty flag is read after the command: a command that failed changed nothing, and
        // an anonymous project is never dirty, so its events stay as they were.
        let dirty = self.is_dirty();
        if dirty != self.last_dirty {
            self.last_dirty = dirty;
            events.push(Event::DirtyChanged(dirty));
        }
        Ok(events)
    }
}

impl<E: AudioEngine> SessionHandler<E> {
    /// Runs one command: every arm is a command the session answers.
    fn dispatch(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::LoadGraph(spec) => self.load_graph(spec),
            Command::SetTrim { stem, trim } => self.update_mix(*stem, |m| m.trim = *trim),
            Command::SetGain { stem, fader } => self.update_mix(*stem, |m| m.fader = *fader),
            Command::SetPan { stem, pan } => self.update_mix(*stem, |m| m.pan = *pan),
            Command::Mute { stem, muted } => self.update_mix(*stem, |m| m.mute = *muted),
            Command::Solo { stem, solo } => self.update_mix(*stem, |m| m.solo = *solo),
            Command::Play => {
                self.engine.play().map_err(port)?;
                Ok(vec![Event::Played])
            }
            Command::Pause => {
                self.engine.pause().map_err(port)?;
                Ok(vec![Event::Paused])
            }
            Command::Seek(position) => {
                self.engine.seek(*position).map_err(port)?;
                Ok(vec![Event::Sought(*position)])
            }
            Command::SetLoop(region) => {
                let before = self.snapshot();
                self.engine.set_loop(*region).map_err(port)?;
                if let Some(project) = self.project.as_mut() {
                    project.set_loop(*region);
                }
                Ok(self.commit_edit(before, vec![Event::LoopChanged(*region)]))
            }
            Command::SetSafetyLimiter(enabled) => {
                let before = self.snapshot();
                self.engine.set_safety_limiter(*enabled).map_err(port)?;
                if let Some(project) = self.project.as_mut() {
                    project.set_safety_limiter(*enabled);
                }
                Ok(self.commit_edit(before, vec![Event::SafetyLimiterChanged(*enabled)]))
            }
            Command::BeginGesture => self.begin_gesture(),
            Command::EndGesture => self.end_gesture(),
            Command::CancelGesture => self.cancel_gesture(),
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
            Command::GetEngineHealth => Ok(vec![Event::EngineHealthReported(self.engine.health())]),
            Command::PollEngine => {
                let notices = self.engine.poll_notices();
                Ok(if notices.is_empty() {
                    Vec::new()
                } else {
                    vec![Event::EngineNotices(notices)]
                })
            }
            // The recovery of a lost device opens the device again and builds the plugin
            // instances again: it takes as long as the device needs, so the app sends
            // this command at a lower rate than it polls the engine.
            Command::RecoverDevice => {
                let notices = self.engine.recover_device();
                Ok(if notices.is_empty() {
                    Vec::new()
                } else {
                    vec![Event::EngineNotices(notices)]
                })
            }
            Command::AddEffect { .. }
            | Command::RemoveEffect(_)
            | Command::MoveEffect { .. }
            | Command::SetEffectBypass { .. }
            | Command::SetEffectParam { .. }
            | Command::GetEffectParams(_) => self.handle_effect(command),
            Command::NewProject { .. }
            | Command::OpenProject { .. }
            | Command::OpenRecovered { .. }
            | Command::SaveProject
            | Command::CloseProject { .. }
            | Command::Autosave
            | Command::DiscardAutosave => self.handle_lifecycle(command),
            Command::ImportStems(_)
            | Command::RemoveStem(_)
            | Command::RenameStem { .. }
            | Command::JobUpdate(_)
            | Command::CancelJob(_) => self.handle_import(command),
            Command::ImportLegacyProject { .. } => self.import_legacy(command),
            Command::AddRegion { .. }
            | Command::RenameRegion { .. }
            | Command::SetRegionColour { .. }
            | Command::SetRegionLooping { .. }
            | Command::SetRegionStems { .. }
            | Command::MoveRegion { .. }
            | Command::ResizeRegion { .. }
            | Command::RemoveRegion(_) => self.handle_region(command),
            Command::ExportMix(request) => self.export_mix(request),
            Command::ExportRegion(request) => self.export_region(request),
            other => Err(AppError::Port {
                port: "SessionHandler",
                message: format!("not a session command: {}", other.kind()),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_ports::EffectParam;
    use crate::fakes::{
        EngineCall, FakeCacheLocation, FakeEngine, FakeJobRunner, FakeLegacyScanner,
        FakeMixExporter, FakeProjectRepository, FakeStemImporter, RepositoryCall,
    };
    use crate::job_ports::{JobEvent, JobId, JobKind};
    use crate::legacy_ports::{ImportReport, LegacyPlan, SkippedItem};
    use crate::storage_ports::{OpenMode, OpenedProject, StorageError};
    use crate::telemetry_ports::EngineNotice;
    use infamous_domain::{
        BusId, CacheKey, ChainSection, ChainTarget, Channels, EffectKind, EffectSlot, EffectState,
        GraphError, GraphSpec, Project, ProjectError, ProjectName, SlotId, StemId, StemMix,
        StemSpec, TimeMap,
    };
    use infamous_units::{Db, FrameCount, SampleRate};
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;

    /// A stem with the given id.
    fn stem(id: u32) -> StemSpec {
        StemSpec {
            id: StemId(id),
            name: format!("stem{id}"),
            source: CacheKey(format!("k{id}")),
            channels: Channels::Mono,
            frames: FrameCount(1_000),
            output: BusId::Master,
            mix: StemMix::default(),
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        }
    }

    fn spec() -> GraphSpec {
        let mut g = GraphSpec::new(SampleRate(48_000));
        g.stems.push(stem(1));
        g
    }

    fn handler() -> (SessionHandler<FakeEngine>, FakeEngine) {
        let engine = FakeEngine::new();
        (SessionHandler::new(engine.clone()), engine)
    }

    fn run(h: &mut SessionHandler<FakeEngine>, c: Command) -> Result<Vec<Event>, AppError> {
        h.handle(CommandId(1), &c)
    }

    #[test]
    fn loading_a_valid_graph_reaches_the_engine() {
        let (mut h, engine) = handler();
        let events = run(&mut h, Command::LoadGraph(spec())).unwrap();
        assert_eq!(events, vec![Event::GraphLoaded { stems: 1 }]);
        assert!(matches!(
            engine.calls().as_slice(),
            [EngineCall::ForgetGraph, EngineCall::Load(_)]
        ));
    }

    /// A graph replaces the open project, so the engine must let go of the graph that runs
    /// now — and with it of the plugin instances that belong to it — before the new one is
    /// loaded. The slot and stem ids are per-project counters, so the two graphs collide:
    /// without the forget the new project would keep the plugin instances of the old one.
    #[test]
    fn loading_a_graph_forgets_the_running_one_first() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let calls = engine.calls();
        assert!(
            matches!(
                calls.as_slice(),
                [
                    EngineCall::ForgetGraph,
                    EngineCall::Load(_),
                    EngineCall::ForgetGraph,
                    EngineCall::Load(_),
                ]
            ),
            "{calls:?}"
        );
    }

    #[test]
    fn an_invalid_graph_is_rejected_before_the_engine() {
        let (mut h, engine) = handler();
        let mut g = spec();
        g.stems[0].mix.pan = 2.0;
        assert!(matches!(
            run(&mut h, Command::LoadGraph(g)),
            Err(AppError::InvalidGraph(_))
        ));
        assert!(engine.calls().is_empty());
    }

    #[test]
    fn a_graph_with_stems_out_of_order_never_reaches_the_engine() {
        let (mut h, engine) = handler();
        let mut g = spec();
        g.stems.push(stem(2));
        // The stems are not in ascending id order. `GraphSpec::validate` accepts that (it only
        // checks limits, unique ids and the mix values), but `Project::from_graph` refuses it,
        // so this is the refusal that only the project model can make.
        g.stems.swap(0, 1);
        assert!(g.validate().is_ok());
        assert_eq!(
            run(&mut h, Command::LoadGraph(g)),
            Err(AppError::Project(ProjectError::StemsOutOfOrder))
        );
        // The engine never saw the refused graph, and no project is open.
        assert!(
            !engine
                .calls()
                .iter()
                .any(|call| matches!(call, EngineCall::Load(_)))
        );
        assert!(h.project().is_none());
    }

    #[test]
    fn mix_commands_update_the_stem_and_notify() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = run(
            &mut h,
            Command::SetPan {
                stem: StemId(1),
                pan: -0.4,
            },
        )
        .unwrap();
        let mix = match &events[0] {
            Event::MixChanged { stem, mix } => {
                assert_eq!(*stem, StemId(1));
                *mix
            }
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(mix.pan, -0.4);
        run(
            &mut h,
            Command::SetGain {
                stem: StemId(1),
                fader: Db(-3.0),
            },
        )
        .unwrap();
        run(
            &mut h,
            Command::Solo {
                stem: StemId(1),
                solo: true,
            },
        )
        .unwrap();
        let last = engine.calls().into_iter().last().unwrap();
        match last {
            EngineCall::SetMix(id, m) => {
                assert_eq!(id, StemId(1));
                assert_eq!((m.pan, m.fader, m.solo), (-0.4, Db(-3.0), true));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn pan_out_of_range_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let before = engine.calls().len();
        assert!(matches!(
            run(
                &mut h,
                Command::SetPan {
                    stem: StemId(1),
                    pan: 1.5
                }
            ),
            Err(AppError::InvalidGraph(_))
        ));
        assert_eq!(engine.calls().len(), before);
    }

    #[test]
    fn non_finite_gain_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let before = engine.calls().len();
        let err = run(
            &mut h,
            Command::SetGain {
                stem: StemId(1),
                fader: Db(f32::NAN),
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::InvalidGraph(GraphError::NonFiniteMix(_))
        ));
        assert_eq!(engine.calls().len(), before);
        // The stored mix did not change: a follow-up event shows the default fader.
        let events = run(
            &mut h,
            Command::Mute {
                stem: StemId(1),
                muted: true,
            },
        )
        .unwrap();
        match &events[0] {
            Event::MixChanged { mix, .. } => assert_eq!(mix.fader, Db::default()),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn overflowing_gain_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let before = engine.calls().len();
        let err = run(
            &mut h,
            Command::SetGain {
                stem: StemId(1),
                fader: Db(800.0),
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::InvalidGraph(GraphError::NonFiniteMix(_))
        ));
        assert_eq!(engine.calls().len(), before);
    }

    #[test]
    fn unknown_stems_and_missing_graph_are_errors() {
        let (mut h, _) = handler();
        assert_eq!(
            run(
                &mut h,
                Command::Mute {
                    stem: StemId(1),
                    muted: true
                }
            ),
            Err(AppError::NoProject)
        );
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        assert_eq!(
            run(
                &mut h,
                Command::Mute {
                    stem: StemId(9),
                    muted: true
                }
            ),
            Err(AppError::UnknownStem(StemId(9)))
        );
    }

    #[test]
    fn transport_commands_map_to_events() {
        let (mut h, engine) = handler();
        assert_eq!(run(&mut h, Command::Play).unwrap(), vec![Event::Played]);
        assert_eq!(run(&mut h, Command::Pause).unwrap(), vec![Event::Paused]);
        assert_eq!(
            run(&mut h, Command::Seek(FrameCount(480))).unwrap(),
            vec![Event::Sought(FrameCount(480))]
        );
        assert_eq!(
            run(&mut h, Command::SetSafetyLimiter(false)).unwrap(),
            vec![
                Event::SafetyLimiterChanged(false),
                Event::HistoryChanged {
                    can_undo: false,
                    can_redo: false
                }
            ]
        );
        assert_eq!(engine.calls().len(), 4);
    }

    #[test]
    fn engine_failures_become_port_errors_and_leave_state_alone() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        engine.fail_with("device lost");
        let err = run(
            &mut h,
            Command::SetPan {
                stem: StemId(1),
                pan: 0.5,
            },
        )
        .unwrap_err();
        assert_eq!(
            err,
            AppError::Port {
                port: "AudioEngine",
                message: "device lost".into()
            }
        );
        // The stored mix did not change: a later valid command starts from pan 0.
        engine.clear_failure();
        let events = run(
            &mut h,
            Command::Mute {
                stem: StemId(1),
                muted: true,
            },
        )
        .unwrap();
        match &events[0] {
            Event::MixChanged { mix, .. } => assert_eq!(mix.pan, 0.0),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn health_is_reported_from_the_engine() {
        let (mut h, _) = handler();
        let events = run(&mut h, Command::GetEngineHealth).unwrap();
        assert!(matches!(
            events.as_slice(),
            [Event::EngineHealthReported(_)]
        ));
    }

    fn fader(h: &SessionHandler<FakeEngine>, stem: u32) -> Db {
        h.project().unwrap().stem(StemId(stem)).unwrap().mix.fader
    }

    fn set_gain(h: &mut SessionHandler<FakeEngine>, db: f32) {
        run(
            h,
            Command::SetGain {
                stem: StemId(1),
                fader: Db(db),
            },
        )
        .unwrap();
    }

    #[test]
    fn a_mix_change_can_be_undone_and_redone() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        set_gain(&mut h, -6.0);
        let events = run(&mut h, Command::Undo).unwrap();
        assert!(events.contains(&Event::HistoryChanged {
            can_undo: false,
            can_redo: true
        }));
        assert_eq!(fader(&h, 1), Db(0.0));
        run(&mut h, Command::Redo).unwrap();
        assert_eq!(fader(&h, 1), Db(-6.0));
    }

    #[test]
    fn every_recording_command_reports_the_history_state() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = run(
            &mut h,
            Command::Mute {
                stem: StemId(1),
                muted: true,
            },
        )
        .unwrap();
        assert_eq!(
            events.last(),
            Some(&Event::HistoryChanged {
                can_undo: true,
                can_redo: false
            })
        );
    }

    #[test]
    fn a_gesture_is_one_undo_step() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::BeginGesture).unwrap();
        for db in [-1.0, -2.0, -3.0, -4.0, -5.0] {
            set_gain(&mut h, db);
        }
        let ended = run(&mut h, Command::EndGesture).unwrap();
        assert!(ended.contains(&Event::HistoryChanged {
            can_undo: true,
            can_redo: false
        }));
        assert_eq!(fader(&h, 1), Db(-5.0));
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(fader(&h, 1), Db(0.0));
        let again = run(&mut h, Command::Undo).unwrap();
        assert_eq!(
            again,
            vec![Event::HistoryChanged {
                can_undo: false,
                can_redo: true
            }]
        );
    }

    #[test]
    fn a_gesture_that_changed_nothing_records_nothing() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::BeginGesture).unwrap();
        let events = run(&mut h, Command::EndGesture).unwrap();
        assert_eq!(
            events,
            vec![Event::HistoryChanged {
                can_undo: false,
                can_redo: false
            }]
        );
    }

    #[test]
    fn a_new_edit_after_an_undo_clears_redo() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        set_gain(&mut h, -6.0);
        run(&mut h, Command::Undo).unwrap();
        set_gain(&mut h, -2.0);
        let events = run(&mut h, Command::Redo).unwrap();
        assert_eq!(
            events,
            vec![Event::HistoryChanged {
                can_undo: true,
                can_redo: false
            }]
        );
        assert_eq!(fader(&h, 1), Db(-2.0));
    }

    #[test]
    fn undo_resyncs_the_engine_with_the_project() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let original = h.project().unwrap().graph();
        set_gain(&mut h, -6.0);
        run(&mut h, Command::Undo).unwrap();
        match engine.calls().into_iter().last().unwrap() {
            EngineCall::Load(graph) => {
                assert_eq!(graph, original);
                assert_eq!(graph, h.project().unwrap().graph());
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn undo_reports_the_whole_project() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        set_gain(&mut h, -6.0);
        let events = run(&mut h, Command::Undo).unwrap();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ProjectChanged(p) if **p == *h.project().unwrap()))
        );
    }

    #[test]
    fn a_failed_engine_load_keeps_the_history() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        set_gain(&mut h, -6.0);
        engine.fail_with("device lost");
        assert!(matches!(
            run(&mut h, Command::Undo),
            Err(AppError::Port { .. })
        ));
        assert_eq!(fader(&h, 1), Db(-6.0));
        engine.clear_failure();
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(fader(&h, 1), Db(0.0));
    }

    /// The only place history is touched on an error path: when the engine refuses the
    /// restore, `cancel_gesture` re-opens the gesture **at its start snapshot**. Anchoring
    /// it at the mid-drag project instead would make a later `EndGesture` record nothing
    /// (start == current then) and leave the drag with no undo entry at all.
    #[test]
    fn a_failed_cancel_keeps_the_gesture_open_and_records_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::BeginGesture).unwrap();
        set_gain(&mut h, -12.0);
        engine.fail_with("device lost");
        // The restore is refused: the error is reported and the project stays mid-drag.
        assert_eq!(
            run(&mut h, Command::CancelGesture).unwrap_err(),
            AppError::Port {
                port: "AudioEngine",
                message: "device lost".into()
            }
        );
        assert_eq!(fader(&h, 1), Db(-12.0), "nothing was restored");
        assert!(
            h.history.in_gesture(),
            "the gesture is reopened at its start"
        );
        // A second refused cancel still records nothing.
        assert!(matches!(
            run(&mut h, Command::CancelGesture),
            Err(AppError::Port { .. })
        ));
        assert_eq!(fader(&h, 1), Db(-12.0));
        // Recovery: one step, anchored at the gesture start — not at the mid-drag state.
        engine.clear_failure();
        let ended = run(&mut h, Command::EndGesture).unwrap();
        assert!(ended.contains(&Event::HistoryChanged {
            can_undo: true,
            can_redo: false
        }));
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(
            fader(&h, 1),
            Db(0.0),
            "the undo goes back past the drag, not to its middle"
        );
        assert_eq!(
            run(&mut h, Command::Undo).unwrap(),
            vec![Event::HistoryChanged {
                can_undo: false,
                can_redo: true
            }],
            "exactly one step was consumed"
        );
    }

    #[test]
    fn ending_a_gesture_that_was_cancelled_records_nothing() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::BeginGesture).unwrap();
        set_gain(&mut h, -12.0);
        run(&mut h, Command::CancelGesture).unwrap();
        assert_eq!(
            run(&mut h, Command::EndGesture).unwrap(),
            vec![Event::HistoryChanged {
                can_undo: false,
                can_redo: false
            }],
            "the cancelled drag leaves nothing behind for a later end to record"
        );
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(fader(&h, 1), Db(0.0), "there is nothing to undo");
    }

    #[test]
    fn loading_a_graph_resets_history_and_gesture() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::BeginGesture).unwrap();
        set_gain(&mut h, -6.0);
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = run(&mut h, Command::Undo).unwrap();
        assert_eq!(
            events,
            vec![Event::HistoryChanged {
                can_undo: false,
                can_redo: false
            }]
        );
        // and a new edit is a normal one-step edit, not swallowed by the dead gesture
        set_gain(&mut h, -1.0);
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(fader(&h, 1), Db(0.0));
    }

    #[test]
    fn the_safety_limiter_and_the_loop_are_undoable() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        let region = infamous_domain::LoopRegion::new(FrameCount(0), FrameCount(100)).unwrap();
        run(&mut h, Command::SetLoop(Some(region))).unwrap();
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(h.project().unwrap().loop_region(), None);
        run(&mut h, Command::Undo).unwrap();
        assert!(h.project().unwrap().master().safety_limiter);
    }

    /// The insert chain of the only stem of `spec()`.
    fn insert() -> ChainTarget {
        ChainTarget::Stem(StemId(1), ChainSection::Insert)
    }

    /// Adds an effect of `kind` to the insert chain and reports the events.
    fn add(h: &mut SessionHandler<FakeEngine>, kind: &str) -> Vec<Event> {
        run(
            h,
            Command::AddEffect {
                target: insert(),
                kind: EffectKind(kind.into()),
                index: None,
            },
        )
        .unwrap()
    }

    /// The one parameter the fake compressor plugin has.
    fn threshold() -> EffectParam {
        EffectParam {
            id: 7,
            name: "Threshold".into(),
            module: String::new(),
            min: -60.0,
            max: 0.0,
            default: -18.0,
            value: -18.0,
            text: "-18 dB".into(),
            stepped: false,
        }
    }

    /// A handler with one plugin effect (slot 1) that the fake engine knows about.
    fn with_compressor() -> (SessionHandler<FakeEngine>, FakeEngine) {
        let engine = FakeEngine::new()
            .with_effect_params(SlotId(1), vec![threshold()])
            .with_effect_state(SlotId(1), b"live".to_vec());
        let mut h = SessionHandler::new(engine.clone());
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        add(&mut h, "clap:com.hai-fai.infamous.compressor");
        (h, engine)
    }

    /// The slot with `id` as the project holds it.
    fn slot_of(h: &SessionHandler<FakeEngine>, id: u32) -> EffectSlot {
        h.project().unwrap().slot(SlotId(id)).unwrap().clone()
    }

    #[test]
    fn adding_an_effect_reloads_the_graph_and_reports_the_slot() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = add(&mut h, "gain");
        assert_eq!(
            events[0],
            Event::EffectAdded {
                slot: SlotId(1),
                target: insert(),
                index: 0
            }
        );
        match engine.calls().into_iter().last().unwrap() {
            EngineCall::Load(graph) => assert_eq!(graph.stems[0].insert_slots.len(), 1),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn an_undo_does_not_hand_out_an_id_that_was_used_before() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let first = add(&mut h, "gain");
        assert_eq!(
            first[0],
            Event::EffectAdded {
                slot: SlotId(1),
                target: insert(),
                index: 0
            }
        );
        run(&mut h, Command::Undo).unwrap();
        // The id of the effect that was undone is not handed out again: a new effect would
        // inherit the state file of the old one (`plugin-state/<slot-id>.bin`).
        let second = add(&mut h, "gain");
        assert_eq!(
            second[0],
            Event::EffectAdded {
                slot: SlotId(2),
                target: insert(),
                index: 0
            }
        );
        assert!(h.project().unwrap().slot(SlotId(1)).is_none());
    }

    #[test]
    fn structural_edits_report_the_whole_project_but_parameter_changes_do_not() {
        let (mut h, _) = with_compressor();
        let events = add(&mut h, "gain");
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ProjectChanged(p) if **p == *h.project().unwrap()))
        );
        let events = run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: -30.0,
            },
        )
        .unwrap();
        assert!(!events.iter().any(|e| matches!(e, Event::ProjectChanged(_))));
    }

    #[test]
    fn adding_to_a_full_chain_fails_and_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        for _ in 0..8 {
            add(&mut h, "gain");
        }
        let calls = engine.calls().len();
        let err = run(
            &mut h,
            Command::AddEffect {
                target: insert(),
                kind: EffectKind("gain".into()),
                index: None,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Project(infamous_domain::ProjectError::TooManySlots { .. })
        ));
        assert_eq!(engine.calls().len(), calls);
        assert_eq!(
            h.project()
                .unwrap()
                .stem(StemId(1))
                .unwrap()
                .insert_slots
                .len(),
            8
        );
    }

    #[test]
    fn an_effect_can_be_moved_bypassed_and_removed() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        add(&mut h, "a");
        add(&mut h, "b");
        let moved = run(
            &mut h,
            Command::MoveEffect {
                slot: SlotId(1),
                index: 1,
            },
        )
        .unwrap();
        assert_eq!(
            moved[0],
            Event::EffectMoved {
                slot: SlotId(1),
                index: 1
            }
        );
        assert_eq!(h.project().unwrap().slot_index(SlotId(1)), Some(1));
        let bypassed = run(
            &mut h,
            Command::SetEffectBypass {
                slot: SlotId(2),
                bypassed: true,
            },
        )
        .unwrap();
        assert_eq!(
            bypassed[0],
            Event::EffectBypassChanged {
                slot: SlotId(2),
                bypassed: true
            }
        );
        assert!(slot_of(&h, 2).bypassed);
        let removed = run(&mut h, Command::RemoveEffect(SlotId(1))).unwrap();
        assert_eq!(removed[0], Event::EffectRemoved(SlotId(1)));
        assert!(h.project().unwrap().slot(SlotId(1)).is_none());
    }

    #[test]
    fn an_unknown_slot_is_an_error_and_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let calls = engine.calls().len();
        for command in [
            Command::RemoveEffect(SlotId(99)),
            Command::SetEffectBypass {
                slot: SlotId(99),
                bypassed: true,
            },
            Command::MoveEffect {
                slot: SlotId(99),
                index: 0,
            },
            Command::SetEffectParam {
                slot: SlotId(99),
                param: 1,
                value: 0.0,
            },
        ] {
            assert_eq!(
                run(&mut h, command).unwrap_err(),
                AppError::Project(infamous_domain::ProjectError::UnknownSlot(SlotId(99)))
            );
        }
        assert_eq!(engine.calls().len(), calls);
    }

    #[test]
    fn effects_need_a_project() {
        let (mut h, _) = handler();
        assert_eq!(
            run(
                &mut h,
                Command::AddEffect {
                    target: ChainTarget::Master,
                    kind: EffectKind("g".into()),
                    index: None,
                }
            )
            .unwrap_err(),
            AppError::NoProject
        );
    }

    #[test]
    fn reading_the_parameters_of_an_effect_needs_a_project() {
        let (mut h, _) = handler();
        assert_eq!(
            run(&mut h, Command::GetEffectParams(SlotId(1))).unwrap_err(),
            AppError::NoProject
        );
    }

    #[test]
    fn an_engine_that_refuses_the_load_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        add(&mut h, "gain");
        let calls = engine.calls().len();
        engine.fail_with("device lost");
        let err = run(
            &mut h,
            Command::AddEffect {
                target: insert(),
                kind: EffectKind("gain".into()),
                index: None,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Port {
                port: "AudioEngine",
                ..
            }
        ));
        // The project is unchanged: the refused effect is not in it.
        assert_eq!(
            h.project()
                .unwrap()
                .stem(StemId(1))
                .unwrap()
                .insert_slots
                .len(),
            1
        );
        // The engine was not asked again.
        assert_eq!(engine.calls().len(), calls);
        // And the refused effect is not in the history: the undo removes the effect that
        // was added before it.
        engine.clear_failure();
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(
            h.project()
                .unwrap()
                .stem(StemId(1))
                .unwrap()
                .insert_slots
                .len(),
            0
        );
    }

    #[test]
    fn undo_of_an_added_effect_removes_it_from_the_engine() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        add(&mut h, "gain");
        run(&mut h, Command::Undo).unwrap();
        match engine.calls().into_iter().last().unwrap() {
            EngineCall::Load(graph) => assert!(graph.stems[0].insert_slots.is_empty()),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn an_undo_reports_the_project_as_it_stands() {
        let (mut h, engine) = with_compressor();
        engine.set_effect_state(SlotId(1), b"newer".to_vec());
        add(&mut h, "gain");
        let events = run(&mut h, Command::Undo).unwrap();
        let reported = events
            .iter()
            .find_map(|e| match e {
                Event::ProjectChanged(p) => Some((**p).clone()),
                _ => None,
            })
            .unwrap();
        // The event carries the project as it stands, not the snapshot the undo took: the
        // state of the plugin is the live one.
        assert_eq!(reported, *h.project().unwrap());
        assert_eq!(
            reported.slot(SlotId(1)).unwrap().state,
            Some(EffectState::new(b"newer".to_vec()))
        );
    }

    #[test]
    fn a_parameter_change_goes_to_the_engine_and_is_remembered_in_the_slot() {
        let (mut h, engine) = with_compressor();
        let events = run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: -30.0,
            },
        )
        .unwrap();
        assert!(
            matches!(&events[0], Event::EffectParamChanged { slot, param } if *slot == SlotId(1) && param.value == -30.0)
        );
        assert!(engine.calls().contains(&EngineCall::SetEffectParam {
            slot: SlotId(1),
            param: 7,
            value: -30.0
        }));
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), Some(&-30.0));
    }

    #[test]
    fn a_parameter_drag_is_one_undo_step_and_undo_restores_the_plugin() {
        let (mut h, mut engine) = with_compressor();
        run(&mut h, Command::BeginGesture).unwrap();
        for v in [-20.0, -30.0, -40.0] {
            run(
                &mut h,
                Command::SetEffectParam {
                    slot: SlotId(1),
                    param: 7,
                    value: v,
                },
            )
            .unwrap();
        }
        run(&mut h, Command::EndGesture).unwrap();
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), Some(&-40.0));
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), None);
        assert_eq!(
            engine.calls().into_iter().last().unwrap(),
            EngineCall::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: -18.0
            } // the plugin's default
        );
        // The plugin really holds the default again, not just the call that asked for it.
        assert_eq!(engine.effect_params(SlotId(1)).unwrap()[0].value, -18.0);
    }

    #[test]
    fn a_non_finite_parameter_is_refused_before_the_engine_is_told() {
        let (mut h, engine) = with_compressor();
        let calls = engine.calls().len();
        let err = run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: f64::NAN,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Project(ProjectError::NonFiniteValue)
        ));
        // The engine was not asked: a command that fails changes nothing.
        assert_eq!(engine.calls().len(), calls);
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), None);
    }

    #[test]
    fn a_parameter_the_project_cannot_hold_is_refused_before_the_engine_is_told() {
        let (mut h, engine) = with_compressor();
        let calls = engine.calls().len();
        let err = run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: 1e300,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Project(ProjectError::NonFiniteValue)
        ));
        assert_eq!(engine.calls().len(), calls);
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), None);
    }

    #[test]
    fn a_plugin_that_reports_an_unstorable_value_leaves_the_engine_and_the_project_in_step() {
        let (mut h, mut engine) = with_compressor();
        // The plugin answers with a value the project cannot hold.
        engine.report_effect_param_once(SlotId(1), 7, f64::NAN);
        let err = run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: -30.0,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Project(ProjectError::NonFiniteValue)
        ));
        // The project keeps the value it had ...
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), None);
        // ... and the plugin was put back where it was.
        assert_eq!(engine.effect_params(SlotId(1)).unwrap()[0].value, -18.0);
    }

    #[test]
    fn a_parameter_change_does_not_rebuild_the_graph() {
        let (mut h, engine) = with_compressor();
        let loads = |engine: &FakeEngine| {
            engine
                .calls()
                .iter()
                .filter(|call| matches!(call, EngineCall::Load(_)))
                .count()
        };
        let before = loads(&engine);
        run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: -30.0,
            },
        )
        .unwrap();
        // A slider tick must not rebuild the chain: the engine is not loaded again.
        assert_eq!(loads(&engine), before);
        // A structural edit does rebuild it.
        add(&mut h, "gain");
        assert_eq!(loads(&engine), before + 1);
    }

    #[test]
    fn live_state_is_captured_before_a_structural_reload() {
        let (mut h, engine) = with_compressor();
        // The plugin writes new state while the session is open.
        engine.set_effect_state(SlotId(1), b"newer".to_vec());
        add(&mut h, "gain");
        match engine
            .calls()
            .into_iter()
            .rfind(|c| matches!(c, EngineCall::Load(_)))
            .unwrap()
        {
            EngineCall::Load(graph) => {
                // The graph the engine got holds the state the plugin wrote last: a state
                // captured after the load would be lost when the chain is rebuilt.
                assert_eq!(
                    graph.stems[0].insert_slots[0].state,
                    Some(EffectState::new(b"newer".to_vec()))
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            slot_of(&h, 1).state,
            Some(EffectState::new(b"newer".to_vec()))
        );
    }

    #[test]
    fn the_state_of_a_removed_effect_survives_an_undo_of_the_removal() {
        let (mut h, engine) = with_compressor();
        engine.set_effect_state(SlotId(1), b"newer".to_vec());
        run(&mut h, Command::RemoveEffect(SlotId(1))).unwrap();
        assert!(h.project().unwrap().slot(SlotId(1)).is_none());
        // The undo brings the effect back with the state the plugin wrote last.
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(
            slot_of(&h, 1).state,
            Some(EffectState::new(b"newer".to_vec()))
        );
    }

    #[test]
    fn a_slot_the_engine_cannot_answer_for_keeps_its_stored_state() {
        let (mut h, engine) = handler(); // FakeEngine knows no effect states
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        add(&mut h, "clap:com.example.gone");
        // The plugin writes its state, and the project takes it over.
        engine.set_effect_state(SlotId(1), vec![9, 9]);
        add(&mut h, "gain");
        assert_eq!(slot_of(&h, 1).state, Some(EffectState::new(vec![9, 9])));
        // The plugin disappears: the engine cannot answer for it any more.
        engine.forget_effect(SlotId(1));
        add(&mut h, "other");
        // The state the project holds is the only one left, and it survives.
        assert_eq!(slot_of(&h, 1).state, Some(EffectState::new(vec![9, 9])));
    }

    #[test]
    fn get_effect_params_reports_what_the_engine_lists() {
        let (mut h, _) = with_compressor();
        let events = run(&mut h, Command::GetEffectParams(SlotId(1))).unwrap();
        assert_eq!(
            events,
            vec![Event::EffectParamsReported {
                slot: SlotId(1),
                params: vec![threshold()],
            }]
        );
        assert!(matches!(
            run(&mut h, Command::GetEffectParams(SlotId(5))),
            Err(AppError::Port {
                port: "AudioEngine",
                ..
            })
        ));
    }

    fn session() -> (
        SessionHandler<FakeEngine>,
        FakeEngine,
        FakeProjectRepository,
    ) {
        let engine = FakeEngine::new();
        let repo = FakeProjectRepository::new();
        let h = SessionHandler::new(engine.clone()).with_repository(Box::new(repo.clone()));
        (h, engine, repo)
    }

    fn new_project(h: &mut SessionHandler<FakeEngine>) -> Vec<Event> {
        run(
            h,
            Command::NewProject {
                name: ProjectName::new("Song").unwrap(),
                parent: PathBuf::from("/music"),
                sample_rate: SampleRate(48_000),
            },
        )
        .unwrap()
    }

    fn opened(autosave_newer: bool, read_only: bool) -> OpenedProject {
        let mut p = Project::new(ProjectName::new("Old").unwrap(), SampleRate(44_100));
        p.add_stem("kick".into(), infamous_domain::StemSource::default())
            .unwrap();
        OpenedProject {
            project: p,
            path: PathBuf::from("/music/Old.infamous"),
            read_only,
            autosave_newer,
        }
    }

    #[test]
    fn a_new_project_is_created_on_disk_and_loaded_clean() {
        let (mut h, engine, repo) = session();
        let events = new_project(&mut h);
        assert!(
            matches!(&events[0], Event::ProjectOpened { path, read_only: false, .. } if path == &PathBuf::from("/music/Song.infamous"))
        );
        assert!(!events.iter().any(|e| matches!(e, Event::DirtyChanged(_))));
        assert_eq!(
            repo.calls(),
            vec![RepositoryCall::Create(PathBuf::from("/music"))]
        );
        assert!(
            matches!(engine.calls().last(), Some(EngineCall::Load(g)) if g.stems.is_empty() && g.sample_rate == SampleRate(48_000))
        );
    }

    #[test]
    fn the_cache_follows_the_open_project() {
        let engine = FakeEngine::new();
        let repo = FakeProjectRepository::new();
        let cache = FakeCacheLocation::new();
        let mut h = SessionHandler::new(engine)
            .with_repository(Box::new(repo.clone()))
            .with_cache_location(Arc::new(cache.clone()));
        new_project(&mut h);
        assert_eq!(cache.current(), Some(PathBuf::from("/fake/project/cache")));
        run(
            &mut h,
            Command::CloseProject {
                discard_changes: false,
            },
        )
        .unwrap();
        assert_eq!(cache.current(), None);
        assert_eq!(
            cache.history(),
            vec![Some(PathBuf::from("/fake/project/cache")), None]
        );
    }

    #[test]
    fn an_edit_makes_the_project_dirty_and_undoing_it_makes_it_clean_again() {
        let (mut h, _, _) = session();
        new_project(&mut h);
        let events = run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        assert!(events.contains(&Event::DirtyChanged(true)));
        let events = run(&mut h, Command::Undo).unwrap();
        assert!(events.contains(&Event::DirtyChanged(false)));
    }

    #[test]
    fn saving_writes_the_project_and_clears_dirty() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        let events = run(&mut h, Command::SaveProject).unwrap();
        assert_eq!(
            events[0],
            Event::ProjectSaved {
                path: PathBuf::from("/music/Song.infamous")
            }
        );
        assert!(events.contains(&Event::DirtyChanged(false)));
        assert!(!repo.last_saved().unwrap().master().safety_limiter);
        // saved again without changes: still clean, no flip
        let again = run(&mut h, Command::SaveProject).unwrap();
        assert!(!again.iter().any(|e| matches!(e, Event::DirtyChanged(_))));
    }

    #[test]
    fn saving_captures_the_live_plugin_state() {
        let engine = FakeEngine::new().with_effect_state(SlotId(1), b"live".to_vec());
        let repo = FakeProjectRepository::new();
        let mut h = SessionHandler::new(engine).with_repository(Box::new(repo.clone()));
        new_project(&mut h);
        run(
            &mut h,
            Command::AddEffect {
                target: ChainTarget::Master,
                kind: EffectKind("clap:x".into()),
                index: None,
            },
        )
        .unwrap();
        run(&mut h, Command::SaveProject).unwrap();
        let saved = repo.last_saved().unwrap();
        assert_eq!(
            saved.slot(SlotId(1)).unwrap().state,
            Some(EffectState::new(b"live".to_vec()))
        );
    }

    #[test]
    fn a_missing_plugin_slot_keeps_its_state_through_a_save() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(
            &mut h,
            Command::AddEffect {
                target: ChainTarget::Master,
                kind: EffectKind("clap:com.example.gone".into()),
                index: None,
            },
        )
        .unwrap();
        let mut p = h.project().unwrap().clone();
        p.set_slot_state(SlotId(1), Some(EffectState::new(vec![4, 5, 6])))
            .unwrap();
        h.project = Some(p);
        run(&mut h, Command::SaveProject).unwrap();
        assert_eq!(
            repo.last_saved().unwrap().slot(SlotId(1)).unwrap().state,
            Some(EffectState::new(vec![4, 5, 6]))
        );
    }

    #[test]
    fn a_failed_save_leaves_the_project_dirty() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        repo.fail_with(StorageError::Io {
            path: PathBuf::from("/music/Song.infamous"),
            reason: "disk full".into(),
        });
        assert!(matches!(
            run(&mut h, Command::SaveProject),
            Err(AppError::Storage(StorageError::Io { .. }))
        ));
        repo.clear_failure();
        // still dirty: a later save flips the flag
        assert!(
            run(&mut h, Command::SaveProject)
                .unwrap()
                .contains(&Event::DirtyChanged(false))
        );
    }

    #[test]
    fn closing_a_dirty_project_without_force_is_refused() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        assert_eq!(
            run(
                &mut h,
                Command::CloseProject {
                    discard_changes: false
                }
            ),
            Err(AppError::UnsavedChanges)
        );
        assert!(h.project().is_some());
        let events = run(
            &mut h,
            Command::CloseProject {
                discard_changes: true,
            },
        )
        .unwrap();
        assert!(events.contains(&Event::ProjectClosed));
        assert!(h.project().is_none());
        assert!(repo.calls().contains(&RepositoryCall::Close));
    }

    #[test]
    fn closing_a_clean_project_needs_no_confirmation() {
        let (mut h, _, _) = session();
        new_project(&mut h);
        assert!(
            run(
                &mut h,
                Command::CloseProject {
                    discard_changes: false
                }
            )
            .unwrap()
            .contains(&Event::ProjectClosed)
        );
    }

    #[test]
    fn closing_the_project_ends_the_gesture_and_forgets_the_history() {
        let (mut h, _, _) = session();
        new_project(&mut h);
        run(&mut h, Command::BeginGesture).unwrap();
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        run(
            &mut h,
            Command::CloseProject {
                discard_changes: true,
            },
        )
        .unwrap();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        // a one-step edit, not swallowed by the dead gesture
        assert!(
            run(&mut h, Command::Undo)
                .unwrap()
                .contains(&Event::HistoryChanged {
                    can_undo: false,
                    can_redo: true
                })
        );
    }

    #[test]
    fn new_and_open_are_refused_over_unsaved_changes() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        let before = repo.calls().len();
        assert_eq!(
            run(
                &mut h,
                Command::NewProject {
                    name: ProjectName::new("B").unwrap(),
                    parent: PathBuf::from("/m"),
                    sample_rate: SampleRate(48_000)
                }
            ),
            Err(AppError::UnsavedChanges)
        );
        assert_eq!(
            run(
                &mut h,
                Command::OpenProject {
                    path: PathBuf::from("/m/x.infamous"),
                    read_only: false
                }
            ),
            Err(AppError::UnsavedChanges)
        );
        // a graph would replace the open project, so it is refused as well
        assert_eq!(
            run(&mut h, Command::LoadGraph(spec())),
            Err(AppError::UnsavedChanges)
        );
        assert_eq!(repo.calls().len(), before);
    }

    #[test]
    fn opening_loads_the_project_and_offers_recovery_when_an_autosave_is_newer() {
        let (mut h, engine, repo) = session();
        repo.will_open(opened(true, false));
        let events = run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: false,
            },
        )
        .unwrap();
        assert!(matches!(
            &events[0],
            Event::ProjectOpened {
                read_only: false,
                ..
            }
        ));
        assert!(events.contains(&Event::RecoveryAvailable {
            path: PathBuf::from("/music/Old.infamous")
        }));
        assert_eq!(h.project().unwrap().stems().len(), 1);
        assert!(
            matches!(engine.calls().last(), Some(EngineCall::Load(g)) if g.sample_rate == SampleRate(44_100))
        );
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::DirtyChanged(true)))
        );
    }

    /// An edit of the open project does not forget the running graph: the plugin that owns
    /// the values must not be restarted (Task 16's rule).
    #[test]
    fn an_edit_of_the_open_project_does_not_forget_the_running_graph() {
        let (mut h, engine, _) = session();
        new_project(&mut h);
        let forgets = |engine: &FakeEngine| {
            engine
                .calls()
                .iter()
                .filter(|call| matches!(call, EngineCall::ForgetGraph))
                .count()
        };
        let before = forgets(&engine);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        run(&mut h, Command::Undo).unwrap();
        run(
            &mut h,
            Command::AddEffect {
                target: ChainTarget::Master,
                kind: EffectKind("gain".into()),
                index: None,
            },
        )
        .unwrap();
        assert_eq!(
            forgets(&engine),
            before,
            "an edit of the open project forgot the running graph"
        );
    }

    /// Opening a project replaces the project that is open, so the engine must let go of the
    /// graph that runs now before it loads the new one. The slot and stem ids are
    /// per-project counters, so the two projects collide: without the forget the new
    /// project would keep the plugin instances of the previous one.
    #[test]
    fn opening_a_project_forgets_the_running_graph_before_it_loads_the_new_one() {
        let (mut h, engine, repo) = session();
        new_project(&mut h);
        repo.will_open(opened(false, false));
        run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: false,
            },
        )
        .unwrap();
        let calls = engine.calls();
        let forget = calls
            .iter()
            .position(|call| matches!(call, EngineCall::ForgetGraph))
            .expect("the engine was not told to forget the running graph");
        let load = calls
            .iter()
            .position(|call| matches!(call, EngineCall::Load(_)))
            .expect("the new graph never reached the engine");
        assert!(
            forget < load,
            "the running graph must be forgotten before the new one is loaded: {calls:?}"
        );
    }

    #[test]
    fn a_recovered_project_counts_as_unsaved() {
        let (mut h, _, repo) = session();
        repo.will_open(opened(false, false));
        let events = run(
            &mut h,
            Command::OpenRecovered {
                path: PathBuf::from("/music/Old.infamous"),
            },
        )
        .unwrap();
        assert!(events.contains(&Event::DirtyChanged(true)));
        assert!(repo.calls().contains(&RepositoryCall::Open {
            path: PathBuf::from("/music/Old.infamous"),
            mode: OpenMode::ReadWrite,
            recover: true
        }));
    }

    #[test]
    fn a_read_only_project_cannot_be_saved() {
        let (mut h, _, repo) = session();
        repo.will_open(opened(false, true));
        run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: true,
            },
        )
        .unwrap();
        assert_eq!(run(&mut h, Command::SaveProject), Err(AppError::ReadOnly));
    }

    #[test]
    fn a_failed_open_changes_nothing() {
        let (mut h, engine, repo) = session();
        new_project(&mut h);
        repo.fail_with(StorageError::Locked {
            path: PathBuf::from("/music/Old.infamous"),
        });
        let err = run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: false,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Storage(StorageError::Locked { .. })
        ));
        assert_eq!(h.project().unwrap().name().as_str(), "Song");
        // the storage refused before it opened anything: the open project is untouched
        assert!(!repo.calls().contains(&RepositoryCall::Close));
        // the engine refuses the new graph: the storage had already opened the new project,
        // so it is closed again and nothing is left half-attached
        repo.clear_failure();
        repo.will_open(opened(false, false));
        engine.fail_with("device lost");
        let err = run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: false,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Port {
                port: "AudioEngine",
                ..
            }
        ));
        assert!(repo.calls().contains(&RepositoryCall::Close));
        assert!(h.project().is_none());
    }

    #[test]
    fn autosave_writes_only_a_dirty_project() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        assert!(run(&mut h, Command::Autosave).unwrap().is_empty());
        assert!(repo.last_autosaved().is_none());
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        assert_eq!(
            run(&mut h, Command::Autosave).unwrap(),
            vec![Event::Autosaved]
        );
        assert!(repo.last_autosaved().is_some());
    }

    #[test]
    fn an_anonymous_project_is_never_dirty() {
        let (mut h, _, _) = session();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        assert!(!events.iter().any(|e| matches!(e, Event::DirtyChanged(_))));
        assert_eq!(run(&mut h, Command::SaveProject), Err(AppError::NoProject));
    }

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

    /// The folders of the project are refused: the import fails, and the failure names the
    /// file that was to be imported.
    #[test]
    fn a_refused_project_folder_makes_the_import_fail_and_names_the_file() {
        let (mut h, engine, repo, runner, importer) = with_jobs();
        new_project(&mut h);
        repo.fail_with(StorageError::Escapes {
            name: "audio".to_owned(),
        });
        let calls = engine.calls().len();
        let events = import(&mut h, &["kick"]);
        assert!(
            matches!(&events[0], Event::JobStarted { label, .. } if label == "Import kick.wav")
        );
        let events = finish_next(&mut h, &runner);
        assert!(
            matches!(&events[0], Event::JobFailed { label, message, .. } if label == "Import kick.wav" && message.contains("audio")),
            "{events:?}"
        );
        assert!(
            importer.imported().is_empty(),
            "nothing was imported: {:?}",
            importer.imported()
        );
        assert!(h.project().unwrap().stems().is_empty());
        assert_eq!(engine.calls().len(), calls);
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

    /// An export request for a WAV file.
    fn request() -> Box<crate::command::ExportRequest> {
        Box::new(crate::command::ExportRequest {
            path: PathBuf::from("/out/mix.wav"),
            format: infamous_domain::ExportFormat::Pcm24,
            mode: infamous_domain::ExportMode::Peak,
            target_lufs: -23.0,
            ceiling_db: -1.0,
        })
    }

    /// A handler that can also export the mix.
    fn with_export() -> (SessionHandler<FakeEngine>, FakeJobRunner, FakeMixExporter) {
        let runner = FakeJobRunner::new();
        let exporter = FakeMixExporter::new();
        let h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(FakeProjectRepository::new()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()))
            .with_exporter(Arc::new(exporter.clone()));
        (h, runner, exporter)
    }

    /// A project with one imported stem.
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
        // A plain mix export overwrites the path the user chose in the save dialog; only
        // region exports claim their name exclusively (round-2 review note).
        assert!(!job.create_exclusive);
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

    /// The audio of a removed stem may only be deleted when the history that could
    /// bring the stem back is really gone.
    ///
    /// A failed open leaves the project that is open exactly as it was: its history is
    /// still there, so the file of the removed stem must be there too.
    #[test]
    fn a_failed_open_keeps_the_audio_of_a_removed_stem() {
        let (mut h, _, repo, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["kick"]);
        finish_next(&mut h, &runner);
        run(&mut h, Command::RemoveStem(StemId(1))).unwrap();
        // The project is saved, so it is clean and may be replaced by another one.
        run(&mut h, Command::SaveProject).unwrap();
        // The open of the other project fails.
        repo.fail_with(StorageError::NotFound {
            path: PathBuf::from("/music/Broken.infamous"),
        });
        assert!(matches!(
            run(
                &mut h,
                Command::OpenProject {
                    path: PathBuf::from("/music/Broken.infamous"),
                    read_only: false,
                }
            ),
            Err(AppError::Storage(StorageError::NotFound { .. }))
        ));
        assert!(
            !removed_audio_calls(&repo).contains(&"audio/kick.wav".to_owned()),
            "the audio of a removed stem must stay while an undo can bring it back"
        );
        // The undo still brings the stem back, and its audio is still there.
        run(&mut h, Command::Undo).unwrap();
        assert!(h.project().unwrap().stem(StemId(1)).is_some());
    }

    /// The same for a create that fails: the project that is open stays open, with its
    /// history and with the audio of the stem that was removed from it.
    #[test]
    fn a_failed_create_keeps_the_audio_of_a_removed_stem() {
        let (mut h, _, repo, runner, _) = with_jobs();
        new_project(&mut h);
        import(&mut h, &["kick"]);
        finish_next(&mut h, &runner);
        run(&mut h, Command::RemoveStem(StemId(1))).unwrap();
        run(&mut h, Command::SaveProject).unwrap();
        repo.fail_with(StorageError::Io {
            path: PathBuf::from("/music"),
            reason: "disk full".into(),
        });
        assert!(matches!(
            run(
                &mut h,
                Command::NewProject {
                    name: ProjectName::new("Other").unwrap(),
                    parent: PathBuf::from("/music"),
                    sample_rate: SampleRate(48_000),
                }
            ),
            Err(AppError::Storage(StorageError::Io { .. }))
        ));
        assert!(
            !removed_audio_calls(&repo).contains(&"audio/kick.wav".to_owned()),
            "the audio of a removed stem must stay while an undo can bring it back"
        );
        run(&mut h, Command::Undo).unwrap();
        assert!(h.project().unwrap().stem(StemId(1)).is_some());
    }

    /// The work the user threw away must not be offered for recovery again: the autosave
    /// of the discarded work is removed with it.
    #[test]
    fn a_discard_removes_the_autosave_of_the_discarded_work() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        run(&mut h, Command::Autosave).unwrap();
        assert!(repo.calls().contains(&RepositoryCall::Autosave));
        run(
            &mut h,
            Command::CloseProject {
                discard_changes: true,
            },
        )
        .unwrap();
        assert!(
            repo.calls().contains(&RepositoryCall::DiscardAutosave),
            "the discarded work must not be offered for recovery again"
        );
    }

    /// A project that is closed without throwing anything away keeps its autosave: the
    /// work in it is still work.
    #[test]
    fn closing_a_project_without_a_discard_does_not_throw_the_autosave_away() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        run(&mut h, Command::Autosave).unwrap();
        run(&mut h, Command::SaveProject).unwrap();
        run(
            &mut h,
            Command::CloseProject {
                discard_changes: false,
            },
        )
        .unwrap();
        assert!(!repo.calls().contains(&RepositoryCall::DiscardAutosave));
    }

    /// The user keeps the saved version: the autosave of the unsaved work is removed, so
    /// it is not offered again on the next open.
    #[test]
    fn keeping_the_saved_version_removes_the_autosave() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        run(&mut h, Command::Autosave).unwrap();
        run(&mut h, Command::DiscardAutosave).unwrap();
        assert!(
            repo.calls().contains(&RepositoryCall::DiscardAutosave),
            "the work the user threw away must not be offered again"
        );
    }

    /// A reader writes nothing: a read-only open does not ask for the cache folder of the
    /// project, and the engine is told that there is no cache.
    #[test]
    fn a_read_only_open_asks_for_no_cache() {
        let engine = FakeEngine::new();
        let repo = FakeProjectRepository::new();
        let cache = FakeCacheLocation::new();
        let mut h = SessionHandler::new(engine)
            .with_repository(Box::new(repo.clone()))
            .with_cache_location(Arc::new(cache.clone()));
        repo.will_open(opened(false, true));
        run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: true,
            },
        )
        .unwrap();
        assert!(
            repo.cache_dir_calls().is_empty(),
            "a reader writes nothing into the project folder"
        );
        assert_eq!(cache.current(), None);
    }

    /// A reader writes nothing: a project that is open read-only can still be closed with
    /// a discard, and the autosave of an earlier session is left alone.
    #[test]
    fn a_read_only_project_can_be_closed_with_a_discard() {
        let engine = FakeEngine::new();
        let repo = FakeProjectRepository::new();
        let mut h = SessionHandler::new(engine).with_repository(Box::new(repo.clone()));
        repo.will_open(opened(false, true));
        run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: true,
            },
        )
        .unwrap();
        run(
            &mut h,
            Command::CloseProject {
                discard_changes: true,
            },
        )
        .expect("a reader may close its project");
        assert!(h.project().is_none());
    }

    /// The audio files the repository was asked to remove.
    fn removed_audio_calls(repo: &FakeProjectRepository) -> Vec<String> {
        repo.calls()
            .into_iter()
            .filter_map(|call| match call {
                RepositoryCall::RemoveAudio { relative, .. } => Some(relative),
                _ => None,
            })
            .collect()
    }

    /// The plan of a legacy project that holds `files`.
    fn plan(files: &[&str]) -> LegacyPlan {
        LegacyPlan {
            name: ProjectName::new("Old Song").unwrap(),
            audio_files: files
                .iter()
                .map(|f| PathBuf::from(format!("/old/Old Song/{f}")))
                .collect(),
            report: ImportReport {
                carried: files.iter().map(|f| (*f).to_owned()).collect(),
                skipped: vec![SkippedItem {
                    item: "beats.json".into(),
                    reason: "tempo data waits for the tempo sub-project".into(),
                }],
            },
            regions: Vec::new(),
        }
    }

    /// A handler that can import a legacy project.
    fn legacy_session(
        plan: LegacyPlan,
    ) -> (
        SessionHandler<FakeEngine>,
        FakeProjectRepository,
        FakeJobRunner,
        FakeLegacyScanner,
    ) {
        let repo = FakeProjectRepository::new();
        let runner = FakeJobRunner::new();
        let scanner = FakeLegacyScanner::new(plan);
        let h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(repo.clone()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()))
            .with_legacy(Box::new(scanner.clone()));
        (h, repo, runner, scanner)
    }

    /// The command that imports the old project in `/old/Old Song`.
    fn legacy_command() -> Command {
        Command::ImportLegacyProject {
            source: PathBuf::from("/old/Old Song"),
            parent: PathBuf::from("/music"),
            sample_rate: SampleRate(48_000),
        }
    }

    #[test]
    fn a_legacy_import_creates_a_project_queues_the_audio_and_reports() {
        let (mut h, repo, runner, scanner) = legacy_session(plan(&["kick.wav", "snare.wav"]));
        let events = run(&mut h, legacy_command()).unwrap();
        assert!(
            matches!(&events[0], Event::ProjectOpened { path, .. } if path == &PathBuf::from("/music/Old Song.infamous"))
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, Event::JobStarted { .. }))
                .count(),
            2
        );
        assert!(
            matches!(events.last(), Some(Event::LegacyReport { report, .. }) if report.skipped.len() == 1)
        );
        assert_eq!(scanner.scanned(), vec![PathBuf::from("/old/Old Song")]);
        assert_eq!(
            repo.calls(),
            vec![RepositoryCall::Create(PathBuf::from("/music"))]
        );
        assert_eq!(h.project().unwrap().name().as_str(), "Old Song");
        // the audio arrives as ordinary undoable imports
        finish_next(&mut h, &runner);
        finish_next(&mut h, &runner);
        assert_eq!(h.project().unwrap().stems().len(), 2);
    }

    #[test]
    fn a_project_without_audio_still_opens_and_reports() {
        let (mut h, _, runner, _) = legacy_session(plan(&[]));
        let events = run(&mut h, legacy_command()).unwrap();
        assert!(runner.pending_labels().is_empty());
        assert!(matches!(events.last(), Some(Event::LegacyReport { .. })));
    }

    #[test]
    fn a_scan_failure_changes_nothing() {
        let (mut h, repo, _, scanner) = legacy_session(plan(&["a.wav"]));
        scanner.fail_with("not an infamous-audio project");
        assert_eq!(
            run(&mut h, legacy_command()),
            Err(AppError::Port {
                port: "LegacyScanner",
                message: "not an infamous-audio project".into()
            })
        );
        assert!(repo.calls().is_empty());
        assert!(h.project().is_none());
    }

    #[test]
    fn a_legacy_import_over_unsaved_changes_is_refused_before_scanning() {
        let (mut h, _, _, scanner) = legacy_session(plan(&["a.wav"]));
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        assert_eq!(run(&mut h, legacy_command()), Err(AppError::UnsavedChanges));
        assert!(scanner.scanned().is_empty());
    }

    #[test]
    fn an_existing_destination_is_an_error() {
        let (mut h, repo, _, _) = legacy_session(plan(&["a.wav"]));
        repo.fail_with(StorageError::Exists {
            path: PathBuf::from("/music/Old Song.infamous"),
        });
        assert!(matches!(
            run(&mut h, legacy_command()),
            Err(AppError::Storage(StorageError::Exists { .. }))
        ));
        assert!(h.project().is_none());
    }

    /// A graph is a new project with new id counters: the old project's file-name claims
    /// must not find a region in it — a same-named import would fill its stem into
    /// whatever region shares the id.
    #[test]
    fn loading_a_graph_clears_the_legacy_region_and_import_file_state() {
        let (mut h, _, _, _, _) = with_jobs();
        h.legacy_region_stems
            .insert("drums.wav".to_owned(), vec![RegionId(1)]);
        h.import_files.insert(JobId(1), "drums.wav".to_owned());
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        assert!(
            h.legacy_region_stems.is_empty(),
            "a stale file name must not find a region in the new graph"
        );
        assert!(
            h.import_files.is_empty(),
            "the running imports of the replaced project never report"
        );
    }

    /// A terminal report takes the file-name claim with it: no entry outlives its job.
    #[test]
    fn a_finished_import_job_takes_its_file_name_claim_with_it() {
        let (mut h, _, _, runner, _) = with_jobs();
        new_project(&mut h);
        let events = import(&mut h, &["kick"]);
        let &Event::JobStarted { id, .. } = &events[0] else {
            panic!("expected a started job, got {events:?}");
        };
        assert_eq!(
            h.import_files.get(&id).map(String::as_str),
            Some("kick.wav")
        );
        finish_next(&mut h, &runner);
        assert!(
            !h.import_files.contains_key(&id),
            "the finished job leaves no claim"
        );
    }

    /// A progress report is not terminal: the finish that follows still needs the name.
    #[test]
    fn a_progress_report_keeps_the_file_name_claim_for_the_finish() {
        let (mut h, _, _, runner, _) = with_jobs();
        new_project(&mut h);
        let events = import(&mut h, &["kick"]);
        let &Event::JobStarted { id, .. } = &events[0] else {
            panic!("expected a started job, got {events:?}");
        };
        run(
            &mut h,
            Command::JobUpdate(JobEvent::Progress { id, fraction: 0.5 }),
        )
        .unwrap();
        assert_eq!(
            h.import_files.get(&id).map(String::as_str),
            Some("kick.wav")
        );
        finish_next(&mut h, &runner);
        assert!(!h.import_files.contains_key(&id));
    }

    #[test]
    fn polling_the_engine_reports_its_notices_once() {
        let (mut h, engine) = handler();
        assert_eq!(run(&mut h, Command::PollEngine).unwrap(), vec![]);
        engine.push_notice(EngineNotice::XrunsIncreased(3));
        engine.push_notice(EngineNotice::DeviceLost);
        let events = run(&mut h, Command::PollEngine).unwrap();
        assert_eq!(
            events,
            vec![Event::EngineNotices(vec![
                EngineNotice::XrunsIncreased(3),
                EngineNotice::DeviceLost,
            ])]
        );
        assert_eq!(run(&mut h, Command::PollEngine).unwrap(), vec![]);
    }
}
