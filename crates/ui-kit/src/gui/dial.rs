//! The Vizia view of a dial: a thin shell around [`DialModel`].

use std::time::Instant;

use vizia_core::prelude::*;

use super::sync::{SCROLL_IDLE, SyncTick};
use crate::input::{ControlKey, Controller, DialInput, DialModel, logical};

/// Events a test or the application can send to a dial directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialEvent {
    /// End a scroll gesture now (the sync tick does this after [`SCROLL_IDLE`]).
    ScrollIdle,
}

/// A radial dial, continuous or stepped depending on the parameter.
pub struct Dial {
    model: DialModel,
    controller: Controller,
    position: Signal<f32>,
    text: Signal<String>,
    last_scroll: Option<Instant>,
}

impl Dial {
    /// Builds a dial that drives `controller`'s binding.
    pub fn new(cx: &mut Context, controller: Controller) -> Handle<'_, Self> {
        let controller = controller.widget("dial");
        let binding = controller.binding().clone();
        let mut model = DialModel::new(binding.meta().clone());
        model.set_host_value(binding.normalized());
        let position = Signal::new(model.position().get());
        let text = Signal::new(model.text());
        let caption = model.meta().name().to_owned();
        let ticks = model.tick_positions().len();
        let name = caption.clone();

        Self {
            model,
            controller,
            position,
            text,
            last_scroll: None,
        }
        .build(cx, move |cx| {
            Label::new(cx, caption)
                .class("ui-dial-caption")
                .hoverable(false);
            ZStack::new(cx, move |cx| {
                if ticks > 1 {
                    Ticks::new(
                        cx,
                        Percentage(100.0),
                        Percentage(10.0),
                        Pixels(2.0),
                        300.0,
                        KnobMode::Discrete(ticks),
                    )
                    .class("ui-dial-ticks");
                }
                ArcTrack::new(
                    cx,
                    false,
                    Percentage(100.0),
                    Percentage(15.0),
                    -240.0,
                    60.0,
                    KnobMode::Continuous,
                )
                .value(position)
                .class("ui-dial-track");
                HStack::new(cx, |cx| {
                    Element::new(cx).class("ui-dial-tick");
                })
                .bind(position, move |handle| {
                    handle.rotate(Angle::Deg(position.get() * 300.0 - 150.0));
                })
                .class("ui-dial-head");
            })
            .class("ui-dial-face")
            .hoverable(false);
            Label::new(cx, text).class("ui-dial-value").hoverable(false);
        })
        .class("ui-dial")
        // Deliberate theming hook: themes may style `.ui-dial.stepped`, but v1 ships no rule.
        .toggle_class("stepped", ticks > 1)
        .navigable(true)
        .role(Role::Slider)
        .name(name)
        // Percent of range (position × 100), not the plain value; the real unit travels in
        // `text_value`.
        .numeric_value(position.map(|p| f64::from(*p) * 100.0))
        .text_value(text)
    }

    fn input(&mut self, input: DialInput) {
        let effects = self.model.handle(input);
        self.controller.apply(&effects);
        self.refresh();
    }

    /// Pushes the model into the drawing/accessibility signals.
    ///
    /// Compare-then-set: `Signal::set` has no equality short-circuit, and the sync tick runs
    /// 30 times a second, so an unconditional write would re-run every binding 30×/s while
    /// the dial sits idle.
    fn refresh(&self) {
        let p = self.model.position().get();
        if self.position.get() != p {
            self.position.set(p);
        }
        let t = self.model.text();
        if self.text.get() != t {
            self.text.set(t);
        }
    }

    fn sync(&mut self) {
        self.model
            .set_host_value(self.controller.binding().normalized());
        if let Some(at) = self.last_scroll
            && at.elapsed() >= SCROLL_IDLE
        {
            self.last_scroll = None;
            self.input(DialInput::ScrollIdle);
        }
        self.refresh();
    }

    /// Re-reads the view's and the binding's availability and enables the model to
    /// match, so a control disabled mid-gesture closes it on the next event or tick
    /// (I6) instead of leaving `Begin` open until some later event reaches it.
    fn reconcile(&mut self, cx: &mut EventContext) {
        let effects = self
            .model
            .set_enabled(!cx.is_disabled() && !self.controller.is_unavailable());
        self.controller.apply(&effects);
    }

    /// A wheel gesture that has outlived [`SCROLL_IDLE`](super::sync::SCROLL_IDLE)
    /// ends on the next event the dial sees, whatever it is — not only on a sync
    /// tick (I6).
    fn end_idle_scroll(&mut self) {
        if let Some(at) = self.last_scroll
            && at.elapsed() >= SCROLL_IDLE
        {
            self.last_scroll = None;
            self.input(DialInput::ScrollIdle);
        }
    }
}

/// The pointer state the dial needs from the window: the cursor y already in
/// logical pixels (V2: `cx.mouse()` and move payloads are physical pixels,
/// `cx.scale_factor()` is the divisor), the scale for the move payloads, the
/// fine-adjust modifier, and whether the left button is held.
struct PointerContext {
    cursor_y: f32,
    scale: f64,
    fine: bool,
    left_down: bool,
}

/// Translates a window event into the dial's terms. Pure — table-tested.
fn translate(event: &WindowEvent, pointer: &PointerContext) -> Option<DialInput> {
    match event {
        WindowEvent::MouseDown(MouseButton::Left) => Some(DialInput::PointerDown {
            y: pointer.cursor_y,
        }),
        // A move with the button up is a release the dial never got (I6): end the
        // gesture instead of dragging.
        WindowEvent::MouseMove(_, _) if !pointer.left_down => Some(DialInput::PointerUp),
        WindowEvent::MouseMove(_, y) => Some(DialInput::PointerMove {
            y: logical(*y, pointer.scale),
            fine: pointer.fine,
        }),
        WindowEvent::MouseUp(MouseButton::Left) => Some(DialInput::PointerUp),
        WindowEvent::MouseDoubleClick(MouseButton::Left) => Some(DialInput::DoubleClick),
        WindowEvent::MouseScroll(_, y) if *y != 0.0 => Some(DialInput::Scroll {
            notches: *y,
            fine: pointer.fine,
        }),
        // Losing focus ends the gesture too (I6): the user is elsewhere now.
        WindowEvent::FocusOut => Some(DialInput::PointerUp),
        WindowEvent::KeyDown(code, _) => control_key(*code).map(|key| DialInput::Key {
            key,
            fine: pointer.fine,
        }),
        _ => None,
    }
}

impl View for Dial {
    fn element(&self) -> Option<&'static str> {
        Some("dial")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| {
            self.reconcile(cx);
            self.sync();
        });
        event.map(|e: &DialEvent, _| match e {
            DialEvent::ScrollIdle => {
                self.last_scroll = None;
                self.input(DialInput::ScrollIdle);
            }
        });
        event.map(|window_event, meta| {
            self.reconcile(cx);
            self.end_idle_scroll();
            let scale = f64::from(cx.scale_factor());
            let pointer = PointerContext {
                cursor_y: logical(cx.mouse().cursor_y, scale),
                scale,
                fine: cx.modifiers().shift(),
                left_down: cx.mouse().left.state == MouseButtonState::Pressed,
            };
            match window_event {
                WindowEvent::MouseDown(MouseButton::Left) => {
                    // A press starts a fresh gesture; drop any wheel residue so the next
                    // sync tick cannot inject a zombie ScrollIdle into it.
                    self.last_scroll = None;
                    cx.capture();
                    cx.focus_with_visibility(false);
                }
                WindowEvent::MouseUp(MouseButton::Left) => cx.release(),
                // The recovery path for a lost release: the window saw it, the dial
                // did not; drop the capture so later events route normally.
                WindowEvent::MouseMove(_, _) if !pointer.left_down => cx.release(),
                WindowEvent::MouseScroll(_, y) if *y != 0.0 => {
                    self.last_scroll = Some(Instant::now())
                }
                _ => {}
            }
            if let Some(input) = translate(window_event, &pointer) {
                self.input(input);
                // The dial owns these events now (M8): they must not bubble to a
                // parent that would act on them too.
                meta.consume();
            }
        });
    }
}

/// Maps a physical key to the keys every control understands.
pub(super) fn control_key(code: Code) -> Option<ControlKey> {
    match code {
        Code::ArrowUp | Code::ArrowRight => Some(ControlKey::Up),
        Code::ArrowDown | Code::ArrowLeft => Some(ControlKey::Down),
        Code::PageUp => Some(ControlKey::PageUp),
        Code::PageDown => Some(ControlKey::PageDown),
        Code::Home => Some(ControlKey::Home),
        Code::End => Some(ControlKey::End),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::binding::{BindingCall, BindingError, MemoryBinding, ParamBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::{Normalized, ValueFormat, ValueRange};

    fn wet() -> Rc<MemoryBinding> {
        Rc::new(MemoryBinding::new(
            ParamMeta::continuous(
                "wet",
                "Wet",
                ValueRange::linear(0.0, 100.0).unwrap(),
                50.0,
                ValueFormat::Percent { precision: 0 },
            )
            .unwrap(),
        ))
    }

    #[test]
    fn keys_drive_the_binding_through_the_view() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(dial, WindowEvent::KeyDown(Code::PageUp, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.6)),
                BindingCall::End
            ]
        );
    }

    #[test]
    fn the_shift_modifier_makes_keys_fine() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.set_shift(true);
        harness.send(dial, WindowEvent::KeyDown(Code::PageUp, None));
        assert!((binding.normalized().get() - 0.51).abs() < 1e-6);
    }

    #[test]
    fn a_double_click_resets_to_the_default() {
        let mut harness = Harness::new();
        let binding = wet();
        binding.set_from_host(Normalized::new(0.9));
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(dial, WindowEvent::MouseDoubleClick(MouseButton::Left));
        assert!((binding.normalized().get() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn scrolling_opens_a_gesture_that_the_idle_event_closes() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(dial, WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::Set(Normalized::new(0.51)))
        );
        harness.send(dial, DialEvent::ScrollIdle);
        assert_eq!(binding.calls().last(), Some(&BindingCall::End));
    }

    #[test]
    fn a_recent_scroll_is_not_closed_by_a_sync_tick() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(dial, WindowEvent::MouseScroll(0.0, 1.0));
        // The wheel was just used, so `last_scroll` is fresh: a tick arriving before
        // `SCROLL_IDLE` has elapsed must leave the gesture open (the positive half — a tick
        // *after* the idle window — is `the_wheel_gesture_ends_when_the_sync_tick_outlives_the_idle_window`).
        harness.sync();
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::Set(Normalized::new(0.51))),
            "a tick must not end a scroll gesture that is still open"
        );
    }

    #[test]
    fn the_wheel_gesture_ends_when_the_sync_tick_outlives_the_idle_window() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(dial, WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::Set(Normalized::new(0.51))),
            "the wheel opened a scroll gesture"
        );
        // Production ends a wheel gesture from `sync()` once `last_scroll` has outlived
        // `SCROLL_IDLE` (the `DialEvent` above is only the test/application shortcut); the
        // harness has no clock, so sleep past the window for real.
        std::thread::sleep(SCROLL_IDLE + std::time::Duration::from_millis(100));
        harness.sync();
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::End),
            "a tick after the idle window ends the wheel gesture"
        );
    }

    #[test]
    fn a_sync_tick_does_not_echo_to_the_binding() {
        let mut harness = Harness::new();
        let binding = wet();
        Dial::new(harness.cx(), Controller::new(binding.clone()));
        binding.set_from_host(Normalized::new(0.25));
        harness.sync();
        assert!(
            binding.calls().is_empty(),
            "host changes are not echoed back"
        );
    }

    /// The position the built view is showing — what the drawing and the accessibility
    /// signals carry (the same seam `toggle.rs`'s `drawn` uses).
    fn drawn(harness: &mut Harness, entity: Entity) -> f32 {
        harness.cx().with_current(entity, |cx| {
            cx.try_data::<Dial>()
                .expect("the dial view is registered under its entity")
                .position
                .get()
        })
    }

    #[test]
    fn a_drag_moves_the_value_by_the_pointer_travel() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.set_bounds(dial, BoundingBox::from_min_max(0.0, 0.0, 100.0, 200.0));
        harness.press_at(50.0, 100.0);
        harness.move_to(50.0, 50.0);
        harness.release();
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.75)),
                BindingCall::End
            ],
            "50 logical px up is a quarter of the range, one Begin..End pair"
        );
    }

    #[test]
    fn on_a_2x_display_the_same_logical_travel_moves_the_same_amount() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.set_bounds(dial, BoundingBox::from_min_max(0.0, 0.0, 100.0, 400.0));
        harness.set_scale_factor(2.0);
        harness.press_at(50.0, 200.0);
        harness.move_to(50.0, 100.0);
        harness.release();
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.75)),
                BindingCall::End
            ],
            "100 physical px at scale 2 is the same 50 logical px as the test above"
        );
    }

    #[test]
    fn disabling_the_dial_mid_drag_ends_the_gesture_on_the_next_sync() {
        let mut harness = Harness::new();
        let binding = wet();
        let disabled = Signal::new(false);
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone()))
            .disabled(disabled)
            .entity();
        harness.set_bounds(dial, BoundingBox::from_min_max(0.0, 0.0, 100.0, 200.0));
        harness.press_at(50.0, 100.0);
        harness.move_to(50.0, 50.0);
        disabled.set(true);
        // A style binding re-runs in the binding system at the end of a flush, so the
        // disable becomes visible to the view on the next tick.
        harness.sync();
        harness.sync();
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.75)),
                BindingCall::End
            ],
            "the open drag is closed by the tick that sees the disable"
        );
    }

    #[test]
    fn moving_without_the_button_down_is_a_release() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.set_bounds(dial, BoundingBox::from_min_max(0.0, 0.0, 100.0, 200.0));
        harness.press_at(50.0, 100.0);
        // The window saw the release but its event never reached the dial (consumed by
        // an intermediate view): the button state is up while the drag is still open.
        harness.cx().mouse.left.state = MouseButtonState::Released;
        harness.move_to(50.0, 50.0);
        assert_eq!(
            binding.calls(),
            vec![BindingCall::Begin, BindingCall::End],
            "the first move after a lost release ends the gesture and moves nothing"
        );
        harness.move_to(50.0, 0.0);
        assert_eq!(
            binding.calls(),
            vec![BindingCall::Begin, BindingCall::End],
            "further moves are inert"
        );
    }

    #[test]
    fn losing_focus_ends_the_gesture() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.set_bounds(dial, BoundingBox::from_min_max(0.0, 0.0, 100.0, 200.0));
        harness.press_at(50.0, 100.0);
        // Focus moves away (Tab to the next control): the dial gets `FocusOut`.
        harness.cx().with_current(Entity::root(), |cx| cx.focus());
        harness.sync();
        assert_eq!(
            binding.calls(),
            vec![BindingCall::Begin, BindingCall::End],
            "losing focus closes the open gesture"
        );
    }

    #[test]
    fn an_idle_wheel_gesture_ends_on_the_next_event_even_without_a_sync_tick() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(dial, WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::Set(Normalized::new(0.51))),
            "the wheel opened a gesture"
        );
        std::thread::sleep(SCROLL_IDLE + std::time::Duration::from_millis(100));
        // Any event the dial sees — even one it ignores — closes the idle wheel gesture.
        harness.send(dial, WindowEvent::KeyDown(Code::KeyA, None));
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::End),
            "the next event ended the wheel gesture without a sync tick"
        );
    }

    #[test]
    fn a_sync_tick_follows_the_host_value() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        binding.set_from_host(Normalized::new(0.25));
        harness.sync();
        assert!(
            (drawn(&mut harness, dial) - 0.25).abs() < 1e-6,
            "the tick pulled the host value into the view's signals"
        );
        assert!(binding.calls().is_empty(), "without echoing anything back");
    }

    /// A view that logs the window events it sees, to watch what bubbles past it.
    struct Listener {
        log: Rc<RefCell<Vec<String>>>,
    }

    impl Listener {
        fn new(log: Rc<RefCell<Vec<String>>>) -> Self {
            Self { log }
        }
    }

    impl View for Listener {
        fn element(&self) -> Option<&'static str> {
            Some("listener")
        }

        fn event(&mut self, _: &mut EventContext, event: &mut Event) {
            event.map(|window_event: &WindowEvent, _| match window_event {
                WindowEvent::MouseDown(MouseButton::Left)
                | WindowEvent::MouseScroll(_, _)
                | WindowEvent::KeyDown(_, _) => {
                    self.log.borrow_mut().push(format!("{:?}", window_event))
                }
                _ => {}
            });
        }
    }

    #[test]
    fn handled_events_are_consumed() {
        let mut harness = Harness::new();
        let binding = wet();
        let log = Rc::new(RefCell::new(Vec::new()));
        let parent = Listener::new(log.clone())
            .build(harness.cx(), |_| {})
            .entity();
        let dial = harness.cx().with_current(parent, |cx| {
            Dial::new(cx, Controller::new(binding.clone())).entity()
        });
        harness.set_bounds(dial, BoundingBox::from_min_max(0.0, 0.0, 100.0, 200.0));
        harness.set_cursor(50.0, 100.0);
        harness.route(WindowEvent::MouseScroll(0.0, 1.0));
        harness.press_at(50.0, 100.0);
        harness.route(WindowEvent::KeyDown(Code::PageUp, None));
        let seen = log
            .borrow()
            .iter()
            .filter(|entry| {
                entry.starts_with("MouseScroll")
                    || entry.starts_with("MouseDown")
                    || entry.starts_with("KeyDown")
            })
            .count();
        assert_eq!(
            seen,
            0,
            "the parent view saw none of the events the dial handled; log: {:?}",
            *log.borrow()
        );
    }

    /// A binding that reports `Unavailable` on every `begin_gesture`.
    #[derive(Debug)]
    struct UnavailableBinding {
        inner: Rc<MemoryBinding>,
    }

    impl ParamBinding for UnavailableBinding {
        fn meta(&self) -> &ParamMeta {
            self.inner.meta()
        }

        fn normalized(&self) -> Normalized {
            self.inner.normalized()
        }

        fn begin_gesture(&self) -> Result<(), BindingError> {
            Err(BindingError::Unavailable)
        }

        fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
            self.inner.set_normalized(value)
        }

        fn end_gesture(&self) -> Result<(), BindingError> {
            self.inner.end_gesture()
        }
    }

    #[test]
    fn the_translation_table_maps_events_to_inputs() {
        let down = PointerContext {
            cursor_y: 40.0,
            scale: 2.0,
            fine: true,
            left_down: true,
        };
        assert_eq!(
            translate(&WindowEvent::MouseDown(MouseButton::Left), &down),
            Some(DialInput::PointerDown { y: 40.0 }),
        );
        assert_eq!(
            translate(&WindowEvent::MouseMove(10.0, 90.0), &down),
            Some(DialInput::PointerMove {
                y: 45.0,
                fine: true
            }),
        );
        let up = PointerContext {
            cursor_y: 40.0,
            scale: 2.0,
            fine: false,
            left_down: false,
        };
        assert_eq!(
            translate(&WindowEvent::MouseMove(10.0, 90.0), &up),
            Some(DialInput::PointerUp),
            "a move with the button up is a lost release"
        );
        assert_eq!(
            translate(&WindowEvent::FocusOut, &up),
            Some(DialInput::PointerUp)
        );
        assert_eq!(
            translate(&WindowEvent::KeyDown(Code::PageUp, None), &up),
            Some(DialInput::Key {
                key: ControlKey::PageUp,
                fine: false
            }),
        );
        assert_eq!(
            translate(&WindowEvent::KeyDown(Code::KeyA, None), &up),
            None
        );
        assert_eq!(translate(&WindowEvent::MouseScroll(0.0, 0.0), &up), None);
        assert_eq!(translate(&WindowEvent::MouseEnter, &up), None);
    }

    #[test]
    fn an_unavailable_binding_disables_the_dial() {
        let mut harness = Harness::new();
        let inner = wet();
        let binding = Rc::new(UnavailableBinding {
            inner: inner.clone(),
        });
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.set_bounds(dial, BoundingBox::from_min_max(0.0, 0.0, 100.0, 200.0));
        harness.press_at(50.0, 100.0);
        harness.move_to(50.0, 50.0);
        harness.sync();
        assert!(
            inner.calls().is_empty(),
            "the refused gesture reaches nothing"
        );
        assert!(
            (drawn(&mut harness, dial) - 0.5).abs() < 1e-6,
            "the dial never moved: the unavailable binding disabled it"
        );
    }
}
