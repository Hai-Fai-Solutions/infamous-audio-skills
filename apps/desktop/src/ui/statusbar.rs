//! The status bar: the status line, the running jobs and the engine's load.
//!
//! The bar is one row with three parts: the status line on the left (with the button
//! that dismisses it), the running jobs in the middle and the engine's load and the
//! open project on the right.

use std::cell::Cell;
use std::rc::Rc;

use infamous_ui_kit::gui;
use vizia::prelude::*;

use super::ShellEvent;
use super::state::Signals;

/// Builds the status bar and returns the element that carries the severity class.
///
/// The severity class is toggled on that element by the heartbeat, so the line changes
/// its colour with the message it shows.
pub fn build(cx: &mut Context, signals: Signals) -> Entity {
    let message_entity = Rc::new(Cell::new(Entity::null()));
    let capture = Rc::clone(&message_entity);

    let row = gui::row(cx, move |cx| {
        // left: the message and the button that dismisses it. Both are hidden while
        // there is nothing to say, so the bar shows only the jobs and the load.
        let message = Label::new(cx, signals.status)
            .class("shell-status-message")
            .display(signals.has_status);
        capture.set(message.entity());
        Button::new(cx, |cx| Label::new(cx, "×"))
            .class("shell-status-dismiss")
            .display(signals.has_status)
            .on_press(|cx| {
                cx.emit(ShellEvent::DismissStatus);
            });
        // The link to the report of the last import of an old project. It is there for
        // as long as the report is: the report stays until the user dismisses it.
        Button::new(cx, |cx| Label::new(cx, "Import report"))
            .class("shell-status-report")
            .display(signals.has_legacy_report)
            .on_press(|cx| {
                cx.emit(ShellEvent::OpenLegacyReport);
            });
        gui::spacer(cx);

        // middle: the jobs that are running
        Label::new(cx, signals.jobs).class("shell-status-jobs");
        gui::spacer(cx);

        // right: the engine's load and the open project
        Label::new(cx, signals.dsp).class("shell-status-dsp");
        Label::new(cx, signals.project).class("shell-status-project");
    });
    row.class("shell-status");
    message_entity.get()
}
