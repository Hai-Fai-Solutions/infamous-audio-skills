//! The Vizia views of the slider: the interactive track and the labelled composite.

use std::time::Instant;

use accesskit::ActionData;
use vizia_core::prelude::*;

use super::dial::control_key;
use super::sync::{SCROLL_IDLE, SyncTick};
use crate::input::{ControlKey, Controller, KEY_STEP, SliderInput, SliderModel, track_fraction};

/// Events a test or the application can send to a slider track directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliderEvent {
    /// End a scroll gesture now (the sync tick does this after [`SCROLL_IDLE`]).
    ScrollIdle,
}

/// The signals a slider track keeps up to date; the labels around it read the same signals.
#[derive(Clone, Copy)]
pub struct SliderSignals {
    /// Thumb position, `0..=1`.
    pub position: Signal<f32>,
    /// The live status text.
    pub status: Signal<String>,
}

impl SliderSignals {
    /// Signals initialised from `model`.
    pub fn new(model: &SliderModel) -> Self {
        Self {
            position: Signal::new(model.value().get()),
            status: Signal::new(model.status()),
        }
    }
}

/// The draggable track with its fill and thumb.
pub struct SliderTrack {
    model: SliderModel,
    controller: Controller,
    signals: SliderSignals,
    orientation: Orientation,
    last_scroll: Option<Instant>,
}

impl SliderTrack {
    /// Builds a track for `controller`'s parameter.
    ///
    /// Initialises the caller's `signals` from the host value before first paint, so a
    /// composite (`labeled_slider`, `param_panel`) may construct them with defaults.
    pub fn new(
        cx: &mut Context,
        controller: Controller,
        orientation: Orientation,
        signals: SliderSignals,
    ) -> Handle<'_, Self> {
        let controller = controller.widget("slider");
        let mut model = SliderModel::new(controller.binding().meta().clone());
        model.set_host_value(controller.binding().normalized());
        signals.position.set(model.value().get());
        signals.status.set(model.status());
        let name = model.title().to_owned();
        let position = signals.position;
        let status = signals.status;

        Self {
            model,
            controller,
            signals,
            orientation,
            last_scroll: None,
        }
        .build(cx, move |cx| {
            let fill = HStack::new(cx, |cx| {
                Element::new(cx).class("ui-slider-thumb");
            })
            .class("ui-slider-fill")
            .alignment(Alignment::Right)
            // The fill and the thumb are part of the track, not targets of their
            // own: the track must stay the entity the pointer hits, so that a
            // press on the thumb is a press on the track (see `event`).
            .hoverable(false);
            match orientation {
                Orientation::Horizontal => {
                    fill.width(position.map(|p| Percentage(*p * 100.0)));
                }
                // Decided in Task 23 (screenshot-verified): the fill grows UPWARD from the
                // track's bottom — `.ui-slider-track.vertical .ui-slider-fill` anchors with
                // `bottom: 0px` — matching the bottom-is-minimum vertical input.
                Orientation::Vertical => {
                    fill.height(position.map(|p| Percentage(*p * 100.0)));
                }
            }
        })
        .class("ui-slider-track")
        .toggle_class("vertical", orientation == Orientation::Vertical)
        // Accessibility only: tells assistive tech which way the track runs; it does
        // not affect layout (the `.vertical` class above is the theming hook).
        .orientation(orientation)
        .navigable(true)
        .role(Role::Slider)
        .name(name)
        // Percent of range (position × 100), not the plain value; the real unit travels in
        // `text_value`.
        .numeric_value(position.map(|p| f64::from(*p) * 100.0))
        .text_value(status)
    }

    fn input(&mut self, input: SliderInput) {
        let effects = self.model.handle(input);
        self.controller.apply(&effects);
        self.refresh();
    }

    /// Pushes the model into the drawing/accessibility signals.
    ///
    /// Compare-then-set: `Signal::set` has no equality short-circuit, and the sync tick runs
    /// 30 times a second, so an unconditional write would re-run every binding 30×/s while
    /// the slider sits idle.
    fn refresh(&self) {
        let p = self.model.value().get();
        if self.signals.position.get() != p {
            self.signals.position.set(p);
        }
        let t = self.model.status();
        if self.signals.status.get() != t {
            self.signals.status.set(t);
        }
    }

    fn sync(&mut self) {
        self.model
            .set_host_value(self.controller.binding().normalized());
        if let Some(at) = self.last_scroll
            && at.elapsed() >= SCROLL_IDLE
        {
            self.last_scroll = None;
            self.input(SliderInput::ScrollIdle);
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
    /// ends on the next event the slider sees, whatever it is — not only on a sync
    /// tick (I6).
    fn end_idle_scroll(&mut self) {
        if let Some(at) = self.last_scroll
            && at.elapsed() >= SCROLL_IDLE
        {
            self.last_scroll = None;
            self.input(SliderInput::ScrollIdle);
        }
    }
}

/// The pointer state the slider needs from the window: its track bounds in pixels, the
/// orientation, the cursor position for the press, the fine-adjust modifier, and whether
/// the left button is held. Bounds and pointer share one unit (V2), so no scale factor
/// enters the fraction (I2 does not apply to the slider).
struct SliderPointer {
    bounds: BoundingBox,
    vertical: bool,
    cursor: (f32, f32),
    fine: bool,
    left_down: bool,
}

/// Translates a window event into the slider's terms. Pure — table-tested.
fn translate(event: &WindowEvent, pointer: &SliderPointer) -> Option<SliderInput> {
    let fraction = |x: f32, y: f32| {
        if pointer.vertical {
            track_fraction(pointer.bounds.y, pointer.bounds.h, y, true)
        } else {
            track_fraction(pointer.bounds.x, pointer.bounds.w, x, false)
        }
    };
    match event {
        WindowEvent::MouseDown(MouseButton::Left) => Some(SliderInput::PointerDown {
            fraction: fraction(pointer.cursor.0, pointer.cursor.1),
            fine: pointer.fine,
        }),
        // A move with the button up is a release the slider never got (I6): end the
        // gesture instead of dragging.
        WindowEvent::MouseMove(_, _) if !pointer.left_down => Some(SliderInput::PointerUp),
        WindowEvent::MouseMove(x, y) => Some(SliderInput::PointerMove {
            fraction: fraction(*x, *y),
            fine: pointer.fine,
        }),
        WindowEvent::MouseUp(MouseButton::Left) => Some(SliderInput::PointerUp),
        WindowEvent::MouseDoubleClick(MouseButton::Left) => Some(SliderInput::DoubleClick),
        WindowEvent::MouseScroll(_, y) if *y != 0.0 => Some(SliderInput::Scroll {
            notches: *y,
            fine: pointer.fine,
        }),
        // Losing focus ends the gesture too (I6): the user is elsewhere now.
        WindowEvent::FocusOut => Some(SliderInput::PointerUp),
        WindowEvent::KeyDown(code, _) => control_key(*code).map(|key| SliderInput::Key {
            key,
            fine: pointer.fine,
        }),
        // Assistive tech drives the slider through action requests (I3): one step per
        // increment/decrement — an AT action *is* one step, so it never carries the
        // fine modifier — and `SetValue`'s payload is percent of range, the scale
        // the accessibility node reports.
        WindowEvent::ActionRequest(request) => match request.action {
            Action::Increment => Some(SliderInput::Key {
                key: ControlKey::Up,
                fine: false,
            }),
            Action::Decrement => Some(SliderInput::Key {
                key: ControlKey::Down,
                fine: false,
            }),
            Action::SetValue => request.data.as_ref().and_then(|data| match data {
                ActionData::NumericValue(percent) => SliderInput::set_from_percent(*percent),
                // A `Value` payload (a string) holds no position to set.
                _ => None,
            }),
            _ => None,
        },
        _ => None,
    }
}

impl View for SliderTrack {
    fn element(&self) -> Option<&'static str> {
        Some("slider-track")
    }

    /// The range and step behind the value, so a screen reader says "slider 33 of
    /// 100, step 1" instead of "slider 33.3" (I3). Percent of range, the scale
    /// `numeric_value` travels in: min 0, max 100, and a step of `100 × KEY_STEP` —
    /// one arrow-key press (an AT increment/decrement steps exactly like
    /// ArrowUp/ArrowDown) as one point on that scale. The product is taken in `f32`
    /// first so the percent step is exactly 1.0, not 0.99999998. The orientation is
    /// set on the handle (`.orientation`): `AccessNode` exposes no orientation
    /// setter, and the accessibility system maps the style property onto the node.
    fn accessibility(&self, _cx: &mut AccessContext, node: &mut AccessNode) {
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(100.0);
        node.set_numeric_value_step(f64::from(KEY_STEP * 100.0));
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| {
            self.reconcile(cx);
            self.sync();
        });
        event.map(|e: &SliderEvent, _| match e {
            SliderEvent::ScrollIdle => {
                self.last_scroll = None;
                self.input(SliderInput::ScrollIdle);
            }
        });
        event.map(|window_event, meta| {
            // **A widget acts on the events that are addressed to it.** Vizia hands
            // every window event to every view of the window, so a widget that
            // answered all of them would move the value of *another* widget's
            // click and swallow the mouse motion of the whole window (the window
            // only updates its own pointer position when the event reaches it
            // unconsumed). The target of the event is the entity the pointer (or
            // the keyboard) is on: the track itself, because the fill and the
            // thumb are not hoverable.
            if meta.target != cx.current() {
                return;
            }
            self.reconcile(cx);
            self.end_idle_scroll();
            // Bounds and pointer share one unit (V2), so the scale factor never
            // enters the fraction (I2 does not apply to the slider).
            let pointer = SliderPointer {
                bounds: cx.bounds(),
                vertical: self.orientation == Orientation::Vertical,
                cursor: (cx.mouse().cursor_x, cx.mouse().cursor_y),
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
                // The recovery path for a lost release: the window saw it, the slider
                // did not; drop the capture so later events route normally.
                WindowEvent::MouseMove(_, _) if !pointer.left_down => cx.release(),
                WindowEvent::MouseScroll(_, y) if *y != 0.0 => {
                    self.last_scroll = Some(Instant::now())
                }
                _ => {}
            }
            if let Some(input) = translate(window_event, &pointer) {
                self.input(input);
                // The slider owns these events now (M8): they must not bubble to a
                // parent that would act on them too.
                meta.consume();
            }
        });
    }
}

/// Optional texts of a [`labeled_slider`].
#[derive(Debug, Clone, Default)]
pub struct SliderLabels {
    /// Replaces the left margin label (default: the formatted minimum).
    pub left: Option<String>,
    /// Replaces the right margin label (default: the formatted maximum).
    pub right: Option<String>,
}

/// A slider with a title, a live status value and left and right margin labels.
pub fn labeled_slider(
    cx: &mut Context,
    controller: Controller,
    labels: SliderLabels,
) -> Handle<'_, VStack> {
    let texts = SliderModel::new(controller.binding().meta().clone())
        .with_labels(labels.left, labels.right);
    let signals = SliderSignals::new(&texts);
    let title = texts.title().to_owned();
    let (left, right) = (texts.left_label(), texts.right_label());

    VStack::new(cx, move |cx| {
        HStack::new(cx, |cx| {
            Label::new(cx, title)
                .class("ui-slider-title")
                .hoverable(false);
            Label::new(cx, signals.status)
                .class("ui-slider-status")
                .hoverable(false);
        })
        .class("ui-slider-head");
        SliderTrack::new(cx, controller, Orientation::Horizontal, signals);
        HStack::new(cx, |cx| {
            Label::new(cx, left)
                .class("ui-slider-margin-left")
                .hoverable(false);
            Label::new(cx, right)
                .class("ui-slider-margin-right")
                .hoverable(false);
        })
        .class("ui-slider-margins");
    })
    .class("ui-labeled-slider")
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::binding::{BindingCall, MemoryBinding, ParamBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::{Normalized, ValueFormat, ValueRange};
    use vizia_core::backend::IntoNode;

    fn threshold() -> Rc<MemoryBinding> {
        Rc::new(MemoryBinding::new(
            ParamMeta::continuous(
                "threshold",
                "Threshold",
                ValueRange::linear(-60.0, 0.0).unwrap(),
                -30.0,
                ValueFormat::Db { precision: 1 },
            )
            .unwrap(),
        ))
    }

    fn track(harness: &mut Harness, binding: &Rc<MemoryBinding>) -> (Entity, SliderSignals) {
        let model = SliderModel::new(binding.meta().clone());
        let signals = SliderSignals::new(&model);
        let entity = SliderTrack::new(
            harness.cx(),
            Controller::new(binding.clone()),
            Orientation::Horizontal,
            signals,
        )
        .entity();
        (entity, signals)
    }

    #[test]
    fn keys_move_the_binding_and_the_status_follows() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, signals) = track(&mut harness, &binding);
        assert_eq!(signals.status.get(), "-30.0 dB");
        harness.send(entity, WindowEvent::KeyDown(Code::PageUp, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.6)),
                BindingCall::End
            ]
        );
        assert_eq!(signals.status.get(), "-24.0 dB");
        assert!((signals.position.get() - 0.6).abs() < 1e-6);
    }

    #[test]
    fn a_double_click_resets_and_a_sync_tick_follows_the_host() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, signals) = track(&mut harness, &binding);
        harness.send(entity, WindowEvent::KeyDown(Code::End, None));
        harness.send(entity, WindowEvent::MouseDoubleClick(MouseButton::Left));
        assert!((binding.normalized().get() - 0.5).abs() < 1e-6);
        // The first tick after the gesture must match the written value to close the
        // settle window; a later host change then reaches the view.
        binding.set_from_host(Normalized::new(0.5));
        harness.sync();
        binding.set_from_host(Normalized::new(0.25));
        harness.sync();
        assert_eq!(signals.status.get(), "-45.0 dB");
    }

    #[test]
    fn the_wheel_gesture_ends_when_the_sync_tick_outlives_the_idle_window() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, _signals) = track(&mut harness, &binding);
        harness.send(entity, WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::Set(Normalized::new(0.51))),
            "the wheel opened a scroll gesture"
        );
        // Production ends a wheel gesture from `sync()` once `last_scroll` has outlived
        // `SCROLL_IDLE` (the `SliderEvent` shortcut has no production sender); the harness
        // has no clock, so sleep past the window for real.
        std::thread::sleep(SCROLL_IDLE + std::time::Duration::from_millis(100));
        harness.sync();
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::End),
            "a tick after the idle window ends the wheel gesture"
        );
    }

    #[test]
    fn the_labelled_composite_shows_default_and_custom_margin_labels() {
        // What assistive tech reads back from the accessibility tree: the default
        // margin labels are the formatted range ends (P6: the old test asserted
        // nothing).
        let mut harness = Harness::new();
        let binding = threshold();
        labeled_slider(
            harness.cx(),
            Controller::new(binding),
            SliderLabels::default(),
        );
        let defaults = exposed_labels(&mut harness);
        assert!(
            defaults.iter().any(|label| label == "Threshold"),
            "the title is exposed; labels: {defaults:?}"
        );
        assert!(
            defaults.iter().any(|label| label == "-30.0 dB"),
            "the live status is exposed; labels: {defaults:?}"
        );
        assert!(
            defaults.iter().any(|label| label == "-60.0 dB"),
            "the default left margin label is the formatted minimum; labels: {defaults:?}"
        );
        assert!(
            defaults.iter().any(|label| label == "0.0 dB"),
            "the default right margin label is the formatted maximum; labels: {defaults:?}"
        );

        let mut other = Harness::new();
        let binding = threshold();
        labeled_slider(
            other.cx(),
            Controller::new(binding),
            SliderLabels {
                left: Some("Soft".to_owned()),
                right: Some("Hard".to_owned()),
            },
        );
        let custom = exposed_labels(&mut other);
        assert!(
            custom.iter().any(|label| label == "Soft"),
            "the custom left margin label replaces the minimum; labels: {custom:?}"
        );
        assert!(
            custom.iter().any(|label| label == "Hard"),
            "the custom right margin label replaces the maximum; labels: {custom:?}"
        );
        assert!(
            !custom.iter().any(|label| label == "-60.0 dB"),
            "the replaced default is gone; labels: {custom:?}"
        );
        assert!(
            !custom.iter().any(|label| label == "0.0 dB"),
            "the replaced default is gone; labels: {custom:?}"
        );
    }

    /// The texts the accessibility tree exposes for `harness`'s current view tree.
    ///
    /// Vizia stores a `Role::Label` node's name in the node's *value*, other roles'
    /// names in the node's label — collect both so every label reads back.
    fn exposed_labels(harness: &mut Harness) -> Vec<String> {
        harness.backend.process_tree_updates();
        harness
            .cx()
            .tree_updates
            .iter()
            .flatten()
            .flat_map(|update| update.nodes.iter())
            .filter_map(|(_, node)| node.label().or_else(|| node.value()).map(str::to_owned))
            .collect()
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

    /// Builds a track under `parent`, for the consumption test.
    fn track_under(harness: &mut Harness, parent: Entity, binding: &Rc<MemoryBinding>) -> Entity {
        harness.cx().with_current(parent, |cx| {
            let model = SliderModel::new(binding.meta().clone());
            let signals = SliderSignals::new(&model);
            SliderTrack::new(
                cx,
                Controller::new(binding.clone()),
                Orientation::Horizontal,
                signals,
            )
            .entity()
        })
    }

    /// **A widget acts on the events that are addressed to it.**
    ///
    /// Vizia hands every window event to every view of the window, so a slider
    /// that answered all of them would move its value when the user clicks
    /// somewhere else entirely — and it would swallow the mouse motion of the
    /// whole window, which is what the window needs to know where the pointer
    /// is. The press of another widget must leave the slider alone.
    #[test]
    fn a_press_elsewhere_leaves_the_slider_alone() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, signals) = track(&mut harness, &binding);
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 200.0, 20.0));
        // Another widget sits to the right of the track and takes the click.
        let other = Label::new(harness.cx(), "elsewhere").entity();
        harness.set_bounds(other, BoundingBox::from_min_max(300.0, 0.0, 400.0, 20.0));

        harness.press_at(350.0, 10.0);
        harness.move_to(360.0, 10.0);
        harness.release();

        assert!(
            binding.calls().is_empty(),
            "the click belonged to another widget: {:?}",
            binding.calls()
        );
        assert!(
            (signals.position.get() - 0.5).abs() < 1e-6,
            "the slider kept its value: {}",
            signals.position.get()
        );
    }

    /// The mouse motion of the window belongs to the window: a slider must not
    /// swallow it, or the pointer position of the whole window freezes at the
    /// place the slider last saw it.
    #[test]
    fn the_slider_does_not_swallow_the_mouse_motion_of_the_window() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, _signals) = track(&mut harness, &binding);
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 200.0, 20.0));
        let other = Label::new(harness.cx(), "elsewhere").entity();
        harness.set_bounds(other, BoundingBox::from_min_max(300.0, 0.0, 400.0, 20.0));

        // The pointer moves over the other widget: the window must see it.
        harness.move_to(350.0, 10.0);
        let cursor = (harness.cx().mouse.cursor_x, harness.cx().mouse.cursor_y);
        assert_eq!(
            cursor,
            (350.0, 10.0),
            "the window learned where the pointer is"
        );
    }

    #[test]
    fn pressing_the_track_jumps_there_and_a_drag_follows() {
        let mut harness = Harness::new();
        let binding = threshold();
        // Start away from the default 0.5 so the jump to the press is a visible Set.
        binding.set_from_host(Normalized::new(0.25));
        let (entity, _signals) = track(&mut harness, &binding);
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 200.0, 20.0));
        harness.press_at(100.0, 10.0);
        harness.move_to(150.0, 10.0);
        harness.release();
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.5)),
                BindingCall::Set(Normalized::new(0.75)),
                BindingCall::End
            ],
            "the press jumps to the click, the drag follows the pointer, one Begin..End pair"
        );
    }

    #[test]
    fn a_vertical_slider_fills_from_the_bottom() {
        let mut harness = Harness::new();
        let binding = threshold();
        let model = SliderModel::new(binding.meta().clone());
        let signals = SliderSignals::new(&model);
        let entity = SliderTrack::new(
            harness.cx(),
            Controller::new(binding.clone()),
            Orientation::Vertical,
            signals,
        )
        .entity();
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 20.0, 200.0));
        harness.press_at(10.0, 150.0);
        assert_eq!(
            binding.calls(),
            vec![BindingCall::Begin, BindingCall::Set(Normalized::new(0.25))],
            "the bottom is the minimum: 150 of 200 down is a quarter up (kills X2)"
        );
    }

    #[test]
    fn a_2x_scale_changes_nothing_for_the_slider() {
        let mut harness = Harness::new();
        let binding = threshold();
        binding.set_from_host(Normalized::new(0.25));
        let (entity, _signals) = track(&mut harness, &binding);
        // On a 2x display the physical bounds double with the physical pointer, so
        // the fraction — and therefore the behaviour — is identical (I2 does not
        // apply: bounds and pointer share one unit and no scale enters the sum).
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 400.0, 40.0));
        harness.set_scale_factor(2.0);
        harness.press_at(200.0, 20.0);
        harness.move_to(300.0, 20.0);
        harness.release();
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.5)),
                BindingCall::Set(Normalized::new(0.75)),
                BindingCall::End
            ],
            "bounds and pointer share one unit: the scale factor never enters the fraction"
        );
    }

    #[test]
    fn disabling_mid_drag_ends_the_gesture_on_the_next_sync() {
        let mut harness = Harness::new();
        let binding = threshold();
        binding.set_from_host(Normalized::new(0.25));
        let disabled = Signal::new(false);
        let model = SliderModel::new(binding.meta().clone());
        let signals = SliderSignals::new(&model);
        let entity = SliderTrack::new(
            harness.cx(),
            Controller::new(binding.clone()),
            Orientation::Horizontal,
            signals,
        )
        .disabled(disabled)
        .entity();
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 200.0, 20.0));
        harness.press_at(100.0, 10.0);
        harness.move_to(150.0, 10.0);
        disabled.set(true);
        // A style binding re-runs in the binding system at the end of a flush, so the
        // disable becomes visible to the view on the next tick.
        harness.sync();
        harness.sync();
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.5)),
                BindingCall::Set(Normalized::new(0.75)),
                BindingCall::End
            ],
            "the open drag is closed by the tick that sees the disable"
        );
    }

    #[test]
    fn moving_without_the_button_down_is_a_release() {
        let mut harness = Harness::new();
        let binding = threshold();
        binding.set_from_host(Normalized::new(0.25));
        let (entity, _signals) = track(&mut harness, &binding);
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 200.0, 20.0));
        harness.press_at(100.0, 10.0);
        // The window saw the release but its event never reached the slider (consumed
        // by an intermediate view): the button state is up while the drag is open.
        harness.cx().mouse.left.state = MouseButtonState::Released;
        harness.move_to(150.0, 10.0);
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.5)),
                BindingCall::End
            ],
            "the first move after a lost release ends the gesture without dragging"
        );
        harness.move_to(180.0, 10.0);
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.5)),
                BindingCall::End
            ],
            "further moves are inert"
        );
    }

    #[test]
    fn losing_focus_ends_the_gesture() {
        let mut harness = Harness::new();
        let binding = threshold();
        binding.set_from_host(Normalized::new(0.25));
        let (entity, _signals) = track(&mut harness, &binding);
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 200.0, 20.0));
        harness.press_at(100.0, 10.0);
        // Focus moves away (Tab to the next control): the slider gets `FocusOut`.
        harness.cx().with_current(Entity::root(), |cx| cx.focus());
        harness.sync();
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.5)),
                BindingCall::End
            ],
            "losing focus closes the open gesture"
        );
    }

    #[test]
    fn an_idle_wheel_gesture_ends_without_a_sync_tick() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, _signals) = track(&mut harness, &binding);
        harness.send(entity, WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::Set(Normalized::new(0.51))),
            "the wheel opened a gesture"
        );
        std::thread::sleep(SCROLL_IDLE + std::time::Duration::from_millis(100));
        // Any event the slider sees — even one it ignores — closes the idle wheel
        // gesture, without waiting for a sync tick.
        harness.send(entity, WindowEvent::KeyDown(Code::KeyA, None));
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::End),
            "the next event ended the wheel gesture without a sync tick"
        );
    }

    #[test]
    fn handled_events_are_consumed() {
        let mut harness = Harness::new();
        let binding = threshold();
        let log = Rc::new(RefCell::new(Vec::new()));
        let parent = Listener::new(log.clone())
            .build(harness.cx(), |_| {})
            .entity();
        let entity = track_under(&mut harness, parent, &binding);
        harness.set_bounds(entity, BoundingBox::from_min_max(0.0, 0.0, 200.0, 20.0));
        harness.set_cursor(100.0, 10.0);
        harness.route(WindowEvent::MouseScroll(0.0, 1.0));
        harness.press_at(100.0, 10.0);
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
            "the parent view saw none of the events the slider handled; log: {:?}",
            *log.borrow()
        );
    }

    #[test]
    fn the_translation_table_maps_events_to_inputs() {
        let pointer = SliderPointer {
            bounds: BoundingBox::from_min_max(100.0, 0.0, 300.0, 20.0),
            vertical: false,
            cursor: (200.0, 10.0),
            fine: true,
            left_down: true,
        };
        assert_eq!(
            translate(&WindowEvent::MouseDown(MouseButton::Left), &pointer),
            Some(SliderInput::PointerDown {
                fraction: 0.5,
                fine: true
            }),
        );
        assert_eq!(
            translate(&WindowEvent::MouseMove(250.0, 10.0), &pointer),
            Some(SliderInput::PointerMove {
                fraction: 0.75,
                fine: true
            }),
        );
        assert_eq!(
            translate(&WindowEvent::MouseUp(MouseButton::Left), &pointer),
            Some(SliderInput::PointerUp),
        );
        assert_eq!(
            translate(&WindowEvent::MouseDoubleClick(MouseButton::Left), &pointer),
            Some(SliderInput::DoubleClick),
        );
        assert_eq!(
            translate(&WindowEvent::MouseScroll(0.0, -1.0), &pointer),
            Some(SliderInput::Scroll {
                notches: -1.0,
                fine: true
            }),
        );
        assert_eq!(
            translate(&WindowEvent::KeyDown(Code::PageUp, None), &pointer),
            Some(SliderInput::Key {
                key: ControlKey::PageUp,
                fine: true
            }),
        );
        assert_eq!(
            translate(&WindowEvent::KeyDown(Code::KeyA, None), &pointer),
            None
        );
        assert_eq!(
            translate(&WindowEvent::MouseScroll(0.0, 0.0), &pointer),
            None
        );
        assert_eq!(translate(&WindowEvent::MouseEnter, &pointer), None);

        let lost = SliderPointer {
            left_down: false,
            fine: false,
            ..pointer
        };
        assert_eq!(
            translate(&WindowEvent::MouseMove(250.0, 10.0), &lost),
            Some(SliderInput::PointerUp),
            "a move with the button up is a lost release"
        );
        assert_eq!(
            translate(&WindowEvent::FocusOut, &lost),
            Some(SliderInput::PointerUp)
        );

        // A vertical track measures y, bottom-up.
        let vertical = SliderPointer {
            bounds: BoundingBox::from_min_max(0.0, 0.0, 20.0, 200.0),
            vertical: true,
            cursor: (10.0, 150.0),
            fine: false,
            left_down: true,
        };
        assert_eq!(
            translate(&WindowEvent::MouseDown(MouseButton::Left), &vertical),
            Some(SliderInput::PointerDown {
                fraction: 0.25,
                fine: false
            }),
        );
        assert_eq!(
            translate(&WindowEvent::MouseMove(10.0, 50.0), &vertical),
            Some(SliderInput::PointerMove {
                fraction: 0.75,
                fine: false
            }),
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

    /// The min, max, step and orientation the accessibility tree exposes for a
    /// slider node.
    ///
    /// Matched by id *and* role: vizia generates child nodes as
    /// `parent_id << 32 | index`, so a root child's id (`0 << 32 | n`) collides
    /// with the id of entity `n` (`IntoNode for Entity` is just `index()`).
    fn access_range(
        harness: &mut Harness,
        slider: Entity,
    ) -> (
        Option<f64>,
        Option<f64>,
        Option<f64>,
        Option<accesskit::Orientation>,
    ) {
        harness.backend.process_tree_updates();
        harness
            .cx()
            .tree_updates
            .iter()
            .flatten()
            .flat_map(|update| update.nodes.iter())
            .find(|(id, node)| *id == slider.accesskit_id() && node.role() == Role::Slider)
            .map(|(_, node)| {
                (
                    node.min_numeric_value(),
                    node.max_numeric_value(),
                    node.numeric_value_step(),
                    node.orientation(),
                )
            })
            .expect("the slider's node reaches the accessibility tree")
    }

    /// A vertical track for `binding`, as `track` builds a horizontal one.
    fn vertical_track(harness: &mut Harness, binding: &Rc<MemoryBinding>) -> Entity {
        let model = SliderModel::new(binding.meta().clone());
        let signals = SliderSignals::new(&model);
        SliderTrack::new(
            harness.cx(),
            Controller::new(binding.clone()),
            Orientation::Vertical,
            signals,
        )
        .entity()
    }

    #[test]
    fn the_slider_node_has_a_range_and_a_step() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, _signals) = track(&mut harness, &binding);
        assert_eq!(
            access_range(&mut harness, entity),
            (
                Some(0.0),
                Some(100.0),
                // The step is `100 × KEY_STEP`: one arrow-key press on the
                // percent-of-range scale the node reports (1.0).
                Some(1.0),
                Some(accesskit::Orientation::Horizontal),
            ),
            "min, max and step of the percent-of-range scale"
        );
    }

    #[test]
    fn a_vertical_slider_reports_vertical_orientation() {
        let mut harness = Harness::new();
        let binding = threshold();
        let entity = vertical_track(&mut harness, &binding);
        let (_, _, _, orientation) = access_range(&mut harness, entity);
        assert_eq!(
            orientation,
            Some(accesskit::Orientation::Vertical),
            "a screen reader must know the track runs bottom-up"
        );
    }

    #[test]
    fn a_horizontal_slider_reports_horizontal_orientation() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, _signals) = track(&mut harness, &binding);
        let (_, _, _, orientation) = access_range(&mut harness, entity);
        assert_eq!(
            orientation,
            Some(accesskit::Orientation::Horizontal),
            "the orientation is reported either way, not only for vertical tracks"
        );
    }

    #[test]
    fn increment_and_decrement_actions_step_the_value() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, _signals) = track(&mut harness, &binding);

        harness.send(entity, action(Action::Increment, entity, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.51)),
                BindingCall::End
            ],
            "Increment steps like ArrowUp: one complete gesture"
        );

        harness.send(entity, action(Action::Decrement, entity, None));
        let calls = binding.calls();
        assert_eq!(calls.len(), 6, "Decrement is its own gesture: {calls:?}");
        assert_eq!(calls[3], BindingCall::Begin);
        assert_eq!(calls[5], BindingCall::End);
        assert!(
            matches!(calls[4], BindingCall::Set(v) if (v.get() - 0.5).abs() < 1e-6),
            "Decrement steps back to where the slider started: {calls:?}"
        );
    }

    #[test]
    fn set_value_action_sets_an_absolute_value() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, _signals) = track(&mut harness, &binding);
        harness.send(
            entity,
            action(
                Action::SetValue,
                entity,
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
    fn actions_on_a_disabled_slider_do_nothing() {
        let mut harness = Harness::new();
        let binding = threshold();
        let disabled = Signal::new(false);
        let model = SliderModel::new(binding.meta().clone());
        let signals = SliderSignals::new(&model);
        let entity = SliderTrack::new(
            harness.cx(),
            Controller::new(binding.clone()),
            Orientation::Horizontal,
            signals,
        )
        .disabled(disabled)
        .entity();
        disabled.set(true);
        // The style binding applies in the binding system at the end of a flush, so
        // the disable is visible to the view on the next tick (as in
        // `disabling_mid_drag_ends_the_gesture_on_the_next_sync`).
        harness.sync();
        harness.sync();

        harness.send(entity, action(Action::Increment, entity, None));
        harness.send(
            entity,
            action(
                Action::SetValue,
                entity,
                Some(accesskit::ActionData::NumericValue(75.0)),
            ),
        );
        assert!(
            binding.calls().is_empty(),
            "a disabled slider answers no action: {:?}",
            binding.calls()
        );
    }
}
