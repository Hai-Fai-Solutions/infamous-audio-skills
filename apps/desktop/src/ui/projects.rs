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

use infamous_ui_kit::gui;
use vizia::prelude::*;

use crate::flows::UnsavedChoice;

use super::Screen;
use super::ShellEvent;
use super::state::Signals;
use super::widgets::rate_selector;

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
        Screen::NewProject | Screen::OpenProject | Screen::ConfirmUnsaved | Screen::Recovery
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
        rate_selector(cx, signals.draft_rate);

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
