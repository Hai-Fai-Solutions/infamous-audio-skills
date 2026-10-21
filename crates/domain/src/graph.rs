//! The graph description the engine plays: stems, their chains and the master.

use std::collections::HashSet;

use infamous_units::{Db, FrameCount, SampleRate};

use crate::stem::{BusId, CacheKey, Channels, EffectSlot, SlotId, StemId, StemMix};
use crate::transport::TimeMap;

/// Most input slots per stem (mic-amp style section).
pub const MAX_INPUT_SLOTS: usize = 3;
/// Most insert slots per stem.
pub const MAX_INSERT_SLOTS: usize = 8;
/// Most slots on the master chain.
pub const MAX_MASTER_SLOTS: usize = 8;
/// Most stems in a graph.
pub const MAX_STEMS: usize = 64;

/// One stem of the graph.
#[derive(Debug, Clone, PartialEq)]
pub struct StemSpec {
    /// Unique id.
    pub id: StemId,
    /// Display name.
    pub name: String,
    /// Prepared source (cache key).
    pub source: CacheKey,
    /// Channel layout of the source.
    pub channels: Channels,
    /// Length of the source in project frames.
    pub frames: FrameCount,
    /// Output bus.
    pub output: BusId,
    /// Mixer state.
    pub mix: StemMix,
    /// Input slots (before the inserts).
    pub input_slots: Vec<EffectSlot>,
    /// Insert slots.
    pub insert_slots: Vec<EffectSlot>,
    /// Warp stage map (identity today).
    pub time_map: TimeMap,
}

/// The master section.
#[derive(Debug, Clone, PartialEq)]
pub struct MasterSpec {
    /// Master effect chain.
    pub slots: Vec<EffectSlot>,
    /// Whether the true-peak safety limiter is active.
    pub safety_limiter: bool,
    /// Ceiling of the safety limiter.
    pub ceiling: Db,
}

impl Default for MasterSpec {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            safety_limiter: true,
            ceiling: Db(-1.0),
        }
    }
}

/// The lowest ceiling the safety limiter may have, in dBFS.
///
/// The same range as the ceiling of an exported file (`crates/domain/src/settings.rs`): a limiter
/// below it silences the project, one above it is not a limiter any more.
pub const MIN_MASTER_CEILING: f32 = -12.0;

/// The highest ceiling the safety limiter may have, in dBFS.
pub const MAX_MASTER_CEILING: f32 = 0.0;

/// Everything the engine needs to play a project.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphSpec {
    /// Project sample rate the engine runs at.
    pub sample_rate: SampleRate,
    /// Whether mono sources get the √2 pan compensation.
    pub mono_pan_compensation: bool,
    /// The stems.
    pub stems: Vec<StemSpec>,
    /// The master section.
    pub master: MasterSpec,
}

/// Why a graph is invalid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphError {
    /// More stems than [`MAX_STEMS`].
    #[error("too many stems: {0}")]
    TooManyStems(usize),
    /// Two stems share an id.
    #[error("duplicate stem id {0:?}")]
    DuplicateStem(StemId),
    /// A slot section is over its limit.
    #[error("too many {section} slots: {count} (max {max})")]
    TooManySlots {
        /// `input`, `insert` or `master`.
        section: &'static str,
        /// Slots present.
        count: usize,
        /// Slots allowed.
        max: usize,
    },
    /// Two slots share an id.
    #[error("duplicate slot id {0:?}")]
    DuplicateSlot(SlotId),
    /// Pan outside −1…+1 or not finite.
    #[error("pan out of range on stem {0:?}")]
    PanOutOfRange(StemId),
    /// A trim or fader value is not finite.
    #[error("non-finite mix value on stem {0:?}")]
    NonFiniteMix(StemId),
    /// The ceiling of the safety limiter is outside the range a limiter can work with.
    #[error("the master ceiling must be between -12 and 0 dBFS")]
    CeilingOutOfRange,
}

impl GraphSpec {
    /// An empty graph at `sample_rate`.
    pub fn new(sample_rate: SampleRate) -> Self {
        Self {
            sample_rate,
            mono_pan_compensation: true,
            stems: Vec::new(),
            master: MasterSpec::default(),
        }
    }

    /// Checks limits, unique ids and pan ranges.
    pub fn validate(&self) -> Result<(), GraphError> {
        if self.stems.len() > MAX_STEMS {
            return Err(GraphError::TooManyStems(self.stems.len()));
        }
        let mut stem_ids = HashSet::new();
        let mut slot_ids = HashSet::new();
        let mut check_slots = |section: &'static str, slots: &[EffectSlot], max: usize| {
            if slots.len() > max {
                return Err(GraphError::TooManySlots {
                    section,
                    count: slots.len(),
                    max,
                });
            }
            for slot in slots {
                if !slot_ids.insert(slot.id) {
                    return Err(GraphError::DuplicateSlot(slot.id));
                }
            }
            Ok(())
        };
        for stem in &self.stems {
            if !stem_ids.insert(stem.id) {
                return Err(GraphError::DuplicateStem(stem.id));
            }
            if !stem.mix.pan.is_finite() || stem.mix.pan.abs() > 1.0 {
                return Err(GraphError::PanOutOfRange(stem.id));
            }
            if !stem.mix.trim.to_linear().is_finite() || !stem.mix.fader.to_linear().is_finite() {
                return Err(GraphError::NonFiniteMix(stem.id));
            }
            check_slots("input", &stem.input_slots, MAX_INPUT_SLOTS)?;
            check_slots("insert", &stem.insert_slots, MAX_INSERT_SLOTS)?;
        }
        // The ceiling is what the limiter holds the mix to: a value outside the range would
        // silence the project or let it through, so it is refused here rather than in the file.
        if !self.master.ceiling.0.is_finite()
            || self.master.ceiling.0 < MIN_MASTER_CEILING
            || self.master.ceiling.0 > MAX_MASTER_CEILING
        {
            return Err(GraphError::CeilingOutOfRange);
        }
        check_slots("master", &self.master.slots, MAX_MASTER_SLOTS)
    }

    /// Length of the longest stem.
    pub fn length(&self) -> FrameCount {
        self.stems
            .iter()
            .map(|s| s.frames)
            .max()
            .unwrap_or_default()
    }

    /// True when at least one stem is soloed.
    pub fn any_solo(&self) -> bool {
        self.stems.iter().any(|s| s.mix.solo)
    }

    /// The stem with `id`.
    pub fn stem(&self, id: StemId) -> Option<&StemSpec> {
        self.stems.iter().find(|s| s.id == id)
    }

    /// Every effect slot of the graph: the input and insert slots of each stem in order, then the
    /// master chain.
    pub fn slots(&self) -> impl Iterator<Item = &EffectSlot> {
        self.stems
            .iter()
            .flat_map(|s| s.input_slots.iter().chain(s.insert_slots.iter()))
            .chain(self.master.slots.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stem::{BusId, CacheKey, Channels, EffectKind, EffectSlot, SlotId, StemId, StemMix};
    use crate::transport::TimeMap;
    use infamous_units::{FrameCount, SampleRate};
    use std::collections::BTreeMap;

    fn slot(id: u32) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind("gain".into()),
            bypassed: false,
            state: None,
            params: BTreeMap::new(),
        }
    }

    fn stem(id: u32, frames: u64) -> StemSpec {
        StemSpec {
            id: StemId(id),
            name: format!("stem {id}"),
            source: CacheKey(format!("k{id}")),
            channels: Channels::Mono,
            frames: FrameCount(frames),
            output: BusId::Master,
            mix: StemMix::default(),
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        }
    }

    fn graph(stems: Vec<StemSpec>) -> GraphSpec {
        let mut g = GraphSpec::new(SampleRate(48_000));
        g.stems = stems;
        g
    }

    #[test]
    fn a_plain_graph_is_valid_and_has_the_longest_stem_as_length() {
        let g = graph(vec![stem(1, 1_000), stem(2, 5_000)]);
        assert_eq!(g.validate(), Ok(()));
        assert_eq!(g.length(), FrameCount(5_000));
        assert!(g.stem(StemId(2)).is_some() && g.stem(StemId(9)).is_none());
    }

    #[test]
    fn duplicate_stem_ids_are_rejected() {
        let g = graph(vec![stem(1, 10), stem(1, 20)]);
        assert_eq!(g.validate(), Err(GraphError::DuplicateStem(StemId(1))));
    }

    #[test]
    fn a_master_ceiling_outside_the_range_is_rejected() {
        let mut g = graph(vec![]);
        g.master.ceiling = Db(-1.0);
        assert_eq!(g.validate(), Ok(()));
        // A ceiling the limiter cannot work with is refused, however it was reached.
        for ceiling in [1e30, 1.0, -13.0, f32::NAN, f32::INFINITY] {
            g.master.ceiling = Db(ceiling);
            assert_eq!(
                g.validate(),
                Err(GraphError::CeilingOutOfRange),
                "ceiling {ceiling}"
            );
        }
    }

    #[test]
    fn the_edges_of_the_ceiling_range_are_accepted() {
        let mut g = graph(vec![]);
        for ceiling in [MIN_MASTER_CEILING, MAX_MASTER_CEILING] {
            g.master.ceiling = Db(ceiling);
            assert_eq!(g.validate(), Ok(()), "ceiling {ceiling}");
        }
    }

    #[test]
    fn slot_limits_are_enforced_per_section() {
        let mut s = stem(1, 10);
        s.input_slots = (0..4).map(slot).collect();
        assert_eq!(
            graph(vec![s]).validate(),
            Err(GraphError::TooManySlots {
                section: "input",
                count: 4,
                max: MAX_INPUT_SLOTS
            })
        );
        let mut s = stem(1, 10);
        s.insert_slots = (0..9).map(slot).collect();
        assert!(matches!(
            graph(vec![s]).validate(),
            Err(GraphError::TooManySlots {
                section: "insert",
                ..
            })
        ));
        let mut g = graph(vec![]);
        g.master.slots = (0..9).map(slot).collect();
        assert!(matches!(
            g.validate(),
            Err(GraphError::TooManySlots {
                section: "master",
                ..
            })
        ));
    }

    #[test]
    fn slots_lists_stem_slots_before_the_master_chain() {
        let mut a = stem(1, 10);
        a.input_slots = vec![slot(1)];
        a.insert_slots = vec![slot(2)];
        let mut b = stem(2, 10);
        b.insert_slots = vec![slot(3)];
        let mut g = graph(vec![a, b]);
        g.master.slots = vec![slot(4)];
        let ids: Vec<u32> = g.slots().map(|s| s.id.0).collect();
        assert_eq!(ids, vec![1, 2, 3, 4]);
    }

    #[test]
    fn slot_ids_must_be_unique_across_the_graph() {
        let mut a = stem(1, 10);
        a.input_slots = vec![slot(7)];
        let mut b = stem(2, 10);
        b.insert_slots = vec![slot(7)];
        assert_eq!(
            graph(vec![a, b]).validate(),
            Err(GraphError::DuplicateSlot(SlotId(7)))
        );
    }

    #[test]
    fn pan_must_be_within_range_and_finite() {
        let mut s = stem(1, 10);
        s.mix.pan = 1.5;
        assert_eq!(
            graph(vec![s]).validate(),
            Err(GraphError::PanOutOfRange(StemId(1)))
        );
        let mut s = stem(1, 10);
        s.mix.pan = f32::NAN;
        assert_eq!(
            graph(vec![s]).validate(),
            Err(GraphError::PanOutOfRange(StemId(1)))
        );
    }

    #[test]
    fn non_finite_mix_gains_are_rejected() {
        let mut s = stem(1, 10);
        s.mix.fader = Db(f32::NAN);
        assert_eq!(
            graph(vec![s]).validate(),
            Err(GraphError::NonFiniteMix(StemId(1)))
        );
        let mut s = stem(1, 10);
        s.mix.trim = Db(f32::NAN);
        assert_eq!(
            graph(vec![s]).validate(),
            Err(GraphError::NonFiniteMix(StemId(1)))
        );
    }

    #[test]
    fn overflowing_mix_gains_are_rejected() {
        let mut s = stem(1, 10);
        s.mix.fader = Db(800.0);
        assert_eq!(
            graph(vec![s]).validate(),
            Err(GraphError::NonFiniteMix(StemId(1)))
        );
    }

    #[test]
    fn solo_overrides_mute_and_silences_the_rest() {
        let mut a = stem(1, 10);
        a.mix.mute = true;
        a.mix.solo = true;
        let b = stem(2, 10);
        let g = graph(vec![a, b]);
        assert!(g.any_solo());
        assert!(g.stems[0].mix.audible(true));
        assert!(!g.stems[1].mix.audible(true));
        assert!(g.stems[1].mix.audible(false));
    }
}
