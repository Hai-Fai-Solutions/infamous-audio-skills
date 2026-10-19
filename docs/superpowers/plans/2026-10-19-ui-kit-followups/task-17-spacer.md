# Task 17 — I8 (spacer): the `spacer` layout helper

> Task 17 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** Tasks 19, 20 · **Shared files:** `gui/mod.rs` (**R**, one re-export line)
> **Gates:** Task 18 (the gallery uses it)

**The gap (I8).** Spec §5 lists `panel`, `row`, `column`, **`spacer`**; `gui/layout.rs` has the first three. The
ledger flagged `spacer` as "for the human" and nobody answered; decision D1 says implement it.

**Files:**
- Modify: `crates/ui-kit/src/gui/layout.rs`, `crates/ui-kit/src/gui/mod.rs`

**Interfaces (Produces):**

```rust
/// An invisible element that takes all the space its stack leaves over (flex-grow 1 on the main axis).
pub fn spacer(cx: &mut Context) -> Handle<'_, Element>;
```

No CSS: size it with Vizia's modifiers (a `Stretch(1.0)` on both axes), so `widgets.css` stays untouched and
no class needs a theme rule. Not hoverable, not navigable, no role (it must not appear in the access tree).

- [ ] **Step 1: Write the failing tests** (Harness; the headless context runs no layout, so assert on the
computed *style*, not on bounds)

```rust
#[test] fn a_spacer_stretches_on_both_axes() { /* read the entity's width/height style values: Stretch(1.0) */ }
#[test] fn a_spacer_is_not_hoverable_or_focusable() {}
#[test] fn a_row_with_a_spacer_between_two_labels_builds() {}
#[test] fn a_spacer_has_no_accessibility_role() { /* tree_updates contains no node for it, or the node is Role::GenericContainer / ignored */ }
```

- [ ] **Step 2: Run — expect FAIL** (`spacer` does not exist).

- [ ] **Step 3: Implement** and re-export from `gui/mod.rs` next to `column, panel, row`.

- [ ] **Step 4: Gates**: as Task 9.

- [ ] **Step 5: Mutation check:** change one axis to a fixed size → `a_spacer_stretches_on_both_axes` fails.
Restore from the copy.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit/src/gui/layout.rs crates/ui-kit/src/gui/mod.rs
git commit -m "feat(ui-kit): spacer layout helper (review I8)"
```
