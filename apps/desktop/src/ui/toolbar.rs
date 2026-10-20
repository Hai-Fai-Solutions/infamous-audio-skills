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
//! The buttons are **rebuilt** when that answer changes, instead of being bound to
//! it: Vizia's reactive `disabled` binding does not always see a change that happens
//! after the view was built, and a button that is dimmed the wrong way round is worse
//! than a button that is rebuilt. The heartbeat only writes the signal when the answer
//! really changed, so the buttons are rebuilt when the model says something new, not
//! thirty times a second.
//!
//! The dimming is a **class** of the button's own (`shell-disabled`), not Vizia's
//! `:disabled` pseudo-class: the pseudo-class is computed when the style pass runs,
//! and a button that was just rebuilt has not been through one yet. The class is set
//! when the button is built, so the button looks exactly like what the model says.

use infamous_ui_kit::gui;
use vizia::prelude::*;

use crate::controls::toolbar_buttons;
use crate::shortcuts::UiAction;

use super::ShellEvent;
use super::state::Signals;

/// Builds the toolbar row.
pub fn build(cx: &mut Context, signals: Signals) {
    let row = gui::row(cx, move |cx| {
        Binding::new(cx, signals.controls, move |cx| {
            let controls = signals.controls.get();
            for entry in toolbar_buttons() {
                button(cx, entry.label, entry.action, controls.get(entry.control));
            }
        });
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
/// `enabled` says whether the model says the action is possible; Vizia's `disabled`
/// is the other way round, and this is the one place the answer is turned around.
///
/// The button does not hold the app: it sends the action to the window, which owns
/// the pump. That keeps the button's callback free of the main thread's data, which
/// Vizia requires of every callback.
fn button(cx: &mut Context, label: &'static str, action: UiAction, enabled: bool) {
    let pressed = action.clone();
    let handle = Button::new(cx, move |cx| Label::new(cx, label))
        .class("shell-toolbar-button")
        .disabled(!enabled);
    let handle = if enabled {
        handle
    } else {
        handle.class("shell-disabled")
    };
    handle.on_press(move |cx| {
        cx.emit(ShellEvent::Action(pressed.clone()));
    });
}
