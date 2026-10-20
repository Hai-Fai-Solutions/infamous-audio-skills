//! Commands: the single way to ask the application to do something (spec section 2).

use infamous_domain::{GraphSpec, LoopRegion, PluginId, StemId};
use infamous_units::{Db, FrameCount};

use crate::diagnostics::{LogQuery, LogSettings};

/// Identifies one command execution; appears in logs as `command.id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(pub u64);

/// Which handler executes a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandTarget {
    /// Logging and diagnostics.
    Diagnostics,
    /// The open project and the audio engine.
    Session,
    /// The plugin catalog.
    Plugins,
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
    /// Undo the last step.
    Undo,
    /// Redo the last undone step.
    Redo,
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
            Self::ListPlugins => "ListPlugins",
            Self::RescanPlugins => "RescanPlugins",
            Self::InstallPlugin(_) => "InstallPlugin",
            Self::UninstallPlugin(_) => "UninstallPlugin",
            Self::SetPluginEnabled { .. } => "SetPluginEnabled",
            Self::BeginGesture => "BeginGesture",
            Self::EndGesture => "EndGesture",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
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
