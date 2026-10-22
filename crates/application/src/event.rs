//! Events: what happened as a result of a command. The UI updates only from events.

use std::path::PathBuf;
use std::sync::Arc;

use infamous_domain::{
    AppSettings, CacheKey, ChainTarget, LoopRegion, PluginId, Project, Region, RegionId,
    SettingsWarning, SlotId, StemId, StemMix,
};
use infamous_dsp::PeakPyramid;
use infamous_units::FrameCount;

use crate::diagnostics::{LogQueryResult, LogSettings};
use crate::engine_ports::{EffectParam, EngineHealth};
use crate::job_ports::{JobId, JobKind};
use crate::legacy_ports::ImportReport;
use crate::plugin_ports::PluginInfo;
use crate::render_mix::RenderOutcome;
use crate::telemetry_ports::EngineNotice;

/// Outcome notifications emitted by command handlers.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Answer to `GetLogSettings`.
    LogSettingsReported(LogSettings),
    /// New log settings are active.
    LogSettingsChanged(LogSettings),
    /// Answer to `QueryLogs`.
    LogsQueried(LogQueryResult),
    /// The graph was loaded.
    GraphLoaded {
        /// Number of stems.
        stems: usize,
    },
    /// A stem's mix state changed.
    MixChanged {
        /// The stem.
        stem: StemId,
        /// Its new mix state.
        mix: StemMix,
    },
    /// Playback started.
    Played,
    /// Playback paused.
    Paused,
    /// The transport moved.
    Sought(FrameCount),
    /// The loop region changed.
    LoopChanged(Option<LoopRegion>),
    /// The safety limiter was switched.
    SafetyLimiterChanged(bool),
    /// Answer to `GetEngineHealth`.
    EngineHealthReported(EngineHealth),
    /// What happened inside the engine since the last poll.
    EngineNotices(Vec<EngineNotice>),
    /// Answer to `ListPlugins`.
    PluginsListed(Vec<PluginInfo>),
    /// Answer to `RescanPlugins`: the freshly scanned list.
    PluginsRescanned(Vec<PluginInfo>),
    /// A plugin was installed into the app-managed folder.
    PluginInstalled(PluginId),
    /// A plugin was removed from the app-managed folder.
    PluginUninstalled(PluginId),
    /// A plugin was enabled or disabled.
    PluginEnabledChanged {
        /// The plugin.
        id: PluginId,
        /// New state.
        enabled: bool,
    },
    /// The undo and redo availability changed (or was queried).
    HistoryChanged {
        /// Whether `Undo` would do something.
        can_undo: bool,
        /// Whether `Redo` would do something.
        can_redo: bool,
    },
    /// The whole project was replaced (undo, redo); rebuild everything shown from it.
    ProjectChanged(Box<Project>),
    /// An effect was added to a chain.
    EffectAdded {
        /// The fresh slot.
        slot: SlotId,
        /// The chain it went into.
        target: ChainTarget,
        /// Its position in that chain.
        index: usize,
    },
    /// An effect was taken out of its chain.
    EffectRemoved(SlotId),
    /// An effect moved inside its chain.
    EffectMoved {
        /// The effect that moved.
        slot: SlotId,
        /// Its new position.
        index: usize,
    },
    /// An effect was bypassed or engaged.
    EffectBypassChanged {
        /// The effect.
        slot: SlotId,
        /// Whether it is skipped.
        bypassed: bool,
    },
    /// One parameter of a plugin effect changed.
    EffectParamChanged {
        /// The effect.
        slot: SlotId,
        /// The parameter as it now stands.
        param: EffectParam,
    },
    /// Answer to `GetEffectParams`.
    EffectParamsReported {
        /// The effect.
        slot: SlotId,
        /// Its parameters, with their current values.
        params: Vec<EffectParam>,
    },
    /// A project was opened.
    ProjectOpened {
        /// The open project.
        project: Box<Project>,
        /// The folder it lives in.
        path: PathBuf,
        /// Whether the folder may not be written.
        read_only: bool,
    },
    /// An autosave is newer than the stored project: recovery is offered.
    RecoveryAvailable {
        /// The folder to recover.
        path: PathBuf,
    },
    /// The project was written to its folder.
    ProjectSaved {
        /// The folder it was written to.
        path: PathBuf,
    },
    /// The autosave copy of the project was written.
    Autosaved,
    /// The project was closed.
    ProjectClosed,
    /// The project gained or lost unsaved changes.
    DirtyChanged(bool),
    /// Answer to `GetSettings`.
    SettingsReported(Box<AppSettings>),
    /// The settings were changed; the warnings name the values that were replaced.
    SettingsChanged {
        /// The settings as they are now.
        settings: Box<AppSettings>,
        /// The values that were replaced by their default.
        warnings: Vec<SettingsWarning>,
    },
    /// A job was handed to the runner.
    JobStarted {
        /// The job.
        id: JobId,
        /// What kind of job it is.
        kind: JobKind,
        /// What the user sees while it runs.
        label: String,
    },
    /// A job made progress.
    JobProgress {
        /// The job.
        id: JobId,
        /// How far it is, 0…1.
        fraction: f32,
    },
    /// A job finished successfully.
    JobFinished(JobId),
    /// A job failed.
    JobFailed {
        /// The job.
        id: JobId,
        /// What the user saw while it ran.
        label: String,
        /// Why it failed.
        message: String,
    },
    /// A job was cancelled.
    JobCancelled(JobId),
    /// A stem was added to the project.
    StemAdded {
        /// The fresh stem.
        stem: StemId,
    },
    /// A stem's audio is decoded and ready.
    StemReady {
        /// The stem.
        stem: StemId,
    },
    /// A stem was taken out of the project.
    StemRemoved(StemId),
    /// A stem was renamed.
    StemRenamed {
        /// The stem.
        stem: StemId,
        /// Its new name.
        name: String,
    },
    /// A stem's audio cannot be used.
    StemUnavailable {
        /// The stem.
        stem: StemId,
        /// Why it cannot be used.
        reason: String,
    },
    /// The waveform peaks of a cache entry are ready to show.
    PeaksReady {
        /// The cache entry the peaks belong to; the UI keys its waveforms by it, so an undo
        /// that brings a stem back finds its peaks again.
        key: CacheKey,
        /// The peaks, built in the background job.
        peaks: Arc<PeakPyramid>,
    },
    /// A peaks job failed: the cache entry has no peaks to show.
    PeaksFailed {
        /// The cache entry that has no peaks.
        key: CacheKey,
        /// Why the job failed.
        reason: String,
    },
    /// The mix was written to a file.
    ExportFinished {
        /// The file that was written.
        path: PathBuf,
        /// What the render measured.
        outcome: RenderOutcome,
    },
    /// A region was written to one file (mixdown) or one file per stem.
    RegionExported {
        /// The region that was exported.
        region: RegionId,
        /// The files that were written.
        paths: Vec<PathBuf>,
    },
    /// An old project was imported: what was carried over and what was left behind.
    LegacyReport {
        /// The old project folder that was read.
        source: PathBuf,
        /// What was carried over and what was left behind.
        report: ImportReport,
    },
    /// A region was created; the list follows in `RegionsChanged`.
    RegionAdded(RegionId),
    /// The regions as they now stand, sorted by start.
    RegionsChanged(Vec<Region>),
}
