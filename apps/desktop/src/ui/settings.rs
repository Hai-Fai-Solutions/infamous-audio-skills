//! The settings screen: a modal panel over the shell.
//!
//! **The panel is inside the window**, not a second OS window (spec section 4): it is a
//! layer over the shell, with a scrim that dims the shell and takes its clicks while
//! the panel is open — the same pattern the plugin manager and the project panels use.
//!
//! The panel edits a **draft**: a copy of the settings the app runs with. The draft is
//! created when the screen opens and thrown away when it closes, so nothing reaches
//! the application until the user presses Apply.
//!
//! **The light/dark switch takes effect at once**: the theme is only a class on the
//! window's root, so the panel tells the window to switch it and the window does it
//! right away. The audio buffer, the audio device and the third-party switch are read
//! once, when the engine and the plugin catalogue are built, so they only take effect
//! at the next start — and the panel says which ones those are.
//!
//! The buttons hold no state of their own: they send an action to the window, which
//! owns the pump. A Vizia callback may not hold the `Ui` (it keeps an `Rc`), so the
//! window carries the action out.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use infamous_ui_kit::binding::{BindingError, ParamBinding, ParamMeta};
use infamous_ui_kit::gui;
use infamous_ui_kit::input::Controller;
use infamous_ui_kit::theme::ThemeId;
use infamous_ui_kit::value::Normalized;
use vizia::prelude::*;

use crate::settings_draft::{DraftBinding, DraftField, SettingsDraft};

use super::Screen;
use super::ShellEvent;
use super::state::{Signals, Ui};
use super::widgets::report;

/// Builds the settings screen: the scrim over the shell and the layer over the scrim.
///
/// The scrim and the layer are children of the window's root, so that the layer covers
/// the whole window and the panel is centred in it.
pub fn build(cx: &mut Context, signals: Signals, ui: Ui) {
    // The scrim: it dims the shell and takes its clicks while the panel is open.
    let open = Memo::new(move |_| signals.screen.get() == Screen::Settings);
    Element::new(cx)
        .size(Stretch(1.0))
        .position_type(PositionType::Absolute)
        .class("settings-scrim")
        .display(open);

    // The layer: it centres the panel over the window. It never takes a click itself
    // (only the panel does), so the shell stays usable while the panel is closed.
    gui::row(cx, move |cx| {
        gui::column(cx, move |cx| {
            // The panel is built when the screen says so and taken away when it does
            // not: an empty layer is nothing to click and nothing to see.
            Binding::new(cx, signals.screen, move |cx| {
                if signals.screen.get() == Screen::Settings {
                    panel(cx, signals, ui.clone());
                }
            });
        })
        .class("settings-layer-inner");
    })
    .class("settings-layer")
    .position_type(PositionType::Absolute);
}

/// The panel: the title, the sections, the note about the restart and the two buttons.
fn panel(cx: &mut Context, signals: Signals, ui: Ui) {
    // A fresh copy of the settings every time the screen opens: the panel always
    // starts on what the app really uses.
    let draft = ui.begin_settings();
    gui::column(cx, move |cx| {
        Label::new(cx, "Settings").class("settings-title");

        // The sections scroll: there are more of them than fit on a small window.
        ScrollView::new(cx, move |cx| {
            gui::column(cx, move |cx| {
                audio(cx, &draft);
                export(cx, &draft);
                plugins(cx, &draft);
                appearance(cx, &draft);
                projects(cx, signals);
            })
            .class("settings-sections");
        })
        .class("settings-scroll");

        // The settings that only take effect at the next start.
        footer(cx, signals);

        // The buttons.
        actions(cx);
    })
    .class("settings-panel")
    .pointer_events(PointerEvents::Auto);
}

/// The controller of one field of the draft, or `None` when the kit refuses the
/// parameter.
fn controller(field: DraftField, draft: &Rc<RefCell<SettingsDraft>>) -> Option<Controller> {
    match DraftBinding::new(field, draft.clone()) {
        Ok(binding) => Some(Controller::new(Rc::new(binding)).on_error(report)),
        Err(error) => {
            tracing::error!(%error, "a setting of the screen has no parameter");
            None
        }
    }
}

/// A selector over one field of the draft.
fn selector(cx: &mut Context, field: DraftField, draft: &Rc<RefCell<SettingsDraft>>) {
    let Some(controller) = controller(field, draft) else {
        return;
    };
    if let Err(error) = gui::Selector::new(cx, controller) {
        tracing::warn!(%error, "a selector of the settings could not be built");
    }
}

/// The audio section: the size of the buffer and the device.
fn audio(cx: &mut Context, draft: &Rc<RefCell<SettingsDraft>>) {
    let draft = draft.clone();
    gui::column(cx, move |cx| {
        Label::new(cx, "Audio").class("settings-section");
        selector(cx, DraftField::Buffer, &draft);

        // The name of the device is free text: an empty name means the system default.
        let device = draft
            .borrow()
            .settings()
            .audio
            .device
            .clone()
            .unwrap_or_default();
        Textbox::new(cx, device)
            .class("settings-field")
            .placeholder("System default")
            .on_edit(|cx, text| {
                cx.emit(ShellEvent::DeviceName(text));
            });
        Label::new(cx, "An empty name means the system default device.").class("settings-note");
    })
    .class("settings-section-box");
}

/// The export section: how an export is finalised and in which format.
fn export(cx: &mut Context, draft: &Rc<RefCell<SettingsDraft>>) {
    let draft = draft.clone();
    gui::column(cx, move |cx| {
        Label::new(cx, "Export").class("settings-section");
        selector(cx, DraftField::ExportMode, &draft);
        selector(cx, DraftField::ExportFormat, &draft);

        // The two sliders stand side by side: the panel is a dialog, not a page.
        gui::row(cx, move |cx| {
            if let Some(controller) = controller(DraftField::TargetLufs, &draft) {
                gui::labeled_slider(cx, controller, gui::SliderLabels::default());
            }
            if let Some(controller) = controller(DraftField::CeilingDb, &draft) {
                gui::labeled_slider(cx, controller, gui::SliderLabels::default());
            }
        })
        .class("settings-row");
    })
    .class("settings-section-box");
}

/// The plugins section: the third-party switch and the warning that belongs to it.
fn plugins(cx: &mut Context, draft: &Rc<RefCell<SettingsDraft>>) {
    let draft = draft.clone();
    gui::column(cx, move |cx| {
        Label::new(cx, "Plugins").class("settings-section");
        if let Some(controller) = controller(DraftField::ThirdParty, &draft) {
            gui::Toggle::new(cx, controller);
        }
        Label::new(
            cx,
            "Third-party plugins can crash the app. They are scanned in a separate process.",
        )
        .class("settings-note");
    })
    .class("settings-section-box");
}

/// The appearance section: the light theme.
///
/// The switch takes effect at once: the theme is a class on the window's root, and the
/// window switches it as soon as the switch is flipped.
fn appearance(cx: &mut Context, draft: &Rc<RefCell<SettingsDraft>>) {
    let draft = draft.clone();
    let light = Signal::new(draft.borrow().settings().ui.light_theme);
    // The theme the window showed when the panel was built: the panel must not switch
    // it when it is only being built.
    let shown = Rc::new(Cell::new(light.get()));
    gui::column(cx, move |cx| {
        Label::new(cx, "Appearance").class("settings-section");
        match DraftBinding::new(DraftField::LightTheme, draft.clone()) {
            Ok(inner) => {
                let binding = Rc::new(ThemeBinding { inner, light });
                let controller = Controller::new(binding).on_error(report);
                gui::Toggle::new(cx, controller);
            }
            Err(error) => {
                tracing::error!(%error, "the light theme has no parameter");
            }
        }
        // The window's root carries the class of the theme, so the window switches the
        // theme as soon as the switch is flipped.
        Binding::new(cx, light, move |cx| {
            let on = light.get();
            if shown.replace(on) != on {
                cx.emit(gui::ThemeEvent::Select(if on {
                    ThemeId::Light
                } else {
                    ThemeId::Dark
                }));
            }
        });
    })
    .class("settings-section-box");
}

/// The projects section: where the new and open dialogs start.
fn projects(cx: &mut Context, signals: Signals) {
    gui::column(cx, move |cx| {
        Label::new(cx, "Projects").class("settings-section");
        gui::row(cx, move |cx| {
            Button::new(cx, |cx| Label::new(cx, "Choose folder…"))
                .class("settings-button")
                .on_press(|cx| {
                    cx.emit(ShellEvent::ChooseProjectsFolder);
                });
            Binding::new(cx, signals.settings, move |cx| {
                let dir = signals.settings.get().projects_dir;
                let text = dir.map_or_else(
                    || "the home folder".to_owned(),
                    |path| path.display().to_string(),
                );
                Label::new(cx, text).class("settings-path");
            });
        })
        .class("settings-row");
    })
    .class("settings-section-box");
}

/// The note about the settings that only take effect at the next start.
fn footer(cx: &mut Context, signals: Signals) {
    Binding::new(cx, signals.settings, move |cx| {
        let notice = signals.settings.get().restart_notice;
        if !notice.is_empty() {
            Label::new(cx, notice).class("settings-restart");
        }
    });
}

/// The two buttons: Apply and Cancel.
fn actions(cx: &mut Context) {
    gui::row(cx, move |cx| {
        Button::new(cx, |cx| Label::new(cx, "Apply"))
            .class("settings-button")
            .on_press(|cx| {
                cx.emit(ShellEvent::ApplySettings);
            });
        Button::new(cx, |cx| Label::new(cx, "Cancel"))
            .class("settings-button")
            .on_press(|cx| {
                cx.emit(ShellEvent::CancelSettings);
            });
    })
    .class("settings-actions");
}

/// The light-theme switch: it edits the draft like every other field and tells the
/// window to switch the theme at once.
struct ThemeBinding {
    /// The binding of the draft's field.
    inner: DraftBinding,
    /// The theme the window shows: the light one or the dark one.
    light: Signal<bool>,
}

impl ParamBinding for ThemeBinding {
    fn meta(&self) -> &ParamMeta {
        self.inner.meta()
    }

    fn normalized(&self) -> Normalized {
        self.inner.normalized()
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        self.inner.begin_gesture()
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        self.inner.set_normalized(value)?;
        // The window watches the signal and switches the theme.
        self.light.set(value.get() >= 0.5);
        Ok(())
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        self.inner.end_gesture()
    }
}
