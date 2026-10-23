//! The region export dialog: a modal panel over the shell (spec section 6).
//!
//! The dialog holds a **draft** — kind, repetitions, format — that starts from the
//! region and the export settings when the strip's `Export…` opens it. The buttons
//! send what the draft says to the window's root, exactly like the other screens: the
//! panel holds no app handle, and the mode, the loudness target and the ceiling come
//! from the export settings when the command is built.

use std::rc::Rc;

use infamous_application::RegionExportKind;
use infamous_domain::{ExportFormat, RegionId};
use infamous_ui_kit::binding::{BindingError, ParamBinding, ParamMeta};
use infamous_ui_kit::gui;
use infamous_ui_kit::input::Controller;
use infamous_ui_kit::value::Normalized;
use vizia::prelude::*;

use crate::region_strip::{RegionExportDraft, step_repetitions};

use super::Screen;
use super::ShellEvent;
use super::state::Signals;

/// Builds the dialog: the scrim over the shell and the layer over the scrim.
///
/// The scrim and the layer are children of the window's root, so that the layer
/// covers the whole window and the panel is centred in it.
pub fn build(cx: &mut Context, signals: Signals) {
    super::widgets::scrim(cx, signals, |screen| screen == Screen::RegionExport)
        .class("region-export-scrim");

    // The layer: it centres the panel over the window. It never takes a click itself
    // (only the panel does), so the shell stays usable while the dialog is closed.
    gui::row(cx, move |cx| {
        gui::column(cx, move |cx| {
            // The panel is built when the screen says so and taken away when it does
            // not: an empty layer is nothing to click and nothing to see. The draft
            // was written before the screen, so it is here when the panel opens.
            Binding::new(cx, signals.screen, move |cx| {
                if signals.screen.get() == Screen::RegionExport
                    && let Some(draft) = signals.region_export.get()
                {
                    panel(cx, draft);
                }
            });
        })
        .class("region-export-layer-inner");
    })
    .class("region-export-layer")
    .position_type(PositionType::Absolute);
}

/// The panel: the title, the kind, the repetitions, the format, the note about the
/// rest of the settings and the two buttons.
fn panel(cx: &mut Context, draft: RegionExportDraft) {
    // The draft's three choices live in signals of their own: the selectors and the
    // stepper write them, and the Export button reads them back. The panel is built
    // every time the screen opens, so they always start on the draft.
    let kind: Signal<RegionExportKind> = Signal::new(draft.kind);
    let repetitions: Signal<u8> = Signal::new(draft.repetitions);
    let format: Signal<ExportFormat> = Signal::new(draft.format);
    let region = draft.region;
    gui::column(cx, move |cx| {
        Label::new(cx, "Export region").class("region-export-title");
        kind_selector(cx, kind);
        repetitions_row(cx, repetitions);
        format_selector(cx, format);
        Label::new(
            cx,
            "Mode, loudness target and ceiling come from the export settings.",
        )
        .class("region-export-note");
        actions(cx, region, kind, repetitions, format);
    })
    .class("region-export-panel")
    .pointer_events(PointerEvents::Auto);
}

/// The kind selector (Mixdown | Stems) as the ui-kit's segmented choice over the
/// draft's own signal — the same shape the settings screen's selectors take (its
/// sample-rate binding maps a choice the same way).
fn kind_selector(cx: &mut Context, kind: Signal<RegionExportKind>) {
    let default = if kind.get() == RegionExportKind::Stems {
        1
    } else {
        0
    };
    let Ok(meta) = ParamMeta::choice(
        "region-export-kind",
        "Kind",
        vec!["Mixdown".to_owned(), "Stems".to_owned()],
        default,
    ) else {
        tracing::warn!("the export kind is not a choice of two options");
        return;
    };
    let binding = Rc::new(KindBinding { meta, kind });
    let controller = Controller::new(binding).on_error(super::widgets::report);
    if let Err(error) = gui::Selector::new(cx, controller) {
        tracing::warn!(%error, "the kind selector of the export dialog could not be built");
    }
}

/// The file-format selector (32-bit float | 24-bit PCM) over the draft's signal.
fn format_selector(cx: &mut Context, format: Signal<ExportFormat>) {
    let default = if format.get() == ExportFormat::Pcm24 {
        1
    } else {
        0
    };
    let Ok(meta) = ParamMeta::choice(
        "region-export-format",
        "Format",
        vec!["32-bit float".to_owned(), "24-bit PCM".to_owned()],
        default,
    ) else {
        tracing::warn!("the export format is not a choice of two options");
        return;
    };
    let binding = Rc::new(FormatBinding { meta, format });
    let controller = Controller::new(binding).on_error(super::widgets::report);
    if let Err(error) = gui::Selector::new(cx, controller) {
        tracing::warn!(%error, "the format selector of the export dialog could not be built");
    }
}

/// The repetitions stepper: `−`, the current count and `+`, always 1…16 (the clamp
/// itself is [`step_repetitions`], headless).
fn repetitions_row(cx: &mut Context, repetitions: Signal<u8>) {
    HStack::new(cx, move |cx| {
        Label::new(cx, "Repetitions").class("region-export-label");
        Button::new(cx, |cx| Label::new(cx, "−"))
            .class("region-export-step")
            .on_press(move |_cx| {
                repetitions.set(step_repetitions(repetitions.get(), false));
            });
        Binding::new(cx, repetitions, move |cx| {
            Label::new(cx, repetitions.get().to_string()).class("region-export-value");
        });
        Button::new(cx, |cx| Label::new(cx, "+"))
            .class("region-export-step")
            .on_press(move |_cx| {
                repetitions.set(step_repetitions(repetitions.get(), true));
            });
    })
    .class("region-export-repetitions");
}

/// Cancel and Export: the draft the dialog built goes out as one message; the window
/// runs it with the export settings and closes the screen.
fn actions(
    cx: &mut Context,
    region: RegionId,
    kind: Signal<RegionExportKind>,
    repetitions: Signal<u8>,
    format: Signal<ExportFormat>,
) {
    gui::row(cx, move |cx| {
        Button::new(cx, |cx| Label::new(cx, "Cancel"))
            .class("region-export-cancel")
            .on_press(|cx| {
                cx.emit(ShellEvent::CloseScreen);
            });
        Button::new(cx, |cx| Label::new(cx, "Export"))
            .class("region-export-primary")
            .on_press(move |cx| {
                cx.emit(ShellEvent::ExportRegion(RegionExportDraft {
                    region,
                    kind: kind.get(),
                    repetitions: repetitions.get(),
                    format: format.get(),
                }));
            });
    })
    .class("region-export-actions");
}

/// The export kind as the parameter the ui-kit's segmented selector drives: the
/// choice spans `0…1`, so the two options are the two halves of the range (the same
/// mapping [`super::widgets::RateBinding`] uses for the sample rates).
struct KindBinding {
    /// What the selector shows.
    meta: ParamMeta,
    /// The draft's kind, written by the selector and read back by Export.
    kind: Signal<RegionExportKind>,
}

impl ParamBinding for KindBinding {
    fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    fn normalized(&self) -> Normalized {
        let index = if self.kind.get() == RegionExportKind::Stems {
            1
        } else {
            0
        };
        Normalized::new(index as f32)
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        self.kind.set(if value.get() >= 0.5 {
            RegionExportKind::Stems
        } else {
            RegionExportKind::Mixdown
        });
        Ok(())
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }
}

/// The file format as the parameter the ui-kit's segmented selector drives; the
/// mapping is the one of [`KindBinding`].
struct FormatBinding {
    /// What the selector shows.
    meta: ParamMeta,
    /// The draft's format, written by the selector and read back by Export.
    format: Signal<ExportFormat>,
}

impl ParamBinding for FormatBinding {
    fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    fn normalized(&self) -> Normalized {
        let index = if self.format.get() == ExportFormat::Pcm24 {
            1
        } else {
            0
        };
        Normalized::new(index as f32)
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        self.format.set(if value.get() >= 0.5 {
            ExportFormat::Pcm24
        } else {
            ExportFormat::Float32
        });
        Ok(())
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }
}

#[cfg(all(test, feature = "gui-tests"))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::cell::RefCell;
    use std::rc::Rc;

    use infamous_ui_kit::gui::testing::Harness;

    use super::*;

    /// Records the shell events the views send.
    struct Recorder {
        /// What was sent, in order.
        seen: Rc<RefCell<Vec<ShellEvent>>>,
    }

    impl Model for Recorder {
        fn event(&mut self, _cx: &mut EventContext, event: &mut Event) {
            event.map(|shell_event: &ShellEvent, _| {
                self.seen.borrow_mut().push(shell_event.clone());
            });
        }
    }

    /// A draft as the strip opens it: region 3, a mixdown, one repetition, 32-bit
    /// float.
    fn a_draft() -> RegionExportDraft {
        RegionExportDraft {
            region: infamous_domain::RegionId(3),
            kind: RegionExportKind::Mixdown,
            repetitions: 1,
            format: ExportFormat::Float32,
        }
    }

    /// The dialog over `draft`, with the screen open; the events it sends come back
    /// for the assertions.
    fn dialog(
        harness: &mut Harness,
        draft: RegionExportDraft,
    ) -> (Entity, Rc<RefCell<Vec<ShellEvent>>>) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let recorder = Recorder {
            seen: Rc::clone(&seen),
        };
        let signals = Signals::new();
        signals.screen.set(Screen::RegionExport);
        signals.region_export.set(Some(draft));
        harness.cx().with_current(Entity::root(), |cx| {
            recorder.build(cx);
            build(cx, signals);
        });
        (Entity::root(), seen)
    }

    /// Every entity in the subtree of `entity` that carries `class`.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }

    /// Presses one view of `class` — the `which`-th of them — laid out at `x0` so
    /// that the view under the cursor is really that one.
    fn press(harness: &mut Harness, entity: Entity, class: &str, which: usize, x0: f32) {
        let targets = with_class(harness, entity, class);
        assert!(
            targets.len() > which,
            "the dialog has {class} number {which}: {} of them",
            targets.len()
        );
        harness.set_bounds(
            targets[which],
            BoundingBox::from_min_max(x0, 0.0, x0 + 24.0, 24.0),
        );
        harness.click_at(x0 + 12.0, 12.0);
    }

    /// **The dialog is built from the draft and Export sends that draft back** — the
    /// window runs it with the export settings; Cancel closes the screen.
    #[test]
    fn the_dialog_sends_its_draft_and_cancel_closes_the_screen() {
        let mut harness = Harness::new();
        let (root, seen) = dialog(&mut harness, a_draft());

        assert_eq!(
            with_class(&mut harness, root, "region-export-panel").len(),
            1,
            "the panel is open"
        );
        assert_eq!(
            with_class(&mut harness, root, "region-export-primary").len(),
            1
        );
        assert_eq!(
            with_class(&mut harness, root, "region-export-step").len(),
            2,
            "the repetitions stepper has its two buttons"
        );

        press(&mut harness, root, "region-export-primary", 0, 0.0);
        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::ExportRegion(a_draft())],
            "Export sends the draft the dialog holds"
        );

        press(&mut harness, root, "region-export-cancel", 0, 60.0);
        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::ExportRegion(a_draft()), ShellEvent::CloseScreen],
            "Cancel asks for nothing but the closed screen"
        );
    }

    /// **The repetitions stepper reaches the draft**: from an opening count of four,
    /// `−` lowers it by one and `+` brings it back — and the draft Export sends shows
    /// it. Either button unwired would show a different number (three or five); the
    /// 1…16 clamp itself is headless,
    /// `region_strip::tests::the_repetition_stepper_stays_between_one_and_sixteen`.
    #[test]
    fn the_repetition_stepper_reaches_the_draft() {
        let mut harness = Harness::new();
        let opening = RegionExportDraft {
            repetitions: 4,
            ..a_draft()
        };
        let (root, seen) = dialog(&mut harness, opening);

        press(&mut harness, root, "region-export-step", 0, 0.0); // −
        press(&mut harness, root, "region-export-step", 1, 30.0); // +
        press(&mut harness, root, "region-export-primary", 0, 60.0);

        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::ExportRegion(RegionExportDraft {
                repetitions: 4,
                ..a_draft()
            })],
            "one press down and one press up: the draft moved with the stepper"
        );
    }

    /// **The two selectors map their choice onto the draft** — the selector's own
    /// clicking is the ui-kit's contract; the mapping between its normalised
    /// position and this dialog's values is this file's, so it is pinned here.
    #[test]
    fn the_selectors_map_their_choice_onto_the_draft() {
        let _harness = Harness::new();
        let kind = Signal::new(RegionExportKind::Mixdown);
        let format = Signal::new(ExportFormat::Float32);

        let kind_binding = KindBinding {
            meta: ParamMeta::choice(
                "region-export-kind",
                "Kind",
                vec!["Mixdown".to_owned(), "Stems".to_owned()],
                0,
            )
            .unwrap(),
            kind,
        };
        assert_eq!(
            kind_binding.normalized().get(),
            0.0,
            "Mixdown is the first option"
        );
        kind_binding.set_normalized(Normalized::new(1.0)).unwrap();
        assert_eq!(
            kind.get(),
            RegionExportKind::Stems,
            "the upper half is Stems"
        );
        kind_binding.set_normalized(Normalized::new(0.0)).unwrap();
        assert_eq!(kind.get(), RegionExportKind::Mixdown);

        let format_binding = FormatBinding {
            meta: ParamMeta::choice(
                "region-export-format",
                "Format",
                vec!["32-bit float".to_owned(), "24-bit PCM".to_owned()],
                0,
            )
            .unwrap(),
            format,
        };
        assert_eq!(format_binding.normalized().get(), 0.0);
        format_binding.set_normalized(Normalized::new(1.0)).unwrap();
        assert_eq!(
            format.get(),
            ExportFormat::Pcm24,
            "the upper half is 24-bit PCM"
        );
        format_binding.set_normalized(Normalized::new(0.0)).unwrap();
        assert_eq!(format.get(), ExportFormat::Float32);
    }
}
