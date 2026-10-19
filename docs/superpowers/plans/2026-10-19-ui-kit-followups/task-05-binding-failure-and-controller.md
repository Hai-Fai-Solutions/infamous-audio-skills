# Task 5 — M3, M5, I5b: `BindingFailure`, per-gesture fault latch, controller tests

> Task 5 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 2 · **Can run in parallel with:** Tasks 6, 7, 8 · **Shared files:** `binding/mod.rs` (**B**), `apps/gallery/src/main.rs` (**G**, second edit)
> **Gates:** Tasks 9–12 (they call `Controller::widget` and `is_unavailable`) · **Breaking change (decision D6)**

**The gaps.** (M3) `BindingError` carries no parameter id, widget or gesture phase, so a composition root
cannot log the `ui.param.id`/`ui.widget`/`ui.gesture` fields spec §10 requires (`panel.rs:12–22` admits it).
(I5b) a failing `set_normalized` is reported on every call: probed 5 effects → 4 reports; during a drag against
a binding returning `Unavailable` the handler fires at mouse-move rate. No widget learns the binding is gone.
(M3/probed) `Controller::apply` is public and passes a second `Begin` while open to the binding: the host sees
`Begin, Begin, End`. (M5) removing `self.open = false` from `finish` (mutation X3) keeps every controller test
green although `Drop` would then send a second `end_gesture` after every completed gesture.

**Files:**
- Modify: `crates/ui-kit/src/binding/error.rs`, `binding/mod.rs`
- Modify: `crates/ui-kit/src/input/controller.rs`, `input/mod.rs` (exports)
- Modify: `crates/ui-kit/src/gui/panel.rs` (handler type in signature and docs)
- Modify: `apps/gallery/src/main.rs` (the handler closure)

**Interfaces (Produces — Tasks 9–12, 18 use these):**

```rust
// binding/error.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GesturePhase { Begin, Set, End }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingFailure { pub param_id: String, pub widget: &'static str, pub phase: GesturePhase, pub error: BindingError }
// input/controller.rs
pub type ErrorHandler = Rc<dyn Fn(&BindingFailure)>;
impl Controller {
    pub fn on_error(self, handler: impl Fn(&BindingFailure) + 'static) -> Self;
    pub fn widget(self, name: &'static str) -> Self;     // default "widget"
    pub fn is_unavailable(&self) -> bool;                  // true once any call returned BindingError::Unavailable
}
```

Behaviour contract:
1. A failing `Begin` reports once with `phase: Begin` and aborts the gesture (as today).
2. Within one gesture the **first** failing `Set` is reported (`phase: Set`); further failing `Set`s of the
   same gesture are not (the latch resets on the next `Begin`). A failing `End` is always reported (`phase: End`).
3. `apply(Effect::Begin)` while a gesture is open is **ignored** (not passed to the binding, not an error):
   the host never sees `Begin, Begin`.
4. `Unavailable` from any call sets `is_unavailable()` permanently for this controller.
5. `Drop` while open still sends exactly one `end_gesture`; after a clean `finish` it sends none.

- [ ] **Step 1: Write the failing tests** in `controller.rs` (use `MemoryBinding`; extend it with
`fail_every_set()` / `fail_with(BindingError)` helpers **in the test module only** if `memory.rs` cannot —
`memory.rs` belongs to Task 6, so do not edit it here):

```rust
#[test] fn a_failing_set_is_reported_once_per_gesture() {   // 5 Set effects, all failing → 1 report, phase Set, param_id "wet", widget "dial"
#[test] fn the_latch_resets_on_the_next_gesture() {          // Begin Set(fail) End Begin Set(fail) End → 2 reports
#[test] fn a_failing_end_is_always_reported() {}
#[test] fn a_second_begin_while_open_never_reaches_the_binding() {  // calls == [Begin, Set, End]
#[test] fn unavailable_marks_the_controller() {}
#[test] fn dropping_after_a_clean_gesture_sends_no_extra_end() {      // Begin Set End, drop → calls end with exactly one End (kills X3)
#[test] fn begin_end_begin_end_is_four_calls_in_order() {}
#[test] fn dropping_mid_gesture_ends_it_once() {}
```

- [ ] **Step 2: Run — expect FAIL** (compile: `BindingFailure`, `widget`, `is_unavailable` do not exist).

- [ ] **Step 3: Implement.** Keep `BindingError` as it is (the allocation in `Gesture(String)` is accepted
and recorded in Task 21). `report` builds the `BindingFailure` from `self.binding.meta().id()` (Task 2's accessor),
`self.widget`, the current phase. Update `param_panel`'s signature/doc to the new handler type and delete the
paragraph that admits the limitation. Update the gallery's handler to print the three fields.

- [ ] **Step 4: Gates**: `cargo test -p infamous-ui-kit` (+ `--no-default-features`), `cargo build -p
infamous-gallery`, clippy, `cargo doc -D warnings`.

- [ ] **Step 5: Mutation checks.** (a) Remove `self.open = false` from `finish`:
`dropping_after_a_clean_gesture_sends_no_extra_end` must fail (this is X3). (b) Remove the latch reset on
`Begin`: `the_latch_resets_on_the_next_gesture` must fail. Restore from copies.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit apps/gallery
git commit -m "feat(ui-kit)!: context-carrying BindingFailure, one report per gesture, no double Begin (review M3, M5, I5b)"
```
