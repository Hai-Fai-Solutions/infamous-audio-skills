# Task 12 — M8, M9: the selector's input path

> Task 12 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Tasks 1, 5 · **Can run in parallel with:** Tasks 9, 10, 11 · **Shared files:** `gui/panel.rs`, `apps/gallery/src/main.rs` (**G**, third edit — only if it calls `Selector::new`)
> **Gates:** Task 16

**The gaps.** (M8, V5) the selector acts on `MouseScroll` and arrow keys but never consumes them; inside a
scrollable strip the wheel scrolls the page and turns the control. (M9) the wheel residue is never reset — the
dial resets it on idle, but `scroll_accumulated` (`model/selector.rs:107`) lives until the next notch, so 0.5
notch today + 0.5 notch next week steps; `SelectorModel::new` returns `Option` while everything else returns
`Result`; no Home/End. (M4 follow-through) `param_panel` silently skips an invalid choice and
`Selector::new` returns `Option` (`panel.rs:46–52`).

**Files:**
- Modify: `crates/ui-kit/src/model/selector.rs`, `crates/ui-kit/src/gui/selector.rs`, `crates/ui-kit/src/gui/panel.rs`
- Modify: `apps/gallery/src/main.rs` **only** if it calls `Selector::new` / `SelectorModel::new` directly

**Interfaces (Produces):**

```rust
// model/selector.rs
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SelectorError { #[error("a selector needs at least two options")] TooFewOptions, #[error("index {0} is not an option")] IndexOutOfRange(usize),
                         #[error("a selector needs a Choice parameter")] NotAChoice }   // added: `Selector::new` must also refuse a non-Choice parameter
impl SelectorModel { pub fn new(options: Vec<String>, index: usize) -> Result<Self, SelectorError>; }
pub enum SelectorInput { /* existing */, ScrollIdle, Home, End }      // Home/End select first/last as one complete gesture
// gui/selector.rs
impl Selector { pub fn new(cx: &mut Context, controller: Controller) -> Result<Handle<'_, Self>, SelectorError>; }
// gui/panel.rs
pub struct PanelIssue { pub param_id: String, pub reason: String }
pub fn param_panel(.., ) -> (Handle<'_, VStack>, Vec<PanelIssue>);  // skipped parameters are returned, not silently dropped; the root handle stays reachable
```

- [ ] **Step 1: Write the failing tests**

Model: `half_a_notch_is_forgotten_after_the_idle` (0.5 notch, `ScrollIdle`, 0.5 notch → no step),
`two_half_notches_in_a_row_step_once`, `home_and_end_select_first_and_last_as_one_gesture`,
`new_reports_why` (`TooFewOptions`, `IndexOutOfRange(5)`), `a_nan_scroll_is_still_ignored`.

View (Harness): `scrolling_the_selector_does_not_scroll_the_parent` (a parent view records events;
none arrive), `arrow_keys_are_consumed`, `the_wheel_residue_is_cleared_by_the_idle_deadline_even_without_a_sync_tick`,
`an_unavailable_binding_disables_the_selector`, and in `panel.rs`:
`a_parameter_the_panel_cannot_show_is_reported` (a `Choice` bound through a hand-built invalid binding — build the
binding with a test double whose `meta()` the panel cannot map; if Task 2's validation makes this unconstructible,
say so and assert on the `SelectorError` path of `Selector::new` instead).

- [ ] **Step 2: Run — expect FAIL.**

- [ ] **Step 3: Implement.** Reset the accumulator on `ScrollIdle`; the view sends it from the same
deadline check as the dial (on tick and on every event). `consume()` handled events. `controller.widget("selector")`.
Reconcile enabled on tick and event. Change the constructors' return types and fix the callers the compiler
lists (including the gallery if it calls them — keep that edit to the call line).

- [ ] **Step 4: Gates**: as Task 9.

- [ ] **Step 5: Mutation checks:** delete the accumulator reset → `half_a_notch_is_forgotten…` fails; delete
`consume` on the scroll arm → the parent-scroll test fails. Restore from copies.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit apps/gallery
git commit -m "fix(ui-kit): selector consumes its events, forgets stale wheel residue, reports why it cannot be built (review M8, M9)"
```
