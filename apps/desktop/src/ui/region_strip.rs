//! The region strip under the lanes: the selected region's name, colour, loop flags,
//! stem toggles, export and delete (spec section 6).
//!
//! The strip decides nothing: every control sends a [`StripMsg`] and the window turns
//! it into a command through [`crate::region_strip::strip_command`]. What the strip
//! shows — the selected region and the stems of the project — comes from the signals
//! the heartbeat writes.

use infamous_ui_kit::gui::{TextField, TextFieldModifiers};
use vizia::prelude::*;

use crate::model::RegionView;
use crate::region_strip::{StripMsg, stem_ticked};

use super::ShellEvent;
use super::state::Signals;

/// How many characters a region's name may hold.
const MAX_NAME_CHARS: usize = 64;

/// Builds the strip under the lanes.
///
/// The strip shows the **selected** region and nothing else: without a selection the
/// binding builds no children, and there is no strip at all.
pub fn build(cx: &mut Context, signals: Signals) {
    Binding::new(cx, signals.selected_region, move |cx| {
        let Some(region) = signals.selected_region.get() else {
            return;
        };
        strip(cx, region, signals);
    });
}

/// The strip itself: the name field, the eight swatches, the loop flag, loop
/// playback, one toggle per stem, the export button and the delete button.
///
/// The strip is a custom view so it can swallow unconsumed wheels: a wheel over its
/// own controls must not bubble up to the editor panel and become a timeline scroll
/// (follow-up G10).
struct RegionStrip;

impl View for RegionStrip {
    fn element(&self) -> Option<&'static str> {
        Some("region-strip")
    }

    fn event(&mut self, _cx: &mut EventContext, event: &mut Event) {
        event.map(|window_event: &WindowEvent, meta| {
            if matches!(window_event, WindowEvent::MouseScroll(..)) {
                meta.consume();
            }
        });
    }
}

fn strip(cx: &mut Context, region: RegionView, signals: Signals) {
    RegionStrip
        .build(cx, move |cx| {
            name_field(cx, region.name.clone());
            for index in 0..8u8 {
                swatch(cx, region.colour, index);
            }
            // The loop flag: the export's default. On, the export dialog presets four
            // repetitions; off, one (spec section 6).
            let looping = region.looping;
            let handle = Button::new(cx, |cx| Label::new(cx, "Loop")).class("region-loop");
            let handle = if looping {
                handle.class("active")
            } else {
                handle
            };
            handle
                .on_press(move |cx| cx.emit(ShellEvent::RegionStrip(StripMsg::Looping(!looping))));
            // Loop playback over the region: the transport's own loop.
            Button::new(cx, |cx| Label::new(cx, "⟲"))
                .class("region-loop-play")
                .on_press(|cx| cx.emit(ShellEvent::RegionStrip(StripMsg::LoopPlayback)));
            // One toggle per stem of the project; the row is rebuilt when the structure
            // of the project changes, and the strip itself when the region does.
            let shown = region.clone();
            Binding::new(cx, signals.strips, move |cx| {
                for strip in signals.strips.get() {
                    let id = strip.id;
                    let ticked = stem_ticked(&shown, id);
                    let title = strip.name.clone();
                    let handle =
                        Button::new(cx, move |cx| Label::new(cx, title)).class("region-stem");
                    let handle = if ticked {
                        handle.class("active")
                    } else {
                        handle
                    };
                    handle.on_press(move |cx| {
                        cx.emit(ShellEvent::RegionStrip(StripMsg::ToggleStem(id)))
                    });
                }
            });
            // The dialog, and the region itself.
            Button::new(cx, |cx| Label::new(cx, "Export…"))
                .class("region-export-button")
                .on_press(|cx| cx.emit(ShellEvent::RegionStrip(StripMsg::OpenExport)));
            Button::new(cx, |cx| Label::new(cx, "🗑"))
                .class("region-delete")
                .on_press(|cx| cx.emit(ShellEvent::RegionStrip(StripMsg::Delete)));
        })
        .class("region-strip");
}

/// The strip's name field: it commits the new name as a strip message.
///
/// Built on its own here (the strip itself nests it in a binding) so the harness can
/// drive it: a field rebuilt *inside* a binding takes the clicks and the focus, yet
/// its edit mode never starts headlessly — the same quirk Task 20 hit in the lane
/// headers, where the commit closure is likewise tested on a plain field.
fn name_field(cx: &mut Context, name: String) -> Handle<'_, TextField> {
    TextField::new(cx, Signal::new(name), MAX_NAME_CHARS)
        .class("region-name")
        .on_commit(|cx, text| {
            cx.emit(ShellEvent::RegionStrip(StripMsg::Rename(text)));
        })
}

/// One palette swatch; the region's own slot carries `active`.
///
/// The eight classes are literals on purpose: the CSS contract matches the classes
/// the views **set** (the class literals of the sources) against the rules the
/// stylesheet names, and a computed class name would be invisible to it.
fn swatch(cx: &mut Context, current: u8, index: u8) {
    let mut handle = Button::new(cx, Element::new).class("swatch");
    handle = match index {
        0 => handle.class("c0"),
        1 => handle.class("c1"),
        2 => handle.class("c2"),
        3 => handle.class("c3"),
        4 => handle.class("c4"),
        5 => handle.class("c5"),
        6 => handle.class("c6"),
        7 => handle.class("c7"),
        _ => handle,
    };
    if current == index {
        handle = handle.class("active");
    }
    handle.on_press(move |cx| cx.emit(ShellEvent::RegionStrip(StripMsg::Colour(index))));
}

#[cfg(all(test, feature = "gui-tests"))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::rc::Rc;

    use infamous_domain::StemId;
    use infamous_ui_kit::gui::testing::Harness;
    use infamous_units::FrameCount;

    use super::*;
    use crate::model::RegionView;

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

    /// The selected region the strip shows: looping, colour 2, no stem set (all).
    fn a_region() -> RegionView {
        RegionView {
            id: infamous_domain::RegionId(1),
            name: "Verse".to_owned(),
            colour: 2,
            start: FrameCount(0),
            end: FrameCount(48_000),
            looping: true,
            stems: BTreeSet::new(),
        }
    }

    /// The strip over `region`, with two stems in the project; the events it sends
    /// come back for the assertions.
    fn strip_view(
        harness: &mut Harness,
        region: Option<RegionView>,
    ) -> (Entity, Rc<RefCell<Vec<ShellEvent>>>) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let recorder = Recorder {
            seen: Rc::clone(&seen),
        };
        harness.cx().with_current(Entity::root(), |cx| {
            recorder.build(cx);
            let signals = Signals::new();
            signals.selected_region.set(region);
            signals.strips.set(vec![
                crate::model::StripKey {
                    id: StemId(1),
                    name: "drums".to_owned(),
                    ready: true,
                    inserts: Vec::new(),
                },
                crate::model::StripKey {
                    id: StemId(2),
                    name: "bass".to_owned(),
                    ready: true,
                    inserts: Vec::new(),
                },
            ]);
            build(cx, signals);
        });
        (Entity::root(), seen)
    }

    /// Every entity in the subtree of `entity` that carries `class`.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }

    /// Presses the one view of `class`, laid out at `x0` so that the view under the
    /// cursor is really that one.
    fn press(harness: &mut Harness, entity: Entity, class: &str, x0: f32) {
        let targets = with_class(harness, entity, class);
        assert_eq!(targets.len(), 1, "one {class} in the strip");
        harness.set_bounds(
            targets[0],
            BoundingBox::from_min_max(x0, 0.0, x0 + 24.0, 24.0),
        );
        harness.click_at(x0 + 12.0, 12.0);
    }

    /// **The strip shows the selected region: its name field, its colour (the region's
    /// own slot marked), its loop flags and one ticked toggle per stem** (an empty set
    /// ticks every stem — W10).
    #[test]
    fn the_strip_shows_the_selected_region() {
        let mut harness = Harness::new();
        let (root, _seen) = strip_view(&mut harness, Some(a_region()));

        assert_eq!(
            with_class(&mut harness, root, "region-strip").len(),
            1,
            "the strip exists for the selected region"
        );
        assert_eq!(
            with_class(&mut harness, root, "region-name").len(),
            1,
            "the name is a text field"
        );
        let swatches = with_class(&mut harness, root, "swatch");
        assert_eq!(swatches.len(), 8, "the whole palette is offered");
        assert_eq!(
            with_class(&mut harness, root, "c2").len(),
            1,
            "the region's own palette slot is one of them"
        );
        assert_eq!(
            with_class(&mut harness, root, "active").len(),
            4,
            "the colour slot, the looping flag and both stems (an empty set ticks all) show active"
        );
        assert_eq!(
            with_class(&mut harness, root, "region-stem").len(),
            2,
            "one toggle per stem of the project"
        );
        assert_eq!(with_class(&mut harness, root, "region-loop-play").len(), 1);
        assert_eq!(
            with_class(&mut harness, root, "region-export-button").len(),
            1
        );
        assert_eq!(with_class(&mut harness, root, "region-delete").len(), 1);
    }

    /// **Without a selected region there is no strip at all.**
    #[test]
    fn the_strip_is_absent_without_a_selection() {
        let mut harness = Harness::new();
        let (root, _seen) = strip_view(&mut harness, None);
        assert!(with_class(&mut harness, root, "region-strip").is_empty());
        assert!(with_class(&mut harness, root, "region-name").is_empty());
    }

    /// **Every button of the strip sends its own message** — the window turns them
    /// into commands (headless in [`crate::region_strip::strip_command`]).
    #[test]
    fn the_buttons_of_the_strip_send_their_messages() {
        let mut harness = Harness::new();
        let (root, seen) = strip_view(&mut harness, Some(a_region()));

        press(&mut harness, root, "c5", 0.0);
        press(&mut harness, root, "region-loop", 30.0);
        press(&mut harness, root, "region-loop-play", 60.0);
        press(&mut harness, root, "region-export-button", 90.0);
        press(&mut harness, root, "region-delete", 120.0);

        assert_eq!(
            *seen.borrow(),
            vec![
                ShellEvent::RegionStrip(StripMsg::Colour(5)),
                ShellEvent::RegionStrip(StripMsg::Looping(false)),
                ShellEvent::RegionStrip(StripMsg::LoopPlayback),
                ShellEvent::RegionStrip(StripMsg::OpenExport),
                ShellEvent::RegionStrip(StripMsg::Delete),
            ],
            "each button asks for its own thing, in order"
        );
    }

    /// **A stem's toggle asks for that stem** — with an empty set the stem shows
    /// ticked, so the first press unticks it (the explicit set follows).
    #[test]
    fn a_stems_toggle_asks_for_that_stem() {
        let mut harness = Harness::new();
        let (root, seen) = strip_view(&mut harness, Some(a_region()));

        let toggles = with_class(&mut harness, root, "region-stem");
        assert_eq!(toggles.len(), 2);
        harness.set_bounds(toggles[1], BoundingBox::from_min_max(0.0, 0.0, 60.0, 24.0));
        harness.click_at(30.0, 12.0);

        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::RegionStrip(StripMsg::ToggleStem(StemId(2)))]
        );
    }

    /// **The name field commits the new name as a strip message** — driven on a plain
    /// field, because a field nested in a binding ignores keystrokes headlessly (the
    /// quirk Task 20 documented); the closure is the production one.
    #[test]
    fn the_name_field_commits_the_rename() {
        let mut harness = Harness::new();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let recorder = Recorder {
            seen: Rc::clone(&seen),
        };
        harness.cx().with_current(Entity::root(), |cx| {
            recorder.build(cx);
        });
        let field = name_field(harness.cx(), "Verse".to_owned()).entity();
        harness.set_bounds(field, BoundingBox::from_min_max(0.0, 0.0, 160.0, 24.0));
        harness.click_at(10.0, 12.0);
        harness.route(WindowEvent::CharInput('X'));
        harness.route(WindowEvent::KeyDown(Code::Enter, None));

        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::RegionStrip(StripMsg::Rename("X".to_owned()))],
            "the commit carries the edited text: the click selected the old name, the keystroke replaced it"
        );
    }
}
