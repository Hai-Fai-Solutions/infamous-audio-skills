//! The one-line text field: Vizia's `Textbox` over the headless [`TextDraft`].
//!
//! The field **commits** on Enter or focus loss, **cancels** on Esc (back to the value
//! it started with), caps the text at a maximum length, and reports its focus upward as
//! [`TextFieldFocus`] so an app can suspend its keyboard shortcuts while the user types
//! (review focus 7: typing a name must not play the song).

use std::cell::Cell;
use std::rc::Rc;

use vizia_core::prelude::*;

use crate::input::TextDraft;

/// Emitted upward when the field gains (`true`) or loses (`false`) keyboard focus.
///
/// Vizia delivers `FocusIn`/`FocusOut` straight to the focused view, so the parent sees
/// focus as the inner box's bubbling [`TextEvent::StartEdit`]/[`TextEvent::EndEdit`];
/// the field turns those into this report, once per transition.
///
/// A field **destroyed** while focused emits no closing `false`: Vizia queues the
/// `FocusOut` at the very entity it is detaching, and the report is dropped with it (a
/// `Destroyed` handler's own `cx.emit` is dropped the same way). What an app suspends on
/// `true`, it must clear itself when the field disappears — round-3 review, task 21.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextFieldFocus(pub bool);

/// What the inner `Textbox` tells its `TextField` parent.
///
/// A `Textbox` callback must be `Send + Sync` and may only emit, so the field's
/// non-`Send` work (the draft and the commit callback) happens here instead.
#[derive(Debug)]
enum FieldMsg {
    /// The box text changed: keep it in the draft, capped at the maximum length.
    Edited(String),
    /// The box submitted (Enter, or a press outside it): edit, then commit if it changed.
    Submitted(String),
    /// Esc: throw the edit away and show the committed text again.
    Cancelled,
    /// The app changed the value from outside (an undo of a rename): start over.
    Reset(String),
}

/// The app's commit callback, as the view stores it.
type CommitCallback = Box<dyn Fn(&mut EventContext, String)>;
/// The app's cancel callback, as the view stores it.
type CancelCallback = Box<dyn Fn(&mut EventContext)>;

/// A one-line text field for names: a [`Textbox`](vizia_core::prelude::Textbox) over a
/// [`TextDraft`], committing on Enter or focus loss and cancelling on Esc.
pub struct TextField {
    /// The headless editing model: the text, the value it started from, the cap.
    draft: TextDraft,
    /// The character cap, kept to rebuild the draft when the app resets the value.
    max_chars: usize,
    /// What the box shows: a mirror of the draft, pushed whenever the draft's text
    /// differs from it (truncation, cancel, external reset).
    mirror: Signal<String>,
    /// The inner `Textbox`, for the click that lands on the field's frame.
    box_entity: Entity,
    /// The focus state last reported through [`TextFieldFocus`].
    focused: bool,
    /// The app's commit callback, run from [`View::event`] where no `Send` is required.
    on_commit: Option<CommitCallback>,
    /// The app's cancel callback (Esc), run beside the commit one.
    on_cancel: Option<CancelCallback>,
}

impl TextField {
    /// A field over `value`, at most `max_chars` characters long.
    ///
    /// The box inside follows the draft; the app reads commits through
    /// [`TextFieldModifiers::on_commit`] and focus through [`TextFieldFocus`].
    pub fn new(cx: &mut Context, value: Signal<String>, max_chars: usize) -> Handle<'_, Self> {
        let draft = TextDraft::new(&value.get(), max_chars);
        let mirror = Signal::new(draft.text().to_owned());
        let box_slot = Rc::new(Cell::new(Entity::null()));
        let slot = Rc::clone(&box_slot);

        Self {
            draft,
            max_chars,
            mirror,
            box_entity: Entity::null(),
            focused: false,
            on_commit: None,
            on_cancel: None,
        }
        .build(cx, move |cx| {
            let box_entity = Textbox::new(cx, mirror)
                .class("text-field-box")
                .on_edit(|cx, text| cx.emit(FieldMsg::Edited(text)))
                // The value is the parsed `T` (`String` here) and `cx` comes first.
                // Vizia submits on Enter and on a press outside it (its `Blur` path);
                // a plain focus loss arrives as `EndEdit` alone, which the field commits
                // in its own `EndEdit` arm below.
                .on_submit(|cx, text, _enter| cx.emit(FieldMsg::Submitted(text)))
                .on_cancel(|cx| cx.emit(FieldMsg::Cancelled))
                .entity();
            slot.set(box_entity);

            // The app changing the value from outside resets the draft — an undo of a
            // rename must replace what is on screen even mid-edit. (`Signal` is `Copy`,
            // so the binding and its builder each keep their own handle.)
            Binding::new(cx, value, move |cx| {
                cx.emit(FieldMsg::Reset(value.get()));
            });
        })
        .modify(move |field| field.box_entity = box_slot.get())
    }

    /// The focus report, sent once per transition.
    fn report_focus(&mut self, cx: &mut EventContext, focused: bool) {
        if self.focused != focused {
            self.focused = focused;
            cx.emit(TextFieldFocus(focused));
        }
    }

    /// Shows the draft's text in the box when a change made them differ (a truncated
    /// edit, a cancel, an external reset); `set_if_changed` keeps a plain keystroke —
    /// which the box already displays — from re-running the box's binding.
    fn sync_mirror(&self) {
        self.mirror.set_if_changed(self.draft.text().to_owned());
    }

    /// A click on the field's frame (not on the box) hands focus and editing to the box.
    fn focus_box(cx: &mut EventContext, box_entity: Entity) {
        cx.with_current(box_entity, |cx| {
            cx.focus_with_visibility(false);
            // Ensures the box is editing: focus may not have changed (so no `FocusIn`
            // would start the edit), e.g. when a previous edit ended with an outside
            // click while focus technically stayed on the box.
            cx.emit(TextEvent::StartEdit);
        });
    }
}

/// Builder modifiers of a [`TextField`] handle.
///
/// A trait, not an inherent impl: `Handle` is `vizia_core`'s type, and the orphan rules
/// let only that crate extend it directly (`E0116`).
pub trait TextFieldModifiers {
    /// The callback of a committed change: runs with the new text when the text
    /// differs from the committed one, is not blank, and the user pressed Enter or
    /// the field lost focus. Esc and unchanged text run it never.
    fn on_commit<F>(self, callback: F) -> Self
    where
        F: Fn(&mut EventContext, String) + 'static;

    /// The callback of a cancelled edit: runs when the user presses Esc (the draft is
    /// back to the committed text by then). An app that opens the field on a gesture —
    /// a double-click that starts a rename — closes it again here, because the field
    /// itself stays open after a cancel.
    fn on_cancel<F>(self, callback: F) -> Self
    where
        F: Fn(&mut EventContext) + 'static;
}

impl TextFieldModifiers for Handle<'_, TextField> {
    fn on_commit<F>(self, callback: F) -> Self
    where
        F: Fn(&mut EventContext, String) + 'static,
    {
        self.modify(|field| field.on_commit = Some(Box::new(callback)))
    }

    fn on_cancel<F>(self, callback: F) -> Self
    where
        F: Fn(&mut EventContext) + 'static,
    {
        self.modify(|field| field.on_cancel = Some(Box::new(callback)))
    }
}

impl View for TextField {
    fn element(&self) -> Option<&'static str> {
        Some("text-field")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        // Messages from the box's callbacks; each was emitted with the box as target
        // and bubbles up to here.
        event.map(|msg: &FieldMsg, _| match msg {
            FieldMsg::Edited(text) => {
                self.draft.edit(text);
                self.sync_mirror();
            }
            FieldMsg::Submitted(text) => {
                self.draft.edit(text);
                self.sync_mirror();
                if let Some(committed) = self.draft.commit()
                    && let Some(callback) = &self.on_commit
                {
                    callback(cx, committed);
                }
            }
            FieldMsg::Cancelled => {
                self.draft.cancel();
                self.sync_mirror();
                if let Some(callback) = &self.on_cancel {
                    callback(cx);
                }
            }
            FieldMsg::Reset(text) => {
                self.draft = TextDraft::new(text, self.max_chars);
                self.sync_mirror();
            }
        });

        // Focus, as the box shows it: it starts editing when it gains the keyboard
        // focus and stops when it loses it — the bubbling edge of `FocusIn`/`FocusOut`,
        // which Vizia delivers straight to the box and never to this parent.
        event.map(|text_event: &TextEvent, meta| match text_event {
            TextEvent::StartEdit => {
                meta.consume();
                self.report_focus(cx, true);
            }
            TextEvent::EndEdit => {
                meta.consume();
                // Focus loss commits too: Tab out (and any programmatic focus move with
                // no mouse press) reaches the box as `FocusOut` → `EndEdit` **without** a
                // `Submit`, so without this the box would keep showing text the model
                // never got. Idempotent by construction: the click-away path runs
                // `Blur` → `Submit` first (both are queued in that order, so the draft is
                // already committed and `commit()` returns `None`), and Esc never gets
                // here because Vizia's `Escape` arm calls `on_cancel` instead of the
                // `EndEdit` it would otherwise emit — after a cancel the draft equals its
                // own start again, so this commits nothing either.
                if let Some(committed) = self.draft.commit()
                    && let Some(callback) = &self.on_commit
                {
                    callback(cx, committed);
                }
                self.report_focus(cx, false);
            }
            _ => {}
        });

        // A click aimed at the field itself (its frame — in a headless test, anywhere
        // the box has no bounds) focuses the box instead of doing nothing; a second
        // press on the same pixel reaches us as `Press` alone.
        event.map(|window_event: &WindowEvent, meta| match window_event {
            WindowEvent::MouseDown(MouseButton::Left) | WindowEvent::Press { mouse: true }
                if meta.target == cx.current() =>
            {
                Self::focus_box(cx, self.box_entity);
            }
            _ => {}
        });
    }
}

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

    /// Places the field where the headless harness can click it (no layout runs here).
    fn place(harness: &mut Harness, entity: Entity) {
        harness.set_bounds(
            entity,
            BoundingBox {
                x: 0.0,
                y: 0.0,
                w: 120.0,
                h: 24.0,
            },
        );
    }

    /// The text as the field's draft holds it.
    fn draft_text(harness: &mut Harness, entity: Entity) -> String {
        harness.cx().with_current(entity, |cx| {
            cx.try_data::<TextField>()
                .expect("the field view is registered under its entity")
                .draft
                .text()
                .to_owned()
        })
    }

    #[test]
    fn the_field_reports_focus() {
        let mut h = Harness::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        Seen(Rc::clone(&seen)).build(h.cx());
        let e = TextField::new(h.cx(), Signal::new("Verse".to_owned()), 64).entity();
        h.set_bounds(
            e,
            BoundingBox {
                x: 0.0,
                y: 0.0,
                w: 120.0,
                h: 24.0,
            },
        );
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
        place(&mut h, e);
        h.click_at(10.0, 10.0);
        // The click focuses the inner box, which selects its text (StartEdit); keys
        // must be `route`d — `send` would deliver them to the field, not the box, and
        // the real window backend retargets keyboard events at the focused view.
        h.route(WindowEvent::CharInput('X'));
        h.route(WindowEvent::KeyDown(Code::Enter, None));
        assert_eq!(committed.borrow().as_slice(), &["X".to_owned()]);
        h.click_at(10.0, 10.0);
        h.route(WindowEvent::CharInput('Y'));
        h.route(WindowEvent::KeyDown(Code::Escape, None));
        assert_eq!(committed.borrow().len(), 1, "Esc commits nothing");
        assert_eq!(
            draft_text(&mut h, e),
            "X",
            "Esc restored the committed text"
        );
    }

    #[test]
    fn a_focus_out_without_a_submit_commits_the_edit() {
        // Tab / Shift+Tab out, or any programmatic focus move with no mouse press: the
        // box gets `FocusOut` and turns it into `TextEvent::EndEdit` alone — no `Submit`
        // (vizia textbox.rs:1095-1097) — so the field itself has to commit what the box
        // still shows, or the box and the model part ways.
        let mut h = Harness::new();
        let committed = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&committed);
        let seen = Rc::new(RefCell::new(Vec::new()));
        Seen(Rc::clone(&seen)).build(h.cx());
        let e = TextField::new(h.cx(), Signal::new("Verse".to_owned()), 64)
            .on_commit(move |_, text| sink.borrow_mut().push(text))
            .entity();
        place(&mut h, e);
        h.click_at(10.0, 10.0);
        h.route(WindowEvent::CharInput('X'));
        assert_eq!(
            draft_text(&mut h, e),
            "X",
            "the edit stands before the focus moves"
        );
        let box_entity = h.cx().with_current(e, |cx| {
            cx.try_data::<TextField>()
                .expect("the field view is registered under its entity")
                .box_entity
        });
        h.send(box_entity, WindowEvent::FocusOut);
        assert_eq!(
            committed.borrow().as_slice(),
            &["X".to_owned()],
            "focus loss alone must commit the edit"
        );
        assert_eq!(
            seen.borrow().as_slice(),
            &[true, false],
            "the focus report ends the edit"
        );
    }

    #[test]
    fn a_cancelled_edit_is_not_committed_by_the_focus_loss_after_it() {
        // The `EndEdit` commit must not resurrect an edit Esc threw away: the box stays
        // in edit mode after `on_cancel`, so the focus loss that follows still emits
        // `EndEdit`, and the draft — back at its start — must commit nothing.
        let mut h = Harness::new();
        let committed = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&committed);
        let e = TextField::new(h.cx(), Signal::new("Verse".to_owned()), 64)
            .on_commit(move |_, text| sink.borrow_mut().push(text))
            .entity();
        place(&mut h, e);
        h.click_at(10.0, 10.0);
        h.route(WindowEvent::CharInput('X'));
        h.route(WindowEvent::KeyDown(Code::Escape, None));
        assert_eq!(
            draft_text(&mut h, e),
            "Verse",
            "Esc restored the committed text"
        );
        let box_entity = h.cx().with_current(e, |cx| {
            cx.try_data::<TextField>()
                .expect("the field view is registered under its entity")
                .box_entity
        });
        h.send(box_entity, WindowEvent::FocusOut);
        assert!(
            committed.borrow().is_empty(),
            "the cancelled edit commits nothing: {:?}",
            *committed.borrow()
        );
    }

    #[test]
    fn typing_space_and_delete_edits_text_and_keeps_the_focus_report() {
        // Review focus 7, widget half: Space, Delete and the undo key are text here —
        // nothing commits, and the field keeps reporting focus so the app can suspend
        // its shortcuts while the user types.
        let mut h = Harness::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        Seen(Rc::clone(&seen)).build(h.cx());
        let committed = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&committed);
        let e = TextField::new(h.cx(), Signal::new("Verse".to_owned()), 64)
            .on_commit(move |_, text| sink.borrow_mut().push(text))
            .entity();
        place(&mut h, e);
        h.click_at(10.0, 10.0);
        h.route(WindowEvent::KeyDown(Code::Delete, None)); // deletes the selected "Verse"
        assert_eq!(draft_text(&mut h, e), "", "Delete removed the selection");
        h.route(WindowEvent::CharInput(' ')); // the spacebar types a space
        assert_eq!(
            draft_text(&mut h, e),
            " ",
            "Space typed a space, not a shortcut"
        );
        h.route(WindowEvent::KeyDown(Code::KeyZ, None)); // the undo key has nothing to undo
        assert_eq!(draft_text(&mut h, e), " ", "the undo key changed no text");
        assert!(
            committed.borrow().is_empty(),
            "typing commits nothing: {:?}",
            *committed.borrow()
        );
        assert_eq!(
            seen.borrow().as_slice(),
            &[true],
            "the field reported focus once and kept it"
        );
    }

    /// **Esc runs the app's cancel callback.** The field itself stays open after a
    /// cancel — it only throws the draft away — so an app that *opens* the field on a
    /// gesture (a double-click that starts a rename) needs this edge to close it
    /// again, and a commit after a cancel must not resurrect the thrown-away text.
    #[test]
    fn escape_runs_the_cancel_callback_and_a_commit_still_works() {
        let mut h = Harness::new();
        let cancelled = Rc::new(RefCell::new(0));
        let sink = Rc::clone(&cancelled);
        let committed = Rc::new(RefCell::new(Vec::new()));
        let commit_sink = Rc::clone(&committed);
        let e = TextField::new(h.cx(), Signal::new("Verse".to_owned()), 64)
            .on_commit(move |_, text| commit_sink.borrow_mut().push(text))
            .on_cancel(move |_| *sink.borrow_mut() += 1)
            .entity();
        place(&mut h, e);
        h.click_at(10.0, 10.0);
        h.route(WindowEvent::CharInput('X'));
        h.route(WindowEvent::KeyDown(Code::Escape, None));
        assert_eq!(*cancelled.borrow(), 1, "Esc ran the cancel callback once");
        assert!(
            committed.borrow().is_empty(),
            "a cancelled edit commits nothing: {:?}",
            *committed.borrow()
        );
        assert_eq!(draft_text(&mut h, e), "Verse", "the draft is back");
        // Enter on the unchanged draft commits nothing and cancels nothing.
        h.route(WindowEvent::KeyDown(Code::Enter, None));
        assert_eq!(*cancelled.borrow(), 1, "Enter is not a cancel");
        assert!(
            committed.borrow().is_empty(),
            "unchanged text commits nothing"
        );
        // A real edit still commits after a cancel. (Where the restored cursor sits is
        // the box's own business; the commit must simply carry the new character.)
        h.route(WindowEvent::CharInput('Y'));
        h.route(WindowEvent::KeyDown(Code::Enter, None));
        let after: Vec<String> = committed.borrow().clone();
        assert_eq!(after.len(), 1, "the edit after the cancel committed once");
        assert!(
            after[0].contains('Y'),
            "the committed text carries the new character: {after:?}"
        );
        assert_eq!(*cancelled.borrow(), 1, "a commit is not a cancel");
    }
}
