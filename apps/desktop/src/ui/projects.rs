//! The project panels: new, open, the unsaved-changes question and the recovery offer.
//!
//! **The panels are inside the window**, not separate OS windows (spec section 4): they
//! are layers over the shell, with a scrim that dims the shell and takes its clicks while
//! a panel is open — the same pattern the plugin manager uses.
//!
//! The panels hold no state of their own: they read the signals and send an action to the
//! window, which owns the pump. A Vizia callback may not hold the `Ui` (it keeps an
//! `Rc`), so the window carries the action out.
//!
//! The rules behind the panels — the name of a project, the guard in front of everything
//! that would throw unsaved work away, the recent list, the import and the export — live in
//! [`crate::flows`], where they are tested without a window.

use std::path::PathBuf;
use std::rc::Rc;

use infamous_ui_kit::binding::{BindingError, ParamBinding, ParamMeta};
use infamous_ui_kit::gui;
use infamous_ui_kit::input::Controller;
use infamous_ui_kit::value::Normalized;
use vizia::prelude::*;

use crate::flows::{RATES, UnsavedChoice};

use super::Screen;
use super::ShellEvent;
use super::state::Signals;

/// Builds the project panels: the scrim over the shell and the layer over the scrim.
///
/// The scrim and the layer are children of the window's root, so that the layer covers
/// the whole window and the panel is centred in it.
pub fn build(cx: &mut Context, signals: Signals) {
    // The scrim: it dims the shell and takes its clicks while a panel is open.
    let open = Memo::new(move |_| owns(signals.screen.get()));
    Element::new(cx)
        .size(Stretch(1.0))
        .position_type(PositionType::Absolute)
        .class("project-scrim")
        .display(open);

    // The layer: it centres the panel over the window. It never takes a click itself
    // (only the panel does), so the shell stays usable while no panel is open.
    gui::row(cx, move |cx| {
        gui::column(cx, move |cx| {
            // The panel is built when the screen says so and taken away when it does
            // not: an empty layer is nothing to click and nothing to see.
            Binding::new(cx, signals.screen, move |cx| match signals.screen.get() {
                Screen::NewProject => new_project(cx, signals),
                Screen::OpenProject => open_project(cx, signals),
                Screen::ConfirmUnsaved => confirm_unsaved(cx),
                Screen::Recovery => recovery(cx),
                Screen::Legacy => legacy(cx),
                _ => {}
            });
        })
        .class("project-layer-inner");
    })
    .class("project-layer")
    .position_type(PositionType::Absolute);
}

/// Whether the screen is one of this module's panels.
fn owns(screen: Screen) -> bool {
    matches!(
        screen,
        Screen::NewProject
            | Screen::OpenProject
            | Screen::ConfirmUnsaved
            | Screen::Recovery
            | Screen::Legacy
    )
}

/// The New-project panel: the name, the folder, the sample rate and the two buttons.
fn new_project(cx: &mut Context, signals: Signals) {
    gui::column(cx, move |cx| {
        Label::new(cx, "New project").class("project-title");

        // The name. The textbox follows the signal, and every edit tells the window what
        // the name is now, so the message under the field is live.
        Textbox::new(cx, signals.draft_name)
            .class("project-field")
            .placeholder("Project name")
            .on_edit(|cx, text| {
                cx.emit(ShellEvent::DraftName(text));
            });

        // The live message under the name field.
        Binding::new(cx, signals.name_error, move |cx| {
            let error = signals.name_error.get();
            if !error.is_empty() {
                Label::new(cx, error).class("error");
            }
        });

        // The folder the project folder is created in.
        gui::row(cx, move |cx| {
            Button::new(cx, |cx| Label::new(cx, "Choose folder…"))
                .class("project-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::ChooseProjectFolder);
                });
            Binding::new(cx, signals.draft_parent, move |cx| {
                let parent = signals.draft_parent.get();
                let text = parent.map_or_else(
                    || "no folder yet".to_owned(),
                    |path| path.display().to_string(),
                );
                Label::new(cx, text).class("project-path");
            });
        })
        .class("project-row");

        // The sample rate.
        rate_selector(cx, signals);

        // The message of the last refusal (a name that is not valid, a folder that is
        // already taken).
        Binding::new(cx, signals.form_error, move |cx| {
            let error = signals.form_error.get();
            if !error.is_empty() {
                Label::new(cx, error).class("error");
            }
        });

        // The buttons.
        gui::row(cx, move |cx| {
            Button::new(cx, |cx| Label::new(cx, "Create"))
                .class("project-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::CreateProject);
                });
            Button::new(cx, |cx| Label::new(cx, "Cancel"))
                .class("project-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::CloseScreen);
                });
        })
        .class("project-actions");
    })
    .class("project-panel");
}

/// The Open-project panel: the folder chooser, the recent list and the read-only offer.
fn open_project(cx: &mut Context, signals: Signals) {
    gui::column(cx, move |cx| {
        Label::new(cx, "Open project").class("project-title");

        gui::row(cx, move |cx| {
            Button::new(cx, |cx| Label::new(cx, "Choose folder…"))
                .class("project-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::ChooseProjectToOpen);
                });
        })
        .class("project-row");

        // The recent projects. One whose folder is gone is dimmed and cannot be clicked.
        Binding::new(cx, signals.recents, move |cx| {
            let recents = signals.recents.get();
            if recents.is_empty() {
                Label::new(cx, "No recent projects.").class("project-empty");
                return;
            }
            gui::column(cx, move |cx| {
                for path in &recents {
                    recent_row(cx, path.clone());
                }
            })
            .class("project-recents");
        });

        // The offer of a project that another instance holds open.
        Binding::new(cx, signals.locked, move |cx| {
            if signals.locked.get().is_none() {
                return;
            }
            gui::column(cx, move |cx| {
                Label::new(cx, "This project is open in another instance.").class("project-note");
                gui::row(cx, move |cx| {
                    Button::new(cx, |cx| Label::new(cx, "Open read-only"))
                        .class("project-button")
                        .on_press(|cx| {
                            cx.emit(ShellEvent::OpenReadOnly);
                        });
                    Button::new(cx, |cx| Label::new(cx, "Cancel"))
                        .class("project-button")
                        .on_press(|cx| {
                            cx.emit(ShellEvent::DismissReadOnly);
                        });
                })
                .class("project-actions");
            })
            .class("project-offer");
        });

        gui::row(cx, move |cx| {
            Button::new(cx, |cx| Label::new(cx, "Close"))
                .class("project-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::CloseScreen);
                });
        })
        .class("project-actions");
    })
    .class("project-panel");
}

/// One entry of the recent list.
fn recent_row(cx: &mut Context, path: PathBuf) {
    let exists = path.exists();
    let label = path.display().to_string();
    let handle = Button::new(cx, move |cx| Label::new(cx, label.clone())).class("project-recent");
    let handle = if exists {
        handle
    } else {
        // The folder is gone: the entry is shown, but it cannot be opened.
        handle.class("project-missing").disabled(true)
    };
    if exists {
        handle.on_press(move |cx| {
            cx.emit(ShellEvent::OpenProject(path.clone()));
        });
    }
}

/// The question in front of everything that would throw unsaved work away.
fn confirm_unsaved(cx: &mut Context) {
    gui::column(cx, move |cx| {
        Label::new(cx, "You have unsaved changes.").class("project-title");
        Label::new(cx, "Save them, throw them away, or stay?").class("project-note");
        gui::row(cx, move |cx| {
            Button::new(cx, |cx| Label::new(cx, "Save"))
                .class("project-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::UnsavedChoice(UnsavedChoice::Save));
                });
            Button::new(cx, |cx| Label::new(cx, "Discard"))
                .class("project-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::UnsavedChoice(UnsavedChoice::Discard));
                });
            Button::new(cx, |cx| Label::new(cx, "Cancel"))
                .class("project-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::UnsavedChoice(UnsavedChoice::Cancel));
                });
        })
        .class("project-actions");
    })
    .class("project-panel");
}

/// The offer of an autosave that is newer than the stored project.
fn recovery(cx: &mut Context) {
    gui::column(cx, move |cx| {
        Label::new(cx, "Unsaved work from a previous session was found.").class("project-note");
        gui::row(cx, move |cx| {
            Button::new(cx, |cx| Label::new(cx, "Recover"))
                .class("project-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::Recover);
                });
            Button::new(cx, |cx| Label::new(cx, "Keep saved version"))
                .class("project-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::KeepSavedVersion);
                });
        })
        .class("project-actions");
    })
    .class("project-panel");
}

/// The import of an old project.
///
/// The panel itself belongs to the task that brings the old-project import; the guard in
/// front of it (the unsaved changes) is already in place.
fn legacy(cx: &mut Context) {
    gui::column(cx, move |cx| {
        Label::new(cx, "Import an old project").class("project-title");
        Label::new(cx, "The import of an old project is not available yet.").class("project-note");
        gui::row(cx, move |cx| {
            Button::new(cx, |cx| Label::new(cx, "Close"))
                .class("project-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::CloseScreen);
                });
        })
        .class("project-actions");
    })
    .class("project-panel");
}

/// The sample rate of the new project.
///
/// The three rates are a choice, so the ui-kit's selector shows them as three segments.
/// The binding is the draft's own rate index: the selector writes it, and the window reads
/// it when the project is created.
fn rate_selector(cx: &mut Context, signals: Signals) {
    let labels: Vec<String> = RATES.iter().copied().map(rate_label).collect();
    let count = labels.len();
    let Ok(meta) = ParamMeta::choice("rate", "Sample rate", labels, 1) else {
        tracing::error!("the sample rate is not a choice of options");
        return;
    };
    let binding = Rc::new(RateBinding {
        meta,
        count,
        index: signals.draft_rate,
    });
    let controller = Controller::new(binding).on_error(report);
    if let Err(error) = gui::Selector::new(cx, controller) {
        tracing::warn!(%error, "the sample rate selector could not be built");
    }
}

/// The label of a sample rate: "44.1 kHz", "48 kHz", "96 kHz".
fn rate_label(rate: u32) -> String {
    let khz = f64::from(rate) / 1000.0;
    if khz.fract() == 0.0 {
        format!("{khz:.0} kHz")
    } else {
        format!("{khz:.1} kHz")
    }
}

/// The sample rate of the new project, as a parameter the ui-kit's selector can drive.
///
/// The normalised value of option `i` is `i / (len - 1)`, exactly what the ui-kit's
/// selector expects.
struct RateBinding {
    /// The parameter the selector shows.
    meta: ParamMeta,
    /// How many rates there are.
    count: usize,
    /// The chosen rate, as the index of the rate.
    index: Signal<usize>,
}

impl ParamBinding for RateBinding {
    fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    fn normalized(&self) -> Normalized {
        let last = (self.count - 1) as f32;
        Normalized::new(self.index.get() as f32 / last)
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        let last = (self.count - 1) as f32;
        let index = (value.get() * last).round() as usize;
        self.index.set(index.min(self.count - 1));
        Ok(())
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }
}

/// Reports a binding failure of the project panels.
fn report(failure: &infamous_ui_kit::binding::BindingFailure) {
    tracing::warn!(
        ui.param = %failure.param_id,
        ui.widget = failure.widget,
        ui.phase = ?failure.phase,
        ui.error.type = %failure.error,
        "the project panel could not follow the widget"
    );
}
