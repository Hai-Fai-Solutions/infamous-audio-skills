//! The transport bar: the two buttons, the position, the seek slider and the loop toggle.
//!
//! The buttons hold no state of their own: they send an action to the window, which
//! owns the pump, exactly like the toolbar's buttons do. The slider and the toggle
//! drive the ui-kit's bindings, which read the model and send their commands through
//! the same window.
//!
//! Everything the transport shows comes from the model, which the 30 Hz heartbeat
//! keeps up to date: the position text, the play/pause label and the loop state are
//! the model's, never the view's.
//!
//! **The transport's controls are dimmed when the model says there is nothing to
//! play.** That is the shell's one rule (see [`crate::controls`]), the same one the
//! toolbar uses: a control is enabled when the model says the action behind it is
//! possible. The controls are rebuilt when that answer changes, for the same reason
//! as the toolbar's buttons.

use std::rc::Rc;

use infamous_application::Command;
use infamous_ui_kit::binding::BindingFailure;
use infamous_ui_kit::gui::{self, SliderLabels, Toggle, labeled_slider};
use infamous_ui_kit::input::Controller;
use infamous_units::FrameCount;
use vizia::prelude::*;

use crate::controls::Control;
use crate::shortcuts::UiAction;
use crate::transport::{LoopBinding, SeekBinding};

use super::ShellEvent;
use super::state::{Signals, Ui};

/// Builds the transport panel.
pub fn build(cx: &mut Context, signals: Signals, ui: Ui) -> Handle<'_, VStack> {
    gui::panel(cx, "Transport", move |cx| {
        gui::row(cx, move |cx| {
            Binding::new(cx, signals.controls, move |cx| {
                let enabled = signals.controls.get().get(Control::Transport);
                to_start(cx, enabled);
                play_pause(cx, signals, enabled);
                position(cx, signals);
                seek(cx, ui.clone(), enabled);
                loop_toggle(cx, ui.clone(), enabled);
            });
        });
    })
    .class("transport")
}

/// The button that goes back to the start of the project.
fn to_start(cx: &mut Context, enabled: bool) {
    // The symbol is drawn in the text font, not as an emoji: the shell has no
    // colours of its own.
    let handle = Button::new(cx, |cx| Label::new(cx, "◀◀"))
        .class("transport-button")
        .name("To the start")
        .disabled(!enabled);
    let handle = if enabled {
        handle
    } else {
        handle.class("shell-disabled")
    };
    handle.on_press(|cx| {
        cx.emit(ShellEvent::Action(UiAction::Run(Command::Seek(
            FrameCount(0),
        ))));
    });
}

/// The play/pause button: its label follows the transport's state.
fn play_pause(cx: &mut Context, signals: Signals, enabled: bool) {
    let label = signals
        .transport_playing
        .map(|playing| if *playing { "⏸" } else { "▶" }.to_owned());
    let handle = Button::new(cx, move |cx| Label::new(cx, label))
        .class("transport-button")
        .name("Play or pause")
        .disabled(!enabled);
    let handle = if enabled {
        handle
    } else {
        handle.class("shell-disabled")
    };
    handle.on_press(|cx| {
        cx.emit(ShellEvent::Action(UiAction::TogglePlay));
    });
}

/// The position and the length, as `"0:05.000 / 1:05.000"`.
fn position(cx: &mut Context, signals: Signals) {
    Label::new(cx, signals.transport_time).class("transport-time");
}

/// The seek slider: it reads the playhead and sends `Seek`.
fn seek(cx: &mut Context, ui: Ui, enabled: bool) {
    let send = Rc::new({
        let ui = ui.clone();
        move |command: Command| ui.send(command)
    });
    let read = Rc::new({
        let ui = ui.clone();
        move || ui.with_model(|model| (model.transport.position, model.transport.length))
    });
    match SeekBinding::new(send, read) {
        Ok(binding) => {
            let controller = Controller::new(Rc::new(binding)).on_error(report);
            let slider = labeled_slider(cx, controller, SliderLabels::default())
                .class("transport-seek")
                .disabled(!enabled);
            if !enabled {
                slider.class("shell-disabled");
            }
        }
        Err(error) => {
            tracing::error!(%error, "the seek slider cannot be built");
        }
    }
}

/// The loop toggle: it reads the loop state and sends the loop command.
fn loop_toggle(cx: &mut Context, ui: Ui, enabled: bool) {
    let send = Rc::new({
        let ui = ui.clone();
        move |command: Command| ui.send(command)
    });
    let read = Rc::new({
        let ui = ui.clone();
        move || {
            ui.with_model(|model| {
                (
                    model.transport.loop_region.is_some(),
                    model.transport.length,
                )
            })
        }
    });
    match LoopBinding::new(send, read) {
        Ok(binding) => {
            let controller = Controller::new(Rc::new(binding)).on_error(report);
            let toggle = Toggle::new(cx, controller).disabled(!enabled);
            if !enabled {
                toggle.class("shell-disabled");
            }
        }
        Err(error) => {
            tracing::error!(%error, "the loop toggle cannot be built");
        }
    }
}

/// Reports a binding failure.
///
/// The transport's refusals are the application's own (the engine said no, or there is
/// nothing to seek in), so they go to the log; the window's status line belongs to
/// the user.
fn report(failure: &BindingFailure) {
    tracing::warn!(
        param = %failure.param_id,
        widget = failure.widget,
        phase = ?failure.phase,
        error = %failure.error,
        "the transport could not follow the widget"
    );
}
