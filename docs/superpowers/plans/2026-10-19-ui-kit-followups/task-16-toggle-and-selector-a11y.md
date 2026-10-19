# Task 16 — I3 (toggle, selector): toggle and selector accessibility

> Task 16 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Tasks 11, 12 · **Can run in parallel with:** Tasks 13, 14, 15 · **Shared files:** none
> **Decision D5:** full accessibility

**The gaps (I3).** The toggle (`Role::Switch`) handles no `ActionRequest::Click`, so a screen reader cannot
flip it. The segmented selector is a `RadioGroup` whose children are plain labels with no role and no
`selected` state; the `<`/`>` arrows of the stepped variant have no accessible name; no `ActionRequest`
handling (click on a segment, increment/decrement on the group). (Toggle and selector already read
`tree_updates` in their tests — extend those helpers, do not write new ones.)

**Files:**
- Modify: `crates/ui-kit/src/gui/toggle.rs`, `crates/ui-kit/src/gui/selector.rs`
- Modify: `crates/ui-kit/src/model/selector.rs` **only if** `SelectorInput` has no "select index" input
  (`Select(usize)` as one complete gesture); otherwise leave it
- Dependency: none to add — the `gui`-gated `accesskit` landed with Task 14's amendment (see its
  note); name `accesskit::{ActionRequest, ActionData}` directly.

**Interfaces:** none new beyond the optional `SelectorInput::Select(usize)`.

- [ ] **Step 1: Write the failing tests**

Toggle: `a_click_action_flips_the_toggle` (route `ActionRequest` with `Action::Click` → `[Begin, Set, End]`),
`a_click_action_on_a_disabled_toggle_does_nothing`.
Selector: `segments_are_radio_buttons_and_exactly_one_is_selected` (read each segment's node: role
`RadioButton`, `selected`/toggled state matches the model index), `the_group_is_a_radio_group_with_the_parameter_name`,
`clicking_a_segment_via_action_selects_it`, `the_arrows_have_names` ("Previous <name>", "Next <name>"),
`increment_and_decrement_actions_move_the_selection`, `selection_changes_update_the_nodes`.

- [ ] **Step 2: Run — expect FAIL.**

- [ ] **Step 3: Implement.** Map `ActionRequest` to the existing inputs through the existing paths so
gestures stay paired. Segment nodes: set role, `selected` from a signal that already drives `checked`. Keep
visual classes unchanged (Task 8's cross-check).

- [ ] **Step 4: Gates**: as Task 9.

- [ ] **Step 5: Mutation checks:** remove the arrow names → `the_arrows_have_names` fails; make the selected
segment's state constant → `segments_are_radio_buttons…` fails. Restore from copies.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit
git commit -m "feat(ui-kit): toggle and selector accessibility actions, roles and names (review I3)"
```
