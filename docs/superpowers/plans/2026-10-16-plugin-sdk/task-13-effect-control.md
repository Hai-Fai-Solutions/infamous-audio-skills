# Task 13 — `EffectControl`, the control sink and the graveyard contract

> This is Task 13 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 13: `EffectControl` — the control sink and the graveyard contract

**Files:**
- Create: `crates/adapters/engine/src/effect_control.rs`
- Modify: `crates/adapters/engine/src/lib.rs`

**Interfaces:**
- Consumes: `infamous_domain::SlotId` (sub-project 1); `infamous_application::EffectParam`, the
  effect-parameter descriptor that `crates/application/src/engine_ports.rs` gains in Task 16 —
  every value and test below constructs one, so this task stays red until Task 16 lands (the
  deliberate-red pattern of Task 16's own steps).
- Produces (`infamous-adapter-engine`):
  - `ControlError(pub String)`.
  - `ControlEvent::{RestartRequested, StateChanged, ProcessFailed { count: u64 }}`.
  - `trait EffectControl { available(&self) -> bool; name(&self) -> String;
    latency(&self) -> u32; params(&mut self) -> Vec<EffectParam>; set_param(&mut self, id: u32,
    value: f64) -> Result<EffectParam, ControlError>; save_state(&mut self) -> Result<Vec<u8>,
    ControlError>; poll(&mut self) -> Vec<ControlEvent>; in_use(&self) -> bool { false } }`.
  - `SlotControls::new(first: Box<dyn EffectControl>)`, `push`, `primary() -> &mut dyn
    EffectControl`, `set_param`, `poll`, `in_use() -> bool`.
  - `ControlSink::default()`, `push(slot: SlotId, control: Box<dyn EffectControl>)`,
    `take(&self) -> HashMap<SlotId, SlotControls>` — `pub(crate)`, filled during a graph compile
    from Task 17 on (`ChainRuntime::build_collecting`).

An effect has two halves. The `AudioEffect` runs on the audio thread; its `EffectControl` stays on
the thread that built the effect — for a CLAP plugin that is the plugin's *main thread*. Built-in
effects have no control (`CreatedEffect.control` is `None`), so nothing about them changes here.

**Why `in_use` exists.** CLAP requires a `PluginInstance` to be destroyed on the main thread, but
the two halves of a hosted effect are dropped at different times: the audio half may still be
inside the retire queue while the main thread has already replaced the slot. The handshake is an
`Arc<()>` held by the audio half (`ClapEffect`) and a `Weak<()>` held by the control
(`ClapControl::in_use` checks `alive.strong_count() > 0`). A replaced control may therefore only be
dropped once its audio half is gone — otherwise the instance is destroyed from the wrong thread or
leaked. The engine keeps such controls in the `graveyard` and polls them; Task 17 wires the
graveyard, and the drop-order rule in `shared-constraints.md` forbids "tidying" the mechanism.

**`SlotControls` is multi-copy.** An effect that can only run on one channel is run twice on a
stereo signal; each copy owns its own plugin instance and control. Edits go to every copy, answers
come from the primary, and `in_use` is true while *any* copy's audio half still exists.

- [ ] **Step 1: Write the failing tests**

Create `crates/adapters/engine/src/effect_control.rs` with only its `#[cfg(test)]` module (below),
declare it in `crates/adapters/engine/src/lib.rs` (`mod effect_control;` after `mod core;`), and
add the re-export line to the `pub use` block (`pub use effect_control::{ControlError,
ControlEvent, EffectControl, SlotControls};` — the exact line Task 17's re-export block expects).

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    struct Counting {
        sets: Rc<Cell<u32>>,
    }

    impl EffectControl for Counting {
        fn available(&self) -> bool {
            true
        }
        fn name(&self) -> String {
            "counting".into()
        }
        fn latency(&self) -> u32 {
            0
        }
        fn params(&mut self) -> Vec<EffectParam> {
            Vec::new()
        }
        fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
            self.sets.set(self.sets.get() + 1);
            Ok(EffectParam {
                id,
                name: "p".into(),
                module: String::new(),
                min: 0.0,
                max: 1.0,
                default: 0.0,
                value,
                text: value.to_string(),
                stepped: false,
            })
        }
        fn save_state(&mut self) -> Result<Vec<u8>, ControlError> {
            Ok(vec![1])
        }
        fn poll(&mut self) -> Vec<ControlEvent> {
            vec![ControlEvent::StateChanged]
        }
    }

    #[test]
    fn the_sink_groups_copies_of_one_slot_and_edits_reach_every_copy() {
        let sets = Rc::new(Cell::new(0));
        let sink = ControlSink::default();
        for slot in [SlotId(1), SlotId(1), SlotId(2)] {
            sink.push(slot, Box::new(Counting { sets: sets.clone() }));
        }
        let mut grouped = sink.take();
        assert_eq!(grouped.len(), 2);
        let param = grouped
            .get_mut(&SlotId(1))
            .unwrap()
            .set_param(7, 0.5)
            .unwrap();
        assert_eq!(param.value, 0.5);
        assert_eq!(sets.get(), 2);
        assert_eq!(grouped.get_mut(&SlotId(1)).unwrap().poll().len(), 2);
        assert!(sink.take().is_empty());
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile. `effect_control.rs` reports `ControlError`, `ControlEvent`,
`EffectControl` and `SlotControls` not found (the tests name them, Step 3 defines them), and
`EffectParam` not found (Task 16).

- [ ] **Step 3: Implement**

`crates/adapters/engine/src/effect_control.rs`, above the tests:

```rust
//! The main-thread side of an effect: parameters, saved state and notifications.
//!
//! An effect has two halves. The [`AudioEffect`](infamous_dsp::AudioEffect) runs on the audio
//! thread. Its [`EffectControl`] stays on the thread that created the effect (for CLAP plugins
//! that is the plugin's *main thread*) and is where parameters are listed and changed, the state
//! is saved and the plugin's requests are collected. Built-in effects have no control.

use std::cell::RefCell;
use std::collections::HashMap;

use infamous_application::EffectParam;
use infamous_domain::SlotId;

/// Why a control operation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ControlError(pub String);

/// Something an effect wants the engine to know about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlEvent {
    /// The plugin asked to be restarted (for example because its latency changed): the engine
    /// should rebuild the effect, carrying its state over.
    RestartRequested,
    /// The plugin's state changed on its own, for example from its own editor.
    StateChanged,
    /// `process` failed `count` more times since the last poll; audio passes through meanwhile.
    ProcessFailed {
        /// Failures since the last poll.
        count: u64,
    },
}

/// Main-thread handle of one effect instance. Not `Send`: it belongs to the thread that built it.
pub trait EffectControl {
    /// False for a placeholder that stands in for a missing plugin.
    fn available(&self) -> bool;

    /// Display name of the effect.
    fn name(&self) -> String;

    /// Latency in frames that was compensated when the effect was built.
    fn latency(&self) -> u32;

    /// The parameters with their current values.
    fn params(&mut self) -> Vec<EffectParam>;

    /// Changes a parameter (in the plugin's own units) and returns it as it now stands. The
    /// change reaches the audio thread through a lock-free queue and takes effect at the next
    /// block.
    fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError>;

    /// The plugin's saved state; a placeholder returns the state it was given.
    fn save_state(&mut self) -> Result<Vec<u8>, ControlError>;

    /// Notifications since the last call.
    fn poll(&mut self) -> Vec<ControlEvent>;

    /// True while the audio-side effect that belongs to this control still exists. A plugin
    /// instance must be destroyed on the main thread, so the control may only be dropped once the
    /// effect is gone (otherwise the instance is leaked).
    fn in_use(&self) -> bool {
        false
    }
}

/// The controls of one slot: one per running copy of the effect. An effect that can only run on
/// one channel is run twice on a stereo signal; edits go to every copy.
pub struct SlotControls {
    copies: Vec<Box<dyn EffectControl>>,
}

impl SlotControls {
    /// Controls for the copies of one slot (at least one).
    pub fn new(first: Box<dyn EffectControl>) -> Self {
        Self {
            copies: vec![first],
        }
    }

    /// Adds the control of another copy.
    pub fn push(&mut self, copy: Box<dyn EffectControl>) {
        self.copies.push(copy);
    }

    /// The copy that answers questions.
    pub fn primary(&mut self) -> &mut dyn EffectControl {
        self.copies[0].as_mut()
    }

    /// Applies the change to every copy and returns the first copy's view.
    pub fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
        let mut result = None;
        for copy in &mut self.copies {
            let param = copy.set_param(id, value)?;
            result.get_or_insert(param);
        }
        result.ok_or_else(|| ControlError("the slot has no running effect".to_owned()))
    }

    /// Notifications of every copy.
    pub fn poll(&mut self) -> Vec<ControlEvent> {
        self.copies.iter_mut().flat_map(|c| c.poll()).collect()
    }

    /// True while the audio-side effect of any copy still exists.
    pub fn in_use(&self) -> bool {
        self.copies.iter().any(|c| c.in_use())
    }
}

/// Collects the controls of the effects created while a graph is compiled.
#[derive(Default)]
pub(crate) struct ControlSink(RefCell<Vec<(SlotId, Box<dyn EffectControl>)>>);

impl ControlSink {
    /// Remembers the control of a copy of the effect in `slot`.
    pub fn push(&self, slot: SlotId, control: Box<dyn EffectControl>) {
        self.0.borrow_mut().push((slot, control));
    }

    /// Everything collected so far, grouped by slot; the sink is empty afterwards.
    pub fn take(&self) -> HashMap<SlotId, SlotControls> {
        let mut grouped: HashMap<SlotId, SlotControls> = HashMap::new();
        for (slot, control) in self.0.take() {
            match grouped.get_mut(&slot) {
                Some(existing) => existing.push(control),
                None => {
                    grouped.insert(slot, SlotControls::new(control));
                }
            }
        }
        grouped
    }
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile with exactly one unresolved item left — `EffectParam` in
`effect_control.rs`. That red is deliberate: Task 16 adds `EffectParam` to `engine_ports.rs`, and
the sink test goes green with it. Nothing else in this task's code can fail: the test drives the
sink, the copies and the edit fan-out directly.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy -p infamous-adapter-engine --all-targets --all-features -- -D warnings`, then
`cargo fmt --all --check && cargo xtask arch-check`.
Expected: clean apart from one declared item — `ControlSink` reports `dead_code` because nothing
collects controls yet; Task 17's `ChainRuntime::build_collecting` puts `ControlSink::default()`
in front of it and clears the lint. Format and the architecture rules are clean now (the full
`mise run rs-check` goes green again in Task 17, when Tasks 16 and 17 complete the workspace).

```bash
git add crates/adapters/engine/src/effect_control.rs crates/adapters/engine/src/lib.rs
git commit -m "feat(engine): add the effect control seam with the compile-time control sink"
```
