//! The plugin manager: a modal panel over the shell.
//!
//! **The panel is inside the window**, not a second OS window (spec section 4): it is a
//! layer over the shell, with a scrim that dims the shell and takes its clicks while
//! the panel is open.
//!
//! The buttons hold no state of their own: they send an action to the window, which
//! owns the pump, exactly like the toolbar's buttons do. A Vizia callback may not hold
//! the `Ui` (it keeps an `Rc`), so the window carries the action out.
//!
//! The rows are **rebuilt** when the model says something new, not on every tick: the
//! heartbeat writes them into a signal only when they really changed. The buttons of a
//! row are rebuilt when the confirmation changes, so that the button that waits for a
//! second click can turn into "Really uninstall?".

use infamous_domain::PluginId;
use infamous_ui_kit::gui;
use vizia::prelude::*;

use crate::plugin_rows::{PluginAction, PluginConfirm, PluginRow};

use super::Screen;
use super::ShellEvent;
use super::state::Signals;

/// Builds the plugin manager: the scrim over the shell and the layer over the scrim.
///
/// The scrim and the layer are children of the window's root, so that the layer covers
/// the whole window and the panel is centred in it.
pub fn build(cx: &mut Context, signals: Signals) {
    // The scrim: it dims the shell and takes its clicks while the panel is open.
    let open = Memo::new(move |_| signals.screen.get() == Screen::Plugins);
    Element::new(cx)
        .size(Stretch(1.0))
        .position_type(PositionType::Absolute)
        .class("plugin-scrim")
        .display(open);

    // The layer: it centres the panel over the window. It never takes a click itself
    // (only the panel does), so the shell stays usable while the panel is closed.
    gui::row(cx, move |cx| {
        gui::column(cx, move |cx| {
            // The panel is built when the screen says so and taken away when it does
            // not: an empty layer is nothing to click and nothing to see.
            Binding::new(cx, signals.screen, move |cx| {
                if signals.screen.get() == Screen::Plugins {
                    panel(cx, signals);
                }
            });
        })
        .class("plugin-layer-inner");
    })
    .class("plugin-layer")
    .position_type(PositionType::Absolute);
}

/// The panel: the header with its buttons, the rows and the note about third-party
/// plugins.
fn panel(cx: &mut Context, signals: Signals) {
    gui::column(cx, move |cx| {
        header(cx);
        rows(cx, signals);
        footer(cx, signals);
    })
    .class("plugin-panel")
    .pointer_events(PointerEvents::Auto);
}

/// The header: the name of the screen, the button that looks at the plugin folders
/// again and the button that closes the panel.
fn header(cx: &mut Context) {
    gui::row(cx, move |cx| {
        Label::new(cx, "Plugins").class("plugin-title");
        gui::spacer(cx);
        Button::new(cx, |cx| Label::new(cx, "Rescan"))
            .class("plugin-button")
            .on_press(|cx| {
                cx.emit(ShellEvent::RescanPlugins);
            });
        Button::new(cx, |cx| Label::new(cx, "Close"))
            .class("plugin-button")
            .on_press(|cx| {
                cx.emit(ShellEvent::CloseScreen);
            });
    })
    .class("plugin-header");
}

/// The rows: one per plugin the catalog knows.
fn rows(cx: &mut Context, signals: Signals) {
    Binding::new(cx, signals.plugin_rows, move |cx| {
        let rows = signals.plugin_rows.get();
        if rows.is_empty() {
            Label::new(cx, "No plugins found.").class("plugin-empty");
            return;
        }
        gui::column(cx, move |cx| {
            for row in &rows {
                row_view(cx, row.clone(), signals);
            }
        })
        .class("plugin-rows");
    });
}

/// One row: the plugin, what is known about it, where it is in its life cycle and the
/// buttons its state allows.
fn row_view(cx: &mut Context, row: PluginRow, signals: Signals) {
    let id = row.id.clone();
    let name = row.name.clone();
    let meta = format!("{} {} · {}", row.vendor, row.version, row.origin_label);
    let status = row.status_text.clone();
    let reason = row.reason.clone();
    let actions = row.actions.clone();

    gui::row(cx, move |cx| {
        // What the plugin is.
        let name = name.clone();
        let meta = meta.clone();
        gui::column(cx, move |cx| {
            Label::new(cx, name.clone()).class("plugin-name");
            Label::new(cx, meta.clone()).class("plugin-meta");
        })
        .class("plugin-identity");
        // Where it is in its life cycle, and why it is broken when it is.
        let status = status.clone();
        let reason = reason.clone();
        gui::column(cx, move |cx| {
            Label::new(cx, status.clone()).class("plugin-status");
            if let Some(reason) = reason.clone() {
                Label::new(cx, reason).class("error");
            }
        })
        .class("plugin-state");
        gui::spacer(cx);
        // The buttons, and what the user is told when one of them waits for a second
        // click.
        let id = id.clone();
        let actions = actions.clone();
        Binding::new(cx, signals.plugin_confirm, move |cx| {
            let pending = signals.plugin_confirm.get();
            let id = id.clone();
            let actions = actions.clone();
            let for_buttons = pending.clone();
            let for_message = id.clone();
            gui::column(cx, move |cx| {
                gui::row(cx, move |cx| {
                    for action in &actions {
                        action_button(cx, id.clone(), *action, for_buttons.clone());
                    }
                })
                .class("plugin-actions");
                if let Some(pending) = &pending
                    && pending.id == for_message
                    && pending.action == PluginAction::Uninstall
                {
                    Label::new(cx, pending.message.clone()).class("plugin-confirm");
                }
            })
            .class("plugin-buttons");
        });
    })
    .class("plugin-row");
}

/// One button of a row.
///
/// The button that waits for a second click says so, and the user is told what the
/// click would do before it does it.
fn action_button(
    cx: &mut Context,
    id: PluginId,
    action: PluginAction,
    pending: Option<PluginConfirm>,
) {
    let waiting = pending.is_some_and(|pending| pending.id == id && pending.action == action);
    let label = if waiting {
        "Really uninstall?"
    } else {
        action.label()
    };
    let handle = Button::new(cx, move |cx| Label::new(cx, label)).class("plugin-button");
    let handle = if waiting {
        handle.class("plugin-waiting")
    } else {
        handle
    };
    handle.on_press(move |cx| {
        cx.emit(ShellEvent::PluginAction(id.clone(), action));
    });
}

/// The note about third-party plugins.
///
/// It is only there when the setting allows third-party plugins at all: the catalog
/// only lists them then, so the note is only true then too.
fn footer(cx: &mut Context, signals: Signals) {
    Binding::new(cx, signals.allow_third_party, move |cx| {
        if signals.allow_third_party.get() {
            Label::new(
                cx,
                "Third-party plugins can crash the app; they are scanned in a separate process.",
            )
            .class("plugin-footer");
        }
    });
}
