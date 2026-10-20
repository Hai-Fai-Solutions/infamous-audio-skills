//! The import of an old project and the report of the last import.
//!
//! **The panels are inside the window**, not separate OS windows (spec section 4): they
//! are layers over the shell, with a scrim that dims the shell and takes its clicks while
//! a panel is open — the same pattern the project panels and the plugin manager use.
//!
//! The panels hold no state of their own: they read the signals and send an action to the
//! window, which owns the pump. A Vizia callback may not hold the `Ui` (it keeps an
//! `Rc`), so the window carries the action out.
//!
//! The rules behind the panel — what the import command is, what the report says — live
//! in [`crate::legacy`], where they are tested without a window.

use infamous_ui_kit::gui;
use vizia::prelude::*;

use super::Screen;
use super::ShellEvent;
use super::state::Signals;
use super::widgets::rate_selector;

/// Builds the legacy panels: the scrim over the shell and the layer over the scrim.
///
/// The scrim and the layer are children of the window's root, so that the layer covers
/// the whole window and the panel is centred in it.
pub fn build(cx: &mut Context, signals: Signals) {
    // The scrim: it dims the shell and takes its clicks while a panel is open.
    let open = Memo::new(move |_| owns(signals.screen.get()));
    Element::new(cx)
        .size(Stretch(1.0))
        .position_type(PositionType::Absolute)
        .class("legacy-scrim")
        .display(open);

    // The layer: it centres the panel over the window. It never takes a click itself
    // (only the panel does), so the shell stays usable while no panel is open.
    gui::row(cx, move |cx| {
        gui::column(cx, move |cx| {
            // The panel is built when the screen says so and taken away when it does
            // not: an empty layer is nothing to click and nothing to see.
            Binding::new(cx, signals.screen, move |cx| match signals.screen.get() {
                Screen::Legacy => import(cx, signals),
                Screen::Report => report(cx, signals),
                _ => {}
            });
        })
        .class("legacy-layer-inner");
    })
    .class("legacy-layer")
    .position_type(PositionType::Absolute);
}

/// Whether the screen is one of this module's panels.
fn owns(screen: Screen) -> bool {
    matches!(screen, Screen::Legacy | Screen::Report)
}

/// The import panel: the old project, the destination, the rate and the two buttons.
fn import(cx: &mut Context, signals: Signals) {
    gui::column(cx, move |cx| {
        Label::new(cx, "Import an old project").class("legacy-title");
        Label::new(
            cx,
            "The old project is only read; nothing in it is changed.",
        )
        .class("legacy-note");

        // The old project that is read.
        gui::row(cx, move |cx| {
            Button::new(cx, |cx| Label::new(cx, "Choose old project…"))
                .class("legacy-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::ChooseLegacySource);
                });
            Binding::new(cx, signals.legacy_source, move |cx| {
                let source = signals.legacy_source.get();
                let text = source.map_or_else(
                    || "no folder yet".to_owned(),
                    |path| path.display().to_string(),
                );
                Label::new(cx, text).class("legacy-path");
            });
        })
        .class("legacy-row");

        // The folder the new project is created in.
        gui::row(cx, move |cx| {
            Button::new(cx, |cx| {
                Label::new(cx, "Choose where to save the new project…")
            })
            .class("legacy-button")
            .on_press(|cx| {
                cx.emit(ShellEvent::ChooseLegacyParent);
            });
            Binding::new(cx, signals.legacy_parent, move |cx| {
                let parent = signals.legacy_parent.get();
                let text = parent.map_or_else(
                    || "no folder yet".to_owned(),
                    |path| path.display().to_string(),
                );
                Label::new(cx, text).class("legacy-path");
            });
        })
        .class("legacy-row");

        // The sample rate of the new project.
        rate_selector(cx, signals.legacy_rate);

        // The message of the last refusal (a folder that is not an old project, a
        // choice that is missing).
        Binding::new(cx, signals.form_error, move |cx| {
            let error = signals.form_error.get();
            if !error.is_empty() {
                Label::new(cx, error).class("error");
            }
        });

        // The buttons.
        gui::row(cx, move |cx| {
            Button::new(cx, |cx| Label::new(cx, "Import"))
                .class("legacy-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::ImportLegacy);
                });
            Button::new(cx, |cx| Label::new(cx, "Cancel"))
                .class("legacy-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::CloseScreen);
                });
        })
        .class("legacy-actions");
    })
    .class("legacy-panel");
}

/// The report of the last import: the summary on top and every line of it below.
fn report(cx: &mut Context, signals: Signals) {
    gui::column(cx, move |cx| {
        Label::new(cx, "Import report").class("legacy-title");

        Binding::new(cx, signals.legacy_report, move |cx| {
            let Some(view) = signals.legacy_report.get() else {
                Label::new(cx, "There is no report.").class("legacy-note");
                return;
            };
            Label::new(cx, view.source.display().to_string()).class("legacy-path");
            Label::new(cx, view.summary.clone()).class("legacy-report-summary");
            let lines = view.lines.clone();
            ScrollView::new(cx, move |cx| {
                gui::column(cx, move |cx| {
                    for line in &lines {
                        if line.carried {
                            Label::new(cx, line.text.clone()).class("ok");
                        } else {
                            Label::new(cx, line.text.clone()).class("dim");
                        }
                    }
                })
                .class("legacy-report-list");
            })
            .class("legacy-report-scroll");
        });

        gui::row(cx, move |cx| {
            Button::new(cx, |cx| Label::new(cx, "Close"))
                .class("legacy-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::DismissLegacyReport);
                });
        })
        .class("legacy-actions");
    })
    .class("legacy-panel");
}
