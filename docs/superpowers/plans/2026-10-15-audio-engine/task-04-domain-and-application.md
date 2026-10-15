# Task 4 — Domain types

> This is Task 4. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../../specs/2026-10-15-audio-engine-design.md).

### Task 4: Domain types — stems, mix state, slots, loop, time map, graph

**Files:**
- Create: `crates/domain/src/stem.rs`, `crates/domain/src/transport.rs`, `crates/domain/src/graph.rs`
- Modify: `crates/domain/src/lib.rs`, `crates/domain/Cargo.toml` (add `thiserror`)

**Interfaces:**
- Consumes: `infamous_units::{Db, FrameCount, SampleRate}`.
- Produces (`infamous_domain`):
  - `StemId(pub u32)`, `SlotId(pub u32)`, `CacheKey(pub String)`, `EffectKind(pub String)`,
    `BusId::Master`, `Channels::{Mono, Stereo}` (`count(self) -> usize`, `from_count(usize) -> Option<Self>`).
  - `EffectSlot { id: SlotId, kind: EffectKind, bypassed: bool, params: BTreeMap<String, f32> }`.
  - `StemMix { trim: Db, fader: Db, pan: f32, mute: bool, solo: bool, polarity_inverted: bool }`
    (`Default`; `audible(&self, any_solo: bool) -> bool`).
  - `LoopRegion::new(start, end) -> Result<Self, LoopError>`, `start()`, `end()`;
    `TimeMap::identity()`, `source_frame(&self, FrameCount) -> FrameCount`.
  - `StemSpec`, `MasterSpec`, `GraphSpec { sample_rate, mono_pan_compensation, stems, master }`
    with `new(SampleRate)`, `validate()`, `length()`, `any_solo()`, `stem(StemId)`;
    `GraphError`; constants `MAX_INPUT_SLOTS = 3`, `MAX_INSERT_SLOTS = 8`, `MAX_MASTER_SLOTS = 8`,
    `MAX_STEMS = 64`.

- [x] **Step 1: Write the failing tests**

`crates/domain/src/transport.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_region_must_be_non_empty() {
        assert_eq!(LoopRegion::new(FrameCount(10), FrameCount(10)), Err(LoopError::Empty));
        assert_eq!(LoopRegion::new(FrameCount(10), FrameCount(5)), Err(LoopError::Empty));
        let r = LoopRegion::new(FrameCount(10), FrameCount(20)).unwrap();
        assert_eq!((r.start(), r.end()), (FrameCount(10), FrameCount(20)));
    }

    #[test]
    fn identity_time_map_returns_the_same_frame() {
        assert_eq!(TimeMap::identity().source_frame(FrameCount(12_345)), FrameCount(12_345));
    }
}
```

`crates/domain/src/graph.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::stem::{BusId, CacheKey, Channels, EffectKind, EffectSlot, SlotId, StemId, StemMix};
    use crate::transport::TimeMap;
    use infamous_units::{FrameCount, SampleRate};
    use std::collections::BTreeMap;

    fn slot(id: u32) -> EffectSlot {
        EffectSlot { id: SlotId(id), kind: EffectKind("gain".into()), bypassed: false, params: BTreeMap::new() }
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
    fn slot_limits_are_enforced_per_section() {
        let mut s = stem(1, 10);
        s.input_slots = (0..4).map(slot).collect();
        assert_eq!(
            graph(vec![s]).validate(),
            Err(GraphError::TooManySlots { section: "input", count: 4, max: MAX_INPUT_SLOTS })
        );
        let mut s = stem(1, 10);
        s.insert_slots = (0..9).map(slot).collect();
        assert!(matches!(
            graph(vec![s]).validate(),
            Err(GraphError::TooManySlots { section: "insert", .. })
        ));
        let mut g = graph(vec![]);
        g.master.slots = (0..9).map(slot).collect();
        assert!(matches!(g.validate(), Err(GraphError::TooManySlots { section: "master", .. })));
    }

    #[test]
    fn slot_ids_must_be_unique_across_the_graph() {
        let mut a = stem(1, 10);
        a.input_slots = vec![slot(7)];
        let mut b = stem(2, 10);
        b.insert_slots = vec![slot(7)];
        assert_eq!(graph(vec![a, b]).validate(), Err(GraphError::DuplicateSlot(SlotId(7))));
    }

    #[test]
    fn pan_must_be_within_range_and_finite() {
        let mut s = stem(1, 10);
        s.mix.pan = 1.5;
        assert_eq!(graph(vec![s]).validate(), Err(GraphError::PanOutOfRange(StemId(1))));
        let mut s = stem(1, 10);
        s.mix.pan = f32::NAN;
        assert_eq!(graph(vec![s]).validate(), Err(GraphError::PanOutOfRange(StemId(1))));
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
```

- [x] **Step 2: Run to verify failure**

Declare the modules in `lib.rs` (`mod graph; mod stem; mod transport;` and the `pub use` lines
from the interface list) and add `thiserror.workspace = true` to `crates/domain/Cargo.toml`.

Run: `cargo test -p infamous-domain`
Expected: FAIL to compile.

- [x] **Step 3: Implement**

`stem.rs`:

```rust
//! Identifiers and per-stem values.

use std::collections::BTreeMap;

use infamous_units::Db;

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
    /// Construction parameters of the effect.
    pub params: BTreeMap<String, f32>,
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
        Self { trim: Db::ZERO, fader: Db::ZERO, pan: 0.0, mute: false, solo: false, polarity_inverted: false }
    }
}

impl StemMix {
    /// Whether the stem is heard, given whether any stem in the graph is soloed.
    pub fn audible(&self, any_solo: bool) -> bool {
        if any_solo { self.solo } else { !self.mute }
    }
}
```

`transport.rs`:

```rust
//! Loop region and time map.

use infamous_units::FrameCount;

/// A loop over `[start, end)` in project frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopRegion {
    start: FrameCount,
    end: FrameCount,
}

/// Why a loop region was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LoopError {
    /// `end` is not after `start`.
    #[error("a loop region must end after it starts")]
    Empty,
}

impl LoopRegion {
    /// A loop over `[start, end)`.
    pub fn new(start: FrameCount, end: FrameCount) -> Result<Self, LoopError> {
        if end <= start {
            return Err(LoopError::Empty);
        }
        Ok(Self { start, end })
    }

    /// First frame of the loop.
    pub fn start(&self) -> FrameCount {
        self.start
    }

    /// Frame after the last frame of the loop.
    pub fn end(&self) -> FrameCount {
        self.end
    }
}

/// Maps output (project) time to source time. Only the identity exists until sub-project 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TimeMap;

impl TimeMap {
    /// The identity map: source frame = output frame.
    pub fn identity() -> Self {
        Self
    }

    /// Source frame that plays at `output`.
    pub fn source_frame(&self, output: FrameCount) -> FrameCount {
        output
    }
}
```

`graph.rs` (above the tests):

```rust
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
        Self { slots: Vec::new(), safety_limiter: true, ceiling: Db(-1.0) }
    }
}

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
}

impl GraphSpec {
    /// An empty graph at `sample_rate`.
    pub fn new(sample_rate: SampleRate) -> Self {
        Self { sample_rate, mono_pan_compensation: true, stems: Vec::new(), master: MasterSpec::default() }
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
                return Err(GraphError::TooManySlots { section, count: slots.len(), max });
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
            check_slots("input", &stem.input_slots, MAX_INPUT_SLOTS)?;
            check_slots("insert", &stem.insert_slots, MAX_INSERT_SLOTS)?;
        }
        check_slots("master", &self.master.slots, MAX_MASTER_SLOTS)
    }

    /// Length of the longest stem.
    pub fn length(&self) -> FrameCount {
        self.stems.iter().map(|s| s.frames).max().unwrap_or_default()
    }

    /// True when at least one stem is soloed.
    pub fn any_solo(&self) -> bool {
        self.stems.iter().any(|s| s.mix.solo)
    }

    /// The stem with `id`.
    pub fn stem(&self, id: StemId) -> Option<&StemSpec> {
        self.stems.iter().find(|s| s.id == id)
    }
}
```

`lib.rs`:

```rust
//! Pure domain model of infamous-audio: stems, mixer state, effect slots, loop and graph.
//!
//! Rules (architecture spec, section 1): no I/O, no threads, no serialization, no logging.
//! Errors are returned as values.

mod graph;
mod stem;
mod transport;

pub use graph::{
    GraphError, GraphSpec, MasterSpec, StemSpec, MAX_INPUT_SLOTS, MAX_INSERT_SLOTS,
    MAX_MASTER_SLOTS, MAX_STEMS,
};
pub use stem::{BusId, CacheKey, Channels, EffectKind, EffectSlot, SlotId, StemId, StemMix};
pub use transport::{LoopError, LoopRegion, TimeMap};
```

- [x] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-domain`
Expected: PASS (8 tests).

- [x] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/domain Cargo.lock
git commit -m "feat(domain): add stems, mix state, effect slots, loop region, time map and graph spec"
```
