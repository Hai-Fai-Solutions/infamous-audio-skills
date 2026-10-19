//! The gallery's view tree, built without a window.
//!
//! The kit's exported harness builds the tree in a plain context, so the gallery can be
//! checked without a display: what it shows, and that it closes itself when it is told to.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use infamous_gallery::arm_close;
use infamous_gallery::build_gallery;
use infamous_gallery::options::Options;
use infamous_ui_kit::gui::prelude::{
    Entity, Event, EventContext, GenerationalId, Model, WindowEvent,
};
use infamous_ui_kit::gui::testing::Harness;
use infamous_ui_kit::theme::ThemeId;

/// Counts the window's close requests.
struct CloseProbe(Rc<Cell<usize>>);

impl Model for CloseProbe {
    fn event(&mut self, _cx: &mut EventContext, event: &mut Event) {
        event.map(|window_event: &WindowEvent, _| {
            if matches!(window_event, WindowEvent::WindowClose) {
                self.0.set(self.0.get() + 1);
            }
        });
    }
}

/// Every entity in `entity`'s subtree carrying `class`, in tree order.
fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
    EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
}

/// Whether `entity` currently carries `class`.
fn has_class(harness: &mut Harness, entity: Entity, class: &str) -> bool {
    with_class(harness, entity, class).contains(&entity)
}

#[test]
fn the_gallery_view_tree_builds_in_both_themes() {
    for theme in [ThemeId::Dark, ThemeId::Light] {
        let mut harness = Harness::new();
        let options = Options {
            theme,
            close_after_seconds: None,
        };
        build_gallery(harness.cx(), &options).expect("the gallery builds");

        // The root carries the theme's class and the surface class the kit installs.
        assert!(
            has_class(&mut harness, Entity::root(), theme.class()),
            "the root carries the {} class",
            theme.name()
        );
        assert!(
            has_class(&mut harness, Entity::root(), "ui-surface"),
            "the root carries the surface class"
        );

        // And the tree holds every widget the gallery shows.
        for class in [
            "ui-panel",
            "ui-dial",
            "ui-meter",
            "ui-slider-track",
            "ui-toggle",
            "ui-selector",
        ] {
            assert!(
                !with_class(&mut harness, Entity::root(), class).is_empty(),
                "the gallery shows a {class}"
            );
        }
    }
}

#[test]
fn the_gallery_closes_after_its_deadline() {
    let mut harness = Harness::new();
    let closes = Rc::new(Cell::new(0));
    let probe = CloseProbe(Rc::clone(&closes));
    harness.cx().with_current(Entity::root(), |cx| {
        probe.build(cx);
    });

    let options = Options {
        theme: ThemeId::Dark,
        close_after_seconds: Some(1),
    };
    build_gallery(harness.cx(), &options).expect("the gallery builds");

    // A second of sync ticks is 31 of them; 40 is comfortably more.
    for _ in 0..40 {
        harness.sync();
    }
    assert_eq!(
        closes.get(),
        1,
        "the gallery asked the window to close exactly once"
    );
}

#[test]
fn a_deadline_already_passed_closes_on_the_next_tick() {
    let mut harness = Harness::new();
    let closes = Rc::new(Cell::new(0));
    let probe = CloseProbe(Rc::clone(&closes));
    harness.cx().with_current(Entity::root(), |cx| {
        probe.build(cx);
    });
    infamous_ui_kit::gui::start_sync(harness.cx());

    // The wall clock, not the tick count: the deadline is already behind us.
    arm_close(harness.cx(), Instant::now() - Duration::from_secs(1));
    harness.sync();
    assert_eq!(
        closes.get(),
        1,
        "the deadline closes the window on the next tick"
    );
}
