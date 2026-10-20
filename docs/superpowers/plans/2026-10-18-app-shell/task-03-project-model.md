# Task 3 — The `Project` model

> Task 3 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 2 · **Can run in parallel with:** 5, 23 · **Shared files (append conflicts possible):** domain/src/lib.rs

`Project` is the single source of truth of an open project (spec S1). `GraphSpec` — what the engine
plays — is *derived* from it by `Project::graph()`. A stem has a durable part (name, audio file inside
the project, content hash, mix, effect slots) and a runtime part (`prepared`: the cache key, channels
and length once the background job has decoded it). Only prepared stems are in the graph.

**Files:**
- Create: `crates/domain/src/project.rs`
- Modify: `crates/domain/src/lib.rs`

**Interfaces:**
- Consumes: `ProjectName` (Task 2); existing `GraphSpec`, `StemSpec`, `MasterSpec`, `GraphError`,
  `MAX_STEMS`, `EffectSlot`, `SlotId`, `StemId`, `StemMix`, `CacheKey`, `Channels`, `BusId`,
  `LoopRegion`, `TimeMap`.
- Produces (`infamous_domain`):
  - `PreparedStem { pub key: CacheKey, pub channels: Channels, pub frames: FrameCount }`
  - `StemSource { pub audio_file: Option<String>, pub content_hash: Option<String> }` (`Default`)
  - `ProjectStem { pub id: StemId, pub name: String, pub source: StemSource, pub prepared: Option<PreparedStem>, pub mix: StemMix, pub input_slots: Vec<EffectSlot>, pub insert_slots: Vec<EffectSlot> }`
  - `ProjectParts { pub name, pub sample_rate, pub mono_pan_compensation, pub stems, pub master: MasterSpec, pub loop_region: Option<LoopRegion>, pub next_stem_id: u32, pub next_slot_id: u32 }`
  - `IdCounter::{Stem, Slot}` (which counter an error is about)
  - `ProjectError::{TooManyStems, UnknownStem(StemId), UnknownSlot(SlotId), TooManySlots { section: &'static str, max: usize }, IndexOutOfRange { index: usize, len: usize }, CountersTooLow { counter: IdCounter }, IdsExhausted { counter: IdCounter }, StemsOutOfOrder, Graph(GraphError)}`
  - `Project`: `new(name, SampleRate)`, `from_graph(&GraphSpec) -> Result<Self, ProjectError>`,
    `restore(ProjectParts) -> Result<Self, ProjectError>`,
    `parts(&self) -> ProjectParts`, `name()`, `rename(ProjectName)`, `sample_rate()`,
    `mono_pan_compensation()`, `stems() -> &[ProjectStem]`, `stem(StemId) -> Option<&ProjectStem>`,
    `add_stem(String, StemSource) -> Result<StemId, ProjectError>`, `remove_stem(StemId) -> Result<ProjectStem, ProjectError>`,
    `rename_stem(StemId, String)`, `set_prepared(StemId, PreparedStem)`, `set_mix(StemId, StemMix)`,
    `check_mix(StemId, &StemMix) -> Result<(), GraphError>`,
    `master() -> &MasterSpec`, `set_safety_limiter(bool)`, `loop_region() -> Option<LoopRegion>`,
    `set_loop(Option<LoopRegion>)`, `graph() -> GraphSpec`.
  - `pub(crate)` fields used by Task 4: `stems`, `master`, `next_slot_id`; `pub(crate)`
    `take_slot_id(&mut self) -> Result<SlotId, ProjectError>` hands out the next slot id.

**Invariants the model keeps (round 3):**
- The id counters never reach `u32::MAX`: `add_stem` and `take_slot_id` use checked arithmetic and
  fail with `IdsExhausted` instead of overflowing, and `restore` refuses a counter at the limit.
- `restore` refuses parts whose counters are not above every id in use (`CountersTooLow`, naming
  the counter) and parts whose stems are not in ascending id order (`StemsOutOfOrder`).
- `from_graph` is **fallible**: it validates the spec and refuses one whose stems are out of
  order, so a project never holds a state whose derived graph is invalid. Task 6 must propagate
  the error (see `task-06-session-handler.md`).
- The stems of a project are in ascending id order: `add_stem` appends, `remove_stem` keeps the
  order, and `restore`/`from_graph` refuse anything else. A hand-edited `project.json` that
  reorders the stems is therefore reported instead of silently accepted.

- [ ] **Step 1: Write the failing tests**

Create `crates/domain/src/project.rs` with this test module only; declare `mod project;` and
`pub use project::{IdCounter, PreparedStem, Project, ProjectError, ProjectParts, ProjectStem, StemSource};` in
`lib.rs`.

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::MAX_STEMS;
    use crate::stem::EffectKind;
    use infamous_units::{Db, FrameCount, SampleRate};

    fn project() -> Project {
        Project::new(ProjectName::new("Song").unwrap(), SampleRate(48_000))
    }

    fn prepared(key: &str) -> PreparedStem {
        PreparedStem {
            key: CacheKey(key.into()),
            channels: Channels::Stereo,
            frames: FrameCount(1_000),
        }
    }

    fn spec_with(mix: StemMix) -> GraphSpec {
        let mut spec = GraphSpec::new(SampleRate(48_000));
        spec.stems.push(StemSpec {
            id: StemId(1),
            name: "a".into(),
            source: CacheKey("ka".into()),
            channels: Channels::Stereo,
            frames: FrameCount(1_000),
            output: BusId::Master,
            mix,
            input_slots: Vec::new(),
            insert_slots: Vec::new(),
            time_map: TimeMap::identity(),
        });
        spec
    }

    fn slot(id: u32) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind("gain".into()),
            bypassed: false,
            params: Default::default(),
            state: None,
        }
    }

    #[test]
    fn stem_ids_ascend_and_are_never_reused() {
        let mut p = project();
        let a = p.add_stem("kick".into(), StemSource::default()).unwrap();
        let b = p.add_stem("snare".into(), StemSource::default()).unwrap();
        assert_eq!((a, b), (StemId(1), StemId(2)));
        p.remove_stem(b).unwrap();
        let c = p.add_stem("hat".into(), StemSource::default()).unwrap();
        assert_eq!(c, StemId(3));
    }

    #[test]
    fn a_project_holds_at_most_max_stems() {
        let mut p = project();
        for i in 0..MAX_STEMS {
            p.add_stem(format!("s{i}"), StemSource::default()).unwrap();
        }
        assert_eq!(
            p.add_stem("one too many".into(), StemSource::default()),
            Err(ProjectError::TooManyStems)
        );
    }

    #[test]
    fn only_prepared_stems_are_in_the_graph() {
        let mut p = project();
        let a = p.add_stem("a".into(), StemSource::default()).unwrap();
        p.add_stem("b".into(), StemSource::default()).unwrap();
        assert!(p.graph().stems.is_empty());
        p.set_prepared(a, prepared("ka")).unwrap();
        let g = p.graph();
        assert_eq!(g.stems.len(), 1);
        assert_eq!(g.stems[0].id, a);
        assert_eq!(g.stems[0].source, CacheKey("ka".into()));
        assert_eq!(g.sample_rate, SampleRate(48_000));
        g.validate().unwrap();
    }

    #[test]
    fn unknown_stems_are_errors_not_panics() {
        let mut p = project();
        assert_eq!(
            p.remove_stem(StemId(9)).unwrap_err(),
            ProjectError::UnknownStem(StemId(9))
        );
        assert_eq!(
            p.set_prepared(StemId(9), prepared("k")),
            Err(ProjectError::UnknownStem(StemId(9)))
        );
        assert_eq!(
            p.rename_stem(StemId(9), "x".into()),
            Err(ProjectError::UnknownStem(StemId(9)))
        );
        assert_eq!(
            p.set_mix(StemId(9), Default::default()),
            Err(ProjectError::UnknownStem(StemId(9)))
        );
    }

    #[test]
    fn an_unknown_stem_is_reported_before_the_mix_is_checked() {
        let mut p = project();
        let bad = StemMix {
            pan: f32::NAN,
            ..StemMix::default()
        };
        assert_eq!(
            p.set_mix(StemId(9), bad),
            Err(ProjectError::UnknownStem(StemId(9)))
        );
    }

    #[test]
    fn a_mix_with_a_bad_pan_is_rejected_and_leaves_the_stem_alone() {
        let mut p = project();
        let a = p.add_stem("a".into(), StemSource::default()).unwrap();
        let bad = StemMix {
            pan: f32::NAN,
            ..StemMix::default()
        };
        assert!(matches!(p.set_mix(a, bad), Err(ProjectError::Graph(_))));
        let too_wide = StemMix {
            pan: 1.5,
            ..StemMix::default()
        };
        assert!(matches!(
            p.set_mix(a, too_wide),
            Err(ProjectError::Graph(_))
        ));
        assert_eq!(p.stem(a).unwrap().mix, StemMix::default());
        let ok = StemMix {
            fader: Db(-6.0),
            pan: -0.5,
            ..StemMix::default()
        };
        p.set_mix(a, ok).unwrap();
        assert_eq!(p.stem(a).unwrap().mix, ok);
    }

    #[test]
    fn an_invalid_graph_is_refused() {
        let bad = spec_with(StemMix {
            pan: 1.5,
            ..StemMix::default()
        });
        assert!(matches!(
            Project::from_graph(&bad),
            Err(ProjectError::Graph(_))
        ));
        let mut twice = spec_with(StemMix::default());
        let copy = twice.stems[0].clone();
        twice.stems.push(copy);
        assert!(matches!(
            Project::from_graph(&twice),
            Err(ProjectError::Graph(_))
        ));
        let good = spec_with(StemMix::default());
        let p = Project::from_graph(&good).unwrap();
        assert_eq!(p.graph(), good);
    }

    #[test]
    fn a_graph_whose_stems_are_out_of_order_is_refused() {
        let mut spec = spec_with(StemMix::default());
        let lower = StemSpec {
            id: StemId(0),
            ..spec.stems[0].clone()
        };
        spec.stems.push(lower);
        assert_eq!(
            Project::from_graph(&spec).unwrap_err(),
            ProjectError::StemsOutOfOrder
        );
    }

    #[test]
    fn from_graph_and_graph_round_trip() {
        let mut p = project();
        let a = p.add_stem("a".into(), StemSource::default()).unwrap();
        p.set_prepared(a, prepared("ka")).unwrap();
        p.set_mix(
            a,
            StemMix {
                fader: Db(-3.0),
                ..StemMix::default()
            },
        )
        .unwrap();
        let g = p.graph();
        let q = Project::from_graph(&g).unwrap();
        assert_eq!(q.graph(), g);
        assert_eq!(q.name().as_str(), "Untitled");
        // counters sit above the highest id present
        let mut q = q;
        assert_eq!(
            q.add_stem("n".into(), StemSource::default()).unwrap(),
            StemId(a.0 + 1)
        );
    }

    #[test]
    fn restore_rejects_duplicate_ids_and_low_counters() {
        let mut p = project();
        let a = p.add_stem("a".into(), StemSource::default()).unwrap();
        p.add_stem("b".into(), StemSource::default()).unwrap();
        let mut dup = p.parts();
        dup.stems[1].id = a;
        assert!(matches!(Project::restore(dup), Err(ProjectError::Graph(_))));
        let mut low = p.parts();
        low.next_stem_id = 1;
        assert_eq!(
            Project::restore(low).unwrap_err(),
            ProjectError::CountersTooLow {
                counter: IdCounter::Stem
            }
        );
        assert_eq!(Project::restore(p.parts()).unwrap().stems().len(), 2);
    }

    #[test]
    fn the_slot_counter_is_checked() {
        let mut p = project();
        p.add_stem("a".into(), StemSource::default()).unwrap();
        let mut parts = p.parts();
        parts.stems[0].insert_slots.push(slot(7));
        parts.next_slot_id = 7;
        assert_eq!(
            Project::restore(parts).unwrap_err(),
            ProjectError::CountersTooLow {
                counter: IdCounter::Slot
            }
        );
    }

    #[test]
    fn a_counter_at_the_limit_is_refused() {
        let mut p = project();
        p.add_stem("a".into(), StemSource::default()).unwrap();
        let mut parts = p.parts();
        parts.next_stem_id = u32::MAX;
        assert_eq!(
            Project::restore(parts).unwrap_err(),
            ProjectError::IdsExhausted {
                counter: IdCounter::Stem
            }
        );
        let mut parts = p.parts();
        parts.next_slot_id = u32::MAX;
        assert_eq!(
            Project::restore(parts).unwrap_err(),
            ProjectError::IdsExhausted {
                counter: IdCounter::Slot
            }
        );
        // The counter itself never overflows: it refuses to hand out another id.
        let mut counter = u32::MAX;
        assert_eq!(
            advance(&mut counter, IdCounter::Stem),
            Err(ProjectError::IdsExhausted {
                counter: IdCounter::Stem
            })
        );
        let mut counter = u32::MAX - 1;
        assert_eq!(
            advance(&mut counter, IdCounter::Stem),
            Err(ProjectError::IdsExhausted {
                counter: IdCounter::Stem
            })
        );
        assert_eq!(counter, u32::MAX - 1);
    }

    #[test]
    fn the_stems_must_be_in_ascending_id_order() {
        let mut p = project();
        p.add_stem("a".into(), StemSource::default()).unwrap();
        p.add_stem("b".into(), StemSource::default()).unwrap();
        let mut parts = p.parts();
        parts.stems.swap(0, 1);
        assert_eq!(
            Project::restore(parts).unwrap_err(),
            ProjectError::StemsOutOfOrder
        );
    }

    #[test]
    fn a_project_survives_a_parts_round_trip() {
        let mut p = project();
        let a = p.add_stem("a".into(), StemSource::default()).unwrap();
        p.set_prepared(a, prepared("ka")).unwrap();
        let q = Project::restore(p.parts()).unwrap();
        assert_eq!(q.graph(), p.graph());
        assert_eq!(q.name(), p.name());
        assert_eq!(q.stems().len(), 1);
    }

    #[test]
    fn the_derived_graph_stays_valid() {
        let mut p = project();
        let a = p.add_stem("a".into(), StemSource::default()).unwrap();
        p.add_stem("b".into(), StemSource::default()).unwrap();
        // Unprepared stems are not in the graph, and the safety limiter is on.
        assert!(p.master().safety_limiter);
        p.graph().validate().unwrap();
        p.set_prepared(a, prepared("ka")).unwrap();
        p.graph().validate().unwrap();
        p.remove_stem(a).unwrap();
        let g = p.graph();
        assert!(g.stems.is_empty());
        assert!(g.master.safety_limiter);
        g.validate().unwrap();
    }

    #[test]
    fn rename_and_loop_and_limiter_are_plain_setters() {
        let mut p = project();
        p.rename(ProjectName::new("Other").unwrap());
        assert_eq!(p.name().as_str(), "Other");
        let region = LoopRegion::new(FrameCount(0), FrameCount(10)).unwrap();
        p.set_loop(Some(region));
        assert_eq!(p.loop_region(), Some(region));
        p.set_safety_limiter(false);
        assert!(!p.master().safety_limiter);
        assert!(!p.graph().master.safety_limiter);
    }
}
```

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p infamous-domain project::` — Expected: FAIL to compile (`Project` not found).

- [ ] **Step 3: Implement**

Add above the test module in `project.rs`:

```rust
//! The open project: the durable description of a song and its mix.

use infamous_units::{FrameCount, SampleRate};

use crate::graph::{GraphError, GraphSpec, MAX_STEMS, MasterSpec, StemSpec};
use crate::project_name::ProjectName;
use crate::stem::{BusId, CacheKey, Channels, EffectSlot, SlotId, StemId, StemMix};
use crate::transport::{LoopRegion, TimeMap};

/// A stem's audio once the background job has decoded it (runtime state, never saved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedStem {
    /// Cache entry that holds the audio at the project rate.
    pub key: CacheKey,
    /// Channel layout.
    pub channels: Channels,
    /// Length in project frames.
    pub frames: FrameCount,
}

/// Where a stem's audio came from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StemSource {
    /// Path of the copied file inside the project folder, relative (`audio/kick.wav`).
    pub audio_file: Option<String>,
    /// Content hash of that file.
    pub content_hash: Option<String>,
}

/// One stem of the project.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectStem {
    /// Unique id; never reused.
    pub id: StemId,
    /// Display name.
    pub name: String,
    /// Origin of the audio.
    pub source: StemSource,
    /// Decoded audio, once available.
    pub prepared: Option<PreparedStem>,
    /// Mixer state.
    pub mix: StemMix,
    /// Input slots (before the inserts).
    pub input_slots: Vec<EffectSlot>,
    /// Insert slots.
    pub insert_slots: Vec<EffectSlot>,
}

/// Everything a [`Project`] is made of; used by storage to rebuild one.
///
/// The stems are stored in ascending id order, and both counters are above every id in use;
/// [`Project::restore`] refuses parts that break either rule.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectParts {
    /// Project name.
    pub name: ProjectName,
    /// Project sample rate.
    pub sample_rate: SampleRate,
    /// Whether mono stems get the pan compensation.
    pub mono_pan_compensation: bool,
    /// The stems, in ascending id order.
    pub stems: Vec<ProjectStem>,
    /// Master section.
    pub master: MasterSpec,
    /// Loop region.
    pub loop_region: Option<LoopRegion>,
    /// Next stem id to hand out; above every stem id in use.
    pub next_stem_id: u32,
    /// Next slot id to hand out; above every slot id in use.
    pub next_slot_id: u32,
}

/// Which id counter an error is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdCounter {
    /// The counter that hands out stem ids.
    Stem,
    /// The counter that hands out effect slot ids.
    Slot,
}

impl std::fmt::Display for IdCounter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Stem => f.write_str("stem id"),
            Self::Slot => f.write_str("effect slot id"),
        }
    }
}

/// Why an edit or a rebuild of a project failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProjectError {
    /// The project already holds [`MAX_STEMS`] stems.
    #[error("a project holds at most {MAX_STEMS} stems")]
    TooManyStems,
    /// No stem has this id.
    #[error("unknown stem {0:?}")]
    UnknownStem(StemId),
    /// No slot has this id.
    #[error("unknown effect slot {0:?}")]
    UnknownSlot(SlotId),
    /// A slot section is full.
    #[error("the {section} section holds at most {max} effects")]
    TooManySlots {
        /// `input`, `insert` or `master`.
        section: &'static str,
        /// Slots allowed.
        max: usize,
    },
    /// A slot position is past the end of its section.
    #[error("position {index} is outside a section of {len} effects")]
    IndexOutOfRange {
        /// Requested position.
        index: usize,
        /// Length of the section.
        len: usize,
    },
    /// An id counter is not above the ids in use (a damaged file).
    #[error("the {counter} counter is not above the ids already in use")]
    CountersTooLow {
        /// Which counter is too low.
        counter: IdCounter,
    },
    /// An id counter has reached the limit of the id space and cannot hand out another id.
    #[error("the {counter} counter is exhausted; no further id can be handed out")]
    IdsExhausted {
        /// Which counter is exhausted.
        counter: IdCounter,
    },
    /// The stems are not in ascending id order (a damaged file or a hand-made graph).
    #[error("the stems are not in ascending id order")]
    StemsOutOfOrder,
    /// The stems or mix values break a graph rule.
    #[error("invalid project: {0}")]
    Graph(#[from] GraphError),
}

/// The open project.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    name: ProjectName,
    sample_rate: SampleRate,
    mono_pan_compensation: bool,
    pub(crate) stems: Vec<ProjectStem>,
    pub(crate) master: MasterSpec,
    loop_region: Option<LoopRegion>,
    next_stem_id: u32,
    pub(crate) next_slot_id: u32,
}

/// The value an id counter may not reach: at it the id space is exhausted.
const MAX_COUNTER: u32 = u32::MAX;

/// The counter that follows the highest id in use: one above it, or one when no id is in use.
///
/// A counter never reaches [`MAX_COUNTER`]: a counter at the limit could not hand out another
/// id and would not survive a save and load round trip, so it is refused here.
fn counter_above(highest: Option<u32>, which: IdCounter) -> Result<u32, ProjectError> {
    let next = match highest {
        Some(max) => max
            .checked_add(1)
            .ok_or(ProjectError::IdsExhausted { counter: which })?,
        None => 1,
    };
    if next == MAX_COUNTER {
        return Err(ProjectError::IdsExhausted { counter: which });
    }
    Ok(next)
}

/// Advances `counter` past the id it holds, or fails when the id space is exhausted.
fn advance(counter: &mut u32, which: IdCounter) -> Result<(), ProjectError> {
    *counter = counter_above(Some(*counter), which)?;
    Ok(())
}

impl Project {
    /// An empty project.
    pub fn new(name: ProjectName, sample_rate: SampleRate) -> Self {
        Self {
            name,
            sample_rate,
            mono_pan_compensation: true,
            stems: Vec::new(),
            master: MasterSpec::default(),
            loop_region: None,
            next_stem_id: 1,
            next_slot_id: 1,
        }
    }

    /// An unsaved project that plays `spec`; the counters start above the ids in use.
    ///
    /// The spec must be valid: a project never holds a state whose derived graph would fail
    /// [`GraphSpec::validate`], so an invalid spec is refused here. Its stems must also be in
    /// ascending id order, the order the project keeps them in.
    pub fn from_graph(spec: &GraphSpec) -> Result<Self, ProjectError> {
        spec.validate()?;
        if !spec.stems.windows(2).all(|pair| pair[0].id < pair[1].id) {
            return Err(ProjectError::StemsOutOfOrder);
        }
        let stems: Vec<ProjectStem> = spec
            .stems
            .iter()
            .map(|s| ProjectStem {
                id: s.id,
                name: s.name.clone(),
                source: StemSource::default(),
                prepared: Some(PreparedStem {
                    key: s.source.clone(),
                    channels: s.channels,
                    frames: s.frames,
                }),
                mix: s.mix,
                input_slots: s.input_slots.clone(),
                insert_slots: s.insert_slots.clone(),
            })
            .collect();
        let next_stem_id = counter_above(stems.iter().map(|s| s.id.0).max(), IdCounter::Stem)?;
        let next_slot_id = counter_above(spec.slots().map(|s| s.id.0).max(), IdCounter::Slot)?;
        Ok(Self {
            name: ProjectName::untitled(),
            sample_rate: spec.sample_rate,
            mono_pan_compensation: spec.mono_pan_compensation,
            stems,
            master: spec.master.clone(),
            loop_region: None,
            next_stem_id,
            next_slot_id,
        })
    }

    /// Rebuilds a project from stored parts, checking every invariant.
    ///
    /// The parts must hold the stems in ascending id order, and both counters must be above
    /// every id in use and below `u32::MAX`; anything else is a damaged file and is refused
    /// without changing anything.
    pub fn restore(parts: ProjectParts) -> Result<Self, ProjectError> {
        let project = Self {
            name: parts.name,
            sample_rate: parts.sample_rate,
            mono_pan_compensation: parts.mono_pan_compensation,
            stems: parts.stems,
            master: parts.master,
            loop_region: parts.loop_region,
            next_stem_id: parts.next_stem_id,
            next_slot_id: parts.next_slot_id,
        };
        project.spec(false).validate()?;
        if !project.stems.windows(2).all(|pair| pair[0].id < pair[1].id) {
            return Err(ProjectError::StemsOutOfOrder);
        }
        let max_stem = project.stems.iter().map(|s| s.id.0).max().unwrap_or(0);
        let max_slot = project
            .spec(false)
            .slots()
            .map(|s| s.id.0)
            .max()
            .unwrap_or(0);
        if project.next_stem_id <= max_stem {
            return Err(ProjectError::CountersTooLow {
                counter: IdCounter::Stem,
            });
        }
        if project.next_slot_id <= max_slot {
            return Err(ProjectError::CountersTooLow {
                counter: IdCounter::Slot,
            });
        }
        if project.next_stem_id == MAX_COUNTER {
            return Err(ProjectError::IdsExhausted {
                counter: IdCounter::Stem,
            });
        }
        if project.next_slot_id == MAX_COUNTER {
            return Err(ProjectError::IdsExhausted {
                counter: IdCounter::Slot,
            });
        }
        Ok(project)
    }

    /// The parts of this project, for storage.
    pub fn parts(&self) -> ProjectParts {
        ProjectParts {
            name: self.name.clone(),
            sample_rate: self.sample_rate,
            mono_pan_compensation: self.mono_pan_compensation,
            stems: self.stems.clone(),
            master: self.master.clone(),
            loop_region: self.loop_region,
            next_stem_id: self.next_stem_id,
            next_slot_id: self.next_slot_id,
        }
    }

    /// The project name.
    pub fn name(&self) -> &ProjectName {
        &self.name
    }

    /// Renames the project (the folder is not renamed).
    pub fn rename(&mut self, name: ProjectName) {
        self.name = name;
    }

    /// Project sample rate.
    pub fn sample_rate(&self) -> SampleRate {
        self.sample_rate
    }

    /// Whether mono stems get the √2 pan compensation.
    pub fn mono_pan_compensation(&self) -> bool {
        self.mono_pan_compensation
    }

    /// The stems in ascending id order.
    pub fn stems(&self) -> &[ProjectStem] {
        &self.stems
    }

    /// The stem with `id`.
    pub fn stem(&self, id: StemId) -> Option<&ProjectStem> {
        self.stems.iter().find(|s| s.id == id)
    }

    /// Hands out the next effect slot id, or fails when the id space is exhausted.
    // Only the chain edits of Task 4 use this.
    #[allow(dead_code)]
    pub(crate) fn take_slot_id(&mut self) -> Result<SlotId, ProjectError> {
        let id = SlotId(self.next_slot_id);
        advance(&mut self.next_slot_id, IdCounter::Slot)?;
        Ok(id)
    }

    fn stem_mut(&mut self, id: StemId) -> Result<&mut ProjectStem, ProjectError> {
        self.stems
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or(ProjectError::UnknownStem(id))
    }

    /// Adds a stem without audio yet and returns its fresh id.
    ///
    /// Fails with [`ProjectError::TooManyStems`] when the project is full and with
    /// [`ProjectError::IdsExhausted`] when the stem id space is used up; the project is left
    /// untouched in both cases.
    pub fn add_stem(&mut self, name: String, source: StemSource) -> Result<StemId, ProjectError> {
        if self.stems.len() >= MAX_STEMS {
            return Err(ProjectError::TooManyStems);
        }
        let id = StemId(self.next_stem_id);
        advance(&mut self.next_stem_id, IdCounter::Stem)?;
        self.stems.push(ProjectStem {
            id,
            name,
            source,
            prepared: None,
            mix: StemMix::default(),
            input_slots: Vec::new(),
            insert_slots: Vec::new(),
        });
        Ok(id)
    }

    /// Removes a stem and returns it.
    pub fn remove_stem(&mut self, id: StemId) -> Result<ProjectStem, ProjectError> {
        let at = self
            .stems
            .iter()
            .position(|s| s.id == id)
            .ok_or(ProjectError::UnknownStem(id))?;
        Ok(self.stems.remove(at))
    }

    /// Renames a stem.
    pub fn rename_stem(&mut self, id: StemId, name: String) -> Result<(), ProjectError> {
        self.stem_mut(id)?.name = name;
        Ok(())
    }

    /// Records that a stem's audio is decoded and ready.
    pub fn set_prepared(&mut self, id: StemId, prepared: PreparedStem) -> Result<(), ProjectError> {
        self.stem_mut(id)?.prepared = Some(prepared);
        Ok(())
    }

    /// Replaces a stem's mixer state after checking it.
    ///
    /// The stem is looked up first: an unknown stem is reported as such even when the mix is
    /// invalid too.
    pub fn set_mix(&mut self, id: StemId, mix: StemMix) -> Result<(), ProjectError> {
        let stem = self.stem_mut(id)?;
        Self::check_mix(id, &mix)?;
        stem.mix = mix;
        Ok(())
    }

    /// Checks a stem's mixer state against the graph rules.
    ///
    /// The pan must be a finite number within −1…+1, and the trim and the fader must not
    /// overflow to a non-finite gain.
    pub fn check_mix(stem: StemId, mix: &StemMix) -> Result<(), ProjectError> {
        if !mix.pan.is_finite() || mix.pan.abs() > 1.0 {
            return Err(GraphError::PanOutOfRange(stem).into());
        }
        if !mix.trim.to_linear().is_finite() || !mix.fader.to_linear().is_finite() {
            return Err(GraphError::NonFiniteMix(stem).into());
        }
        Ok(())
    }

    /// The master section.
    pub fn master(&self) -> &MasterSpec {
        &self.master
    }

    /// Switches the master safety limiter.
    pub fn set_safety_limiter(&mut self, enabled: bool) {
        self.master.safety_limiter = enabled;
    }

    /// The loop region.
    pub fn loop_region(&self) -> Option<LoopRegion> {
        self.loop_region
    }

    /// Sets or clears the loop region.
    pub fn set_loop(&mut self, region: Option<LoopRegion>) {
        self.loop_region = region;
    }

    /// What the engine plays: the prepared stems only.
    pub fn graph(&self) -> GraphSpec {
        self.spec(true)
    }

    fn spec(&self, only_prepared: bool) -> GraphSpec {
        let stems = self
            .stems
            .iter()
            .filter(|s| !only_prepared || s.prepared.is_some())
            .map(|s| {
                let (source, channels, frames) = match &s.prepared {
                    Some(p) => (p.key.clone(), p.channels, p.frames),
                    None => (CacheKey(String::new()), Channels::Mono, FrameCount(0)),
                };
                StemSpec {
                    id: s.id,
                    name: s.name.clone(),
                    source,
                    channels,
                    frames,
                    output: BusId::Master,
                    mix: s.mix,
                    input_slots: s.input_slots.clone(),
                    insert_slots: s.insert_slots.clone(),
                    time_map: TimeMap::identity(),
                }
            })
            .collect();
        GraphSpec {
            sample_rate: self.sample_rate,
            mono_pan_compensation: self.mono_pan_compensation,
            stems,
            master: self.master.clone(),
        }
    }
}
```

- [ ] **Step 4: Run to verify it passes**

Run: `cargo test -p infamous-domain project::` — Expected: 16 passed.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/domain docs/superpowers/plans/2026-10-18-app-shell
git commit -m "feat(domain): add the Project model that derives the engine graph"
```
