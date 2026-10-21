//! The toolbar: the buttons of the shell.
//!
//! Every button carries out the same [`UiAction`] the keyboard shortcut for that key
//! carries out, so the two can never drift apart: both go through
//! [`crate::ui::run_action`].
//!
//! **A button is dimmed when the model says its action is not possible.** The answer
//! comes from the shell's one rule ([`crate::controls`]); the view only turns the
//! "enabled" answer into Vizia's `disabled`, which means the opposite.
//!
//! **The buttons are built once and never rebuilt.** A rebuilt button loses the click
//! that started on it: the press and the release would land on two different views, and
//! the button would never see its own press. The button therefore *binds* the answer
//! of the model instead of being rebuilt with it: the answer is a signal, and the
//! button's `disabled` follows it.
//!
//! The dimming is a **class** of the button's own (`shell-disabled`), not Vizia's
//! `:disabled` pseudo-class: the pseudo-class is computed when the style pass runs,
//! and a button that was just rebuilt has not been through one yet. The class is set
//! when the button is built, so the button looks exactly like what the model says.

use infamous_ui_kit::gui;
use vizia::prelude::*;

use crate::controls::{Control, Controls, toolbar_buttons};
use crate::shortcuts::UiAction;

use super::ShellEvent;
use super::state::Signals;

/// Builds the toolbar row.
pub fn build(cx: &mut Context, signals: Signals) {
    let row = gui::row(cx, move |cx| {
        for entry in toolbar_buttons() {
            button(
                cx,
                entry.label,
                entry.action,
                signals.controls,
                entry.control,
            );
        }
        overflow(cx);
    });
    row.class("shell-toolbar");
}

/// The overflow of the toolbar: the entries that do not fit on it.
///
/// The menu is a popup of the window itself, so it needs no second OS window and no
/// state of its own: an entry sends the same action a button of the toolbar would.
fn overflow(cx: &mut Context) {
    Dropdown::new(
        cx,
        move |cx| {
            Button::new(cx, |cx| Label::new(cx, "More…"))
                .class("shell-overflow-button")
                .on_press(|cx| {
                    cx.emit(PopupEvent::Switch);
                });
        },
        move |cx| {
            Label::new(cx, "Import old project…")
                .class("shell-overflow-item")
                .on_press(|cx| {
                    cx.emit(ShellEvent::Action(UiAction::OpenLegacyImport));
                    cx.emit(PopupEvent::Close);
                });
        },
    )
    .class("shell-overflow");
}

/// One button of the toolbar.
///
/// `control` names the answer of the model that says whether the button can be used.
/// The button follows that answer; it is never rebuilt, so a click that starts on it
/// always ends on it.
fn button(
    cx: &mut Context,
    label: &'static str,
    action: UiAction,
    controls: Signal<Controls>,
    control: Control,
) {
    // `disabled` is the other way round: the button is disabled when the model says
    // its action is not possible.
    let disabled = controls.map(move |controls| !controls.get(control));
    let pressed = action.clone();
    let entity = {
        let handle = Button::new(cx, move |cx| Label::new(cx, label))
            .class("shell-toolbar-button")
            .disabled(disabled)
            .on_press(move |cx| {
                cx.emit(ShellEvent::Action(pressed.clone()));
            });
        handle.entity()
    };
    // The dimming follows the same answer as the button's own state. The class is
    // set on the button itself, not on the binding that watches the answer.
    let dim = disabled;
    Binding::new(cx, disabled, move |cx| {
        let unusable = dim.get();
        cx.with_current(entity, |cx| {
            cx.toggle_class("shell-disabled", unusable);
        });
    });
}
