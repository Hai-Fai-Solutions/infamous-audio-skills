# Task 11 — I1, M8, P7: the toggle acts on `Press`

> Task 11 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Tasks 1, 5 · **Can run in parallel with:** Tasks 9, 10, 12 · **Shared files:** none
> **Gates:** Task 16 · **Decision D9:** activate on Vizia's `Press`, like the selector

**The gap (I1, V1).** `gui/toggle.rs:99–102` activates on `WindowEvent::MouseDown`. On a second press within
500 ms at the same pixel Vizia emits `MouseDoubleClick` and consumes the `MouseDown`; the toggle has no
`MouseDoubleClick` arm, and its comment claims "two presses net to zero". *Failure:* click Bypass on, click
again within half a second — it stays on. The selector is unaffected (it uses `on_press`, which fires from
`Press`). `Harness::send` bypasses all of this, so no test could see it. (M8) handled events are not consumed.
(P7) Space/Enter act on any `KeyUp`, even when the matching `KeyDown` happened elsewhere (focus arrived
mid-press).

**Files:**
- Modify: `crates/ui-kit/src/gui/toggle.rs`

**Interfaces:**
- Consumes: Task 1 (`click_at`, `route`, `set_bounds`), Task 5 (`Controller::widget`).
- Produces: nothing new; behaviour only.

- [ ] **Step 1: Write the failing test first (this is the red step for I1)**

```rust
#[test]
fn two_quick_clicks_flip_the_toggle_twice() {
    let mut harness = Harness::new();
    let binding = bypass_binding();
    let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone())).entity();
    harness.set_bounds(toggle, BoundingBox { x: 0.0, y: 0.0, w: 80.0, h: 24.0 });
    harness.click_at(10.0, 10.0);
    harness.click_at(10.0, 10.0);          // within 500 ms, same pixel: Vizia's double-click path
    assert!(!is_checked(&mut harness, toggle), "two clicks must net to off");
    assert_eq!(binding.calls().iter().filter(|c| **c == BindingCall::Begin).count(), 2);
}
```

Also: `a_single_click_turns_it_on`, `a_click_on_a_disabled_toggle_does_nothing`,
`space_released_without_a_prior_press_does_nothing` (P7: `KeyUp(Space)` with no `KeyDown` first),
`space_pressed_and_released_toggles_once` (including key auto-repeat: `KeyDown` ×5 then `KeyUp` → one toggle),
`handled_events_are_consumed`, `an_unavailable_binding_disables_it`.

- [ ] **Step 2: Run — expect FAIL.** `two_quick_clicks_flip_the_toggle_twice` fails with the toggle still on
(one `Begin`, not two). If it passes, V1 is wrong for this seam: stop and report (Task 1's characterization
test would have flagged it).

- [ ] **Step 3: Implement.** Replace the `MouseDown` arm with the `Press` path the selector uses (read
`selector.rs`'s `on_press` wiring and mirror it, including focus without visibility and ignoring disabled);
delete the false comment. Track `key_armed: bool` set on `KeyDown(Space|Enter|NumpadEnter)` and consumed on
the matching `KeyUp` (P7). `event.consume()` on handled events. `controller.widget("toggle")`. Reconcile
enabled on tick and event (`!cx.is_disabled() && !controller.is_unavailable()`).

- [ ] **Step 4: Gates**: as Task 9.

- [ ] **Step 5: Mutation check.** Put the `MouseDown` arm back (keep the new test): the double-click test fails
again. Restore from the copy.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit/src/gui/toggle.rs
git commit -m "fix(ui-kit): the toggle acts on Press, so a fast second click is not swallowed (review I1, M8, P7)"
```
