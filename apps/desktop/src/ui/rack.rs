//! The rack: the chain of the selected stem (or of the master), the buttons of every slot
//! and the generic parameter panel of the selected slot.
//!
//! **The buttons hold no state of their own.** They send an action to the window, which
//! owns the pump, exactly like the toolbar's buttons do: a Vizia callback may not hold
//! the `Ui` (it keeps an `Rc`), so the window carries the action out.
//!
//! The rows and the panel are **rebuilt** when the model says something new, not on
//! every tick: the heartbeat writes them into signals only when they really changed. The
//! parameter panel is rebuilt when another slot is picked or when the plugin's list of
//! parameters changes — never when a parameter only moves, so a drag does not replace
//! the widget under the pointer.

use std::rc::Rc;

use infamous_domain::SlotId;
use infamous_ui_kit::binding::BindingFailure;
use infamous_ui_kit::gui::{self, param_panel};
use infamous_ui_kit::input::ErrorHandler;
use vizia::prelude::*;

use crate::rack::{EffectChoice, EffectIo, RackTarget, SlotRow};

use super::ShellEvent;
use super::state::{RackPanel, Signals, Ui};

/// Builds the rack panel.
pub fn build(cx: &mut Context, signals: Signals, ui: Ui) -> Handle<'_, VStack> {
    gui::panel(cx, "Rack", move |cx| {
        header(cx, signals);
        rows(cx, signals);
        parameters(cx, signals, ui.clone());
    })
    .class("rack")
}

/// The header: the name of the chain and a button for every effect that may be added.
fn header(cx: &mut Context, signals: Signals) {
    Binding::new(cx, signals.rack_header, move |cx| {
        let header = signals.rack_header.get();
        gui::row(cx, move |cx| {
            Label::new(cx, header.title.clone()).class("rack-target");
            for choice in &header.effects {
                add_button(cx, header.target, choice.clone());
            }
        })
        .class("rack-header");
    });
}

/// The "+ effect" button of one effect that may be added.
fn add_button(cx: &mut Context, target: RackTarget, choice: EffectChoice) {
    let label = format!("+ {}", choice.title);
    let handle = Button::new(cx, move |cx| Label::new(cx, label.clone())).class("rack-add");
    handle.on_press(move |cx| {
        cx.emit(ShellEvent::AddEffect(target, choice.clone()));
    });
}

/// The rows: one per slot of the chain the rack shows.
fn rows(cx: &mut Context, signals: Signals) {
    Binding::new(cx, signals.rack_rows, move |cx| {
        let rows = signals.rack_rows.get();
        let selected = signals.rack_selected;
        gui::column(cx, move |cx| {
            for row in &rows {
                row_view(cx, row.clone(), selected);
            }
        })
        .class("rack-rows");
    });
}

/// One row: the name of the effect, the bypass, the two move buttons and the button that
/// takes the effect out.
fn row_view(cx: &mut Context, row: SlotRow, selected: Signal<Option<SlotId>>) {
    let id = row.id;
    // The row is marked as selected while it is the one the user picked.
    let is_selected = Memo::new(move |_| selected.get() == Some(id));
    let missing = row.missing;
    let title = if missing {
        format!("{} (missing)", row.title)
    } else {
        row.title.clone()
    };
    let bypassed = row.bypassed;
    let can_move_up = row.can_move_up;
    let can_move_down = row.can_move_down;
    let bypass_row = row.clone();
    let remove_row = row.clone();

    let row = gui::row(cx, move |cx| {
        cx.toggle_class("selected", is_selected);
        // The name of the effect: clicking it picks the slot and asks for its
        // parameters. A plugin that is missing is marked as such.
        let mut name = Button::new(cx, move |cx| Label::new(cx, title.clone())).class("rack-slot");
        if missing {
            name = name.class("missing");
        }
        name.on_press(move |cx| {
            cx.emit(ShellEvent::SelectSlot(id));
        });
        // The bypass.
        let label = if bypassed { "Bypassed" } else { "Bypass" };
        let bypass = Button::new(cx, move |cx| Label::new(cx, label)).class("bypass");
        bypass.on_press(move |cx| {
            cx.emit(ShellEvent::ToggleBypass(bypass_row.clone()));
        });
        // The two move buttons; they are dimmed when the row cannot move.
        move_button(cx, "▲", id, true, can_move_up);
        move_button(cx, "▼", id, false, can_move_down);
        // The button that takes the effect out of the chain.
        let remove = Button::new(cx, |cx| Label::new(cx, "✕")).class("rack-remove");
        remove.on_press(move |cx| {
            cx.emit(ShellEvent::RemoveEffect(remove_row.clone()));
        });
    })
    .class("rack-row");
    if missing {
        // A plugin that is missing is marked as such, so the user knows that the
        // effect is not there.
        row.class("missing");
    }
}

/// One of the two buttons that move a slot up or down in the chain.
fn move_button(cx: &mut Context, label: &'static str, slot: SlotId, up: bool, enabled: bool) {
    let handle = Button::new(cx, move |cx| Label::new(cx, label)).class("rack-move");
    let handle = handle.disabled(!enabled);
    let handle = if enabled {
        handle
    } else {
        handle.class("shell-disabled")
    };
    handle.on_press(move |cx| {
        cx.emit(ShellEvent::MoveEffect { slot, up });
    });
}

/// The parameter panel of the selected slot.
///
/// A slot whose plugin is missing has no parameters at all, and a slot the engine cannot
/// answer for has none either: both say so instead of showing an empty panel.
fn parameters(cx: &mut Context, signals: Signals, ui: Ui) {
    Binding::new(cx, signals.rack_panel, move |cx| {
        let panel = signals.rack_panel.get();
        match panel {
            Some(panel) if panel.missing => {
                Label::new(cx, format!("Plugin missing: {}", panel.title)).class("rack-empty");
            }
            Some(panel) if panel.ids.is_empty() => {
                Label::new(cx, "No parameters").class("rack-empty");
            }
            Some(panel) => {
                build_panel(cx, &panel, &ui);
            }
            None => {
                Label::new(cx, "No parameters").class("rack-empty");
            }
        }
    });
}

/// The generic parameter panel of one slot.
fn build_panel(cx: &mut Context, panel: &RackPanel, ui: &Ui) {
    let params = ui.with_model(|model| model.effect_params.get(&panel.slot).cloned());
    let Some(params) = params else {
        Label::new(cx, "No parameters").class("rack-empty");
        return;
    };
    let io: Rc<dyn EffectIo> = Rc::new(ui.clone());
    let bindings = crate::rack::param_bindings(panel.slot, &params, &io);
    let (handle, issues) = param_panel(cx, &panel.title, bindings, handler());
    for issue in issues {
        tracing::warn!(
            param = %issue.param_id,
            reason = %issue.reason,
            "the rack could not build a control for a parameter"
        );
    }
    handle.class("rack-panel");
}

/// The one error handler of the rack.
fn handler() -> ErrorHandler {
    Rc::new(report)
}

/// Reports a binding failure.
///
/// The rack's refusals are the application's own (the engine said no), so they go to the
/// log; the window's status line belongs to the user.
fn report(failure: &BindingFailure) {
    tracing::warn!(
        ui.param = %failure.param_id,
        ui.widget = failure.widget,
        ui.phase = ?failure.phase,
        ui.error.type = %failure.error,
        "the rack could not follow the widget"
    );
}
