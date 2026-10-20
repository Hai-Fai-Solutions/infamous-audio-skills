//! A window-less harness: build views in a plain `Context` and feed them events.
//!
//! The harness is exported behind the `test-support` feature, so a downstream crate — the
//! app shell, a plugin editor, the gallery — can test its own panels:
//!
//! ```
//! use std::rc::Rc;
//! use infamous_ui_kit::binding::{MemoryBinding, ParamMeta};
//! use infamous_ui_kit::gui::prelude::BoundingBox;
//! use infamous_ui_kit::gui::{Toggle, testing::Harness};
//! use infamous_ui_kit::input::Controller;
//!
//! let mut harness = Harness::new();
//! let binding = Rc::new(MemoryBinding::new(ParamMeta::toggle("bypass", "Bypass", false).unwrap()));
//! let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone())).entity();
//! harness.set_bounds(toggle, BoundingBox { x: 0.0, y: 0.0, w: 80.0, h: 24.0 });
//! harness.click_at(10.0, 10.0);
//! assert!(!binding.calls().is_empty());
//! ```
//!
//! The crate re-exports the Vizia prelude as [`super::prelude`], so a downstream test needs
//! no `vizia_core` dependency of its own.

use std::any::Any;

use vizia_core::backend::{BackendContext, WindowDescription};
use vizia_core::events::EventManager;
use vizia_core::prelude::*;

/// Owns a context and an event manager; events are delivered with [`Harness::send`].
///
/// # Usage
///
/// 1. **Build** a view into [`Harness::cx`] and keep its [`Entity`].
/// 2. **Place** it with [`Harness::set_bounds`]: the headless context runs no layout, so a
///    view has no bounds until the test gives it some.
/// 3. **Route** events into it with [`Harness::route`], or with the shortcuts
///    [`Harness::press_at`], [`Harness::release`], [`Harness::move_to`] and
///    [`Harness::click_at`]. [`Harness::send`] delivers a message to one target without the
///    event manager's pre-processing.
/// 4. **Sync** with [`Harness::sync`], which delivers the widget sync tick — the moment a
///    widget re-reads its binding.
///
/// What the harness does **not** do: it runs no layout and no rendering. The bounds are
/// whatever the test sets, nothing is drawn, and no window exists.
pub struct Harness {
    /// The backend context wrapping the headless `Context`.
    pub backend: BackendContext,
    manager: EventManager,
}

impl Harness {
    /// A fresh harness with an empty view tree.
    pub fn new() -> Self {
        let mut harness = Self {
            backend: BackendContext::new(Context::default()),
            manager: EventManager::new(),
        };
        // Register the root entity as a window so the event manager's
        // `internal_state_updates` (hover, double-click, press synthesis) run.
        harness
            .backend
            .add_main_window(Entity::root(), &WindowDescription::default(), 1.0);
        harness.backend.context().windows.insert(
            Entity::root(),
            WindowState {
                window_description: WindowDescription::default(),
                scale_factor: 1.0,
                needs_relayout: false,
                needs_redraw: false,
                redraw_list: Default::default(),
                dirty_rect: None,
                owner: None,
                is_modal: false,
                should_close: false,
                content: None,
            },
        );
        harness
    }

    /// The context to build views into.
    pub fn cx(&mut self) -> &mut Context {
        self.backend.context()
    }

    /// Delivers `message` to `target` only, then runs the event loop until it is quiet.
    pub fn send<M: Any + Send>(&mut self, target: Entity, message: M) {
        // Use a non-window origin so the event manager skips `internal_state_updates`
        // and delivers directly, preserving the original harness behaviour.
        self.backend.send_event(
            Event::new(message)
                .target(target)
                .origin(Entity::null())
                .propagate(Propagation::Direct),
        );
        self.flush();
    }

    /// Delivers a [`SyncTick`](super::SyncTick) to every view.
    pub fn sync(&mut self) {
        self.backend.send_event(super::SyncTick::event());
        self.flush();
    }

    /// Holds or releases the Shift key for the following events.
    pub fn set_shift(&mut self, held: bool) {
        *self.backend.modifiers() = if held {
            Modifiers::SHIFT
        } else {
            Modifiers::empty()
        };
    }

    /// Physical-pixel cursor position seen by `cx.mouse()`.
    pub fn set_cursor(&mut self, x: f32, y: f32) {
        let cx = self.backend.context();
        cx.mouse.cursor_x = x;
        cx.mouse.cursor_y = y;
    }

    /// Layout bounds of `entity` (the headless context runs no layout).
    pub fn set_bounds(&mut self, entity: Entity, bounds: BoundingBox) {
        self.backend.cache().set_bounds(entity, bounds);
    }

    /// `cx.scale_factor()` for the following events (default 1.0).
    pub fn set_scale_factor(&mut self, scale: f64) {
        self.backend.set_scale_factor(scale);
    }

    /// Delivers `event` from the window origin through the manager's pre-processing
    /// (capture, hover, double-click detection, press synthesis), then runs the loop until quiet.
    ///
    /// The headless context runs no layout pass, so `cx.hovered` cannot be discovered by the
    /// event manager's own hover system for mouse-button/scroll events. Before those events,
    /// `route` injects a synthetic `MouseMove` directed at the root so that the manager's hover
    /// system updates `cx.hovered` from the supplied bounds; the actual event then follows with
    /// the correct target.
    pub fn route(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::MouseDown(_)
            | WindowEvent::MouseUp(_)
            | WindowEvent::MouseScroll(_, _) => {
                let cx = self.backend.context();
                let x = cx.mouse.cursor_x;
                let y = cx.mouse.cursor_y;
                self.backend.send_event(
                    Event::new(WindowEvent::MouseMove(x, y))
                        .target(Entity::root())
                        .origin(Entity::root())
                        .propagate(Propagation::Direct),
                );
                self.flush();
            }
            _ => {}
        }

        self.backend.emit_window_event(Entity::root(), event);
        self.flush();
    }

    /// `set_cursor` + `route(MouseDown(Left))`.
    pub fn press_at(&mut self, x: f32, y: f32) {
        self.set_cursor(x, y);
        self.route(WindowEvent::MouseDown(MouseButton::Left));
    }

    /// `route(MouseUp(Left))`.
    pub fn release(&mut self) {
        self.route(WindowEvent::MouseUp(MouseButton::Left));
    }

    /// `set_cursor` + `route(MouseMove(x, y))`.
    pub fn move_to(&mut self, x: f32, y: f32) {
        self.set_cursor(x, y);
        self.route(WindowEvent::MouseMove(x, y));
    }

    /// `press_at` then `release` — two of these within 500 ms are a double click.
    pub fn click_at(&mut self, x: f32, y: f32) {
        self.press_at(x, y);
        self.release();
    }

    fn flush(&mut self) {
        self.manager.flush_events(self.backend.context(), |_| {});
    }
}

impl Default for Harness {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    struct Probe {
        log: Rc<RefCell<Vec<String>>>,
    }

    impl Probe {
        fn new(log: Rc<RefCell<Vec<String>>>) -> Self {
            Self { log }
        }
    }

    impl View for Probe {
        fn element(&self) -> Option<&'static str> {
            Some("probe")
        }

        fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
            event.map(|window_event: &WindowEvent, _| {
                self.log.borrow_mut().push(format!("{:?}", window_event));
                if matches!(window_event, WindowEvent::MouseDown(_)) {
                    let cursor = (cx.mouse().cursor_x, cx.mouse().cursor_y);
                    let scale = cx.scale_factor();
                    self.log
                        .borrow_mut()
                        .push(format!("cursor={:?} scale={}", cursor, scale));
                }
            });
        }
    }

    fn probe(log: Rc<RefCell<Vec<String>>>, cx: &mut Context) -> Entity {
        Probe::new(log).build(cx, |_| {}).entity()
    }

    #[test]
    fn a_routed_click_reaches_the_view_under_the_cursor() {
        let mut harness = Harness::new();
        let log = Rc::new(RefCell::new(Vec::new()));
        let entity = probe(log.clone(), harness.cx());
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 100.0, 100.0));

        harness.click_at(10.0, 10.0);

        let log = log.borrow();
        assert!(log.iter().any(|entry| entry == "MouseDown(Left)"));
        assert!(log.iter().any(|entry| entry == "MouseUp(Left)"));
        let down_pos = log.iter().position(|e| e == "MouseDown(Left)").unwrap();
        let up_pos = log.iter().position(|e| e == "MouseUp(Left)").unwrap();
        assert!(down_pos < up_pos, "MouseDown must arrive before MouseUp");
    }

    #[test]
    fn a_second_quick_click_is_a_double_click_and_the_second_press_is_consumed() {
        let mut harness = Harness::new();
        let log = Rc::new(RefCell::new(Vec::new()));
        let entity = probe(log.clone(), harness.cx());
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 100.0, 100.0));

        harness.click_at(10.0, 10.0);
        harness.click_at(10.0, 10.0);

        let log = log.borrow();
        assert!(log.iter().any(|entry| entry == "MouseDoubleClick(Left)"));
        assert_eq!(
            log.iter()
                .filter(|entry| *entry == "MouseDown(Left)")
                .count(),
            1,
            "the second MouseDown must be consumed and replaced by MouseDoubleClick"
        );
    }

    #[test]
    fn the_cursor_and_the_scale_factor_are_visible_to_the_view() {
        let mut harness = Harness::new();
        let log = Rc::new(RefCell::new(Vec::new()));
        let entity = probe(log.clone(), harness.cx());
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 100.0, 100.0));

        harness.set_scale_factor(2.0);
        harness.press_at(42.0, 24.0);

        let log = log.borrow();
        assert!(
            log.iter()
                .any(|entry| entry == "cursor=(42.0, 24.0) scale=2"),
            "cursor and scale factor must be readable through EventContext; log: {:?}",
            *log
        );
    }

    #[test]
    fn send_still_delivers_without_preprocessing() {
        let mut harness = Harness::new();
        let log = Rc::new(RefCell::new(Vec::new()));
        let entity = probe(log.clone(), harness.cx());

        harness.send(entity, WindowEvent::MouseDown(MouseButton::Left));
        harness.send(entity, WindowEvent::MouseDown(MouseButton::Left));

        assert_eq!(
            log.borrow()
                .iter()
                .filter(|entry| *entry == "MouseDown(Left)")
                .count(),
            2,
            "send must bypass double-click pre-processing and deliver both presses"
        );
    }

    #[test]
    fn a_routed_move_reaches_the_view_under_the_cursor() {
        let mut harness = Harness::new();
        let log = Rc::new(RefCell::new(Vec::new()));
        let entity = probe(log.clone(), harness.cx());
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 100.0, 100.0));

        harness.move_to(10.0, 10.0);

        assert!(
            log.borrow()
                .iter()
                .any(|entry| entry == "MouseMove(10.0, 10.0)"),
            "move_to must route a MouseMove to the view under the cursor"
        );
    }
}
