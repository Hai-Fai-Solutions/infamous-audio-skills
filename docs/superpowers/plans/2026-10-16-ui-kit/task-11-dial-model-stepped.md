# Task 11 — The dial model: stepped behaviour

> This is Task 11 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 11: The dial model: stepped behaviour

**Files:**
- Create: `crates/ui-kit/src/input/dial/stepped.rs`, `crates/ui-kit/src/input/dial/stepped_tests.rs`
- Modify: `crates/ui-kit/src/input/dial/mod.rs`

**Interfaces:**
- Consumes: `DialMode`, `DialModel` (Task 10), `Steps` (Task 5).
- Produces: no new public items. `DialModel::new` now picks the stepped strategy for a
  `ParamKind::Stepped(steps)` parameter. Behaviour (spec section 5):
  - the head rests on a step: `position()` is `steps.position(index)` (even: 1, 3, 7, 10 dB sit at
    0, 1/3, 2/3, 1 of the sweep); `plain()` is the step value; `tick_positions()` has one entry per
    step;
  - the binding receives the host-normalised value of the step, `range.to_normalized(step value)`
    (for `[1, 3, 7, 10]` over `1..=10`, step 2 is `6/9`);
  - drag accumulates travel: one step per 24 px (48 px with the fine modifier); leftover travel is
    kept between moves and reset by a new press;
  - scroll accumulates notches (the fine modifier does not apply); keys step by one, Home/End go to
    the first/last step; double click goes to the step nearest `default_plain`.

- [ ] **Step 1: Write the failing tests**

Create `crates/ui-kit/src/input/dial/stepped_tests.rs`:

```rust
//! Tests of the stepped dial.

use super::*;
use crate::value::{Steps, ValueFormat};

fn stepped() -> DialModel {
    let steps = Steps::new([1.0, 3.0, 7.0, 10.0]).unwrap();
    DialModel::new(
        ParamMeta::stepped(
            "gr",
            "Reduction",
            steps,
            3.0,
            ValueFormat::Db { precision: 0 },
        )
        .unwrap(),
    )
}

fn sets(effects: &[Effect]) -> Vec<f32> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Set(v) => Some(v.get()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_stepped_dial_snaps_to_the_default_step_and_sits_on_a_tick() {
    let dial = stepped();
    assert!((dial.position().get() - 1.0 / 3.0).abs() < 1e-6);
    assert_eq!(dial.plain(), 3.0);
    assert_eq!(dial.text(), "3 dB");
    assert_eq!(dial.tick_positions().len(), 4);
    assert!((dial.angle_deg() - (-150.0 + 100.0)).abs() < 1e-4);
}

#[test]
fn stepped_drag_moves_one_step_per_24_pixels() {
    let mut dial = stepped();
    dial.handle(DialInput::PointerDown { y: 200.0 });
    let first = dial.handle(DialInput::PointerMove {
        y: 190.0,
        fine: false,
    });
    assert!(first.is_empty(), "10 px is below one step");
    let second = dial.handle(DialInput::PointerMove {
        y: 170.0,
        fine: false,
    });
    assert_eq!(sets(&second).len(), 1);
    assert_eq!(dial.plain(), 7.0);
    let back = dial.handle(DialInput::PointerMove {
        y: 220.0,
        fine: false,
    });
    assert_eq!(sets(&back).len(), 1);
    assert!((sets(&back)[0] - 2.0 / 9.0).abs() < 1e-6);
    assert_eq!(
        dial.plain(),
        3.0,
        "the 6 px left over plus 50 px down is one step down"
    );
    let end = dial.handle(DialInput::PointerMove {
        y: 270.0,
        fine: false,
    });
    assert_eq!(sets(&end).len(), 1);
    assert_eq!(
        dial.plain(),
        1.0,
        "two more steps down are clamped at the first step"
    );
}

#[test]
fn the_stepped_fine_modifier_needs_48_pixels_per_step() {
    let mut dial = stepped();
    dial.handle(DialInput::PointerDown { y: 200.0 });
    assert!(
        dial.handle(DialInput::PointerMove {
            y: 160.0,
            fine: true
        })
        .is_empty()
    );
    assert_eq!(
        sets(&dial.handle(DialInput::PointerMove {
            y: 150.0,
            fine: true
        }))
        .len(),
        1
    );
}

#[test]
fn stepped_keys_scroll_and_ends() {
    let mut dial = stepped();
    dial.handle(DialInput::Key {
        key: ControlKey::Up,
        fine: false,
    });
    assert_eq!(dial.plain(), 7.0);
    dial.handle(DialInput::Scroll {
        notches: 0.5,
        fine: false,
    });
    assert_eq!(dial.plain(), 7.0, "half a notch accumulates");
    dial.handle(DialInput::Scroll {
        notches: 0.5,
        fine: false,
    });
    assert_eq!(dial.plain(), 10.0);
    dial.handle(DialInput::Key {
        key: ControlKey::Home,
        fine: false,
    });
    assert_eq!(dial.plain(), 1.0);
}

#[test]
fn the_binding_receives_the_host_normalised_value_of_a_step() {
    let mut dial = stepped();
    let effects = dial.handle(DialInput::Key {
        key: ControlKey::Up,
        fine: false,
    });
    assert!((sets(&effects)[0] - 6.0 / 9.0).abs() < 1e-6);
    // Index 1 is the only discriminating step: the host value is 2/9, an index
    // fraction would be 1/3 — they differ by 0.111, far outside the tolerance.
    let mut dial = stepped();
    dial.handle(DialInput::Key {
        key: ControlKey::Home,
        fine: false,
    });
    let effects = dial.handle(DialInput::Key {
        key: ControlKey::Up,
        fine: false,
    });
    assert!((sets(&effects)[0] - 2.0 / 9.0).abs() < 1e-6);
}

#[test]
fn stepped_double_click_goes_to_the_nearest_step_of_the_default() {
    let mut dial = stepped();
    dial.handle(DialInput::Key {
        key: ControlKey::End,
        fine: false,
    });
    dial.handle(DialInput::DoubleClick);
    assert_eq!(dial.plain(), 3.0);
    // The reset lands on index 1 and sends the host-normalised value of that step,
    // not its dial position (2/9, not 1/3).
    let mut dial = stepped();
    dial.handle(DialInput::Key {
        key: ControlKey::End,
        fine: false,
    });
    let effects = dial.handle(DialInput::DoubleClick);
    assert!((sets(&effects)[0] - 2.0 / 9.0).abs() < 1e-6);
}

#[test]
fn disabling_clears_the_pending_scroll_residue() {
    let mut dial = stepped();
    let first = dial.handle(DialInput::Scroll {
        notches: 0.75,
        fine: false,
    });
    assert!(first.is_empty(), "0.75 notches is below one step");
    assert_eq!(dial.set_enabled(false), vec![]);
    dial.set_enabled(true);
    let second = dial.handle(DialInput::Scroll {
        notches: 0.75,
        fine: false,
    });
    assert!(
        second.is_empty(),
        "the residue was cleared across the disable"
    );
    assert_eq!(dial.plain(), 3.0);
}
```

In `input/dial/mod.rs`, append at the very end of the file (after the closing brace of
`mod tests`):

```rust

#[cfg(test)]
mod stepped_tests;
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --no-default-features input::dial::stepped_tests`
Expected: FAIL (the code compiles, because Task 10 already builds a dial for stepped parameters):
the assertions fail, for example `a_stepped_dial_snaps_to_the_default_step_and_sits_on_a_tick`
with `left: 0.2222… right: 0.3333…`, and `plain()` returning a value that is not one of 1, 3, 7, 10.
Five of the six tests fail. `stepped_double_click_goes_to_the_nearest_step_of_the_default` passes
against Task 10's continuous strategy already: its `plain()` assertion holds there because the
continuous reset snaps to `default_plain` (3.0) too — the doubling payload assertion added later in
this test is what pins the stepped behaviour.

- [ ] **Step 3: Implement the stepped strategy**

`crates/ui-kit/src/input/dial/stepped.rs`:

```rust
//! The stepped dial: the value always rests on one of a list of steps.

use super::mode::DialMode;
use crate::binding::ParamMeta;
use crate::input::{ControlKey, STEPPED_FINE_PIXELS_PER_STEP, STEPPED_PIXELS_PER_STEP};
use crate::value::{Normalized, Steps};

/// Stepped behaviour: travel and wheel notches accumulate into whole steps.
#[derive(Debug)]
pub(super) struct SteppedMode {
    steps: Steps,
    drag_travel: f32,
    scroll_travel: f32,
}

impl SteppedMode {
    pub(super) fn new(steps: Steps) -> Self {
        Self {
            steps,
            drag_travel: 0.0,
            scroll_travel: 0.0,
        }
    }

    fn index(&self, meta: &ParamMeta, value: Normalized) -> usize {
        self.steps.nearest(meta.range.to_plain(value))
    }

    fn normalized_of(&self, meta: &ParamMeta, index: usize) -> Normalized {
        meta.range.to_normalized(self.steps.value(index))
    }

    fn moved_by(&self, meta: &ParamMeta, value: Normalized, delta: i32) -> Normalized {
        let index = self.index(meta, value);
        self.normalized_of(meta, self.steps.step_by(index, delta))
    }
}

/// Takes the whole part out of `travel` in units of `unit`, keeping the remainder in `travel`.
fn take_whole(travel: &mut f32, unit: f32) -> i32 {
    let whole = (*travel / unit).trunc();
    *travel -= whole * unit;
    whole as i32
}

impl DialMode for SteppedMode {
    fn position(&self, meta: &ParamMeta, value: Normalized) -> Normalized {
        self.steps.position(self.index(meta, value))
    }

    fn plain(&self, meta: &ParamMeta, value: Normalized) -> f32 {
        self.steps.value(self.index(meta, value))
    }

    fn ticks(&self) -> Vec<Normalized> {
        (0..self.steps.len())
            .map(|i| self.steps.position(i))
            .collect()
    }

    fn reset_target(&self, meta: &ParamMeta) -> Normalized {
        self.normalized_of(meta, self.steps.nearest(meta.default_plain))
    }

    fn drag_started(&mut self) {
        self.drag_travel = 0.0;
    }

    fn drag(&mut self, meta: &ParamMeta, value: Normalized, up: f32, fine: bool) -> Normalized {
        let unit = if fine {
            STEPPED_FINE_PIXELS_PER_STEP
        } else {
            STEPPED_PIXELS_PER_STEP
        };
        self.drag_travel += up;
        let whole = take_whole(&mut self.drag_travel, unit);
        self.moved_by(meta, value, whole)
    }

    fn scroll(
        &mut self,
        meta: &ParamMeta,
        value: Normalized,
        notches: f32,
        _fine: bool,
    ) -> Normalized {
        self.scroll_travel += notches;
        let whole = take_whole(&mut self.scroll_travel, 1.0);
        self.moved_by(meta, value, whole)
    }

    fn scroll_ended(&mut self) {
        self.scroll_travel = 0.0;
    }

    fn key(
        &mut self,
        meta: &ParamMeta,
        value: Normalized,
        key: ControlKey,
        _fine: bool,
    ) -> Normalized {
        let index = self.index(meta, value);
        let next = match key {
            ControlKey::Up | ControlKey::PageUp => self.steps.step_by(index, 1),
            ControlKey::Down | ControlKey::PageDown => self.steps.step_by(index, -1),
            ControlKey::Home => 0,
            ControlKey::End => self.steps.len() - 1,
        };
        self.normalized_of(meta, next)
    }
}
```

- [ ] **Step 4: Select it in `DialModel::new`**

In `input/dial/mod.rs` make these four edits.

1. After `mod mode;` add `mod stepped;` (so the module list is `continuous`, `mode`, `stepped`).
2. After `use self::mode::DialMode;` add `use self::stepped::SteppedMode;`.
3. Change `use crate::binding::ParamMeta;` to `use crate::binding::{ParamKind, ParamMeta};`.
4. In `DialModel::new`, replace the line
   `let mode: Box<dyn DialMode> = Box::new(ContinuousMode);` with:

```rust
        let mode: Box<dyn DialMode> = match &meta.kind {
            ParamKind::Stepped(steps) => Box::new(SteppedMode::new(steps.clone())),
            _ => Box::new(ContinuousMode),
        };
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit --no-default-features`
Expected: PASS, 59 tests (52 + 7 stepped).

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
cargo clippy -p infamous-ui-kit --no-default-features --all-targets -- -D warnings
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the stepped dial strategy (1, 3, 7, 10 dB style steps)"
```

**Expected output:** `rs-check` green; one commit. `git diff HEAD~1 -- crates/ui-kit/src/input/dial/mod.rs`
shows exactly the four edits above plus the `mod stepped_tests;` line.
