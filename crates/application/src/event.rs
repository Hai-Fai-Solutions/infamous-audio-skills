//! Events: what happened as a result of a command. The UI updates only from events.

use infamous_domain::{LoopRegion, PluginId, Project, StemId, StemMix};
use infamous_units::FrameCount;

use crate::diagnostics::{LogQueryResult, LogSettings};
use crate::engine_ports::EngineHealth;
use crate::plugin_ports::PluginInfo;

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
}
