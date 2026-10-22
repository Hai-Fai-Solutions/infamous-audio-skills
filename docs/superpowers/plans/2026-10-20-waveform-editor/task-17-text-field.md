# Task 17 — `ui-kit`: `TextField`

> Task 17 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) and section 3 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 2, 4, 15 · **Shared files:** **K** (`gui/mod.rs`, `widgets.css`)

A one-line text field for region and stem names (W13): Vizia's `Textbox` with the kit's theme and a
small, testable editing model — **commit** on Enter or focus loss, **cancel** on Esc (back to the
value it started with), a maximum length in characters, and a focus report so the app can suspend
its keyboard shortcuts while the user types (Review Focus 7).

**Files:**
- Create: `crates/ui-kit/src/input/text.rs` (headless model)
- Create: `crates/ui-kit/src/gui/text_field.rs`
- Modify: `crates/ui-kit/src/input/mod.rs`, `crates/ui-kit/src/gui/mod.rs`
- Modify: `crates/ui-kit/assets/themes/widgets.css`
- Modify: `crates/ui-kit/tests/theme_contract.rs` — its `view_classes()` file list is hard-coded;
  `src/gui/text_field.rs` must be added to it or `every_ui_class_selector_is_set_by_a_view_and_
  every_view_class_has_a_rule` fails on `.text-field-box` ("styled by widgets.css but set by no
  view"). The plan did not list this file.

**Interfaces:**
- Produces:
  - `input::TextDraft` — `TextDraft::new(initial: &str, max_chars: usize)`, `edit(&mut self, text: &str)`
    (keeps at most `max_chars` characters), `commit(&mut self) -> Option<String>` (the new text when
    it differs from the initial one and is not blank after trimming; then the draft's initial value
    becomes it), `cancel(&mut self) -> String` (the initial value), `text() -> &str`
  - `gui::TextField::new(cx, value: Signal<String>, max_chars: usize) -> Handle<TextField>` — element `text-field`
  - `gui::TextFieldModifiers::on_commit(F) where F: Fn(&mut EventContext, String) + 'static`,
    implemented for `Handle<TextField>` and exported with the widget. (The task originally said
    `Handle<TextField>::on_commit` as an inherent method — that is an `E0116` orphan-rule error:
    `Handle` is `vizia_core`'s type and only that crate may extend it directly. A local trait is
    the established pattern — `gui::dial.rs` does it with `DialModifiers` — and the call site,
    `TextField::new(…).on_commit(…)`, is unchanged.)
  - `gui::TextFieldFocus(pub bool)` — emitted upward when the field gains (`true`) or loses (`false`) keyboard focus

- [ ] **Step 1: Write the failing tests**

`input/text.rs`:

```rust
//! The editing model of a one-line text field.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_name_is_committed_once() {
        let mut d = TextDraft::new("Verse", 64);
        d.edit("Chorus");
        assert_eq!(d.commit(), Some("Chorus".to_owned()));
        assert_eq!(d.commit(), None, "nothing changed since");
    }

    #[test]
    fn an_unchanged_or_blank_text_commits_nothing() {
        let mut d = TextDraft::new("Verse", 64);
        assert_eq!(d.commit(), None);
        d.edit("   ");
        assert_eq!(d.commit(), None);
    }

    #[test]
    fn cancel_goes_back_to_the_start() {
        let mut d = TextDraft::new("Verse", 64);
        d.edit("Chor");
        assert_eq!(d.cancel(), "Verse");
        assert_eq!(d.text(), "Verse");
    }

    #[test]
    fn the_length_is_counted_in_characters() {
        let mut d = TextDraft::new("", 3);
        d.edit("äöüß");
        assert_eq!(d.text(), "äöü");
    }
}
```

`gui/text_field.rs`:

```rust
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::gui::testing::Harness;

    struct Seen(Rc<RefCell<Vec<bool>>>);
    impl Model for Seen {
        fn event(&mut self, _cx: &mut EventContext, event: &mut Event) {
            event.map(|f: &TextFieldFocus, _| self.0.borrow_mut().push(f.0));
        }
    }

    #[test]
    fn the_field_reports_focus() {
        let mut h = Harness::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        Seen(Rc::clone(&seen)).build(h.cx());
        let e = TextField::new(h.cx(), Signal::new("Verse".to_owned()), 64).entity();
        h.set_bounds(e, BoundingBox { x: 0.0, y: 0.0, w: 120.0, h: 24.0 });
        h.click_at(10.0, 10.0);
        h.click_at(500.0, 500.0);
        assert_eq!(seen.borrow().as_slice(), &[true, false]);
    }

    #[test]
    fn enter_commits_and_escape_restores() {
        let mut h = Harness::new();
        let committed = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&committed);
        let value = Signal::new("Verse".to_owned());
        let e = TextField::new(h.cx(), value, 64)
            .on_commit(move |_, text| sink.borrow_mut().push(text))
            .entity();
        h.set_bounds(e, BoundingBox { x: 0.0, y: 0.0, w: 120.0, h: 24.0 });
        h.click_at(10.0, 10.0);
        h.route(WindowEvent::CharInput('X'));
        h.route(WindowEvent::KeyDown(Code::Enter, None));
        assert_eq!(committed.borrow().as_slice(), &["X".to_owned()]);
        h.click_at(10.0, 10.0);
        h.route(WindowEvent::CharInput('Y'));
        h.route(WindowEvent::KeyDown(Code::Escape, None));
        assert_eq!(committed.borrow().len(), 1, "Esc commits nothing");
    }
}
```

(Original snippet used `h.send(e, …)` — corrected: `Harness::send` delivers with
`Propagation::Direct` **to the target only**, so `send(e, …)` stops at the field and never
reaches its child `Textbox`; `Harness::route` runs the window event through the manager's
pre-processing, which retargets `CharInput`/`KeyDown` at the focused view (`event_manager.rs`
`meta.target = cx.focused`) exactly like the real window backend. `TextEvent::SelectAll` is not
a `WindowEvent` and cannot be routed at all — and it is unnecessary: focusing the box emits
`TextEvent::StartEdit`, which selects all the text (`textbox.rs:1482`). A third test,
`typing_space_and_delete_edits_text_and_keeps_the_focus_report`, pins review focus 7 at the
widget: Delete deletes the selection, a space types a space, the undo key changes nothing,
nothing commits, and the focus report stays `true` the whole time.)

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-ui-kit --no-default-features text:: && cargo test -p infamous-ui-kit --features test-support text_field`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`input/text.rs`:

```rust
/// What a one-line text field holds while it is edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextDraft {
    initial: String,
    text: String,
    max_chars: usize,
}

impl TextDraft {
    /// A draft starting at `initial`, at most `max_chars` characters long.
    pub fn new(initial: &str, max_chars: usize) -> Self {
        let initial: String = initial.chars().take(max_chars).collect();
        Self { text: initial.clone(), initial, max_chars }
    }

    /// The text was edited.
    pub fn edit(&mut self, text: &str) {
        self.text = text.chars().take(self.max_chars).collect();
    }

    /// The text to commit, when it changed and is not blank; the draft then starts from it.
    pub fn commit(&mut self) -> Option<String> {
        if self.text.trim().is_empty() || self.text == self.initial {
            return None;
        }
        self.initial = self.text.clone();
        Some(self.text.clone())
    }

    /// Throws the edit away and returns the text the draft started with.
    pub fn cancel(&mut self) -> String {
        self.text = self.initial.clone();
        self.initial.clone()
    }

    /// The text as it stands.
    pub fn text(&self) -> &str {
        &self.text
    }
}
```

`gui/text_field.rs`: a `View` holding the `TextDraft`, the `value` signal and an optional
commit callback. `new` builds a `Textbox` over an internal `Signal<String>` mirroring the draft
(class `text-field-box`), wired as:
- `on_edit(cx, text)` → `draft.edit(&text)`;
- `on_submit(cx, text, _)` → `draft.edit(&text)`, then `if let Some(t) = draft.commit() { callback(cx, t) }`
  (the real signature is `Fn(&mut EventContext, T, bool)` — `cx` first, the parsed `T` (`String`
  here), then the `enter` flag; inventory §3 — and Vizia submits on Enter **and** on focus loss,
  so both commit);
- `on_cancel(cx)` → `let t = draft.cancel();` set the mirror signal to `t`;
- a `Binding` on `value` resets the draft to the new value when the app changes it from outside
  (an undo of a rename).
Focus: the inventory section 3 names how focus in/out is visible — `FocusIn`/`FocusOut` are
delivered **straight** to the box (`emit_to` → `Propagation::Direct`, so a parent never sees
them) and become the bubbling `TextEvent::StartEdit`/`EndEdit` the box emits with `cx.emit`
(`Propagation::Up`). The field listens for those two, and on each *transition* emits
`TextFieldFocus(true|false)` with `cx.emit`. The callbacks Vizia takes must be `Send + Sync`
(textbox.rs:1004-1036): forward them as events to the `TextField` itself
(`cx.emit(FieldMsg::Submitted(text))`) and run the non-`Send` commit callback in
`TextField::event`. One behaviour beyond the sketch: a click aimed at the field's frame (not
at the box) hands focus and `StartEdit` to the box — without it, a click anywhere but the box
itself would do nothing (`MouseDown` on a non-focusable frame leaves focus where it was).

> **Review note (round 3)** — Two things the focus handling above now carries, both verified
> against the vendored `vizia` (rev `a644494`, `crates/vizia_core/src/views/textbox.rs`):
> - **Focus loss commits as well as reports.** `FocusOut` becomes `TextEvent::EndEdit` and
>   nothing else (`:1095-1097`); `Submit` comes only from a press outside (`:1074`), Enter
>   (`:1166`) and the box's `Blur` path (`:1542-1543`). Tab / Shift+Tab and any programmatic
>   focus move with no mouse press therefore arrive as `EndEdit` **without** a `Submit`, so the
>   `EndEdit` arm commits the draft too — otherwise the box keeps text the model never got.
>   Idempotent: `Blur` queues `Submit` before `EndEdit`, and Esc never reaches `EndEdit` because
>   `on_cancel` is set (`:1288-1292` calls the callback instead), after which the draft equals
>   its own start again. Tests: `a_focus_out_without_a_submit_commits_the_edit`,
>   `a_cancelled_edit_is_not_committed_by_the_focus_loss_after_it`.
> - **A field destroyed while focused reports nothing, and the widget cannot fix that alone.**
>   Vizia queues `FocusOut` at the removed box and detaches the entity before the queue drains,
>   so no `EndEdit` and no `TextFieldFocus(false)` leaves the field. A `WindowEvent::Destroyed`
>   arm would run — `Context::remove` calls `view.event(…, Destroyed)` while the view is still
>   alive — but the `cx.emit(TextFieldFocus(false))` it can make targets the entity being
>   detached, and the report is dropped before it can bubble (harness: still `[true]` with such
>   an arm in place). Reaching a live receiver would need `emit_to(<ancestor>, …)`, which no
>   longer bubbles through the field's ancestors. The reliable reset is the app's when the field
>   disappears — see the round-3 note in task 21.

`widgets.css`:

```css
text-field .text-field-box {
    background-color: var(--ui-track);
    color: var(--ui-text);
    border-width: 1px;
    border-color: var(--ui-tick);
    corner-radius: 3px;
    height: 22px;
}

text-field .text-field-box:focus {
    border-color: var(--ui-focus);
}
```

(The snippet originally said `border-radius: 3px` — corrected: `vizia_style` has no
`border-radius` property (`crates/vizia_style/src/property.rs` registers `corner-radius` at
`:99`, which is what the rest of `widgets.css` uses), so the declaration would have been
dropped and the rule would round nothing.)

- [ ] **Step 4: Run the tests**

Run the commands of Step 2 and `cargo test -p infamous-ui-kit --test theme_contract`.
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/ui-kit docs/superpowers/plans/2026-10-20-waveform-editor/task-17-text-field.md
git commit -m "feat(ui-kit): a one-line text field that commits on Enter, cancels on Esc and reports its focus"
```

(The `docs/…task-17…` path is in the commit because this file was corrected in it — shared
constraints: "Where a task file and the real code disagree, the task file is wrong: fix it in
the same commit as the code".)
