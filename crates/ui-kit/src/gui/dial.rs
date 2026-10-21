//! The Vizia view of a dial: a thin shell around [`DialModel`].

use std::time::Instant;

use accesskit::ActionData;
use vizia_core::prelude::*;

use super::sync::{SCROLL_IDLE, SyncTick};
use crate::input::{ControlKey, Controller, DialInput, DialModel, logical};
use crate::value::ValueRange;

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
    /// Whether the value label is drawn (spec §5, `show_value`); visual only —
    /// the accessibility tree carries the value either way.
    show: Signal<bool>,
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
        let show = Signal::new(true);
        let caption = model.meta().name().to_owned();
        let ticks = model.tick_positions().len();
        let from_centre = arc_from_centre(model.meta().range());
        let name = caption.clone();

        Self {
            model,
            controller,
            position,
            text,
            show,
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
                    from_centre,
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
            Label::new(cx, text)
                .class("ui-dial-value")
                .hoverable(false)
                // Visual only: assistive tech reads the value off the dial's own
                // node (`text_value`/`numeric_value`), which this does not touch.
                .display(show.map(|shown| if *shown { Display::Flex } else { Display::None }));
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

    /// The step assistive tech is told about, in percent of range — the scale
    /// `numeric_value` travels in: one point per percent for a continuous dial,
    /// one of the `steps - 1` equal intervals a stepped dial's positions sit on
    /// for a stepped one.
    fn access_step(&self) -> f64 {
        let steps = self.model.tick_positions().len();
        if steps > 1 {
            100.0 / (steps - 1) as f64
        } else {
            1.0
        }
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
        // Assistive tech drives the dial through action requests (I3): one step per
        // increment/decrement — an AT action *is* one step, so it never carries the
        // fine modifier — and `SetValue`'s payload is percent of range, the scale
        // the accessibility node reports.
        WindowEvent::ActionRequest(request) => match request.action {
            Action::Increment => Some(DialInput::Key {
                key: ControlKey::Up,
                fine: false,
            }),
            Action::Decrement => Some(DialInput::Key {
                key: ControlKey::Down,
                fine: false,
            }),
            Action::SetValue => request.data.as_ref().and_then(|data| match data {
                ActionData::NumericValue(percent) => DialInput::set_from_percent(*percent),
                // A `Value` payload (a string) holds no position to set.
                _ => None,
            }),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the arc of a dial for `range` draws from the centre of the sweep
/// (spec §5: "arc from min, or from centre for bipolar ranges").
///
/// Vizia's `ArcTrack` in centre mode anchors its fill at `-90°` — the middle of
/// our sweep, i.e. normalised 0.5, the dial's 12 o'clock. It derives that anchor
/// from the *angles* alone and never from the range, so it is the range's zero
/// only when the zero maps exactly onto the middle of the scale: a symmetric
/// bipolar range on a linear scale. An asymmetric one (−12..24, zero at a third)
/// or a symmetric one on a power scale (zero at 0.707) must keep the centre off,
/// or the fill would grow against the wrong anchor.
fn arc_from_centre(range: &ValueRange) -> bool {
    range.is_bipolar() && range.to_normalized(0.0).get() == 0.5
}

impl View for Dial {
    fn element(&self) -> Option<&'static str> {
        Some("dial")
    }

    /// The range and step behind the value, so a screen reader says "slider 33 of
    /// 100, step 1" instead of "slider 33.3" (I3). Copied from Vizia's own `Knob`
    /// (`views/knob.rs:145–200`); percent of range, the scale `numeric_value`
    /// travels in.
    fn accessibility(&self, _cx: &mut AccessContext, node: &mut AccessNode) {
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(100.0);
        node.set_numeric_value_step(self.access_step());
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
            // **A widget acts on the events that are addressed to it** (the same
            // rule the slider follows): Vizia hands every window event to every
            // view of the window, so a dial that answered all of them would turn
            // with another widget's click and swallow the mouse motion of the
            // whole window.
            if meta.target != cx.current() {
                return;
            }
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

/// Builder modifiers of a [`Dial`] handle.
pub trait DialModifiers {
    /// Shows or hides the value label under the dial (spec §5); shown by default.
    ///
    /// Visual only: assistive tech keeps reading the value off the dial's
    /// accessibility node either way.
    fn show_value(self, show: bool) -> Self;
}

impl DialModifiers for Handle<'_, Dial> {
    fn show_value(self, show: bool) -> Self {
        // The label's `display` binding listens on the view's signal; flipping the
        // signal applies on the next flush (the binding system runs inside it).
        self.modify(|dial| dial.show.set(show))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::binding::{BindingCall, BindingError, MemoryBinding, ParamBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::{Normalized, Steps, ValueFormat, ValueRange};
    use vizia_core::backend::IntoNode;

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

    /// An accessibility `ActionRequest` for `kind`, aimed at `target`'s node — the
    /// shape the platform bridge delivers one in (AccessKit's struct literal names
    /// every field; there is no constructor).
    fn action(kind: Action, target: Entity, data: Option<accesskit::ActionData>) -> WindowEvent {
        WindowEvent::ActionRequest(accesskit::ActionRequest {
            action: kind,
            target_tree: accesskit::TreeId::ROOT,
            target_node: target.accesskit_id(),
            data,
        })
    }

    /// The min, max and step the accessibility tree exposes for `dial`'s slider node.
    ///
    /// Matched by id *and* role: vizia generates child nodes as
    /// `parent_id << 32 | index`, so a root child's id (`0 << 32 | n`) collides
    /// with the id of entity `n` (`IntoNode for Entity` is just `index()`).
    fn access_range(
        harness: &mut Harness,
        dial: Entity,
    ) -> (Option<f64>, Option<f64>, Option<f64>) {
        harness.backend.process_tree_updates();
        harness
            .cx()
            .tree_updates
            .iter()
            .flatten()
            .flat_map(|update| update.nodes.iter())
            .find(|(id, node)| *id == dial.accesskit_id() && node.role() == Role::Slider)
            .map(|(_, node)| {
                (
                    node.min_numeric_value(),
                    node.max_numeric_value(),
                    node.numeric_value_step(),
                )
            })
            .expect("the dial's node reaches the accessibility tree")
    }

    /// A four-step binding, for the stepped half of the range/step test.
    fn reduction() -> Rc<MemoryBinding> {
        Rc::new(MemoryBinding::new(
            ParamMeta::stepped(
                "gr",
                "Reduction",
                Steps::new([1.0, 3.0, 7.0, 10.0]).unwrap(),
                3.0,
                ValueFormat::Db { precision: 0 },
            )
            .unwrap(),
        ))
    }

    #[test]
    fn the_access_node_has_a_range_and_a_step() {
        // A continuous dial reports its percent-of-range scale — the same scale
        // `numeric_value` travels in — one point per percent.
        let mut harness = Harness::new();
        let dial = Dial::new(harness.cx(), Controller::new(wet())).entity();
        assert_eq!(
            access_range(&mut harness, dial),
            (Some(0.0), Some(100.0), Some(1.0)),
            "min, max and the one-point step of a continuous dial"
        );

        // A stepped dial's positions sit on `steps - 1` equal intervals, so one
        // step of the scale is `100 / (steps - 1)` percent of the range.
        let mut harness = Harness::new();
        let dial = Dial::new(harness.cx(), Controller::new(reduction())).entity();
        let (min, max, step) = access_range(&mut harness, dial);
        assert_eq!((min, max), (Some(0.0), Some(100.0)));
        assert_eq!(
            step,
            Some(100.0 / 3.0),
            "four steps → three intervals of 100/3 percent"
        );
    }

    #[test]
    fn increment_and_decrement_actions_step_the_value() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();

        harness.send(dial, action(Action::Increment, dial, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.51)),
                BindingCall::End
            ],
            "Increment steps like ArrowUp: one complete gesture"
        );

        harness.send(dial, action(Action::Decrement, dial, None));
        let calls = binding.calls();
        assert_eq!(calls.len(), 6, "Decrement is its own gesture: {calls:?}");
        assert_eq!(calls[3], BindingCall::Begin);
        assert_eq!(calls[5], BindingCall::End);
        assert!(
            matches!(calls[4], BindingCall::Set(v) if (v.get() - 0.5).abs() < 1e-6),
            "Decrement steps back to where the dial started: {calls:?}"
        );
    }

    #[test]
    fn set_value_action_sets_an_absolute_value() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(
            dial,
            action(
                Action::SetValue,
                dial,
                Some(accesskit::ActionData::NumericValue(25.0)),
            ),
        );
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.25)),
                BindingCall::End
            ],
            "SetValue carries percent of range — 25 → a quarter, one gesture"
        );
    }

    #[test]
    fn actions_on_a_disabled_dial_do_nothing() {
        let mut harness = Harness::new();
        let binding = wet();
        let disabled = Signal::new(false);
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone()))
            .disabled(disabled)
            .entity();
        disabled.set(true);
        // The style binding applies in the binding system at the end of a flush, so
        // the disable is visible to the view on the next tick (as in
        // `disabling_the_dial_mid_drag_ends_the_gesture_on_the_next_sync`).
        harness.sync();
        harness.sync();

        harness.send(dial, action(Action::Increment, dial, None));
        harness.send(
            dial,
            action(
                Action::SetValue,
                dial,
                Some(accesskit::ActionData::NumericValue(75.0)),
            ),
        );
        assert!(
            binding.calls().is_empty(),
            "a disabled dial answers no action: {:?}",
            binding.calls()
        );
    }

    #[test]
    fn a_symmetric_bipolar_dial_draws_from_the_centre() {
        // Symmetric bipolar: the range's zero sits exactly on the middle of the
        // sweep, which is where Vizia's `ArcTrack` anchors a centred arc.
        assert!(arc_from_centre(&ValueRange::linear(-12.0, 12.0).unwrap()));
        // `-12..24` spans zero, but its zero sits a third into the range. Vizia's
        // `ArcTrack` centres on the *middle of the sweep* (normalised 0.5, the
        // dial's 12 o'clock) only — it has no notion of the range's zero — so the
        // centred arc must stay off here or the fill would grow against an anchor
        // that is not the zero.
        assert!(!arc_from_centre(&ValueRange::linear(-12.0, 24.0).unwrap()));
        // …and the anchor is the *normalised* middle, not `min == -max`: on a
        // power scale the zero of `-12..12` lands at 0.707, not at 0.5.
        let power = ValueRange::new(-12.0, 12.0, crate::value::Scale::Power(2.0)).unwrap();
        assert!(!arc_from_centre(&power));
        // Not bipolar: there is no centre to draw from.
        assert!(!arc_from_centre(&ValueRange::linear(0.0, 1.0).unwrap()));
    }

    /// The value label of `dial` — the entity carrying its class. (Not
    /// `last_child()`: a style binding's `Binding` view is also a child of the
    /// dial, ignored and without a cache entry.)
    fn value_label(harness: &mut Harness, dial: Entity) -> Entity {
        EventContext::new_with_current(harness.cx(), dial)
            .get_entities_by_class("ui-dial-value")
            .into_iter()
            .next()
            .expect("the dial has a value label")
    }

    /// Flushes (so style bindings apply), runs one layout pass, and returns the
    /// value label's layout bounds. Layout's `Node::visible` skips `Display::None`,
    /// so a hidden label never receives bounds — `Style.display` itself is
    /// `pub(crate)` in `vizia_core` 0.4 and cannot be read from here (probing note).
    fn laid_out_label_bounds(harness: &mut Harness, dial: Entity) -> BoundingBox {
        harness.sync();
        harness.backend.process_visual_updates();
        let label = value_label(harness, dial);
        harness.backend.cache().get_bounds(label)
    }

    #[test]
    fn show_value_defaults_to_true() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding)).entity();
        assert!(
            harness
                .cx()
                .with_current(dial, |cx| cx.try_data::<Dial>().expect("dial").show.get()),
            "the value label is shown unless asked otherwise"
        );
        // Shown means laid out: the default build gives the label real bounds —
        // the positive control that makes the hiding test below mean anything.
        let bounds = laid_out_label_bounds(&mut harness, dial);
        assert!(
            bounds.w > 0.0 && bounds.h > 0.0,
            "the default build lays the value label out: {bounds:?}"
        );
    }

    #[test]
    fn show_value_false_hides_the_value_label() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone()))
            .show_value(false)
            .entity();
        let bounds = laid_out_label_bounds(&mut harness, dial);
        assert_eq!(
            (bounds.w, bounds.h),
            (0.0, 0.0),
            "layout skipped the hidden label: it never receives bounds"
        );

        // Hiding is visual only: assistive tech still reads the value off the dial.
        harness.backend.process_tree_updates();
        let shown_text = binding.meta().format().format(50.0);
        assert!(
            harness.cx().tree_updates.iter().flatten().any(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == Role::Slider
                        && node.value() == Some(shown_text.as_str())
                        && node.numeric_value() == Some(50.0)
                })
            }),
            "the hidden dial still carries its text ({shown_text}) and numeric value"
        );
    }
}
