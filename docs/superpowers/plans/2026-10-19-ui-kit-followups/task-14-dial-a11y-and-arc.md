# Task 14 — I3 (dial), I8: dial accessibility, bipolar arc, `show_value`

> Task 14 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 9 · **Can run in parallel with:** Tasks 13, 15, 16 · **Shared files:** `input/dial/mod.rs` (**M**: second edit; Task 20 follows)
> **Gates:** Task 18 · **Decisions D1 (bipolar arc, `show_value`), D5 (full a11y)**

**The gaps.** (I3) the dial sets role, name, numeric and text value, but no `View::accessibility` override: no
`min_numeric_value`/`max_numeric_value`/step (a screen reader says "slider 33.3" with no range) and no
`WindowEvent::ActionRequest` handling (`Increment`, `Decrement`, `SetValue`), so VoiceOver/Orca cannot operate
it; compare Vizia's own `Knob` (`views/knob.rs:145–200`). The dial's a11y is asserted in no test. (I8) spec §5
says the arc runs from the minimum "or from centre for bipolar ranges"; `ArcTrack::new(.., false, ..)`
(`dial.rs:61`) is hard-coded and `ValueRange::is_bipolar` has no non-test caller. `Dial::show_value(false)`
(spec §5) does not exist.

**Files:**
- Modify: `crates/ui-kit/src/gui/dial.rs`, `crates/ui-kit/src/input/dial/mod.rs`
- Modify: `crates/ui-kit/src/gui/mod.rs` (one word: re-export `DialModifiers` — the Interfaces
  block below produces a public trait, and `gui::dial` is a private module, so without the
  re-export the modifier would be unreachable for the gallery; corrected here by Task 14,
  whose commit carries it)
- Dependency: `crates/ui-kit/Cargo.toml` already gained a `gui`-gated `accesskit` (see the
  `feat(xtask)!: allow AccessKit in ui-kit` commit) because `vizia_core` re-exports only
  `Action`/`Live`/`Role`; name `accesskit::{ActionRequest, ActionData, NodeId, TreeId}` directly.
  `accesskit` is already the version `vizia_core` pins, so there is no second copy in the tree.

**Interfaces (Produces):**

```rust
// input/dial/mod.rs
pub enum DialInput { /* existing */, Set(Normalized) }       // one complete gesture: Begin, Set, End (Effects as for double-click reset)
// gui/dial.rs — builder modifier on the handle
pub trait DialModifiers { fn show_value(self, show: bool) -> Self; }   // implemented for Handle<'_, Dial>; default true
```

**Probing note (2026-10-19):** `show_value_false_hides_the_value_label` cannot read the label's
`display` directly — `Style.display` and `Context.style` are `pub(crate)` in `vizia_core` 0.4, and
`DrawContext::display()` cannot be built outside the crate. Observe it indirectly: after
`BackendContext::process_visual_updates()`, layout's `Node::visible` skips `Display::None`, so a
hidden label never receives bounds — assert the label entity's cache bounds are empty, or that a
routed click at the old label position no longer hits it. Say in your report which seam you used.

- [ ] **Step 1: Write the failing tests**

Model: `set_is_one_complete_gesture` (`Set(0.7)` → `[Begin, Set(0.7), End]`), `set_clamps_and_ignores_nan`.

View, with `Harness` and `tree_updates` (see how `toggle.rs`'s tests read the access tree):
`the_access_node_has_a_range_and_a_step` (min 0, max 100; step 1 for continuous, `100/(n-1)` for stepped),
`increment_and_decrement_actions_step_the_value` (route an `ActionRequest` with `accesskit::Action::Increment`
→ calls `[Begin, Set, End]` like a key press), `set_value_action_sets_an_absolute_value` (`SetValue` 25 → `Set(0.25)`),
`actions_on_a_disabled_dial_do_nothing`.

Arc: `a_symmetric_bipolar_dial_draws_from_the_centre` (range −12..12 → the `ArcTrack` was built with the
centre flag — expose the decision as a pure `fn arc_from_centre(range: &ValueRange) -> bool` and table-test it:
symmetric bipolar → true; −12..24 → false with a comment explaining that Vizia's `ArcTrack` centres on the
middle of the sweep only; 0..1 → false). `is_bipolar_has_a_production_caller` is satisfied by the build (no test).

`show_value`: `show_value_false_hides_the_value_label` (the value label's display is off; the numeric/text
value in the access tree is **still present** — hiding is visual only), `show_value_defaults_to_true`.

- [ ] **Step 2: Run — expect FAIL.**

- [ ] **Step 3: Implement.** Override `View::accessibility` on `Dial` (look at `knob.rs` for the exact node
API and copy its calls). In `event`, map `WindowEvent::ActionRequest` to `DialInput::Key{Up/Down}` and
`DialInput::Set`, through the same `self.input(..)` path (gestures stay paired). `arc_from_centre` decides the
`ArcTrack` flag. `show_value` uses a `Signal<bool>` bound to the value label's `display`; **no CSS change**
(widgets.css belongs to Task 13 in this round). Task 8's class cross-check must stay green.

- [ ] **Step 4: Gates**: as Task 9.

- [ ] **Step 5: Mutation checks:** make `Increment` a no-op → its test fails; flip `arc_from_centre`'s
symmetric case → its table test fails. Restore from copies.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit
git commit -m "feat(ui-kit): dial accessibility ranges and actions, bipolar arc, show_value (review I3, I8)"
```
