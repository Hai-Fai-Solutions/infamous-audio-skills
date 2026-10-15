# Phase 2 — Domain types and the application layer

> This is Tasks 4–5. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`../2026-10-15-audio-engine.md`](../2026-10-15-audio-engine.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../specs/2026-10-15-audio-engine-design.md).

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

- [ ] **Step 1: Write the failing tests**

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

- [ ] **Step 2: Run to verify failure**

Declare the modules in `lib.rs` (`mod graph; mod stem; mod transport;` and the `pub use` lines
from the interface list) and add `thiserror.workspace = true` to `crates/domain/Cargo.toml`.

Run: `cargo test -p infamous-domain`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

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

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-domain`
Expected: PASS (8 tests).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/domain Cargo.lock
git commit -m "feat(domain): add stems, mix state, effect slots, loop region, time map and graph spec"
```

---

---
### Task 5: Application layer — ports, commands, engine handler, router

**Files:**
- Create: `crates/application/src/source_ports.rs`, `engine_ports.rs`, `engine_handler.rs`, `router.rs`
- Modify: `crates/application/src/command.rs`, `event.rs`, `error.rs`, `ports.rs`, `fakes.rs`,
  `lib.rs`, `crates/application/Cargo.toml`

**Interfaces:**
- Consumes: Task 4 domain types; the pipeline of sub-project 0 (`CommandHandler`, `Pipeline`).
- Produces (`infamous_application`):
  - Source ports: `SourceInfo { frames: FrameCount, channels: Channels, sample_rate: SampleRate }`;
    `trait SourceReader: Send { fn info(&self) -> SourceInfo; fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError>; }`
    (interleaved, returns frames read, 0 at or after the end);
    `trait SourceOpener: Send + Sync { fn open(&self, &CacheKey) -> Result<Box<dyn SourceReader>, PortError>; }`;
    `DecodedInfo { sample_rate, channels }`; `trait DecodeStream: Send { fn info(&self) -> DecodedInfo; fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, PortError>; }`;
    `trait AudioDecoder { fn open(&self, &Path) -> Result<Box<dyn DecodeStream>, PortError>; fn version(&self) -> u32; }`;
    `trait Resampler: Send { fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), PortError>; fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), PortError>; }`;
    `trait ResamplerFactory { fn create(&self, from: SampleRate, to: SampleRate, Channels) -> Result<Box<dyn Resampler>, PortError>; fn version(&self) -> u32; }`;
    `ContentHash(pub String)`;
    `trait CacheWriter: Send { fn write(&mut self, &[f32]) -> Result<(), PortError>; fn commit(self: Box<Self>) -> Result<SourceInfo, PortError>; }`;
    `trait SourceCache { fn fingerprint(&self, &Path) -> Result<ContentHash, PortError>; fn lookup(&self, &CacheKey) -> Result<Option<SourceInfo>, PortError>; fn begin(&self, &CacheKey, Channels, SampleRate) -> Result<Box<dyn CacheWriter>, PortError>; }`;
    `CancelToken` (`new`, `cancel`, `is_cancelled`, `Clone`).
  - Engine ports: `EngineHealth { dsp_load: f32, xruns: u64, underruns: u64, sample_rate: SampleRate, buffer_frames: u32, resampling: bool, playing: bool, position: FrameCount }`;
    `trait AudioEngine { load, set_mix, set_safety_limiter, play, pause, seek, set_loop, health }`
    (signatures in Step 3); `trait RenderSink { fn write(&mut self, &[f32]) -> Result<(), PortError>; }`;
    `RenderRequest<'a> { spec: &'a GraphSpec, start: FrameCount, end: FrameCount, block_frames: u32 }`;
    `trait OfflineRenderer { fn render(&self, &RenderRequest<'_>, &mut dyn RenderSink, &CancelToken, &mut dyn FnMut(FrameCount)) -> Result<FrameCount, PortError>; }`.
  - Commands: `LoadGraph(GraphSpec)`, `Play`, `Pause`, `Seek(FrameCount)`, `SetLoop(Option<LoopRegion>)`,
    `SetTrim { stem, trim: Db }`, `SetGain { stem, fader: Db }`, `SetPan { stem, pan: f32 }`,
    `Mute { stem, muted: bool }`, `Solo { stem, solo: bool }`, `SetSafetyLimiter(bool)`,
    `GetEngineHealth`; `Command::target() -> CommandTarget::{Diagnostics, Engine}`.
  - Events: `GraphLoaded { stems: usize }`, `MixChanged { stem, mix }`, `Played`, `Paused`,
    `Sought(FrameCount)`, `LoopChanged(Option<LoopRegion>)`, `SafetyLimiterChanged(bool)`,
    `EngineHealthReported(EngineHealth)`.
  - `AppError::{InvalidGraph(GraphError), UnknownStem(StemId)}`.
  - `EngineHandler::new(engine)`, `RouterHandler::new(diagnostics, engine)`;
    `Metrics::record_engine(&self, &EngineHealth)` (default no-op).
  - Fakes: `FakeEngine` (`new()`, `calls()`, `fail_with(&str)`, `set_health(EngineHealth)`),
    `EngineCall` enum.

- [ ] **Step 1: Write the failing tests**

`crates/application/src/engine_handler.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{EngineCall, FakeEngine};
    use infamous_domain::{BusId, CacheKey, Channels, StemMix, StemSpec, TimeMap};
    use infamous_units::{Db, FrameCount, SampleRate};

    fn spec() -> GraphSpec {
        let mut g = GraphSpec::new(SampleRate(48_000));
        g.stems.push(StemSpec {
            id: StemId(1),
            name: "kick".into(),
            source: CacheKey("k".into()),
            channels: Channels::Mono,
            frames: FrameCount(1_000),
            output: BusId::Master,
            mix: StemMix::default(),
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        });
        g
    }

    fn handler() -> (EngineHandler<FakeEngine>, FakeEngine) {
        let engine = FakeEngine::new();
        (EngineHandler::new(engine.clone()), engine)
    }

    fn run(h: &mut EngineHandler<FakeEngine>, c: Command) -> Result<Vec<Event>, AppError> {
        h.handle(CommandId(1), &c)
    }

    #[test]
    fn loading_a_valid_graph_reaches_the_engine() {
        let (mut h, engine) = handler();
        let events = run(&mut h, Command::LoadGraph(spec())).unwrap();
        assert_eq!(events, vec![Event::GraphLoaded { stems: 1 }]);
        assert!(matches!(engine.calls().as_slice(), [EngineCall::Load(_)]));
    }

    #[test]
    fn an_invalid_graph_is_rejected_before_the_engine() {
        let (mut h, engine) = handler();
        let mut g = spec();
        g.stems[0].mix.pan = 2.0;
        assert!(matches!(run(&mut h, Command::LoadGraph(g)), Err(AppError::InvalidGraph(_))));
        assert!(engine.calls().is_empty());
    }

    #[test]
    fn mix_commands_update_the_stem_and_notify() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = run(&mut h, Command::SetPan { stem: StemId(1), pan: -0.4 }).unwrap();
        let mix = match &events[0] {
            Event::MixChanged { stem, mix } => {
                assert_eq!(*stem, StemId(1));
                *mix
            }
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(mix.pan, -0.4);
        run(&mut h, Command::SetGain { stem: StemId(1), fader: Db(-3.0) }).unwrap();
        run(&mut h, Command::Solo { stem: StemId(1), solo: true }).unwrap();
        let last = engine.calls().into_iter().last().unwrap();
        match last {
            EngineCall::SetMix(id, m) => {
                assert_eq!(id, StemId(1));
                assert_eq!((m.pan, m.fader, m.solo), (-0.4, Db(-3.0), true));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn pan_out_of_range_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let before = engine.calls().len();
        assert!(matches!(
            run(&mut h, Command::SetPan { stem: StemId(1), pan: 1.5 }),
            Err(AppError::InvalidGraph(_))
        ));
        assert_eq!(engine.calls().len(), before);
    }

    #[test]
    fn unknown_stems_and_missing_graph_are_errors() {
        let (mut h, _) = handler();
        assert_eq!(
            run(&mut h, Command::Mute { stem: StemId(1), muted: true }),
            Err(AppError::UnknownStem(StemId(1)))
        );
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        assert_eq!(
            run(&mut h, Command::Mute { stem: StemId(9), muted: true }),
            Err(AppError::UnknownStem(StemId(9)))
        );
    }

    #[test]
    fn transport_commands_map_to_events() {
        let (mut h, engine) = handler();
        assert_eq!(run(&mut h, Command::Play).unwrap(), vec![Event::Played]);
        assert_eq!(run(&mut h, Command::Pause).unwrap(), vec![Event::Paused]);
        assert_eq!(
            run(&mut h, Command::Seek(FrameCount(480))).unwrap(),
            vec![Event::Sought(FrameCount(480))]
        );
        assert_eq!(
            run(&mut h, Command::SetSafetyLimiter(false)).unwrap(),
            vec![Event::SafetyLimiterChanged(false)]
        );
        assert_eq!(engine.calls().len(), 4);
    }

    #[test]
    fn engine_failures_become_port_errors_and_leave_state_alone() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        engine.fail_with("device lost");
        let err = run(&mut h, Command::SetPan { stem: StemId(1), pan: 0.5 }).unwrap_err();
        assert_eq!(err, AppError::Port { port: "AudioEngine", message: "device lost".into() });
        // The stored mix did not change: a later valid command starts from pan 0.
        engine.clear_failure();
        let events = run(&mut h, Command::Mute { stem: StemId(1), muted: true }).unwrap();
        match &events[0] {
            Event::MixChanged { mix, .. } => assert_eq!(mix.pan, 0.0),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn health_is_reported_from_the_engine() {
        let (mut h, _) = handler();
        let events = run(&mut h, Command::GetEngineHealth).unwrap();
        assert!(matches!(events.as_slice(), [Event::EngineHealthReported(_)]));
    }
}
```

`crates/application/src/router.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeEngine, FakeLogControl, FakeLogStore};
    use crate::{DiagnosticsHandler, EngineHandler, LogSettings};
    use std::path::PathBuf;

    #[test]
    fn commands_go_to_the_handler_of_their_target() {
        let control = FakeLogControl::new(LogSettings::with_directory(PathBuf::from("/logs")));
        let engine = FakeEngine::new();
        let mut router = RouterHandler::new(
            DiagnosticsHandler::new(control, FakeLogStore::default()),
            EngineHandler::new(engine.clone()),
        );
        let events = router.handle(CommandId(1), &Command::GetLogSettings).unwrap();
        assert!(matches!(events.as_slice(), [Event::LogSettingsReported(_)]));
        let events = router.handle(CommandId(2), &Command::Play).unwrap();
        assert_eq!(events, vec![Event::Played]);
        assert_eq!(engine.calls().len(), 1);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-application`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`crates/application/Cargo.toml`: add `infamous-units.workspace = true` under `[dependencies]`.

`source_ports.rs`:

```rust
//! Ports for preparing and reading audio sources.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use infamous_domain::{CacheKey, Channels};
use infamous_units::{FrameCount, SampleRate};

use crate::ports::PortError;

/// Format of a prepared (cached) source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceInfo {
    /// Length in frames at the project rate.
    pub frames: FrameCount,
    /// Channel layout.
    pub channels: Channels,
    /// Sample rate of the cached audio (the project rate).
    pub sample_rate: SampleRate,
}

/// Positioned reader over one prepared source; interleaved `f32`.
pub trait SourceReader: Send {
    /// Format of the source.
    fn info(&self) -> SourceInfo;

    /// Reads up to `out.len() / channels` frames starting at `start`; returns the frames read
    /// (0 at or after the end). Must be safe to call from a non-real-time worker thread.
    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError>;
}

/// Opens prepared sources by cache key.
pub trait SourceOpener: Send + Sync {
    /// Opens the source, or reports why it cannot be read.
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError>;
}

/// Format of a decoded stream before resampling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedInfo {
    /// Sample rate of the file.
    pub sample_rate: SampleRate,
    /// Channel layout of the file.
    pub channels: Channels,
}

/// A decoder reading one file chunk by chunk.
pub trait DecodeStream: Send {
    /// Format of the stream.
    fn info(&self) -> DecodedInfo;

    /// Appends the next chunk of interleaved samples to `out`; `false` at the end of the stream.
    fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, PortError>;
}

/// Opens audio files for decoding.
pub trait AudioDecoder {
    /// Opens `path`; unsupported formats and channel layouts are errors.
    fn open(&self, path: &Path) -> Result<Box<dyn DecodeStream>, PortError>;

    /// Version of the decoder behaviour; part of the cache key.
    fn version(&self) -> u32;
}

/// An offline streaming sample-rate converter.
pub trait Resampler: Send {
    /// Converts interleaved input, appending interleaved output.
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), PortError>;

    /// Flushes buffered samples at the end of the stream.
    fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), PortError>;
}

/// Creates resamplers.
pub trait ResamplerFactory {
    /// A converter from `from` to `to`.
    fn create(
        &self,
        from: SampleRate,
        to: SampleRate,
        channels: Channels,
    ) -> Result<Box<dyn Resampler>, PortError>;

    /// Version of the resampling behaviour; part of the cache key.
    fn version(&self) -> u32;
}

/// Hash of a file's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentHash(pub String);

/// Writes one cache entry; dropping it without `commit` leaves no file behind.
pub trait CacheWriter: Send {
    /// Appends interleaved samples.
    fn write(&mut self, interleaved: &[f32]) -> Result<(), PortError>;

    /// Finishes the entry atomically and returns its format.
    fn commit(self: Box<Self>) -> Result<SourceInfo, PortError>;
}

/// The cache of prepared sources.
pub trait SourceCache {
    /// Content hash of the file at `path`.
    fn fingerprint(&self, path: &Path) -> Result<ContentHash, PortError>;

    /// Format of an existing entry.
    fn lookup(&self, key: &CacheKey) -> Result<Option<SourceInfo>, PortError>;

    /// Starts a new entry.
    fn begin(
        &self,
        key: &CacheKey,
        channels: Channels,
        rate: SampleRate,
    ) -> Result<Box<dyn CacheWriter>, PortError>;
}

/// Cooperative cancellation shared between a job and its controller.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A token that is not cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
```

`engine_ports.rs`:

```rust
//! Ports of the audio engine.

use infamous_domain::{GraphSpec, LoopRegion, StemId, StemMix};
use infamous_units::{FrameCount, SampleRate};

use crate::ports::PortError;
use crate::source_ports::CancelToken;

/// Read-only health snapshot of the engine (spec section 5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineHealth {
    /// Share of the callback time budget in use, 0…1 (can exceed 1 on overrun).
    pub dsp_load: f32,
    /// Callbacks that exceeded their time budget.
    pub xruns: u64,
    /// Stream refills that were not ready in time.
    pub underruns: u64,
    /// Engine (project) sample rate.
    pub sample_rate: SampleRate,
    /// Device buffer size in frames.
    pub buffer_frames: u32,
    /// True when the output resampler is in use.
    pub resampling: bool,
    /// Whether the transport is playing.
    pub playing: bool,
    /// Position being heard.
    pub position: FrameCount,
}

/// The real-time engine as seen by the application layer.
pub trait AudioEngine {
    /// Loads or updates the whole graph (diffed against the running one).
    fn load(&mut self, spec: &GraphSpec) -> Result<(), PortError>;
    /// Updates one stem's mixer state with ramps; solo/mute interplay is resolved by the engine.
    fn set_mix(&mut self, stem: StemId, mix: &StemMix) -> Result<(), PortError>;
    /// Enables or disables the master safety limiter.
    fn set_safety_limiter(&mut self, enabled: bool) -> Result<(), PortError>;
    /// Starts playback.
    fn play(&mut self) -> Result<(), PortError>;
    /// Pauses playback.
    fn pause(&mut self) -> Result<(), PortError>;
    /// Moves the transport.
    fn seek(&mut self, position: FrameCount) -> Result<(), PortError>;
    /// Sets or clears the loop region.
    fn set_loop(&mut self, region: Option<LoopRegion>) -> Result<(), PortError>;
    /// Current health.
    fn health(&self) -> EngineHealth;
}

/// Receives rendered interleaved stereo frames.
pub trait RenderSink {
    /// Writes a block of interleaved stereo samples.
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError>;
}

/// What to render offline.
#[derive(Debug, Clone, Copy)]
pub struct RenderRequest<'a> {
    /// The graph to render; the safety limiter is disabled during export.
    pub spec: &'a GraphSpec,
    /// First frame (inclusive).
    pub start: FrameCount,
    /// End frame (exclusive).
    pub end: FrameCount,
    /// Processing block size in frames.
    pub block_frames: u32,
}

/// Renders a graph faster than real time without a device.
pub trait OfflineRenderer {
    /// Renders `[start, end)` into `sink`; returns the frames written.
    fn render(
        &self,
        request: &RenderRequest<'_>,
        sink: &mut dyn RenderSink,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(FrameCount),
    ) -> Result<FrameCount, PortError>;
}
```

`command.rs` (replace the whole file):

```rust
//! Commands: the single way to ask the application to do something (spec section 2).

use infamous_domain::{GraphSpec, LoopRegion, StemId};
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
    /// The audio engine.
    Engine,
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
        }
    }

    /// The handler responsible for this command.
    pub fn target(&self) -> CommandTarget {
        match self {
            Self::GetLogSettings | Self::SetLogSettings(_) | Self::QueryLogs(_) => {
                CommandTarget::Diagnostics
            }
            _ => CommandTarget::Engine,
        }
    }
}
```

`event.rs` (replace):

```rust
//! Events: what happened as a result of a command. The UI updates only from events.

use infamous_domain::{LoopRegion, StemId, StemMix};
use infamous_units::FrameCount;

use crate::diagnostics::{LogQueryResult, LogSettings};
use crate::engine_ports::EngineHealth;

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
}
```

`error.rs` (replace):

```rust
//! Errors returned by `Application::execute`. A failed command changes nothing.

use infamous_domain::{GraphError, StemId};

use crate::diagnostics::{QueryError, SettingsError};

/// Why a command failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppError {
    /// Log settings failed validation.
    #[error("invalid log settings")]
    InvalidSettings(#[from] SettingsError),
    /// Log query failed validation.
    #[error("invalid log query")]
    InvalidQuery(#[from] QueryError),
    /// The graph or a mix value failed validation.
    #[error("invalid graph")]
    InvalidGraph(#[from] GraphError),
    /// No such stem in the loaded graph.
    #[error("unknown stem {0:?}")]
    UnknownStem(StemId),
    /// An adapter behind a port failed.
    #[error("{port} failed: {message}")]
    Port {
        /// Name of the port.
        port: &'static str,
        /// Adapter error message.
        message: String,
    },
}
```

`ports.rs`: add `use crate::engine_ports::EngineHealth;` to the imports and extend `Metrics`:

```rust
/// Records application metrics (spec section 3.3).
pub trait Metrics {
    /// One finished command.
    fn record_command(&self, kind: &'static str, outcome: Outcome, duration: Duration);

    /// A health snapshot of the audio engine (sampled periodically by the composition root).
    fn record_engine(&self, _health: &EngineHealth) {}
}
```

`engine_handler.rs` (above its tests):

```rust
//! Executes the engine commands against the `AudioEngine` port.

use infamous_domain::{GraphError, GraphSpec, StemId, StemMix};

use crate::command::{Command, CommandId};
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::pipeline::CommandHandler;
use crate::ports::PortError;

/// Holds the loaded graph (the session's mix state) and drives the engine.
pub struct EngineHandler<E> {
    engine: E,
    graph: Option<GraphSpec>,
}

fn port(error: PortError) -> AppError {
    AppError::Port { port: "AudioEngine", message: error.0 }
}

impl<E: AudioEngine> EngineHandler<E> {
    /// A handler driving `engine`.
    pub fn new(engine: E) -> Self {
        Self { engine, graph: None }
    }

    fn update_mix(
        &mut self,
        stem: StemId,
        change: impl FnOnce(&mut StemMix),
    ) -> Result<Vec<Event>, AppError> {
        let graph = self.graph.as_mut().ok_or(AppError::UnknownStem(stem))?;
        let spec = graph
            .stems
            .iter_mut()
            .find(|s| s.id == stem)
            .ok_or(AppError::UnknownStem(stem))?;
        let mut mix = spec.mix;
        change(&mut mix);
        if !mix.pan.is_finite() || mix.pan.abs() > 1.0 {
            return Err(AppError::InvalidGraph(GraphError::PanOutOfRange(stem)));
        }
        self.engine.set_mix(stem, &mix).map_err(port)?;
        spec.mix = mix;
        Ok(vec![Event::MixChanged { stem, mix }])
    }
}

impl<E: AudioEngine> CommandHandler for EngineHandler<E> {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::LoadGraph(spec) => {
                spec.validate()?;
                self.engine.load(spec).map_err(port)?;
                self.graph = Some(spec.clone());
                Ok(vec![Event::GraphLoaded { stems: spec.stems.len() }])
            }
            Command::SetTrim { stem, trim } => self.update_mix(*stem, |m| m.trim = *trim),
            Command::SetGain { stem, fader } => self.update_mix(*stem, |m| m.fader = *fader),
            Command::SetPan { stem, pan } => self.update_mix(*stem, |m| m.pan = *pan),
            Command::Mute { stem, muted } => self.update_mix(*stem, |m| m.mute = *muted),
            Command::Solo { stem, solo } => self.update_mix(*stem, |m| m.solo = *solo),
            Command::Play => {
                self.engine.play().map_err(port)?;
                Ok(vec![Event::Played])
            }
            Command::Pause => {
                self.engine.pause().map_err(port)?;
                Ok(vec![Event::Paused])
            }
            Command::Seek(position) => {
                self.engine.seek(*position).map_err(port)?;
                Ok(vec![Event::Sought(*position)])
            }
            Command::SetLoop(region) => {
                self.engine.set_loop(*region).map_err(port)?;
                Ok(vec![Event::LoopChanged(*region)])
            }
            Command::SetSafetyLimiter(enabled) => {
                self.engine.set_safety_limiter(*enabled).map_err(port)?;
                if let Some(graph) = self.graph.as_mut() {
                    graph.master.safety_limiter = *enabled;
                }
                Ok(vec![Event::SafetyLimiterChanged(*enabled)])
            }
            Command::GetEngineHealth => Ok(vec![Event::EngineHealthReported(self.engine.health())]),
            other => Err(AppError::Port {
                port: "EngineHandler",
                message: format!("not an engine command: {}", other.kind()),
            }),
        }
    }
}
```

`router.rs` (above its tests):

```rust
//! Sends each command to the handler responsible for it.

use crate::command::{Command, CommandId, CommandTarget};
use crate::error::AppError;
use crate::event::Event;
use crate::pipeline::CommandHandler;

/// Routes by [`Command::target`].
pub struct RouterHandler<D, E> {
    diagnostics: D,
    engine: E,
}

impl<D: CommandHandler, E: CommandHandler> RouterHandler<D, E> {
    /// A router over the diagnostics and engine handlers.
    pub fn new(diagnostics: D, engine: E) -> Self {
        Self { diagnostics, engine }
    }
}

impl<D: CommandHandler, E: CommandHandler> CommandHandler for RouterHandler<D, E> {
    fn handle(&mut self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command.target() {
            CommandTarget::Diagnostics => self.diagnostics.handle(id, command),
            CommandTarget::Engine => self.engine.handle(id, command),
        }
    }
}
```

`fakes.rs` — append (and add `use std::cell::RefCell; use std::rc::Rc;` if not present, plus
`use infamous_domain::{GraphSpec, LoopRegion, StemId, StemMix}; use infamous_units::{FrameCount, SampleRate};
use crate::engine_ports::{AudioEngine, EngineHealth};`):

```rust
/// One call received by [`FakeEngine`].
#[derive(Debug, Clone, PartialEq)]
pub enum EngineCall {
    /// `load`
    Load(GraphSpec),
    /// `set_mix`
    SetMix(StemId, StemMix),
    /// `set_safety_limiter`
    SetSafetyLimiter(bool),
    /// `play`
    Play,
    /// `pause`
    Pause,
    /// `seek`
    Seek(FrameCount),
    /// `set_loop`
    SetLoop(Option<LoopRegion>),
}

/// `AudioEngine` that records its calls; clones share state.
#[derive(Debug, Clone)]
pub struct FakeEngine {
    calls: Rc<RefCell<Vec<EngineCall>>>,
    failure: Rc<RefCell<Option<String>>>,
    health: Rc<RefCell<EngineHealth>>,
}

impl FakeEngine {
    /// An engine that accepts everything and reports idle health.
    pub fn new() -> Self {
        Self {
            calls: Rc::default(),
            failure: Rc::default(),
            health: Rc::new(RefCell::new(EngineHealth {
                dsp_load: 0.0,
                xruns: 0,
                underruns: 0,
                sample_rate: SampleRate(48_000),
                buffer_frames: 256,
                resampling: false,
                playing: false,
                position: FrameCount(0),
            })),
        }
    }

    /// Calls received so far.
    pub fn calls(&self) -> Vec<EngineCall> {
        self.calls.borrow().clone()
    }

    /// Makes every later call fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *self.failure.borrow_mut() = Some(message.to_owned());
    }

    /// Stops failing.
    pub fn clear_failure(&self) {
        *self.failure.borrow_mut() = None;
    }

    /// Replaces the reported health.
    pub fn set_health(&self, health: EngineHealth) {
        *self.health.borrow_mut() = health;
    }

    fn record(&self, call: EngineCall) -> Result<(), PortError> {
        if let Some(message) = self.failure.borrow().clone() {
            return Err(PortError(message));
        }
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

impl Default for FakeEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine for FakeEngine {
    fn load(&mut self, spec: &GraphSpec) -> Result<(), PortError> {
        self.record(EngineCall::Load(spec.clone()))
    }
    fn set_mix(&mut self, stem: StemId, mix: &StemMix) -> Result<(), PortError> {
        self.record(EngineCall::SetMix(stem, *mix))
    }
    fn set_safety_limiter(&mut self, enabled: bool) -> Result<(), PortError> {
        self.record(EngineCall::SetSafetyLimiter(enabled))
    }
    fn play(&mut self) -> Result<(), PortError> {
        self.record(EngineCall::Play)
    }
    fn pause(&mut self) -> Result<(), PortError> {
        self.record(EngineCall::Pause)
    }
    fn seek(&mut self, position: FrameCount) -> Result<(), PortError> {
        self.record(EngineCall::Seek(position))
    }
    fn set_loop(&mut self, region: Option<LoopRegion>) -> Result<(), PortError> {
        self.record(EngineCall::SetLoop(region))
    }
    fn health(&self) -> EngineHealth {
        *self.health.borrow()
    }
}
```

`lib.rs` (replace):

```rust
//! Application layer: use cases, the command layer, middleware and ports.
//!
//! Everything a user (or later the MCP interface) does enters as a [`Command`]. See the
//! architecture spec, sections 2 and 3.

mod app;
mod command;
mod diagnostics;
mod diagnostics_handler;
mod engine_handler;
mod engine_ports;
mod error;
mod event;
mod middleware;
mod pipeline;
mod ports;
mod router;
mod source_ports;

#[cfg(any(test, feature = "fakes"))]
pub mod fakes;

pub use app::Application;
pub use command::{Command, CommandId, CommandTarget};
pub use diagnostics::{
    LogLevel, LogQuery, LogQueryResult, LogRecord, LogSettings, QueryError, SettingsError,
};
pub use diagnostics_handler::DiagnosticsHandler;
pub use engine_handler::EngineHandler;
pub use engine_ports::{
    AudioEngine, EngineHealth, OfflineRenderer, RenderRequest, RenderSink,
};
pub use error::AppError;
pub use event::Event;
pub use middleware::{MetricsMiddleware, TracingMiddleware};
pub use pipeline::{CommandHandler, Middleware, Next, Pipeline};
pub use ports::{Clock, LogControl, LogStore, Metrics, Outcome, PortError};
pub use router::RouterHandler;
pub use source_ports::{
    AudioDecoder, CacheWriter, CancelToken, ContentHash, DecodeStream, DecodedInfo, Resampler,
    ResamplerFactory, SourceCache, SourceInfo, SourceOpener, SourceReader,
};
```

Update the CLI composition root so the workspace keeps compiling: in `apps/cli/src/main.rs` the
`Pipeline::new(DiagnosticsHandler::new(...))` call stays valid (the pipeline accepts any
`CommandHandler`); no change is needed unless the compiler reports an exhaustive `match` on
`Command` or `Event` in `apps/cli` — if it does, add a catch-all arm that prints nothing.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test --workspace --all-features`
Expected: PASS, including the 7 engine-handler tests and the router test.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/application apps/cli Cargo.lock
git commit -m "feat(application): add engine and source ports, engine commands, handler and router"
```

---
