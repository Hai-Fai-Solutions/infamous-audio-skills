# Task 10 — I6, M2, M8, I4: the slider's input path

> Task 10 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Tasks 1, 5, 6 · **Can run in parallel with:** Tasks 9, 11, 12 · **Shared files:** `input/slider.rs` (**M**: this task owns it in round 4; Tasks 15 and 20 follow)
> **Gates:** Task 15

**The gaps.** (I4) mutation X2 — inverting the vertical slider's `track_fraction` flag (`slider.rs:127`) —
survived; no gui test sends `MouseDown/Move/Up` to a slider track. (M2, probed)
`SliderInput::PointerDown { fraction: NaN }` sets the slider to its minimum (`track_fraction` returns NaN for
a NaN pointer, `slider.rs:54–60`, and `NaN.clamp()` stays NaN); `SelectorModel::Scroll` already guards
non-finite input, the slider does not. (I6) same lifecycle gaps as the dial: disabling mid-drag is only noticed
on the next window event, a lost release is not recovered, the wheel gesture ends only from the sync check.
(M8) handled events are not consumed. (I2 does **not** apply: the slider uses `bounds()`, the same unit as the
pointer — keep it that way and pin it with a test on a 2× scale.) (P6) the test
`the_labelled_composite_builds_with_default_and_custom_margin_labels` asserts nothing.

**Files:**
- Modify: `crates/ui-kit/src/gui/slider.rs`, `crates/ui-kit/src/input/slider.rs`

**Interfaces:**
- Consumes: Task 1 harness, Task 5 `Controller::{widget, is_unavailable}`, Task 6 settle (already in the model).
- Produces: `gui/slider.rs` — `fn translate(event: &WindowEvent, ctx: &SliderPointer) -> Option<SliderInput>` with
  `struct SliderPointer { bounds: BoundingBox, vertical: bool, cursor: (f32, f32), fine: bool, left_down: bool }`
  (crate-private, table-tested).

- [ ] **Step 1: Write the failing headless tests (M2)** in `input/slider.rs`:
`track_fraction_of_a_nan_pointer_is_none_or_ignored` — change `track_fraction` to return `Option<f32>` or make
the model drop it; choose the smaller change and keep `track_fraction`'s public signature if it is re-exported
(it is: `input/mod.rs`), i.e. **drop non-finite input inside `SliderModel::handle`** and add
`a_nan_pointer_changes_nothing` (value unchanged, no effects), `a_nan_scroll_is_ignored`.

- [ ] **Step 2: Write the failing view tests (Harness)**

```rust
#[test] fn pressing_the_track_jumps_there_and_a_drag_follows() {          // set_bounds(track, 0..200 × 0..20); press_at(100, 10) → Set(0.5); move_to(150, 10) → Set(0.75); release → End
#[test] fn a_vertical_slider_fills_from_the_bottom() {                      // vertical: press_at(10, 150) of 200 → Set(0.25)   (kills X2)
#[test] fn a_2x_scale_changes_nothing_for_the_slider() {}                   // bounds and pointer share one unit
#[test] fn disabling_mid_drag_ends_the_gesture_on_the_next_sync() {}
#[test] fn moving_without_the_button_down_is_a_release() {}
#[test] fn losing_focus_ends_the_gesture() {}
#[test] fn an_idle_wheel_gesture_ends_without_a_sync_tick() {}
#[test] fn handled_events_are_consumed() {}
#[test] fn the_labelled_composite_shows_default_and_custom_margin_labels() {} // replaces the assertion-free test: read the label texts back
```

- [ ] **Step 3: Run — expect FAIL.**

- [ ] **Step 4: Implement** as Task 9, Steps 4.1–4.6 for the slider (`translate`, `reconcile` on tick and
event, lost release, `FocusOut`, scroll deadline, `consume`, `controller.widget("slider")`). Do **not** change
the shift-release re-anchor behaviour (P5, accepted; a test pins it).

- [ ] **Step 5: Gates**: as Task 9.

- [ ] **Step 6: Mutation checks:** X2 (vertical flag inverted) → the vertical test fails; delete the NaN drop →
`a_nan_pointer_changes_nothing` fails; delete the lost-release branch → its test fails; delete `consume` → the
consume test fails. Restore each from a copy.

- [ ] **Step 7: Commit**

```bash
git add crates/ui-kit
git commit -m "fix(ui-kit): slider recovers lost releases, ignores NaN, consumes its events, is tested through the pointer (review I6, M2, M8)"
```
