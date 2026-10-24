//! Commands: the single way to ask the application to do something (spec section 2).

use std::collections::BTreeSet;
use std::path::PathBuf;

use infamous_domain::{
    AppSettings, ChainTarget, EffectKind, ExportFormat, ExportMode, GraphSpec, LoopRegion,
    PluginId, ProjectName, RegionColour, RegionId, SlotId, StemId,
};
use infamous_units::{Db, FrameCount, SampleRate};

use crate::diagnostics::{LogQuery, LogSettings};
use crate::job_ports::{JobEvent, JobId};

/// Identifies one command execution; appears in logs as `command.id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(pub u64);

/// What the user asks for when the mix is exported.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportRequest {
    /// The file to write.
    pub path: PathBuf,
    /// The file format.
    pub format: ExportFormat,
    /// How the mix is finalised.
    pub mode: ExportMode,
    /// The loudness target in LUFS (loudness mode).
    pub target_lufs: f64,
    /// The true-peak ceiling in dBFS.
    pub ceiling_db: f64,
}

/// How often a region export may repeat its region.
pub const MAX_REPETITIONS: u8 = 16;

/// What a region export renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionExportKind {
    /// One file: the whole graph, master chain and limiter, in the requested finalise
    /// mode.
    Mixdown,
    /// One file per stem in the region's set (empty means every prepared stem, W10),
    /// each through its own chain and fader, without the master section and finalised
    /// at unity gain so the files line up when stacked.
    Stems,
}

/// What the user asks for when a region is exported.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionExportRequest {
    /// The region to export.
    pub region: RegionId,
    /// Whether the export is one mixdown or one file per stem.
    pub kind: RegionExportKind,
    /// How often the region is rendered in one continuous render; 1…
    /// [`MAX_REPETITIONS`].
    pub repetitions: u8,
    /// The file format.
    pub format: ExportFormat,
    /// How the mix is finalised (the mixdown only; stems are finalised at unity).
    pub mode: ExportMode,
    /// The loudness target in LUFS (loudness mode).
    pub target_lufs: f64,
    /// The true-peak ceiling in dBFS.
    pub ceiling_db: f64,
}

/// Which handler executes a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandTarget {
    /// Logging and diagnostics.
    Diagnostics,
    /// The open project and the audio engine.
    Session,
    /// The plugin catalog.
    Plugins,
    /// The user settings.
    Settings,
}

/// Every action the application accepts. Later sub-projects add variants.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Report the active log settings.
    GetLogSettings,
    /// Validate and apply new log settings at runtime.
    SetLogSettings(LogSettings),
    /// Read stored log records.
    QueryLogs(LogQuery),
    /// Load or update the whole graph.
    LoadGraph(GraphSpec),
    /// Start playback.
    Play,
    /// Pause playback.
    Pause,
    /// Move the transport.
    Seek(FrameCount),
    /// Set or clear the loop region.
    SetLoop(Option<LoopRegion>),
    /// Set a stem's trim.
    SetTrim {
        /// Target stem.
        stem: StemId,
        /// New trim.
        trim: Db,
    },
    /// Set a stem's fader.
    SetGain {
        /// Target stem.
        stem: StemId,
        /// New fader level.
        fader: Db,
    },
    /// Set a stem's pan.
    SetPan {
        /// Target stem.
        stem: StemId,
        /// −1 … +1.
        pan: f32,
    },
    /// Mute or unmute a stem.
    Mute {
        /// Target stem.
        stem: StemId,
        /// New state.
        muted: bool,
    },
    /// Solo or unsolo a stem.
    Solo {
        /// Target stem.
        stem: StemId,
        /// New state.
        solo: bool,
    },
    /// Enable or disable the master safety limiter.
    SetSafetyLimiter(bool),
    /// Report the engine health.
    GetEngineHealth,
    /// Ask the engine what happened since the last poll (device events, counters).
    PollEngine,
    /// Recover from a lost audio device, if one is waiting.
    ///
    /// The recovery opens the device again and builds the plugin instances again: it
    /// takes as long as the device needs, so it does not belong in the heartbeat of the
    /// app. The app sends this command at a lower rate than it polls the engine.
    RecoverDevice,
    /// List the known plugins with their status.
    ListPlugins,
    /// Look at the plugin folders again and report what they hold.
    RescanPlugins,
    /// Install an available plugin into the app-managed folder.
    InstallPlugin(PluginId),
    /// Remove an installed plugin; first-party plugins become available again.
    UninstallPlugin(PluginId),
    /// Enable or disable an installed plugin.
    SetPluginEnabled {
        /// Target plugin (CLAP id).
        id: PluginId,
        /// New state.
        enabled: bool,
    },
    /// Start coalescing the edits that follow into one undo step.
    BeginGesture,
    /// Finish the open gesture.
    EndGesture,
    /// Abandon the open gesture and put the project back where the gesture began; no undo
    /// step is recorded.
    CancelGesture,
    /// Undo the last step.
    Undo,
    /// Redo the last undone step.
    Redo,
    /// Add an effect to a chain; `index` `None` appends it.
    AddEffect {
        /// The chain to add it to.
        target: ChainTarget,
        /// The effect to instantiate.
        kind: EffectKind,
        /// Where in the chain it goes; `None` appends it.
        index: Option<usize>,
    },
    /// Take an effect out of its chain.
    RemoveEffect(SlotId),
    /// Move an effect inside its own chain.
    MoveEffect {
        /// The effect to move.
        slot: SlotId,
        /// Its new position.
        index: usize,
    },
    /// Bypass or engage an effect.
    SetEffectBypass {
        /// The effect.
        slot: SlotId,
        /// Whether it is skipped.
        bypassed: bool,
    },
    /// Change one parameter of a plugin effect.
    SetEffectParam {
        /// The effect.
        slot: SlotId,
        /// The parameter id inside the plugin.
        param: u32,
        /// The new value, in the plugin's own units.
        value: f64,
    },
    /// Report the parameters of a plugin effect.
    GetEffectParams(SlotId),
    /// Create a project folder and open the new project.
    NewProject {
        /// The name of the new project.
        name: ProjectName,
        /// The folder the project folder is created in.
        parent: PathBuf,
        /// The sample rate of the new project.
        sample_rate: SampleRate,
    },
    /// Open a project folder.
    OpenProject {
        /// The folder to open.
        path: PathBuf,
        /// Whether the project is opened read-only.
        read_only: bool,
    },
    /// Open a project folder from its autosave, after a crash.
    OpenRecovered {
        /// The folder to recover.
        path: PathBuf,
    },
    /// Write the open project to its folder.
    SaveProject,
    /// Close the open project.
    CloseProject {
        /// Whether the unsaved changes are thrown away.
        discard_changes: bool,
    },
    /// Write the autosave copy of the open project.
    Autosave,
    /// Throw the autosave copy of the open project away.
    ///
    /// The autosave holds the work that was not saved. When that work is thrown away, the
    /// autosave must not be offered for recovery again.
    DiscardAutosave,
    /// Report the current user settings.
    GetSettings,
    /// Replace the user settings; invalid values are replaced and reported.
    SetSettings(Box<AppSettings>),
    /// Remember a project folder in the recent list.
    NoteRecentProject(PathBuf),
    /// Import files into the open project; one job per file.
    ImportStems(Vec<PathBuf>),
    /// Take a stem out of the project.
    RemoveStem(StemId),
    /// Give a stem another name.
    RenameStem {
        /// The stem to rename.
        stem: StemId,
        /// Its new name.
        name: String,
    },
    /// Hand a job's report to the session.
    JobUpdate(JobEvent),
    /// Ask a job to stop.
    CancelJob(JobId),
    /// Render the mix to a file; the render runs as a background job.
    ExportMix(Box<ExportRequest>),
    /// Export a region as a mixdown or as one file per stem, repeated 1…16 times; the
    /// render runs as a background job and records no undo step.
    ExportRegion(Box<RegionExportRequest>),
    /// Create a region over a span of the timeline.
    AddRegion {
        /// Where it starts.
        start: FrameCount,
        /// Where it ends, after `start`.
        end: FrameCount,
    },
    /// Give a region another name.
    RenameRegion {
        /// The region to rename.
        region: RegionId,
        /// Its new name.
        name: String,
    },
    /// Give a region another colour.
    SetRegionColour {
        /// The region to recolour.
        region: RegionId,
        /// Its new palette colour.
        colour: RegionColour,
    },
    /// Set whether a region's export offers repetitions by default.
    SetRegionLooping {
        /// The region to switch.
        region: RegionId,
        /// Its new looping flag.
        looping: bool,
    },
    /// Set the stems a region's export renders; empty means all stems.
    SetRegionStems {
        /// The region to switch.
        region: RegionId,
        /// The stems its export renders.
        stems: BTreeSet<StemId>,
    },
    /// Move a region, keeping its length.
    MoveRegion {
        /// The region to move.
        region: RegionId,
        /// Its new start.
        start: FrameCount,
    },
    /// Give a region a new span.
    ResizeRegion {
        /// The region to resize.
        region: RegionId,
        /// Its new start.
        start: FrameCount,
        /// Its new end, after `start`.
        end: FrameCount,
    },
    /// Take a region out of the project.
    RemoveRegion(RegionId),
    /// Import an old Python project into a new project.
    ImportLegacyProject {
        /// The old project folder that is read.
        source: PathBuf,
        /// The folder the new project folder is created in.
        parent: PathBuf,
        /// The sample rate of the new project.
        sample_rate: SampleRate,
    },
}

impl Command {
    /// Stable name used in logs (`command.kind`) and metrics.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::GetLogSettings => "GetLogSettings",
            Self::SetLogSettings(_) => "SetLogSettings",
            Self::QueryLogs(_) => "QueryLogs",
            Self::LoadGraph(_) => "LoadGraph",
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::Seek(_) => "Seek",
            Self::SetLoop(_) => "SetLoop",
            Self::SetTrim { .. } => "SetTrim",
            Self::SetGain { .. } => "SetGain",
            Self::SetPan { .. } => "SetPan",
            Self::Mute { .. } => "Mute",
            Self::Solo { .. } => "Solo",
            Self::SetSafetyLimiter(_) => "SetSafetyLimiter",
            Self::GetEngineHealth => "GetEngineHealth",
            Self::PollEngine => "PollEngine",
            Self::RecoverDevice => "RecoverDevice",
            Self::ListPlugins => "ListPlugins",
            Self::RescanPlugins => "RescanPlugins",
            Self::InstallPlugin(_) => "InstallPlugin",
            Self::UninstallPlugin(_) => "UninstallPlugin",
            Self::SetPluginEnabled { .. } => "SetPluginEnabled",
            Self::BeginGesture => "BeginGesture",
            Self::EndGesture => "EndGesture",
            Self::CancelGesture => "CancelGesture",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::AddEffect { .. } => "AddEffect",
            Self::RemoveEffect(_) => "RemoveEffect",
            Self::MoveEffect { .. } => "MoveEffect",
            Self::SetEffectBypass { .. } => "SetEffectBypass",
            Self::SetEffectParam { .. } => "SetEffectParam",
            Self::GetEffectParams(_) => "GetEffectParams",
            Self::NewProject { .. } => "NewProject",
            Self::OpenProject { .. } => "OpenProject",
            Self::OpenRecovered { .. } => "OpenRecovered",
            Self::SaveProject => "SaveProject",
            Self::CloseProject { .. } => "CloseProject",
            Self::Autosave => "Autosave",
            Self::DiscardAutosave => "DiscardAutosave",
            Self::GetSettings => "GetSettings",
            Self::SetSettings(_) => "SetSettings",
            Self::NoteRecentProject(_) => "NoteRecentProject",
            Self::ImportStems(_) => "ImportStems",
            Self::RemoveStem(_) => "RemoveStem",
            Self::RenameStem { .. } => "RenameStem",
            Self::JobUpdate(_) => "JobUpdate",
            Self::CancelJob(_) => "CancelJob",
            Self::ExportMix(_) => "ExportMix",
            Self::ExportRegion(_) => "ExportRegion",
            Self::AddRegion { .. } => "AddRegion",
            Self::RenameRegion { .. } => "RenameRegion",
            Self::SetRegionColour { .. } => "SetRegionColour",
            Self::SetRegionLooping { .. } => "SetRegionLooping",
            Self::SetRegionStems { .. } => "SetRegionStems",
            Self::MoveRegion { .. } => "MoveRegion",
            Self::ResizeRegion { .. } => "ResizeRegion",
            Self::RemoveRegion(_) => "RemoveRegion",
            Self::ImportLegacyProject { .. } => "ImportLegacyProject",
        }
    }

    /// The handler responsible for this command.
    pub fn target(&self) -> CommandTarget {
        match self {
            Self::GetLogSettings | Self::SetLogSettings(_) | Self::QueryLogs(_) => {
                CommandTarget::Diagnostics
            }
            Self::ListPlugins
            | Self::RescanPlugins
            | Self::InstallPlugin(_)
            | Self::UninstallPlugin(_)
            | Self::SetPluginEnabled { .. } => CommandTarget::Plugins,
            Self::GetSettings | Self::SetSettings(_) | Self::NoteRecentProject(_) => {
                CommandTarget::Settings
            }
            _ => CommandTarget::Session,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_commands_have_stable_names_and_the_plugin_target() {
        let cases = [
            (Command::ListPlugins, "ListPlugins"),
            (Command::RescanPlugins, "RescanPlugins"),
            (
                Command::InstallPlugin(PluginId("com.example.a".into())),
                "InstallPlugin",
            ),
            (
                Command::UninstallPlugin(PluginId("com.example.a".into())),
                "UninstallPlugin",
            ),
            (
                Command::SetPluginEnabled {
                    id: PluginId("com.example.a".into()),
                    enabled: true,
                },
                "SetPluginEnabled",
            ),
        ];
        for (command, name) in cases {
            assert_eq!(command.kind(), name);
            assert_eq!(command.target(), CommandTarget::Plugins);
        }
    }
}
