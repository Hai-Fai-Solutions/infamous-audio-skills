# Task 4 — Editing effect chains on a `Project`

> Task 4 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 3 · **Can run in parallel with:** 6 · **Shared files (append conflicts possible):** domain/src/lib.rs, domain/src/project.rs

Adding, removing, moving and bypassing effects, and recording their parameter values and saved state,
as pure domain operations with the limits of `graph.rs` (`MAX_INPUT_SLOTS` 3, `MAX_INSERT_SLOTS` 8,
`MAX_MASTER_SLOTS` 8). Slot ids come from the project counter and are never reused.

**Files:**
- Create: `crates/domain/src/chain_edit.rs`
- Modify: `crates/domain/src/lib.rs`, `crates/domain/src/project.rs` (one new error variant)

**Interfaces:**
- Consumes: `Project` and its `pub(crate)` fields (Task 3), `EffectKind`, `EffectSlot`, `EffectState`,
  `SlotId`, `StemId`.
- Produces (`infamous_domain`):
  - `ChainSection::{Input, Insert}`; `ChainTarget::{Stem(StemId, ChainSection), Master}` (both
    `Debug, Clone, Copy, PartialEq, Eq, Hash`).
  - `ProjectError::NonFiniteValue` (new variant).
  - `impl Project`: `add_slot(&mut self, ChainTarget, EffectKind, Option<usize>) -> Result<SlotId, ProjectError>`
    (`None` appends), `remove_slot(&mut self, SlotId) -> Result<RemovedSlot, ProjectError>` with
    `RemovedSlot { pub target: ChainTarget, pub index: usize, pub slot: EffectSlot }`,
    `move_slot(&mut self, SlotId, usize) -> Result<(), ProjectError>` (position within its own chain),
    `set_slot_bypass(&mut self, SlotId, bool)`, `set_slot_param(&mut self, SlotId, String, f32)`,
    `set_slot_state(&mut self, SlotId, Option<EffectState>)` (all `-> Result<(), ProjectError>`),
    `slot(&self, SlotId) -> Option<&EffectSlot>`, `slot_target(&self, SlotId) -> Option<ChainTarget>`.

- [ ] **Step 1: Write the failing tests**

Create `crates/domain/src/chain_edit.rs` with this test module only; add `mod chain_edit;` and
`pub use chain_edit::{ChainSection, ChainTarget, RemovedSlot};` to `lib.rs`.

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::PluginId;
    use crate::project::{PreparedStem, StemSource};
    use crate::project_name::ProjectName;
    use crate::stem::{CacheKey, Channels};
    use infamous_units::{FrameCount, SampleRate};

    fn project_with_stem() -> (Project, StemId) {
        let mut p = Project::new(ProjectName::new("P").unwrap(), SampleRate(48_000));
        let s = p.add_stem("s".into(), StemSource::default()).unwrap();
        (p, s)
    }

    fn prepared(key: &str) -> PreparedStem {
        PreparedStem {
            key: CacheKey(key.into()),
            channels: Channels::Stereo,
            frames: FrameCount(1_000),
        }
    }

    fn kind(name: &str) -> EffectKind {
        EffectKind(name.into())
    }

    #[test]
    fn slots_are_appended_with_fresh_ids() {
        let (mut p, s) = project_with_stem();
        let t = ChainTarget::Stem(s, ChainSection::Insert);
        let a = p.add_slot(t, kind("gain"), None).unwrap();
        let b = p.add_slot(t, kind("lowpass"), None).unwrap();
        assert_ne!(a, b);
        let kinds: Vec<_> = p
            .stem(s)
            .unwrap()
            .insert_slots
            .iter()
            .map(|x| x.kind.0.clone())
            .collect();
        assert_eq!(kinds, ["gain", "lowpass"]);
    }

    #[test]
    fn a_slot_can_be_inserted_at_a_position() {
        let (mut p, s) = project_with_stem();
        let t = ChainTarget::Stem(s, ChainSection::Insert);
        p.add_slot(t, kind("a"), None).unwrap();
        p.add_slot(t, kind("c"), None).unwrap();
        p.add_slot(t, kind("b"), Some(1)).unwrap();
        let kinds: Vec<_> = p
            .stem(s)
            .unwrap()
            .insert_slots
            .iter()
            .map(|x| x.kind.0.clone())
            .collect();
        assert_eq!(kinds, ["a", "b", "c"]);
        assert_eq!(
            p.add_slot(t, kind("x"), Some(9)),
            Err(ProjectError::IndexOutOfRange { index: 9, len: 3 })
        );
    }

    #[test]
    fn each_section_enforces_its_limit() {
        let (mut p, s) = project_with_stem();
        for _ in 0..3 {
            p.add_slot(ChainTarget::Stem(s, ChainSection::Input), kind("g"), None)
                .unwrap();
        }
        assert_eq!(
            p.add_slot(ChainTarget::Stem(s, ChainSection::Input), kind("g"), None),
            Err(ProjectError::TooManySlots {
                section: "input",
                max: 3
            })
        );
        for _ in 0..8 {
            p.add_slot(ChainTarget::Stem(s, ChainSection::Insert), kind("g"), None)
                .unwrap();
        }
        assert_eq!(
            p.add_slot(ChainTarget::Stem(s, ChainSection::Insert), kind("g"), None),
            Err(ProjectError::TooManySlots {
                section: "insert",
                max: 8
            })
        );
        for _ in 0..8 {
            p.add_slot(ChainTarget::Master, kind("g"), None).unwrap();
        }
        assert_eq!(
            p.add_slot(ChainTarget::Master, kind("g"), None),
            Err(ProjectError::TooManySlots {
                section: "master",
                max: 8
            })
        );
    }

    #[test]
    fn the_limit_is_per_chain_not_per_project() {
        let (mut p, a) = project_with_stem();
        let b = p.add_stem("t".into(), StemSource::default()).unwrap();
        for _ in 0..3 {
            p.add_slot(ChainTarget::Stem(a, ChainSection::Input), kind("g"), None)
                .unwrap();
        }
        // The first stem's input chain is full, the second stem's is not: the limit counts
        // the slots of one chain, not of the project.
        for _ in 0..3 {
            p.add_slot(ChainTarget::Stem(b, ChainSection::Input), kind("g"), None)
                .unwrap();
        }
        assert_eq!(p.stem(a).unwrap().input_slots.len(), 3);
        assert_eq!(p.stem(b).unwrap().input_slots.len(), 3);
        assert_eq!(
            p.add_slot(ChainTarget::Stem(b, ChainSection::Input), kind("g"), None),
            Err(ProjectError::TooManySlots {
                section: "input",
                max: 3
            })
        );
    }

    #[test]
    fn adding_to_an_unknown_stem_fails() {
        let (mut p, _) = project_with_stem();
        assert_eq!(
            p.add_slot(
                ChainTarget::Stem(StemId(77), ChainSection::Insert),
                kind("g"),
                None
            ),
            Err(ProjectError::UnknownStem(StemId(77)))
        );
    }

    #[test]
    fn a_refused_add_leaves_the_project_untouched() {
        let (mut p, s) = project_with_stem();
        let t = ChainTarget::Stem(s, ChainSection::Insert);
        // Three refusals: an unknown stem, a position past the end of the chain and a full
        // chain. None of them may take a slot id.
        assert!(
            p.add_slot(
                ChainTarget::Stem(StemId(77), ChainSection::Insert),
                kind("g"),
                None
            )
            .is_err()
        );
        assert!(p.add_slot(t, kind("g"), Some(4)).is_err());
        for _ in 0..8 {
            p.add_slot(t, kind("g"), None).unwrap();
        }
        assert!(p.add_slot(t, kind("g"), None).is_err());
        // The counter did not move: the next slot takes the id the first add would have.
        let id = p.add_slot(ChainTarget::Master, kind("g"), None).unwrap();
        assert_eq!(id, SlotId(9));
        assert_eq!(p.master().slots.len(), 1);
        assert_eq!(p.stem(s).unwrap().insert_slots.len(), 8);
    }

    #[test]
    fn removing_a_slot_reports_where_it_was() {
        let (mut p, s) = project_with_stem();
        let t = ChainTarget::Stem(s, ChainSection::Insert);
        p.add_slot(t, kind("a"), None).unwrap();
        let b = p.add_slot(t, kind("b"), None).unwrap();
        let removed = p.remove_slot(b).unwrap();
        assert_eq!((removed.target, removed.index, removed.slot.id), (t, 1, b));
        assert!(p.slot(b).is_none());
        assert_eq!(p.remove_slot(b).unwrap_err(), ProjectError::UnknownSlot(b));
    }

    #[test]
    fn slot_ids_are_not_reused_after_a_removal() {
        let (mut p, s) = project_with_stem();
        let t = ChainTarget::Stem(s, ChainSection::Insert);
        let a = p.add_slot(t, kind("a"), None).unwrap();
        p.remove_slot(a).unwrap();
        let b = p.add_slot(t, kind("b"), None).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn a_slot_moves_within_its_chain() {
        let (mut p, s) = project_with_stem();
        let t = ChainTarget::Stem(s, ChainSection::Insert);
        let a = p.add_slot(t, kind("a"), None).unwrap();
        p.add_slot(t, kind("b"), None).unwrap();
        p.add_slot(t, kind("c"), None).unwrap();
        p.move_slot(a, 2).unwrap();
        let kinds: Vec<_> = p
            .stem(s)
            .unwrap()
            .insert_slots
            .iter()
            .map(|x| x.kind.0.clone())
            .collect();
        assert_eq!(kinds, ["b", "c", "a"]);
        assert_eq!(
            p.move_slot(a, 3),
            Err(ProjectError::IndexOutOfRange { index: 3, len: 3 })
        );
    }

    #[test]
    fn bypass_params_and_state_are_recorded() {
        let (mut p, s) = project_with_stem();
        let a = p
            .add_slot(
                ChainTarget::Stem(s, ChainSection::Insert),
                EffectKind::clap(&PluginId("x".into())),
                None,
            )
            .unwrap();
        p.set_slot_bypass(a, true).unwrap();
        p.set_slot_param(a, "Threshold".into(), -18.0).unwrap();
        p.set_slot_state(a, Some(EffectState::new(vec![1, 2])))
            .unwrap();
        let slot = p.slot(a).unwrap();
        assert!(slot.bypassed);
        assert_eq!(slot.params.get("Threshold"), Some(&-18.0));
        assert_eq!(slot.state.as_ref().unwrap().as_bytes(), &[1, 2]);
        assert_eq!(
            p.set_slot_param(a, "T".into(), f32::NAN),
            Err(ProjectError::NonFiniteValue)
        );
        assert_eq!(
            p.set_slot_param(a, "T".into(), f32::INFINITY),
            Err(ProjectError::NonFiniteValue)
        );
        assert!(!p.slot(a).unwrap().params.contains_key("T"));
    }

    #[test]
    fn an_unknown_slot_is_reported_before_the_value_is_checked() {
        let (mut p, _) = project_with_stem();
        assert_eq!(
            p.set_slot_param(SlotId(77), "T".into(), f32::NAN),
            Err(ProjectError::UnknownSlot(SlotId(77)))
        );
    }

    #[test]
    fn master_slots_are_found_and_the_graph_stays_valid() {
        let (mut p, s) = project_with_stem();
        let m = p.add_slot(ChainTarget::Master, kind("g"), None).unwrap();
        let i = p
            .add_slot(ChainTarget::Stem(s, ChainSection::Input), kind("g"), None)
            .unwrap();
        assert_eq!(p.slot_target(m), Some(ChainTarget::Master));
        assert_eq!(
            p.slot_target(i),
            Some(ChainTarget::Stem(s, ChainSection::Input))
        );
        // The stem is prepared, so the graph really holds it and its slots: an unprepared
        // stem is left out of the graph and the check below would prove nothing.
        p.set_prepared(s, prepared("k")).unwrap();
        let g = p.graph();
        assert_eq!(g.stems.len(), 1);
        assert_eq!(g.stems[0].input_slots.len(), 1);
        assert_eq!(g.master.slots.len(), 1);
        g.validate().unwrap();
    }
}
```

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p infamous-domain chain_edit` — Expected: FAIL to compile (`ChainTarget` not found).

- [ ] **Step 3: Implement**

In `project.rs` add to `ProjectError` (after `StemsOutOfOrder`, before `Graph`):

```rust
    /// A parameter value is NaN or infinite.
    #[error("a parameter value must be a finite number")]
    NonFiniteValue,
```

Add above the test module in `chain_edit.rs`:

```rust
//! Pure edits of the effect chains of a [`Project`].

use crate::graph::{MAX_INPUT_SLOTS, MAX_INSERT_SLOTS, MAX_MASTER_SLOTS};
use crate::plugin::EffectState;
use crate::project::{Project, ProjectError};
use crate::stem::{EffectKind, EffectSlot, SlotId, StemId};

/// Which chain of a stem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChainSection {
    /// Before the inserts.
    Input,
    /// The insert chain.
    Insert,
}

/// A chain that holds effect slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChainTarget {
    /// One chain of a stem.
    Stem(StemId, ChainSection),
    /// The master chain.
    Master,
}

/// A slot that was taken out of its chain.
#[derive(Debug, Clone, PartialEq)]
pub struct RemovedSlot {
    /// The chain it was in.
    pub target: ChainTarget,
    /// Its position there.
    pub index: usize,
    /// The slot with its parameters and state.
    pub slot: EffectSlot,
}

/// The name of a chain section and how many slots it may hold.
fn section_name(target: ChainTarget) -> (&'static str, usize) {
    match target {
        ChainTarget::Stem(_, ChainSection::Input) => ("input", MAX_INPUT_SLOTS),
        ChainTarget::Stem(_, ChainSection::Insert) => ("insert", MAX_INSERT_SLOTS),
        ChainTarget::Master => ("master", MAX_MASTER_SLOTS),
    }
}

impl Project {
    /// The chain of `target`, or an error when the stem is unknown.
    fn chain(&self, target: ChainTarget) -> Result<&[EffectSlot], ProjectError> {
        match target {
            ChainTarget::Master => Ok(&self.master.slots),
            ChainTarget::Stem(id, section) => {
                let stem = self
                    .stems
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or(ProjectError::UnknownStem(id))?;
                Ok(match section {
                    ChainSection::Input => &stem.input_slots,
                    ChainSection::Insert => &stem.insert_slots,
                })
            }
        }
    }

    /// The chain of `target`, or an error when the stem is unknown.
    fn chain_mut(&mut self, target: ChainTarget) -> Result<&mut Vec<EffectSlot>, ProjectError> {
        match target {
            ChainTarget::Master => Ok(&mut self.master.slots),
            ChainTarget::Stem(id, section) => {
                let stem = self
                    .stems
                    .iter_mut()
                    .find(|s| s.id == id)
                    .ok_or(ProjectError::UnknownStem(id))?;
                Ok(match section {
                    ChainSection::Input => &mut stem.input_slots,
                    ChainSection::Insert => &mut stem.insert_slots,
                })
            }
        }
    }

    /// Every chain of the project: the two chains of each stem, then the master chain.
    fn chains(&self) -> impl Iterator<Item = (ChainTarget, &[EffectSlot])> {
        self.stems
            .iter()
            .flat_map(|s| {
                [
                    (
                        ChainTarget::Stem(s.id, ChainSection::Input),
                        s.input_slots.as_slice(),
                    ),
                    (
                        ChainTarget::Stem(s.id, ChainSection::Insert),
                        s.insert_slots.as_slice(),
                    ),
                ]
            })
            .chain(std::iter::once((
                ChainTarget::Master,
                self.master.slots.as_slice(),
            )))
    }

    /// The chain a slot is in and its position there.
    fn locate(&self, slot: SlotId) -> Option<(ChainTarget, usize)> {
        self.chains().find_map(|(target, chain)| {
            chain
                .iter()
                .position(|s| s.id == slot)
                .map(|at| (target, at))
        })
    }

    /// The slot with `slot`, or an error when no slot has that id.
    fn slot_mut(&mut self, slot: SlotId) -> Result<&mut EffectSlot, ProjectError> {
        let (target, at) = self.locate(slot).ok_or(ProjectError::UnknownSlot(slot))?;
        Ok(&mut self.chain_mut(target)?[at])
    }

    /// Adds an effect to a chain at `index` (`None` appends) and returns its fresh slot id.
    ///
    /// Fails with [`ProjectError::TooManySlots`] when the chain is full, with
    /// [`ProjectError::IndexOutOfRange`] when `index` is past the end of the chain and with
    /// [`ProjectError::UnknownStem`] when the target stem does not exist. The chain is checked
    /// before a slot id is taken, so a refused add leaves the project untouched, the id counter
    /// included.
    pub fn add_slot(
        &mut self,
        target: ChainTarget,
        kind: EffectKind,
        index: Option<usize>,
    ) -> Result<SlotId, ProjectError> {
        let (section, max) = section_name(target);
        let len = self.chain(target)?.len();
        if len >= max {
            return Err(ProjectError::TooManySlots { section, max });
        }
        let at = index.unwrap_or(len);
        if at > len {
            return Err(ProjectError::IndexOutOfRange { index: at, len });
        }
        let id = self.take_slot_id()?;
        let chain = self.chain_mut(target)?;
        chain.insert(
            at,
            EffectSlot {
                id,
                kind,
                bypassed: false,
                params: Default::default(),
                state: None,
            },
        );
        Ok(id)
    }

    /// Takes a slot out of its chain.
    pub fn remove_slot(&mut self, slot: SlotId) -> Result<RemovedSlot, ProjectError> {
        let (target, index) = self.locate(slot).ok_or(ProjectError::UnknownSlot(slot))?;
        let removed = self.chain_mut(target)?.remove(index);
        Ok(RemovedSlot {
            target,
            index,
            slot: removed,
        })
    }

    /// Moves a slot to `index` within its own chain.
    pub fn move_slot(&mut self, slot: SlotId, index: usize) -> Result<(), ProjectError> {
        let (target, at) = self.locate(slot).ok_or(ProjectError::UnknownSlot(slot))?;
        let chain = self.chain_mut(target)?;
        if index >= chain.len() {
            return Err(ProjectError::IndexOutOfRange {
                index,
                len: chain.len(),
            });
        }
        let moved = chain.remove(at);
        chain.insert(index, moved);
        Ok(())
    }

    /// Bypasses or engages a slot.
    pub fn set_slot_bypass(&mut self, slot: SlotId, bypassed: bool) -> Result<(), ProjectError> {
        self.slot_mut(slot)?.bypassed = bypassed;
        Ok(())
    }

    /// Records a parameter value under its key.
    ///
    /// The slot is looked up first: an unknown slot is reported as such even when the value is
    /// invalid too. A value that is not finite is refused with
    /// [`ProjectError::NonFiniteValue`] and the slot is left alone.
    pub fn set_slot_param(
        &mut self,
        slot: SlotId,
        key: String,
        value: f32,
    ) -> Result<(), ProjectError> {
        let entry = self.slot_mut(slot)?;
        if !value.is_finite() {
            return Err(ProjectError::NonFiniteValue);
        }
        entry.params.insert(key, value);
        Ok(())
    }

    /// Records the saved state of a plugin effect.
    pub fn set_slot_state(
        &mut self,
        slot: SlotId,
        state: Option<EffectState>,
    ) -> Result<(), ProjectError> {
        self.slot_mut(slot)?.state = state;
        Ok(())
    }

    /// The slot with `slot`.
    pub fn slot(&self, slot: SlotId) -> Option<&EffectSlot> {
        self.chains()
            .find_map(|(_, chain)| chain.iter().find(|s| s.id == slot))
    }

    /// The chain a slot is in.
    pub fn slot_target(&self, slot: SlotId) -> Option<ChainTarget> {
        self.locate(slot).map(|(target, _)| target)
    }
}
```

Task 4 is the only user of `Project::take_slot_id`, so the `#[allow(dead_code)]` that Task 3 left on
it is removed with this change.

**Deviations from the first draft of this task (the code above is the one that was written):**

- The plugin slot of the test is built with the domain's own constructor
  (`EffectKind::clap(&PluginId("x"))`) instead of the literal `"clap:x"`, so the test uses the frozen
  `CLAP_KIND_PREFIX` rather than repeating it.
- `params.get("T").is_none()` became `!params.contains_key("T")`: clippy's
  `unnecessary_get_then_check` fires on the former and the gate runs clippy with `-D warnings`.
- `ProjectError::NonFiniteValue` sits after `StemsOutOfOrder`, the last of the plain variants
  before `Graph`, because Task 3 added `CountersTooLow { counter }`, `IdsExhausted { counter }` and
  `StemsOutOfOrder` after this task was first written.
- `chains()` hands out `&[EffectSlot]` slices instead of `&Vec<EffectSlot>`.

**Round 4 (review fixes):**

- `add_slot` checks the chain before it takes a slot id: the unknown stem, the full chain and the
  out-of-range position are all refused before `take_slot_id()`, so a refused add leaves the
  project untouched, the id counter included — the same rule `Project::add_stem` follows.
- `set_slot_param` looks the slot up before it checks the value, like `Project::set_mix`: an
  unknown slot is reported as such even when the value is not finite.
- The insert chain's own limit (`MAX_INSERT_SLOTS`, 8) is tested, and so is the fact that the
  limit counts the slots of one chain: two stems may each hold their own three input slots.
- The graph test prepares its stem first, so the graph it validates really holds the stem and
  its slots.
- New tests: `the_limit_is_per_chain_not_per_project`, `a_refused_add_leaves_the_project_untouched`
  and `an_unknown_slot_is_reported_before_the_value_is_checked`.

- [ ] **Step 4: Run to verify it passes**

Run: `cargo test -p infamous-domain` — Expected: all pass (previous tests included).

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/domain docs/superpowers/plans/2026-10-18-app-shell/task-04-chain-editing.md
git commit -m "feat(domain): edit effect chains on a project"
```
