//! Ports for finding, installing and enabling plugins.

use std::path::PathBuf;

use infamous_domain::PluginId;

use crate::ports::PortError;

/// Who made a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginOrigin {
    /// Ships with the app and is verified by hash.
    FirstParty,
    /// Found in a system plugin folder; only usable with the experimental setting.
    ThirdParty,
}

/// Where a plugin is in its life cycle (spec section 6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginStatus {
    /// Ships with the app but is not installed yet.
    Available,
    /// Installed and switched off; not loaded.
    Disabled,
    /// Installed and ready to load.
    Enabled,
    /// Cannot be used; the reason is shown to the user.
    Broken {
        /// Why.
        reason: String,
    },
    /// Was active during a crash; enabling it again asks for confirmation first.
    NeedsConfirmation,
}

impl PluginOrigin {
    /// The origin in the machine spelling the tools and the logs use.
    ///
    /// This is the one spelling of an origin outside the prose a person reads: the MCP
    /// tool layer renders a plugin with it, and the desktop's plugin manager shows
    /// [`PluginOrigin::label`] instead.
    pub fn code(&self) -> &'static str {
        match self {
            Self::FirstParty => "first_party",
            Self::ThirdParty => "third_party",
        }
    }

    /// The origin as a person reads it.
    ///
    /// A third-party plugin is experimental: it is not verified by hash and it may crash
    /// the app, so the label says so.
    pub fn label(&self) -> &'static str {
        match self {
            Self::FirstParty => "Built in",
            Self::ThirdParty => "Third party (experimental)",
        }
    }
}

impl PluginStatus {
    /// The status in the machine spelling the tools and the logs use.
    ///
    /// This is the one spelling of a status outside the prose a person reads: the MCP
    /// tool layer renders a plugin with it, and the desktop's plugin manager shows
    /// [`PluginStatus::label`] instead.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Disabled => "disabled",
            Self::Enabled => "enabled",
            Self::Broken { .. } => "broken",
            Self::NeedsConfirmation => "needs_confirmation",
        }
    }

    /// The status as a person reads it.
    ///
    /// A broken plugin is shown as "Broken" and its reason is shown beside it, so the
    /// reason is not part of the label.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Available => "Not installed",
            Self::Disabled => "Installed, off",
            Self::Enabled => "On",
            Self::Broken { .. } => "Broken",
            Self::NeedsConfirmation => "Was active during a crash",
        }
    }
}

/// What the catalog knows about one plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfo {
    /// CLAP id.
    pub id: PluginId,
    /// Display name.
    pub name: String,
    /// Vendor.
    pub vendor: String,
    /// Version string of the installed or available file.
    pub version: String,
    /// One-line description.
    pub description: Option<String>,
    /// CLAP feature tags.
    pub features: Vec<String>,
    /// First or third party.
    pub origin: PluginOrigin,
    /// Life-cycle state.
    pub status: PluginStatus,
    /// For an installed first-party plugin: the version of the newer bundled copy, if the app
    /// ships one. `install` upgrades to it.
    pub update_available: Option<String>,
}

/// The file to load for a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginLocation {
    /// The CLAP bundle.
    pub path: PathBuf,
    /// Version of the file at `path`.
    pub version: String,
}

/// Why a plugin cannot be loaded right now.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LocateError {
    /// No such plugin is installed.
    #[error("plugin {0:?} is not installed")]
    NotInstalled(PluginId),
    /// The plugin is installed but switched off.
    #[error("plugin {0:?} is disabled")]
    Disabled(PluginId),
    /// The plugin is installed but unusable (failed verification, scan failure, crash suspect).
    #[error("plugin {id:?} cannot be used: {reason}")]
    Unusable {
        /// The plugin.
        id: PluginId,
        /// Why.
        reason: String,
    },
}

/// Finds the file of an enabled plugin. Used by the audio engine when it creates an effect.
///
/// **This is not a pure query.** A successful `locate` is the engine's "about to load this" call,
/// and an implementation may act on that: the folder catalog re-verifies a first-party bundle's
/// hash against its manifest right before returning the path (one read and SHA-256 of the bundle,
/// on the thread that creates the effect), and records a third-party plugin as *loaded* in the
/// crash ledger (D12) — which has to happen before the library runs, and this is the last call
/// before it does. A read-only implementation answers `NotInstalled` instead of writing. Tests:
/// `locate_records_a_loaded_third_party_plugin_exactly_once_and_nothing_else`.
pub trait PluginLocator: Send + Sync {
    /// The file to load for `id`, or why there is none.
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError>;
}

/// The plugin catalog: what exists, what is installed and what is enabled.
pub trait PluginCatalog: PluginLocator {
    /// Every known plugin.
    fn list(&self) -> Vec<PluginInfo>;
    /// Looks at the plugin folders again and returns the new list.
    fn rescan(&self) -> Result<Vec<PluginInfo>, PortError>;
    /// Installs an available plugin into the app-managed folder (disabled until enabled).
    fn install(&self, id: &PluginId) -> Result<(), PortError>;
    /// Removes an installed plugin; first-party plugins become available again.
    fn uninstall(&self, id: &PluginId) -> Result<(), PortError>;
    /// Enables or disables an installed plugin. Enabling a crash suspect confirms it.
    fn set_enabled(&self, id: &PluginId, enabled: bool) -> Result<(), PortError>;
}
