//! The toolbar: the buttons of the shell.
//!
//! Every button carries out the same [`UiAction`] the keyboard shortcut for that key
//! carries out, so the two can never drift apart: both go through
//! [`crate::ui::run_action`].

use infamous_application::Command;
use infamous_ui_kit::gui;
use vizia::prelude::*;

use crate::shortcuts::UiAction;

use super::ShellEvent;
use super::state::Signals;

/// Builds the toolbar row.
pub fn build(cx: &mut Context, signals: Signals) {
    let row = gui::row(cx, move |cx| {
        button(cx, "New", UiAction::NewProject, None);
        button(cx, "Open", UiAction::OpenProject, None);
        button(
            cx,
            "Save",
            UiAction::Run(Command::SaveProject),
            Some(signals.can_save),
        );
        button(cx, "Import", UiAction::ImportStems, None);
        button(cx, "Export", UiAction::ExportMix, None);
        button(
            cx,
            "Undo",
            UiAction::Run(Command::Undo),
            Some(signals.can_undo),
        );
        button(
            cx,
            "Redo",
            UiAction::Run(Command::Redo),
            Some(signals.can_redo),
        );
        button(cx, "Plugins", UiAction::OpenPlugins, None);
        button(cx, "Settings", UiAction::OpenSettings, None);
    });
    row.class("shell-toolbar");
}

/// One button of the toolbar.
///
/// The button does not hold the app: it sends the action to the window, which owns the
/// pump. That keeps the button's callback free of the main thread's data, which Vizia
/// requires of every callback.
fn button(cx: &mut Context, label: &'static str, action: UiAction, enabled: Option<Signal<bool>>) {
    let pressed = action.clone();
    let handle = Button::new(cx, move |cx| Label::new(cx, label)).class("shell-toolbar-button");
    let handle = match enabled {
        Some(enabled) => handle.disabled(enabled),
        None => handle,
    };
    handle.on_press(move |cx| {
        cx.emit(ShellEvent::Action(pressed.clone()));
    });
}
