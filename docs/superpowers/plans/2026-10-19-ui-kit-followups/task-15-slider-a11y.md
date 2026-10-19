# Task 15 — I3 (slider): slider accessibility

> Task 15 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 10 · **Can run in parallel with:** Tasks 13, 14, 16 · **Shared files:** `input/slider.rs` (**M**: second edit; Task 20 follows)
> **Decision D5:** full accessibility

**The gap (I3).** The slider sets role, name and value (`slider.rs:93`) but: no `View::accessibility` override
(no min/max/step); no `ActionRequest` handling (`Increment`, `Decrement`, `SetValue`) — compare Vizia's own
`Slider` (`slider.rs:209–226`); the vertical slider sets no orientation. Nothing about the slider's a11y is
asserted in a test.

**Files:**
- Modify: `crates/ui-kit/src/gui/slider.rs`, `crates/ui-kit/src/input/slider.rs`
- Dependency: none to add — the `gui`-gated `accesskit` landed with Task 14's amendment (see its
  note); name `accesskit::{ActionRequest, ActionData}` directly.

**Interfaces (Produces):**

```rust
// input/slider.rs
pub enum SliderInput { /* existing */, Set(Normalized) }   // one complete gesture: Begin, Set, End
```

- [ ] **Step 1: Write the failing tests** (Harness + `tree_updates`)

`the_slider_node_has_a_range_and_a_step`, `a_vertical_slider_reports_vertical_orientation`,
`a_horizontal_slider_reports_horizontal_orientation`, `increment_and_decrement_actions_step_the_value`,
`set_value_action_sets_an_absolute_value`, `actions_on_a_disabled_slider_do_nothing`; headless:
`set_is_one_complete_gesture`, `set_ignores_nan`.

- [ ] **Step 2: Run — expect FAIL.**

- [ ] **Step 3: Implement** exactly as Task 14's pattern (override `accessibility`, map `ActionRequest` onto
`SliderInput::Key`/`Set` through the existing input path). Orientation from the track's `vertical` flag.
Step: `100 × KEY_STEP` (percent) for the fine step; document the choice in the code comment.

- [ ] **Step 4: Gates**: as Task 9.

- [ ] **Step 5: Mutation check:** drop the orientation call → the vertical test fails. Restore from the copy.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit
git commit -m "feat(ui-kit): slider accessibility ranges, orientation and actions (review I3)"
```
