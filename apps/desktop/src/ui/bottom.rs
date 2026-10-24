//! The bottom area: the Editor and Rack tabs (spec W5, layout option C).
//!
//! The tab row sits above the content of the open tab. The content is **rebuilt** when
//! the open tab changes: the [`Binding`] on [`Signals::bottom_tab`] shows the editor's
//! own panel (Task 20 fills it) or the rack. Which tab is open is the editor's own
//! decision ([`crate::editor::EditorState`]); the views only ask for a tab with
//! [`ShellEvent::ShowTab`] and read the open one from the signal.

use vizia::prelude::*;

use super::state::{Signals, Ui};
use super::{ShellEvent, rack};
use crate::editor::BottomTab;

/// Builds the tab row and the content of the active tab.
pub fn build(cx: &mut Context, signals: Signals, ui: Ui) -> Handle<'_, VStack> {
    VStack::new(cx, move |cx| {
        HStack::new(cx, move |cx| {
            for (tab, title) in [(BottomTab::Editor, "Editor"), (BottomTab::Rack, "Rack")] {
                // The `active` class follows the open tab. This Vizia revision has no
                // `Handle::toggle_class`; the class goes on the button itself through
                // the view context inside its content closure (the pattern `rack.rs`
                // uses inside `gui::row`), and the memo re-runs when the signal moves.
                let active = Memo::new(move |_| signals.bottom_tab.get() == tab);
                Button::new(cx, move |cx| {
                    cx.toggle_class("active", active);
                    Label::new(cx, title)
                })
                .class("bottom-tab")
                .on_press(move |cx| {
                    cx.emit(ShellEvent::ShowTab(tab));
                });
            }
        })
        .class("bottom-tabs");
        let ui = ui.clone();
        Binding::new(cx, signals.bottom_tab, move |cx| {
            match signals.bottom_tab.get() {
                BottomTab::Editor => {
                    // The editor's own panel: ruler, region bar, lanes and playhead
                    // (Task 20).
                    let editor_ui = ui.clone();
                    super::editor::build(cx, signals, editor_ui);
                }
                BottomTab::Rack => {
                    rack::build(cx, signals, ui.clone());
                }
            }
        });
    })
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

    /// The stylesheet of the shell: the bottom area's rules live in it.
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

    /// The app the rack inside the bottom area talks to: a fake audio device and no
    /// project.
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

    /// The bottom area over `root`, with `tab` open.
    fn bottom(harness: &mut Harness, root: &Path, tab: BottomTab) -> Entity {
        let signals = Signals::new();
        signals.bottom_tab.set(tab);
        build(harness.cx(), signals, app(root)).entity()
    }

    /// Every entity in the subtree of `entity` that carries `class`.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }

    /// **The bottom area offers exactly the two tabs, and one of them is open.**
    ///
    /// Spec W5: the bottom area holds the Editor and the Rack tab. A tab row with no
    /// open tab (or two) leaves the user without the content they clicked for.
    #[test]
    fn the_tab_row_offers_the_editor_and_the_rack_with_one_open() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let bottom = bottom(&mut harness, root.path(), BottomTab::Editor);

        let tabs = with_class(&mut harness, bottom, "bottom-tab");
        assert_eq!(tabs.len(), 2, "the row offers the Editor and the Rack tab");
        // Exactly one *tab* is open. (The open Editor panel carries `active` on its
        // own toolbar buttons — Follow, and the lane height that matches — so the
        // tabs themselves are asked, not the whole subtree.)
        let open = tabs
            .iter()
            .filter(|tab| with_class(&mut harness, **tab, "active").contains(tab))
            .count();
        assert_eq!(open, 1, "exactly one tab is open");
        assert!(
            with_class(&mut harness, tabs[0], "active").contains(&tabs[0]),
            "the Editor tab is the open one at the start"
        );
        assert_eq!(
            with_class(&mut harness, bottom, "editor-panel").len(),
            1,
            "the open tab's content is shown"
        );
    }

    /// **The open tab decides what the bottom area shows.**
    ///
    /// The content is a `Binding` on the tab signal: clicking the other tab must
    /// replace the editor's panel with the rack (and back), not stack them.
    #[test]
    fn the_open_tab_decides_what_the_bottom_area_shows() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let signals = Signals::new();
        let bottom = build(harness.cx(), signals, app(root.path())).entity();

        assert_eq!(with_class(&mut harness, bottom, "editor-panel").len(), 1);
        assert_eq!(with_class(&mut harness, bottom, "rack").len(), 0);

        signals.bottom_tab.set(BottomTab::Rack);
        harness.sync();
        assert_eq!(
            with_class(&mut harness, bottom, "editor-panel").len(),
            0,
            "the editor's panel is gone while the Rack tab is open"
        );
        assert_eq!(
            with_class(&mut harness, bottom, "rack").len(),
            1,
            "the rack shows while the Rack tab is open"
        );

        signals.bottom_tab.set(BottomTab::Editor);
        harness.sync();
        assert_eq!(
            with_class(&mut harness, bottom, "editor-panel").len(),
            1,
            "the Editor tab brings its panel back"
        );
        assert_eq!(with_class(&mut harness, bottom, "rack").len(), 0);
    }

    /// **Pressing a tab button asks for that tab.**
    ///
    /// The button only emits `ShellEvent::ShowTab`; the window's root turns it into
    /// [`EditorState::show`](crate::editor::EditorState::show) and the heartbeat
    /// writes the signal back — so the event the button sends is the one thing the
    /// view itself has to get right.
    #[test]
    fn pressing_a_tab_button_asks_for_that_tab() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = shell();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let recorder = Recorder {
            seen: Rc::clone(&seen),
        };
        harness.cx().with_current(Entity::root(), |cx| {
            recorder.build(cx);
        });

        let signals = Signals::new();
        let bottom = build(harness.cx(), signals, app(root.path())).entity();
        let tabs = with_class(&mut harness, bottom, "bottom-tab");
        assert_eq!(tabs.len(), 2);
        harness.set_bounds(tabs[0], BoundingBox::from_min_max(0.0, 0.0, 80.0, 28.0));
        harness.set_bounds(tabs[1], BoundingBox::from_min_max(80.0, 0.0, 160.0, 28.0));

        harness.click_at(120.0, 14.0);
        assert_eq!(
            *seen.borrow(),
            vec![ShellEvent::ShowTab(BottomTab::Rack)],
            "the Rack tab button asks for the Rack tab"
        );
        harness.click_at(40.0, 14.0);
        assert_eq!(
            *seen.borrow(),
            vec![
                ShellEvent::ShowTab(BottomTab::Rack),
                ShellEvent::ShowTab(BottomTab::Editor)
            ],
            "the Editor tab button asks for the Editor tab"
        );
    }
}
