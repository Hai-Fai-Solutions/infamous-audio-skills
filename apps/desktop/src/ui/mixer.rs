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
use infamous_ui_kit::gui::{
    self, Dial, Meter, SliderSignals, SliderTrack, TextField, TextFieldModifiers, Toggle,
};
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
use super::widgets::{focus_open_field, rename_commit};

/// Builds the mixer panel.
///
/// The strips of the stems live in a region that **scrolls sideways**: a project may
/// hold more stems than the mixer can show, and a stem whose strip is clipped away is a
/// stem the user cannot mix. The master strip stands beside that region, so it is always
/// in sight.
pub fn build(cx: &mut Context, signals: Signals, ui: Ui) -> Handle<'_, VStack> {
    // Which stem's strip name is being renamed (double-click), if any — one signal
    // for the whole mixer, exactly like the lane headers' own.
    let renaming: Signal<Option<StemId>> = Signal::new(None);
    gui::panel(cx, "Mixer", move |cx| {
        // The master strip is always there; it does not belong to the strips of the stems.
        let master = ui.clone();
        gui::row(cx, move |cx| {
            // The strips of the stems: rebuilt when the structure of the project changes,
            // and scrolled sideways when there are more of them than the mixer can show.
            let strips_ui = ui.clone();
            ScrollView::new(cx, move |cx| {
                Binding::new(cx, signals.strips, move |cx| {
                    let strips = signals.strips.get();
                    let ui = strips_ui.clone();
                    gui::row(cx, move |cx| {
                        for strip in strips {
                            strip_view(cx, strip, &ui, signals.selected_stem, renaming);
                        }
                    })
                    .class("mixer-strips");
                });
            })
            .class("mixer-scroll");
            master_strip(cx, &master);
        })
        .class("mixer-row");
    })
    .class("mixer")
}

/// One strip of a stem: its name, the `M ▾` button that opens its effects, its meter,
/// its fader, its pan, its trim, its mute, its solo and the effects on its inserts.
///
/// A stem that is not ready yet shows its name and "Preparing…" and nothing else: there
/// is nothing to mix yet.
fn strip_view(
    cx: &mut Context,
    strip: StripKey,
    ui: &Ui,
    selected: Signal<Option<StemId>>,
    renaming: Signal<Option<StemId>>,
) {
    let io: Rc<dyn SessionIo> = Rc::new(ui.clone());
    let id = strip.id;
    let name = strip.name.clone();
    let ready = strip.ready;
    let inserts = strip.inserts.clone();
    // The strip is marked as selected while it is the one the user picked.
    let is_selected = Memo::new(move |_| selected.get() == Some(id));

    gui::column(cx, move |cx| {
        cx.toggle_class("selected", is_selected);
        // The name: a click picks the stem; a double-click renames it (spec section
        // 6 — follow-up F7: the mixer strip's name opens a `TextField` →
        // `RenameStem`). The commit and the cancel are the shared `rename_commit`.
        let label_name = name.clone();
        Binding::new(cx, renaming, move |cx| {
            if renaming.get() == Some(id) {
                let value = Signal::new(label_name.clone());
                let opened = TextField::new(cx, value, 64)
                    .class("strip-rename")
                    .on_commit(rename_commit(renaming, id))
                    .on_cancel(move |_| renaming.set(None))
                    .entity();
                // The field that is open is the field the next keystroke goes to: it
                // takes the keyboard the moment the double-click opens it (round-13
                // review, the same move the lane headers' own field makes: while the
                // field opened unfocused, typing went nowhere while Space played the
                // song, Delete removed the region and Ctrl+Z undid, with the rename
                // box visibly open).
                focus_open_field(cx, opened);
            } else {
                Label::new(cx, label_name.clone())
                    .class("strip-name")
                    .on_press(move |cx| {
                        cx.emit(ShellEvent::SelectStem(id));
                    })
                    .on_double_click(move |_cx, _button| renaming.set(Some(id)));
            }
        });
        // The `M ▾` control: it opens the stem's effects — the Rack tab shows the
        // stem's chain (spec W5).
        let open = Button::new(cx, |cx| Label::new(cx, "M ▾")).class("strip-effects-open");
        open.on_press(move |cx| {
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
        // The effects on the inserts; the rack itself is the bottom area's Rack tab
        // (spec W5), which the `M ▾` button above opens.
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

#[cfg(all(test, feature = "gui-tests"))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;

    use infamous_ui_kit::gui::testing::Harness;

    use super::*;
    use crate::bootstrap::Options;
    use crate::dialogs::NativeDialogs;
    use crate::model::AppModel;
    use crate::paths::Paths;
    use crate::pump::{Pump, SystemClock};
    use crate::ui::gui_tests;

    /// The stylesheet of the shell.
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

    /// The app the mixer talks to: a fake audio device and no project.
    fn app(root: &Path) -> Ui {
        let runtime = match crate::bootstrap::build(Options {
            paths: Paths::under(root),
            fake_audio: true,
            allow_third_party_override: None,
            writer: None,
        }) {
            Ok(runtime) => runtime,
            Err(error) => panic!("the app builds: {error}"),
        };
        Ui::new(
            Pump::new(
                runtime,
                AppModel::new(Default::default()),
                Box::new(SystemClock),
            ),
            Rc::new(NativeDialogs::new()),
            root.to_path_buf(),
        )
    }

    /// Every entity in the subtree of `entity` that carries `class`.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }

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

    /// The strips of `count` stems.
    fn strips(count: usize) -> Vec<StripKey> {
        (0..count)
            .map(|number| StripKey {
                id: StemId(number as u32 + 1),
                name: format!("stem {number}"),
                ready: false,
                inserts: Vec::new(),
            })
            .collect()
    }

    /// The mixer, with `count` stems in it.
    fn mixer(harness: &mut Harness, root: &Path, count: usize) -> Entity {
        mixer_of(harness, &app(root), count)
    }

    /// The mixer over `ui` — the app the window's root talks to, so a test that reads
    /// the model builds the strips over that very app.
    fn mixer_of(harness: &mut Harness, ui: &Ui, count: usize) -> Entity {
        let signals = Signals::new();
        signals.strips.set(strips(count));
        build(harness.cx(), signals, ui.clone()).entity()
    }

    /// **Every stem of the mixer has a strip, and every strip can be reached.**
    ///
    /// The strips of the stems live in a region that scrolls sideways: a project may
    /// hold more stems than the mixer can show, and a strip that is clipped away and
    /// cannot be scrolled to is a stem the user cannot mix at all.
    #[test]
    fn the_strips_of_the_stems_live_in_a_region_that_scrolls() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let mixer = mixer(&mut harness, root.path(), 51);

        let scroll = with_class(&mut harness, mixer, "mixer-scroll");
        assert_eq!(scroll.len(), 1, "the mixer has one scrolling region");
        let scroll = scroll[0];

        assert_eq!(
            with_class(&mut harness, scroll, "strip").len(),
            51,
            "every stem has its strip inside the scrolling region"
        );
        assert!(
            !with_class(&mut harness, mixer, "thumb").is_empty(),
            "the region that holds the strips has a scrollbar, so the strips can be scrolled to"
        );
    }

    /// **The master strip stays beside the strips, not among them.**
    ///
    /// The master strip is the one the user cannot do without: it must stay visible and
    /// it must not be one of the strips that scroll away.
    #[test]
    fn the_master_strip_stays_beside_the_scrolling_strips() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let mixer = mixer(&mut harness, root.path(), 51);

        let master = with_class(&mut harness, mixer, "strip-master");
        assert_eq!(master.len(), 1, "the mixer has one master strip");
        assert!(
            with_class(&mut harness, master[0], "mixer-scroll").is_empty(),
            "the master strip must not be inside the scrolling region"
        );

        let scroll = with_class(&mut harness, mixer, "mixer-scroll");
        assert_eq!(scroll.len(), 1, "the mixer has one scrolling region");
        assert!(
            with_class(&mut harness, scroll[0], "strip-master").is_empty(),
            "the master strip must not scroll away with the stems"
        );
    }

    /// **The strips are wider than the region that shows them.**
    ///
    /// This is the rule the layout has to keep: a strip that does not fit is not a
    /// strip that is lost — the region that holds the strips scrolls sideways, so every
    /// stem of the project stays reachable.
    #[test]
    fn the_strips_do_not_fit_in_the_region_that_shows_them() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let mixer = mixer(&mut harness, root.path(), 51);
        harness.backend.process_style_updates();
        harness.backend.process_visual_updates();

        let scroll = with_class(&mut harness, mixer, "mixer-scroll");
        let strips = with_class(&mut harness, mixer, "mixer-strips");
        assert_eq!(scroll.len(), 1, "the mixer has one scrolling region");
        assert_eq!(strips.len(), 1, "the mixer has one row of strips");
        let region = harness.backend.cache().get_bounds(scroll[0]);
        let row = harness.backend.cache().get_bounds(strips[0]);
        assert!(
            row.w > region.w,
            "the strips ({row:?}) must be wider than the region that shows them ({region:?}): \
             a strip that does not fit has to be scrollable to"
        );
    }

    /// **Pressing `M ▾` picks the stem, which opens the Rack tab (spec W5).**
    ///
    /// The button only emits `ShellEvent::SelectStem`; the window's root turns it into
    /// [`EditorState::stem_selected`](crate::editor::EditorState::stem_selected) and the
    /// heartbeat writes the tab signal back — so the event the button sends is the one
    /// thing the view itself has to get right.
    #[test]
    fn pressing_the_effects_opener_picks_the_stem() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let recorder = Recorder {
            seen: Rc::clone(&seen),
        };
        harness.cx().with_current(Entity::root(), |cx| {
            recorder.build(cx);
        });

        let mixer = mixer(&mut harness, root.path(), 1);
        let open = with_class(&mut harness, mixer, "strip-effects-open");
        assert_eq!(
            open.len(),
            1,
            "the strip has the button that opens its effects"
        );
        harness.set_bounds(open[0], BoundingBox::from_min_max(0.0, 0.0, 60.0, 24.0));

        harness.click_at(30.0, 12.0);
        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::SelectStem(StemId(1))],
            "the M ▾ button asks for its stem, which the root turns into the Rack tab"
        );
    }

    /// **A double-click on a strip's name opens the rename field and hands it the
    /// keyboard** (spec section 6, follow-up F7: the mixer strip's name → `TextField` →
    /// `RenameStem`), and the first click has already picked the stem. The field that
    /// is open is the field the next keystroke goes to: without that (round 13 review)
    /// the box appeared unfocused — typing went nowhere while Space played the song,
    /// Delete removed the region and Ctrl+Z undid, with the rename box visibly open —
    /// so this asserts `model.text_focus` under the real root, the same way
    /// `editor::tests::a_lane_name_double_click_opens_the_rename_field_focused` does
    /// for the lanes. The commit the field runs is the shared `widgets::rename_commit`
    /// (pinned in the editor's suite on a plain field, because a field nested in a
    /// binding ignores keystrokes headlessly); Esc closes this field through the
    /// ui-kit's own cancel callback.
    #[test]
    fn double_clicking_a_strips_name_opens_the_rename_field_focused() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let ui = app(root.path());
        // The real root: only it turns the field's focus report into
        // `model.text_focus`, which is what suspends the shortcuts (review focus 7).
        let _ = gui_tests::rooted(&mut harness, &ui);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let recorder = Recorder {
            seen: Rc::clone(&seen),
        };
        harness.cx().with_current(Entity::root(), |cx| {
            recorder.build(cx);
        });
        let mixer = mixer_of(&mut harness, &ui, 1);

        // The master strip shows a name too; the one to rename is the stem's.
        let names = with_class(&mut harness, mixer, "strip-name");
        let master = with_class(&mut harness, mixer, "strip-master");
        assert_eq!(master.len(), 1, "the mixer has its master strip");
        assert_eq!(
            names.len(),
            2,
            "the stem's strip and the master both show a name"
        );
        let master_names = with_class(&mut harness, master[0], "strip-name");
        let stem_names: Vec<Entity> = names
            .into_iter()
            .filter(|entity| !master_names.contains(entity))
            .collect();
        assert_eq!(
            stem_names.len(),
            1,
            "exactly one name belongs to the stem's strip"
        );
        harness.set_bounds(
            stem_names[0],
            BoundingBox::from_min_max(0.0, 0.0, 80.0, 24.0),
        );
        harness.click_at(40.0, 12.0);
        harness.click_at(40.0, 12.0);
        assert_eq!(
            with_class(&mut harness, mixer, "strip-rename").len(),
            1,
            "the double-click opened the rename field"
        );
        assert!(
            ui.with_model(|model| model.text_focus),
            "the field that opened has the keyboard: the shortcuts stand down"
        );
        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::SelectStem(StemId(1))],
            "the first click of the double click picked the stem"
        );
    }
}
