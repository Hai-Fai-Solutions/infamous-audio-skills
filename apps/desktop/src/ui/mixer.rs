//! The mixer: one strip per stem and the master strip.
//!
//! Every control is a ui-kit widget driven by a binding of [`crate::bindings`]: the
//! widget's three calls become commands, so the mixer never touches a port and one drag
//! is one undo step.
//!
//! The strips are **rebuilt** when the structure of the project changes (a stem is added,
//! removed, renamed or becomes ready), not on every tick: the heartbeat writes the list
//! of strips into a signal only when it really changed, and the mixer rebuilds itself
//! from that signal.
//!
//! The buttons of a strip do not hold the app either: they send an action to the window,
//! which owns the pump, exactly like the toolbar's buttons do.

use std::rc::Rc;

use infamous_application::Command;
use infamous_domain::StemId;
use infamous_ui_kit::binding::BindingFailure;
use infamous_ui_kit::gui::{self, Dial, Meter, SliderSignals, SliderTrack, Toggle};
use infamous_ui_kit::input::{Controller, ErrorHandler, SliderModel};
use infamous_ui_kit::model::MeterKind;
use vizia::prelude::*;

use crate::bindings::{
    LimiterBinding, MasterMeterSource, MixParam, SessionIo, StemMeterSource, StemMixBinding,
    StripKey,
};
use crate::model::SlotView;
use crate::shortcuts::UiAction;

use super::ShellEvent;
use super::state::{Signals, Ui};

/// Builds the mixer panel.
pub fn build(cx: &mut Context, signals: Signals, ui: Ui) -> Handle<'_, VStack> {
    gui::panel(cx, "Mixer", move |cx| {
        // The master strip is always there; it does not belong to the strips of the stems.
        let master = ui.clone();
        gui::row(cx, move |cx| {
            // The strips of the stems: rebuilt when the structure of the project changes.
            Binding::new(cx, signals.strips, move |cx| {
                let strips = signals.strips.get();
                let ui = ui.clone();
                gui::row(cx, move |cx| {
                    for strip in strips {
                        strip_view(cx, strip, &ui, signals.selected_stem);
                    }
                })
                .class("mixer-strips");
            });
            master_strip(cx, &master);
        })
        .class("mixer-row");
    })
    .class("mixer")
}

/// One strip of a stem: its name, its meter, its fader, its pan, its trim, its mute, its
/// solo and the effects on its inserts.
///
/// A stem that is not ready yet shows its name and "Preparing…" and nothing else: there
/// is nothing to mix yet.
fn strip_view(cx: &mut Context, strip: StripKey, ui: &Ui, selected: Signal<Option<StemId>>) {
    let io: Rc<dyn SessionIo> = Rc::new(ui.clone());
    let id = strip.id;
    let name = strip.name.clone();
    let ready = strip.ready;
    let inserts = strip.inserts.clone();
    // The strip is marked as selected while it is the one the user picked.
    let is_selected = Memo::new(move |_| selected.get() == Some(id));

    gui::column(cx, move |cx| {
        cx.toggle_class("selected", is_selected);
        // The name; clicking it picks the stem.
        let label = Label::new(cx, name.clone()).class("strip-name");
        label.on_press(move |cx| {
            cx.emit(ShellEvent::SelectStem(id));
        });
        if !ready {
            Label::new(cx, "Preparing…").class("dim");
            return;
        }
        // The meter of the stem.
        Meter::new(
            cx,
            Rc::new(StemMeterSource::new(id, io.clone())),
            MeterKind::Level,
            name.clone(),
        )
        .class("strip-meter");
        // The fader.
        fader(cx, id, io.clone());
        // The pan and the trim.
        if let Some(pan) = dial(cx, id, io.clone(), MixParam::Pan) {
            pan.class("strip-pan");
        }
        if let Some(trim) = dial(cx, id, io.clone(), MixParam::Trim) {
            trim.class("strip-trim");
        }
        // The mute and the solo.
        if let Some(mute) = toggle(cx, id, io.clone(), MixParam::Mute) {
            mute.class("mute");
        }
        if let Some(solo) = toggle(cx, id, io.clone(), MixParam::Solo) {
            solo.class("solo");
        }
        // The button that takes the stem out of the project.
        remove(cx, id);
        // The effects on the inserts; the rack comes in a later task.
        effects(cx, inserts);
    })
    .class("strip");
}

/// The fader of a stem: a vertical track that drives the stem's gain.
fn fader(cx: &mut Context, id: StemId, io: Rc<dyn SessionIo>) {
    let binding = match StemMixBinding::new(id, MixParam::Fader, io) {
        Ok(binding) => binding,
        Err(error) => {
            tracing::error!(%error, "the fader of a stem cannot be built");
            return;
        }
    };
    let controller = Controller::new(Rc::new(binding)).with_error_handler(handler());
    // The slider's own labels are not needed in a strip: the value is shown above the
    // track, and the track is vertical.
    let model = SliderModel::new(controller.binding().meta().clone());
    let signals = SliderSignals::new(&model);
    let value = signals.status;
    gui::column(cx, move |cx| {
        Label::new(cx, value).class("strip-value");
        SliderTrack::new(cx, controller, Orientation::Vertical, signals);
    })
    .class("strip-fader");
}

/// One dial of a stem: the pan or the trim.
///
/// Nothing is built when the parameter cannot be described; that never happens with the
/// constants of the mixer, but a widget without a parameter would be worse than none.
fn dial<'a>(
    cx: &'a mut Context,
    id: StemId,
    io: Rc<dyn SessionIo>,
    param: MixParam,
) -> Option<Handle<'a, Dial>> {
    let binding = match StemMixBinding::new(id, param, io) {
        Ok(binding) => binding,
        Err(error) => {
            tracing::error!(%error, "a dial of a stem cannot be built");
            return None;
        }
    };
    let controller = Controller::new(Rc::new(binding)).with_error_handler(handler());
    Some(Dial::new(cx, controller))
}

/// One switch of a stem: the mute or the solo.
fn toggle<'a>(
    cx: &'a mut Context,
    id: StemId,
    io: Rc<dyn SessionIo>,
    param: MixParam,
) -> Option<Handle<'a, Toggle>> {
    let binding = match StemMixBinding::new(id, param, io) {
        Ok(binding) => binding,
        Err(error) => {
            tracing::error!(%error, "a switch of a stem cannot be built");
            return None;
        }
    };
    let controller = Controller::new(Rc::new(binding)).with_error_handler(handler());
    Some(Toggle::new(cx, controller))
}

/// The button that takes the stem out of the project.
fn remove(cx: &mut Context, id: StemId) {
    let handle = Button::new(cx, |cx| Label::new(cx, "✕")).class("strip-remove");
    handle.on_press(move |cx| {
        cx.emit(ShellEvent::Action(UiAction::Run(Command::RemoveStem(id))));
    });
}

/// The effects on the inserts of a stem, one small label each.
///
/// A plugin that is missing is marked, so the user knows that the effect is not there.
fn effects(cx: &mut Context, inserts: Vec<SlotView>) {
    gui::column(cx, move |cx| {
        for slot in inserts {
            let label = Label::new(cx, slot.title).class("strip-effect");
            if slot.missing {
                label.class("missing");
            }
        }
    })
    .class("strip-effects");
}

/// The master strip: the meter of the master bus and the safety limiter.
fn master_strip(cx: &mut Context, ui: &Ui) {
    let io: Rc<dyn SessionIo> = Rc::new(ui.clone());
    gui::column(cx, move |cx| {
        Label::new(cx, "Master").class("strip-name");
        Meter::new(
            cx,
            Rc::new(MasterMeterSource::new(io.clone())),
            MeterKind::Level,
            "Master",
        )
        .class("strip-meter");
        let binding = match LimiterBinding::new(io.clone()) {
            Ok(binding) => binding,
            Err(error) => {
                tracing::error!(%error, "the limiter toggle cannot be built");
                return;
            }
        };
        let controller = Controller::new(Rc::new(binding)).with_error_handler(handler());
        Toggle::new(cx, controller).class("limiter");
    })
    .class("strip")
    .class("strip-master");
}

/// The one error handler of the mixer.
fn handler() -> ErrorHandler {
    Rc::new(report)
}

/// Reports a binding failure.
///
/// The mixer's refusals are the application's own (the engine said no), so they go to
/// the log; the window's status line belongs to the user.
fn report(failure: &BindingFailure) {
    tracing::warn!(
        ui.widget = failure.widget,
        ui.param = %failure.param_id,
        ui.phase = ?failure.phase,
        ui.error.type = %failure.error,
        "the mixer could not follow the widget"
    );
}
