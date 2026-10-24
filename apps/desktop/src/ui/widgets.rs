//! The widgets the panels of the window share.
//!
//! The panels are built by several modules, and a widget that two of them use must
//! look the same and behave the same: it lives here, once.

use std::cell::Cell;
use std::rc::Rc;

use infamous_application::Command;
use infamous_domain::StemId;
use infamous_ui_kit::binding::{BindingError, ParamBinding, ParamMeta};
use infamous_ui_kit::gui;
use infamous_ui_kit::input::Controller;
use infamous_ui_kit::value::Normalized;
use vizia::prelude::*;

use crate::flows::RATES;
use crate::shortcuts::UiAction;

use super::Screen;
use super::ShellEvent;
use super::state::Signals;

/// The scrim of a modal panel: the layer that dims the shell and takes its clicks.
///
/// The scrim covers the whole window, so it must **not** be a pointer target while its
/// panel is closed: the window's hit test finds the topmost view under the pointer, and
/// a scrim that is still a target swallows every click of the shell — the faders, the
/// toolbar, the panel's own buttons.
///
/// The rule therefore lives in the stylesheet: the scrim is hidden and click-through
/// until the `panel-scrim-open` class says that its panel is open. The class follows the
/// screen signal, so the scrim opens and closes with its panel.
///
/// The caller adds the class of its own panel (`legacy-scrim` and the like) to the
/// handle this returns.
pub fn scrim<'a>(
    cx: &'a mut Context,
    signals: Signals,
    owns: fn(Screen) -> bool,
) -> Handle<'a, Element> {
    // The class follows the screen itself: the scrim opens and closes with its panel.
    // The entity is captured in a cell, because the binding is built before the
    // element it watches.
    let entity = Rc::new(Cell::new(Entity::null()));
    let watched = Rc::clone(&entity);
    Binding::new(cx, signals.screen, move |cx| {
        let open = owns(signals.screen.get());
        let target = watched.get();
        if target != Entity::null() {
            cx.with_current(target, |cx| {
                cx.toggle_class("panel-scrim-open", open);
            });
        }
    });
    let handle = Element::new(cx)
        .size(Stretch(1.0))
        .position_type(PositionType::Absolute);
    entity.set(handle.entity());
    handle
}

/// The sample rate of a new project, as a parameter the ui-kit's selector can drive.
///
/// The three rates are a choice, so the selector shows them as three segments. The
/// binding is the draft's own rate index: the selector writes it, and the window
/// reads it when the project is created.
pub fn rate_selector(cx: &mut Context, index: Signal<usize>) {
    let labels: Vec<String> = RATES.iter().copied().map(rate_label).collect();
    let count = labels.len();
    let Ok(meta) = ParamMeta::choice("rate", "Sample rate", labels, 1) else {
        tracing::error!("the sample rate is not a choice of options");
        return;
    };
    let binding = Rc::new(RateBinding { meta, count, index });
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

/// The sample rate of a new project, as a parameter the ui-kit's selector can drive.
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

/// Reports a binding failure of a panel of the window.
pub fn report(failure: &infamous_ui_kit::binding::BindingFailure) {
    tracing::warn!(
        ui.param = %failure.param_id,
        ui.widget = failure.widget,
        ui.phase = ?failure.phase,
        ui.error.type = %failure.error,
        "a panel of the window could not follow the widget"
    );
}

/// What a rename field does when its text is committed: the name its row shows
/// becomes a label again (the field would otherwise stay open over the row forever)
/// and the rename becomes a command. Esc runs the field's cancel callback instead —
/// the edit ends and no command is sent.
///
/// The lane headers of the editor and the strips of the mixer share it, so both
/// rename a stem the same way (spec section 6, follow-up F7).
pub fn rename_commit(
    renaming: Signal<Option<StemId>>,
    stem: StemId,
) -> impl Fn(&mut EventContext, String) {
    move |cx, text| {
        renaming.set(None);
        cx.emit(ShellEvent::Action(UiAction::Run(Command::RenameStem {
            stem,
            name: text,
        })));
    }
}

/// Hands the keyboard to a field that just opened: the same move
/// [`infamous_ui_kit::gui::TextField`] makes for a click on its own frame — the inner
/// box focused (invisibly: the gesture opened the field, so there is no focus ring to
/// show) and editing from the first keystroke.
///
/// The lane headers' rename field and the mixer strips' own share it (round-12 and
/// round-13 reviews): a field that opens *without* it appears while the app-level
/// shortcuts stay armed — the first Space plays the song and the first Delete removes
/// a region with the rename box visibly open — and the characters typed before the
/// next click into the box are lost.
pub fn focus_open_field(cx: &mut Context, field: Entity) {
    let Some(box_entity) = EventContext::new_with_current(cx, field).nth_child(0) else {
        return;
    };
    cx.with_current(box_entity, |cx| {
        cx.focus_with_visibility(false);
        cx.emit(TextEvent::StartEdit);
    });
}

#[cfg(all(test, feature = "gui-tests"))]
mod tests {
    use infamous_ui_kit::gui::testing::Harness;

    use super::*;
    use crate::ui::Screen;

    /// The stylesheet of the shell: the scrim's rules live in it.
    const SHELL_CSS: &str = include_str!("../../assets/shell.css");

    /// A harness with the shell's stylesheet.
    fn shell() -> Harness {
        let mut harness = Harness::new();
        assert!(
            harness.cx().add_stylesheet(SHELL_CSS).is_ok(),
            "the shell's stylesheet parses"
        );
        harness
    }

    /// The view the mouse is over.
    fn hovered(harness: &mut Harness) -> Entity {
        EventContext::new_with_current(harness.cx(), Entity::root()).hovered()
    }

    /// **A modal scrim takes the clicks only while its panel is open.**
    ///
    /// The scrim covers the whole window, so a scrim that is still a pointer target
    /// swallows every click of the shell: the faders, the toolbar and the panel's own
    /// buttons would all answer to a click that was meant for something else.
    #[test]
    fn a_closed_scrim_is_not_a_pointer_target() {
        let mut harness = shell();
        let signals = Signals::new();
        let scrim = scrim(harness.cx(), signals, |screen| screen == Screen::Settings)
            .class("settings-scrim")
            .entity();
        harness.set_bounds(scrim, BoundingBox::from_min_max(0.0, 0.0, 1200.0, 800.0));
        harness.backend.process_style_updates();

        harness.move_to(600.0, 400.0);
        assert_ne!(
            hovered(&mut harness),
            scrim,
            "the closed scrim must not take the click"
        );
    }

    /// The other half of the rule: while the panel is open, the scrim takes the
    /// clicks, so the shell behind it cannot be used.
    #[test]
    fn an_open_scrim_is_a_pointer_target() {
        let mut harness = shell();
        let signals = Signals::new();
        let scrim = scrim(harness.cx(), signals, |screen| screen == Screen::Settings)
            .class("settings-scrim")
            .entity();
        harness.set_bounds(scrim, BoundingBox::from_min_max(0.0, 0.0, 1200.0, 800.0));
        harness.backend.process_style_updates();

        // The panel opens: the scrim follows it. The class is set when the binding
        // of the screen runs, which happens with the next event of the window.
        signals.screen.set(Screen::Settings);
        harness.move_to(600.0, 400.0);
        harness.backend.process_style_updates();
        harness.backend.process_visual_updates();

        harness.move_to(601.0, 400.0);
        assert_eq!(
            hovered(&mut harness),
            scrim,
            "the open scrim must take the click, so that the shell behind it cannot be used"
        );
    }
}
