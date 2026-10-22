//! What the window shows about the open project.
//!
//! These are plain data: the views (Tasks 28–35) wrap them in Vizia signals. Nothing here
//! talks to a port or sends a command; the model builds them from the events the
//! application emits.

use std::path::PathBuf;

use infamous_application::{Peak, PluginInfo, PluginStatus};
use infamous_domain::{
    CLAP_KIND_PREFIX, CacheKey, EffectSlot, LoopRegion, SlotId, StemId, StemMix,
};
use infamous_units::{FrameCount, SampleRate};

/// The open project, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectView {
    /// The project's name.
    pub name: String,
    /// The folder it lives in; `None` while it is only in memory.
    pub path: Option<PathBuf>,
    /// Whether the folder may not be written.
    pub read_only: bool,
    /// Whether the project has changes that are not saved yet.
    pub dirty: bool,
}

/// One stem, as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct StemView {
    /// The stem.
    pub id: StemId,
    /// Its name.
    pub name: String,
    /// Its mixer state.
    pub mix: StemMix,
    /// Whether its audio is decoded and ready to play.
    pub ready: bool,
    /// The cache entry its waveform is keyed by; `None` while the stem is not prepared.
    ///
    /// The key is the cache entry, not the stem: an undo that brings the stem back finds
    /// its waveform in [`super::AppModel::waveforms`] at once (review focus 1).
    pub cache_key: Option<CacheKey>,
    /// Its peak since the last snapshot.
    pub peak: Peak,
    /// The effects before the inserts.
    pub input_slots: Vec<SlotView>,
    /// The insert effects.
    pub insert_slots: Vec<SlotView>,
}

/// One effect slot, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotView {
    /// The slot.
    pub id: SlotId,
    /// The effect it holds, as the project spells it (`gain`, `clap:<plugin id>`).
    pub kind: String,
    /// What the slot is called: the plugin's name, or the kind itself.
    pub title: String,
    /// Whether the effect is skipped.
    pub bypassed: bool,
    /// Whether the plugin is missing: not installed, not enabled, or unknown.
    pub missing: bool,
}

/// What identifies a strip of the mixer.
///
/// The mixer rebuilds a strip only when this changes: the list of the strips is the
/// **structure** of the mixer, and a fader that moves does not change it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripKey {
    /// The stem the strip belongs to.
    pub id: StemId,
    /// The stem's display name.
    pub name: String,
    /// Whether the stem's audio is ready to play.
    pub ready: bool,
    /// The insert effects the strip's summary line shows.
    pub inserts: Vec<SlotView>,
}

/// The master section, as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct MasterView {
    /// Whether the true-peak safety limiter is active.
    pub safety_limiter: bool,
    /// The master chain.
    pub slots: Vec<SlotView>,
    /// The peak of the master bus since the last snapshot.
    pub peak: Peak,
}

impl Default for MasterView {
    fn default() -> Self {
        Self {
            safety_limiter: true,
            slots: Vec::new(),
            peak: Peak::default(),
        }
    }
}

/// The transport, as the window shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportView {
    /// Whether the transport is playing.
    pub playing: bool,
    /// The position being heard.
    pub position: FrameCount,
    /// The length of the longest prepared stem.
    pub length: FrameCount,
    /// The loop region, if there is one.
    pub loop_region: Option<LoopRegion>,
    /// The rate the project runs at.
    pub sample_rate: SampleRate,
}

impl Default for TransportView {
    fn default() -> Self {
        Self {
            playing: false,
            position: FrameCount(0),
            length: FrameCount(0),
            loop_region: None,
            sample_rate: SampleRate(48_000),
        }
    }
}

/// What a slot is called, and whether its plugin is missing.
///
/// A built-in kind (`gain`) is called by its own name and is never missing. A plugin kind
/// (`clap:<plugin id>`) is called by the plugin's name when the catalog knows the plugin and
/// it is enabled; otherwise it is missing, and it is called by the bare plugin id when the
/// catalog does not know it at all.
pub fn slot_title(kind: &str, plugins: &[PluginInfo]) -> (String, bool) {
    let Some(id) = kind.strip_prefix(CLAP_KIND_PREFIX) else {
        return (kind.to_owned(), false);
    };
    match plugins.iter().find(|p| p.id.0 == id) {
        Some(info) => (info.name.clone(), info.status != PluginStatus::Enabled),
        None => (id.to_owned(), true),
    }
}

/// What the window shows for one effect slot.
pub fn slot_view(slot: &EffectSlot, plugins: &[PluginInfo]) -> SlotView {
    let (title, missing) = slot_title(&slot.kind.0, plugins);
    SlotView {
        id: slot.id,
        kind: slot.kind.0.clone(),
        title,
        bypassed: slot.bypassed,
        missing,
    }
}
