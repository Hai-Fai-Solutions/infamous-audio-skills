# Task 9 — I2, I6, M2, M8, I4: the dial's input path

> Task 9 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Tasks 1, 5, 6 · **Can run in parallel with:** Tasks 10, 11, 12 · **Shared files:** `input/dial/*` and `value/normalized.rs` (**M**: this task owns them in round 4; Task 14 follows)
> **Gates:** Task 14

**The gaps.** (I2, V2) pointer positions are physical pixels but `DRAG_PER_PIXEL = 1/200` and
`STEPPED_PIXELS_PER_STEP = 24` are applied raw (`dial.rs:153,159`); `grep scale_factor crates/ui-kit/src`
finds nothing — on a 2× display a full-range drag is 100 logical px. (I6) `set_enabled(!cx.is_disabled())`
runs only inside the window-event branch, so disabling a dial mid-drag leaves `Begin` open until some later
event reaches it; there is no recovery from a lost release (`MouseMove` never checks the button state, no
`FocusOut` arm); a wheel gesture ends only from the `SyncTick` check. (M2, probed) `DialInput::PointerMove {
y: NaN }` yields `Set(0.0)` because `Normalized::offset(NaN)` goes through `Normalized::new(NaN) = 0`, and the
NaN is stored as `drag_last_y` so every later move is NaN; in stepped mode NaN permanently poisons
`drag_travel` (`stepped.rs:40–44`). (M8, V5) the view acts on scroll/arrows/press but never consumes them.
(I4) mutations X1 (`y: 0.0` in `MouseMove`) and X7 (delete `set_host_value` from `Dial::sync`) survived;
the test `a_sync_tick_follows_the_host_value` only asserts "no echo".

**Files:**
- Modify: `crates/ui-kit/src/gui/dial.rs`
- Modify: `crates/ui-kit/src/input/dial/{mod,continuous,stepped}.rs`, `input/continuous.rs`, `value/normalized.rs`

**Interfaces:**
- Consumes: Task 1 (`Harness::{press_at, move_to, release, set_scale_factor, set_bounds, route}`), Task 5
  (`Controller::{widget, is_unavailable}`), Task 6 (settle window already inside `DialModel`).
- Produces (crate-private unless noted):

```rust
// input/continuous.rs
pub fn logical(physical: f32, scale: f64) -> f32;     // physical / scale; scale not finite or <= 0 → 1.0; non-finite physical → 0.0? NO: returns f32::NAN passthrough is forbidden → returns Option? see Step 3
// gui/dial.rs
struct PointerContext { cursor_y: f32, scale: f64, fine: bool, left_down: bool }
fn translate(event: &WindowEvent, ctx: &PointerContext) -> Option<DialInput>;   // pure; table-tested
```

- [ ] **Step 1: Write the failing headless tests (M2)**

In `normalized.rs`: `offset_ignores_a_non_finite_delta` (`Normalized::new(0.4).offset(f32::NAN).get() == 0.4`, same
for ±inf). In `dial` model tests: `a_nan_pointer_move_changes_nothing_and_does_not_poison_the_drag`
(down at 100, move NaN, move 90 → value rose by 10 × `DRAG_PER_PIXEL`), `a_nan_scroll_is_ignored`,
`a_nan_stepped_move_does_not_poison_travel`. In `continuous.rs`: `logical_divides_by_the_scale` (2.0 → half),
`a_bad_scale_means_one` (0, −1, NaN, inf).

- [ ] **Step 2: Write the failing view tests (Harness, real routing)**

```rust
#[test] fn a_drag_moves_the_value_by_the_pointer_travel() {        // press_at(50, 100), move_to(50, 50), release → Begin, Set(+50/200), End   (kills X1)
#[test] fn on_a_2x_display_the_same_logical_travel_moves_the_same_amount() { // set_scale_factor(2.0); physical travel 100 == logical 50 → same Set as above
#[test] fn disabling_the_dial_mid_drag_ends_the_gesture_on_the_next_sync() {  // disable via cx, harness.sync() → binding saw End
#[test] fn moving_without_the_button_down_is_a_release() {      // press, then route MouseMove with left button up → End, further moves ignored
#[test] fn losing_focus_ends_the_gesture() {}
#[test] fn an_idle_wheel_gesture_ends_on_the_next_event_even_without_a_sync_tick() {}
#[test] fn a_sync_tick_follows_the_host_value() {           // set_from_host(0.25); sync → the view's `position` signal reads 0.25   (kills X7; replaces the misnamed test)
#[test] fn a_sync_tick_does_not_echo_to_the_binding() {      // the old test, renamed
#[test] fn handled_events_are_consumed() {}                // scroll/key/press: a parent view sees none of them
#[test] fn an_unavailable_binding_disables_the_dial() {}    // fail_next → Unavailable → controller.is_unavailable → model disabled
```

Read the signal through `try_data::<Dial>()` the way `toggle.rs`'s `drawn` helper does.

- [ ] **Step 3: Run — expect FAIL** (compile for the helpers, then assertion failures: the 2× test sees
double the travel; the lost-release test keeps dragging; the consume test sees events at the parent).

- [ ] **Step 4: Implement**

1. `Normalized::offset`: return `self` for a non-finite delta. `DialModel::handle`: drop non-finite
   `PointerDown/Move y` and `Scroll notches`; guard `take_whole` against non-finite travel.
2. `logical(physical, scale)` as above (a non-finite `physical` is passed through — the model drops it).
3. `translate` in `gui/dial.rs` builds `DialInput` from a `WindowEvent` and the context (cursor y already
   divided by the scale). The `event` closure builds the context from `cx.mouse()`, `cx.scale_factor()`,
   `cx.modifiers()` and calls `translate`.
4. `reconcile(&mut self, cx)` = `set_enabled(!cx.is_disabled() && !self.controller.is_unavailable())`, applied
   at the top of **both** the `SyncTick` handler and the window-event handler. `MouseMove` with the left button
   not down ⇒ `PointerUp` (and `cx.release()`); `WindowEvent::FocusOut` ⇒ `PointerUp`; every event first
   checks the scroll deadline (`last_scroll.elapsed() >= SCROLL_IDLE`).
5. `event.consume()` for the events the dial acts on. 6. `controller.widget("dial")` in `Dial::new`.

- [ ] **Step 5: Gates**: `cargo test -p infamous-ui-kit` + `--no-default-features`, clippy, `cargo doc`,
`cargo build -p infamous-gallery`.

- [ ] **Step 6: Mutation checks** (restore each from a copy): X1 (`y: 0.0` in `MouseMove`) → `a_drag_moves…` fails;
X7 (delete `set_host_value` in `Dial::sync`) → `a_sync_tick_follows…` fails; remove the `/ scale` → the 2× test
fails; delete the lost-release branch → its test fails.

- [ ] **Step 7: Commit**

```bash
git add crates/ui-kit
git commit -m "fix(ui-kit): dial drags in logical pixels, recovers lost releases, ignores NaN, consumes its events (review I2, I6, M2, M8)"
```

Body: red step and the four mutation checks observed; V2 verdict from Task 0 cited.
