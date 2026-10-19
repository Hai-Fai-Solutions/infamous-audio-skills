# Task 1 — I4 (seam): the harness routes events through the real event manager

> Task 1 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** Tasks 2, 3, 4 · **Shared files:** none (only this task edits `gui/testing.rs` until Task 19)
> **Gates:** Tasks 9–12, 19

**The gap (review I4, V6).** `Harness::send` uses `emit_to`, which skips capture, hover, the cursor position,
layout bounds and Vizia's `internal_state_updates`. That is why no test can see a double-click being
synthesised (I1), a drag using the real cursor (I2), or a lost release (I6), and why four mutation checks
survived (X1, X2, X7). This task gives tests a second way in that goes through the real pre-processing.

**Files:**
- Modify: `crates/ui-kit/src/gui/testing.rs` (new methods; remove nothing)

**Interfaces (Produces — Tasks 9–12 and 19 use these names exactly):**

```rust
impl Harness {
    /// Physical-pixel cursor position seen by `cx.mouse()`.
    pub fn set_cursor(&mut self, x: f32, y: f32);
    /// Layout bounds of `entity` (the headless context runs no layout).
    pub fn set_bounds(&mut self, entity: Entity, bounds: BoundingBox);
    /// `cx.scale_factor()` for the following events (default 1.0).
    pub fn set_scale_factor(&mut self, scale: f64);
    /// Delivers `event` from the window origin through the manager's pre-processing
    /// (capture, hover, double-click detection, press synthesis), then runs the loop until quiet.
    pub fn route(&mut self, event: WindowEvent);
    /// `set_cursor` + `route(MouseDown(Left))`.
    pub fn press_at(&mut self, x: f32, y: f32);
    /// `route(MouseUp(Left))`.
    pub fn release(&mut self);
    /// `set_cursor` + `route(MouseMove(x, y))`.
    pub fn move_to(&mut self, x: f32, y: f32);
    /// `press_at` then `release` — two of these within 500 ms are a double click.
    pub fn click_at(&mut self, x: f32, y: f32);
}
```

`send` and `sync` keep their behaviour; existing tests must stay green untouched.

- [ ] **Step 1: Read how the manager pre-processes**

Read `vizia_core` `events/event_manager.rs` (`flush_events`, `internal_state_updates`, the `MouseDown`/`MouseUp`
branches) and `backend/mod.rs` (`BackendContext`). Decide which of `cx.mouse()` fields, `cx.cache`
bounds and `cx.hovered` the manager reads to find the target. Write the finding as the doc comment of
`route`. **If hit-testing cannot run without a layout pass**, implement `route` by setting `hovered` to the
entity whose bounds contain the cursor (from `set_bounds`) and then calling the manager — and say so in the
doc comment. Do not invent a layout engine.

- [ ] **Step 2: Write the failing tests (in `testing.rs`'s own `tests` module)**

Use a tiny probe view that records every `WindowEvent` it receives into an `Rc<RefCell<Vec<String>>>`
(`Press`, `MouseDown`, `MouseUp`, `MouseDoubleClick`, `MouseMove` rendered with `{:?}`).

```rust
#[test]
fn a_routed_click_reaches_the_view_under_the_cursor() { /* bounds 0..100, click_at(10, 10): log contains MouseDown then MouseUp */ }

#[test]
fn a_second_quick_click_is_a_double_click_and_the_second_press_is_consumed() {
    // click_at twice with no sleep: V1. The log must show MouseDoubleClick and exactly ONE
    // MouseDown for the pair. This characterises Vizia and is the proof that the seam sees
    // pre-processing; Task 11 builds its red test on it.
}

#[test]
fn the_cursor_and_the_scale_factor_are_visible_to_the_view() { /* set_cursor / set_scale_factor read back through EventContext */ }

#[test]
fn send_still_delivers_without_preprocessing() { /* emit_to path unchanged: a MouseDown sent with `send` is logged even twice */ }
```

- [ ] **Step 3: Run — expect FAIL (compile error: the methods do not exist)**

`cargo test -p infamous-ui-kit gui::testing` → `no method named set_cursor` etc.

- [ ] **Step 4: Implement**, then run the four tests green and the whole suite (123 + 6) unchanged.

- [ ] **Step 5: Mutation check.** In `route`, send the event with `emit_to` instead of through the manager;
`a_second_quick_click_is_a_double_click…` must fail. Restore from the backup copy.

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all && cargo clippy -p infamous-ui-kit --all-targets -- -D warnings && cargo test -p infamous-ui-kit
git add crates/ui-kit/src/gui/testing.rs
git commit -m "test(ui-kit): route harness events through the real event manager (review I4)"
```

If V1 turns out to be wrong in Step 2 (the second press is *not* consumed), do not weaken the test: stop and
report — Task 11's premise changes.
