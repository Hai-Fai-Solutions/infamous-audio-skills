//! Pure domain model of infamous-audio: stems, mixer state, effect slots, loop and graph.
//!
//! Rules (architecture spec, section 1): no I/O, no threads, no serialization, no logging.
//! Errors are returned as values.

mod chain_edit;
mod graph;
mod plugin;
mod project;
mod project_name;
mod region;
mod settings;
mod stem;
mod transport;

pub use chain_edit::{ChainSection, ChainTarget, RemovedSlot};
pub use graph::{
    GraphError, GraphSpec, MAX_INPUT_SLOTS, MAX_INSERT_SLOTS, MAX_MASTER_CEILING, MAX_MASTER_SLOTS,
    MAX_STEMS, MIN_MASTER_CEILING, MasterSpec, StemSpec,
};
pub use plugin::{CLAP_KIND_PREFIX, EffectState, PluginId};
pub use project::{
    IdCounter, PreparedStem, Project, ProjectError, ProjectParts, ProjectStem, StemSource,
};
pub use project_name::{ProjectName, ProjectNameError};
pub use region::{
    MAX_NAME_CHARS, MAX_REGIONS, NameError, REGION_COLOURS, Region, RegionColour, RegionError,
    RegionId, RegionName, RegionSpan, display_name,
};
pub use settings::{
    AppSettings, AudioSettings, ExportFormat, ExportMode, ExportSettings, PluginSettings,
    SettingsWarning, UiSettings,
};
pub use stem::{BusId, CacheKey, Channels, EffectKind, EffectSlot, SlotId, StemId, StemMix};
pub use transport::{LoopError, LoopRegion, TimeMap};
