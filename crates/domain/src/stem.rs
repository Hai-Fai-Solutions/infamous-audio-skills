//! Identifiers and per-stem values.

use std::collections::BTreeMap;

use infamous_units::Db;

use crate::plugin::EffectState;

/// Identifies a stem within a graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StemId(pub u32);

/// Identifies an effect slot; unique across the whole graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotId(pub u32);

/// Name of a prepared source in the cache.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey(pub String);

/// Which effect a slot holds; the engine resolves it through its effect registry.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EffectKind(pub String);

/// Where a stem is routed. Only the master exists today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BusId {
    /// The master bus.
    Master,
}

/// Channel layout of a stem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channels {
    /// One channel.
    Mono,
    /// Two channels.
    Stereo,
}

impl Channels {
    /// Number of channels.
    pub fn count(self) -> usize {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
        }
    }

    /// Layout for a channel count, if supported.
    pub fn from_count(count: usize) -> Option<Self> {
        match count {
            1 => Some(Self::Mono),
            2 => Some(Self::Stereo),
            _ => None,
        }
    }
}

/// One effect in a chain.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectSlot {
    /// Graph-wide unique id.
    pub id: SlotId,
    /// Effect to instantiate.
    pub kind: EffectKind,
    /// Skipped when true.
    pub bypassed: bool,
    /// Construction parameters of a built-in effect, keyed by the plain parameter name
    /// (`db`, `hz`). A plugin slot carries its current values under the module-qualified
    /// parameter key instead (`Env/Amount`, or the display name for a top-level
    /// parameter), so two parameters with the same display name in different modules
    /// never share a key (final review L-3).
    pub params: BTreeMap<String, f32>,
    /// Saved state of a plugin effect, loaded right after the plugin is created.
    pub state: Option<EffectState>,
}

/// Mixer state of one stem.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StemMix {
    /// Input gain before the chain.
    pub trim: Db,
    /// Fader after the chain.
    pub fader: Db,
    /// −1 (left) … +1 (right).
    pub pan: f32,
    /// Silences the stem unless a solo is active.
    pub mute: bool,
    /// Solo; overrides mute.
    pub solo: bool,
    /// Inverts the polarity at the trim stage.
    pub polarity_inverted: bool,
}

impl Default for StemMix {
    fn default() -> Self {
        Self {
            trim: Db::ZERO,
            fader: Db::ZERO,
            pan: 0.0,
            mute: false,
            solo: false,
            polarity_inverted: false,
        }
    }
}

impl StemMix {
    /// Whether the stem is heard, given whether any stem in the graph is soloed.
    pub fn audible(&self, any_solo: bool) -> bool {
        if any_solo { self.solo } else { !self.mute }
    }
}
