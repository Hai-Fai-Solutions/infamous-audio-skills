//! The Vizia view of a selector: segmented buttons or previous/next arrows.

use std::time::Instant;

use vizia_core::prelude::*;

use super::dial::control_key;
use super::sync::{SCROLL_IDLE, SyncTick};
use crate::binding::ParamKind;
use crate::input::{ControlKey, Controller};
use crate::model::{SelectorError, SelectorInput, SelectorModel};

/// Events the selector's own buttons send to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectorEvent {
    /// Pick option `n`.
    Pick(usize),
    /// Step to the next option.
    Next,
    /// Step to the previous option.
    Previous,
}

/// A choice between named options.
pub struct Selector {
    model: SelectorModel,
    controller: Controller,
    index: Signal<usize>,
    last_scroll: Option<Instant>,
}

impl Selector {
    /// Builds a selector for a `Choice` parameter; [`SelectorError::NotAChoice`] for a
    /// parameter of another kind, and the model's error for a `Choice` with fewer than
    /// two options or a bad starting index.
    pub fn new(
        cx: &mut Context,
        controller: Controller,
    ) -> Result<Handle<'_, Self>, SelectorError> {
        let controller = controller.widget("selector");
        let meta = controller.binding().meta().clone();
        let ParamKind::Choice(options) = meta.kind() else {
            return Err(SelectorError::NotAChoice);
        };
        let options = options.clone();
        let mut model = SelectorModel::new(options.clone(), 0)?;
        model.set_host_value(controller.binding().normalized());
        let index = Signal::new(model.index());
        let segmented = model.is_segmented();
        let caption = meta.name().to_owned();
        let name = caption.clone();
        // The arrows' accessible names: a bare "<"/">" reads as punctuation, so
        // assistive tech is told which parameter the stepped variant steps (I3).
        let previous_name = format!("Previous {caption}");
        let next_name = format!("Next {caption}");
        // Percent-of-range denominator and the option labels for the text value; the
        // model refuses fewer than two options, so `steps` cannot be zero.
        let steps = (options.len() - 1) as f64;
        let text_labels = options.clone();

        Ok(Self {
            model,
            controller,
            index,
            last_scroll: None,
        }
        .build(cx, move |cx| {
            Label::new(cx, caption)
                .class("ui-selector-caption")
                .hoverable(false);
            HStack::new(cx, move |cx| {
                if segmented {
                    for (position, option) in options.iter().enumerate() {
                        Segment::new(cx, position, option.clone(), index);
                    }
                } else {
                    let labels = options.clone();
                    Label::new(cx, "<")
                        .class("ui-selector-arrow")
                        .name(previous_name)
                        .on_press(|cx| cx.emit(SelectorEvent::Previous));
                    Label::new(cx, index.map(move |i| labels[*i].clone()))
                        .class("ui-selector-label")
                        .hoverable(false);
                    Label::new(cx, ">")
                        .class("ui-selector-arrow")
                        .name(next_name)
                        .on_press(|cx| cx.emit(SelectorEvent::Next));
                }
            })
            .class("ui-selector-row");
        })
        .class("ui-selector")
        .navigable(true)
        .role(Role::RadioGroup)
        .name(name)
        // Percent of range (option index / last index × 100) like the dial, and the
        // current option's label as the human-readable text value.
        .numeric_value(index.map(move |i| *i as f64 * 100.0 / steps))
        .text_value(index.map(move |i| text_labels[*i].clone())))
    }

    fn input(&mut self, input: SelectorInput) {
        let effects = self.model.handle(input);
        self.controller.apply(&effects);
        self.refresh();
    }

    /// Pushes the model into the drawing/accessibility signal.
    ///
    /// Compare-then-set: `Signal::set` has no equality short-circuit, and the sync tick runs
    /// 30 times a second, so an unconditional write would re-run every `checked` binding
    /// 30×/s while the selector sits idle.
    fn refresh(&self) {
        let index = self.model.index();
        if self.index.get() != index {
            self.index.set(index);
        }
    }

    fn sync(&mut self) {
        self.model
            .set_host_value(self.controller.binding().normalized());
        self.end_idle_scroll();
        self.refresh();
    }

    /// Re-reads the view's and the binding's availability and enables the model to
    /// match, so a selector disabled or made unavailable stops accepting input on the
    /// next event or tick instead of acting from stale state.
    fn reconcile(&mut self, cx: &mut EventContext) {
        self.model
            .set_enabled(!cx.is_disabled() && !self.controller.is_unavailable());
    }

    /// Wheel residue that has outlived [`SCROLL_IDLE`] is forgotten on the next event
    /// the selector sees, whatever it is — not only on a sync tick (the dial's check,
    /// M9: 0.5 notch today must not combine with 0.5 notch next week).
    fn end_idle_scroll(&mut self) {
        if let Some(at) = self.last_scroll
            && at.elapsed() >= SCROLL_IDLE
        {
            self.last_scroll = None;
            self.input(SelectorInput::ScrollIdle);
        }
    }
}

/// One segment of the segmented variant: a radio button a screen reader can read
/// and click. A plain `Label` swallows no action requests — the platform bridge
/// delivers a segment's click straight to the segment's own entity, never to the
/// group — so the segment is its own thin view (I3); its visuals hang on the
/// `.ui-selector-segment` class like the label it replaces.
struct Segment {
    position: usize,
}

impl Segment {
    /// Builds the segment for option `position`, drawing `text` and following the
    /// selector's `index` signal.
    fn new(
        cx: &mut Context,
        position: usize,
        text: String,
        index: Signal<usize>,
    ) -> Handle<'_, Self> {
        let name = text.clone();
        Self { position }
            .build(cx, |_| {})
            .text(text)
            .class("ui-selector-segment")
            // `:checked` is the stylesheet's paint hook (`.ui-selector-segment:checked`,
            // Task 8's contract); `selected` is the radio state assistive tech reads.
            // Both follow the one index signal that already drove `checked` —
            // `AccessNode` exposes no `set_selected`, so the state travels as the
            // style property the accessibility system maps onto the node, the same
            // seam as the slider's orientation.
            .checked(index.map(move |i| *i == position))
            .selected(index.map(move |i| *i == position))
            .on_press(move |cx| cx.emit(SelectorEvent::Pick(position)))
            // A radio button, not bare text: role and name make the segment
            // announce as its option — the name lands on the node's label rather
            // than its value because the role is no longer `Label`.
            .role(Role::RadioButton)
            .name(name)
    }
}

impl View for Segment {
    fn element(&self) -> Option<&'static str> {
        // The element name the label this replaces carried, so any element-based
        // styling keeps matching; the visuals hang on the class either way.
        Some("label")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|window_event, meta| match window_event {
            // A screen reader clicks the segment's own node (I3): the bridge aims
            // the request at this entity, so the segment turns it into the same
            // `Pick` a mouse press emits and the selector takes the same gated,
            // paired path.
            WindowEvent::ActionRequest(request) if request.action == Action::Click => {
                if !cx.is_disabled() {
                    cx.emit(SelectorEvent::Pick(self.position));
                }
                meta.consume();
            }
            _ => {}
        });
    }
}

impl View for Selector {
    fn element(&self) -> Option<&'static str> {
        Some("selector")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| {
            self.reconcile(cx);
            self.sync();
        });
        event.map(|e: &SelectorEvent, meta| {
            self.reconcile(cx);
            match e {
                SelectorEvent::Pick(position) => self.input(SelectorInput::Pick(*position)),
                SelectorEvent::Next => self.input(SelectorInput::Next),
                SelectorEvent::Previous => self.input(SelectorInput::Previous),
            }
            meta.consume();
        });
        event.map(|window_event, meta| {
            self.reconcile(cx);
            self.end_idle_scroll();
            // No `MouseDown` arm: a press lands on a segment or an arrow, whose `on_press`
            // Vizia gates on the press's own target (`cx.current == meta.target`), so a
            // bubbled press can never act on the wrong option.
            match window_event {
                WindowEvent::MouseScroll(_, y) if *y != 0.0 => {
                    self.last_scroll = Some(Instant::now());
                    self.input(SelectorInput::Scroll(*y));
                    // The selector owns the wheel now (M8/V5): inside a scrollable strip
                    // an un-consumed scroll would turn the control *and* scroll the page.
                    meta.consume();
                }
                // Arrow keys step, and auto-repeat on purpose — each repeated step is one
                // complete three-call gesture — so unlike a toggle's activation keys
                // (which fire on release, never repeats) `KeyDown` is correct here.
                // Home/End jump to the first/last option, likewise one gesture each.
                WindowEvent::KeyDown(code, _) => match control_key(*code) {
                    Some(ControlKey::Up) => {
                        self.input(SelectorInput::Next);
                        meta.consume();
                    }
                    Some(ControlKey::Down) => {
                        self.input(SelectorInput::Previous);
                        meta.consume();
                    }
                    Some(ControlKey::Home) => {
                        self.input(SelectorInput::Home);
                        meta.consume();
                    }
                    Some(ControlKey::End) => {
                        self.input(SelectorInput::End);
                        meta.consume();
                    }
                    _ => {}
                },
                // Assistive tech steps the group through action requests (I3): an
                // AT increment/decrement *is* one option step, through the same
                // path an arrow key takes — so each is one complete three-call
                // gesture. Segment clicks never land here: the bridge aims them
                // at the segment's own node (see `Segment`).
                WindowEvent::ActionRequest(request) => match request.action {
                    Action::Increment => {
                        self.input(SelectorInput::Next);
                        meta.consume();
                    }
                    Action::Decrement => {
                        self.input(SelectorInput::Previous);
                        meta.consume();
                    }
                    _ => {}
                },
                _ => {}
            }
        });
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
    use vizia_core::backend::IntoNode;

    fn presets() -> Rc<MemoryBinding> {
        let options = ["Off", "Drums", "Bass", "Vocals", "Guitar", "Master", "Auto"];
        let meta = ParamMeta::choice(
            "preset",
            "Preset",
            options.iter().map(|s| (*s).to_owned()).collect(),
            0,
        )
        .unwrap();
        Rc::new(MemoryBinding::new(meta))
    }

    /// A five-option parameter: the largest set that still renders as segments.
    fn routing() -> Rc<MemoryBinding> {
        let options = ["In", "Bus 1", "Bus 2", "Bus 3", "Out"];
        let meta = ParamMeta::choice(
            "routing",
            "Routing",
            options.iter().map(|s| (*s).to_owned()).collect(),
            0,
        )
        .unwrap();
        Rc::new(MemoryBinding::new(meta))
    }

    /// The state a click, a key or a sync tick must have pushed into the built view.
    fn drawn(harness: &mut Harness, entity: Entity) -> usize {
        harness.cx().with_current(entity, |cx| {
            cx.try_data::<Selector>()
                .expect("the selector view is registered under its entity")
                .index
                .get()
        })
    }

    /// What the stylesheet and the accessibility tree read back: the `:checked` pseudo-class.
    fn is_checked(harness: &mut Harness, entity: Entity) -> bool {
        EventContext::new_with_current(harness.cx(), entity).is_checked()
    }

    /// Whether `entity` currently carries `class` (what the stylesheet matches on).
    fn has_class(harness: &mut Harness, entity: Entity, class: &str) -> bool {
        with_class(harness, entity, class).contains(&entity)
    }

    /// Every descendant of `entity` carrying `class`, in tree order.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }

    #[test]
    fn the_arrow_keys_step_through_the_options() {
        let mut harness = Harness::new();
        let binding = presets();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        // Seven options: the arrow layout, not the segmented one.
        assert!(has_class(&mut harness, selector, "ui-selector"));
        assert!(
            with_class(&mut harness, selector, "ui-selector-segment").is_empty(),
            "seven options do not fit the segmented layout"
        );
        assert_eq!(
            with_class(&mut harness, selector, "ui-selector-arrow").len(),
            2,
            "the arrow layout builds a previous and a next button"
        );
        assert_eq!(
            with_class(&mut harness, selector, "ui-selector-label").len(),
            1,
            "and one label showing the selected option"
        );
        assert_eq!(
            with_class(&mut harness, selector, "ui-selector-caption").len(),
            1,
            "and a caption naming the parameter above the control"
        );
        assert_eq!(
            drawn(&mut harness, selector),
            0,
            "the view starts on the first option"
        );
        // Focus 7: the group reaches assistive tech as a RadioGroup named for the
        // parameter, focusable like everything a mouse can reach, carrying the current
        // option as text value and its position as percent-of-range numeric value.
        harness.backend.process_tree_updates();
        assert!(
            harness.cx().tree_updates.iter().flatten().any(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == Role::RadioGroup
                        && node.label() == Some("Preset")
                        && node.supports_action(Action::Focus)
                        && node.value() == Some("Off")
                        && node.numeric_value() == Some(0.0)
                })
            }),
            "the selector is exposed as a focusable RadioGroup named after the parameter"
        );
        harness.send(selector, WindowEvent::KeyDown(Code::ArrowRight, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(1.0 / 6.0)),
                BindingCall::End
            ]
        );
        assert_eq!(
            drawn(&mut harness, selector),
            1,
            "the arrow pushed the view on one option"
        );
        // The step reached assistive tech too: text value = the option's label, numeric
        // value = its position in the range.
        harness.backend.process_tree_updates();
        assert!(
            harness.cx().tree_updates.iter().flatten().any(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == Role::RadioGroup
                        && node.value() == Some("Drums")
                        && node
                            .numeric_value()
                            .is_some_and(|v| (v - 100.0 / 6.0).abs() < 1e-6)
                })
            }),
            "stepping updates the selector's text and numeric values"
        );
        // Arrow keys step and auto-repeat on purpose (unlike a toggle's activation
        // keys, which must fire on release): a second key-down steps again…
        harness.send(selector, WindowEvent::KeyDown(Code::ArrowRight, None));
        assert_eq!(
            drawn(&mut harness, selector),
            2,
            "a repeated key-down steps again"
        );
        // …and Down is the previous option.
        harness.send(selector, WindowEvent::KeyDown(Code::ArrowDown, None));
        assert_eq!(drawn(&mut harness, selector), 1, "Down steps back");
        assert_eq!(
            binding.calls().len(),
            9,
            "each step is one whole three-call gesture"
        );
    }

    #[test]
    fn picking_an_option_sends_its_index() {
        let mut harness = Harness::new();
        let binding = presets();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        harness.send(selector, SelectorEvent::Pick(3));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.5)),
                BindingCall::End
            ]
        );
        assert!((binding.normalized().get() - 0.5).abs() < 1e-6);
        assert_eq!(
            drawn(&mut harness, selector),
            3,
            "the view shows the picked option"
        );
        // A sync tick follows the host without echoing: the host's value is pulled in.
        // The first tick after the gesture must match the written value to close the
        // settle window; a later host change then reaches the view.
        binding.set_from_host(Normalized::new(0.5));
        harness.sync();
        binding.set_from_host(Normalized::MAX);
        harness.sync();
        assert_eq!(
            drawn(&mut harness, selector),
            6,
            "the tick pulled the host's option into the view"
        );
        assert_eq!(
            binding.calls().len(),
            3,
            "…and the tick adds no calls of its own"
        );
    }

    #[test]
    fn the_wheel_steps_one_option_per_notch() {
        let mut harness = Harness::new();
        let binding = presets();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        // A fraction of a notch changes nothing yet but stays in the accumulator…
        harness.send(selector, WindowEvent::MouseScroll(0.0, 0.5));
        assert_eq!(binding.calls(), vec![], "half a notch is not a gesture yet");
        assert_eq!(
            drawn(&mut harness, selector),
            0,
            "and the view has not moved"
        );
        // …and the next half completes it: one option per accumulated notch, one gesture.
        harness.send(selector, WindowEvent::MouseScroll(0.0, 0.5));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(1.0 / 6.0)),
                BindingCall::End
            ]
        );
        assert_eq!(drawn(&mut harness, selector), 1, "a whole notch steps up");
        // A downward notch steps back — again one whole three-call gesture.
        harness.send(selector, WindowEvent::MouseScroll(0.0, -1.0));
        assert_eq!(
            drawn(&mut harness, selector),
            0,
            "the wheel steps both ways"
        );
        assert_eq!(
            binding.calls().len(),
            6,
            "each notch change is one whole three-call gesture"
        );
    }

    #[test]
    fn five_options_render_as_checked_segments() {
        let mut harness = Harness::new();
        let binding = routing();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        let segments = with_class(&mut harness, selector, "ui-selector-segment");
        assert_eq!(segments.len(), 5, "five options are five segments");
        assert!(
            with_class(&mut harness, selector, "ui-selector-arrow").is_empty(),
            "the segmented layout builds no arrows"
        );
        assert_eq!(
            with_class(&mut harness, selector, "ui-selector-caption").len(),
            1,
            "the segmented layout captions the parameter name above the control too"
        );
        let checked: Vec<bool> = segments
            .iter()
            .map(|segment| is_checked(&mut harness, *segment))
            .collect();
        assert_eq!(
            checked,
            vec![true, false, false, false, false],
            "the first option starts `:checked`"
        );
        harness.send(selector, SelectorEvent::Pick(2));
        assert_eq!(
            drawn(&mut harness, selector),
            2,
            "the view follows the pick"
        );
        let checked: Vec<bool> = segments
            .iter()
            .map(|segment| is_checked(&mut harness, *segment))
            .collect();
        assert_eq!(
            checked,
            vec![false, false, true, false, false],
            "`:checked` moved to the picked segment — what the stylesheet paints"
        );
    }

    #[test]
    fn a_disabled_selector_ignores_clicks_at_the_view() {
        let mut harness = Harness::new();
        // Park the host mid-range: the build must start on the host's option, and every
        // disabled input below has a different option to step to (an end-of-range index
        // would clamp its next step into a no-op and hide a missing disable gate).
        // Two disabled builds: each input path must gate on the view's disabled state by
        // itself — the first input to run would otherwise switch the model off for every
        // later one and mask a missing gate in the arms it did not go through.
        let keying = presets();
        keying.set_from_host(Normalized::new(0.5));
        // The Handle modifier consumes the handle, so disable in one expression; the
        // enabled direction is already pinned by the tests above.
        let keys = Selector::new(harness.cx(), Controller::new(keying.clone()))
            .unwrap()
            .disabled(true)
            .entity();
        assert!(
            EventContext::new_with_current(harness.cx(), keys).is_disabled(),
            "the selector really was built disabled"
        );
        assert_eq!(
            drawn(&mut harness, keys),
            3,
            "a disabled selector still starts on the host's option"
        );
        harness.send(keys, WindowEvent::KeyDown(Code::ArrowRight, None));
        harness.send(keys, WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(
            keying.calls(),
            vec![],
            "a disabled selector turns keys and scrolls into nothing"
        );
        assert_eq!(
            drawn(&mut harness, keys),
            3,
            "and keeps showing the selection"
        );

        let clicking = presets();
        clicking.set_from_host(Normalized::new(0.5));
        let click_target = Selector::new(harness.cx(), Controller::new(clicking.clone()))
            .unwrap()
            .disabled(true)
            .entity();
        harness.send(click_target, SelectorEvent::Pick(2));
        assert_eq!(
            clicking.calls(),
            vec![],
            "a disabled selector turns clicks into nothing"
        );
        assert_eq!(
            drawn(&mut harness, click_target),
            3,
            "and the clicked option never reached the view"
        );
        // The display keeps working while disabled: a tick still pulls the host value.
        clicking.set_from_host(Normalized::MAX);
        harness.sync();
        assert_eq!(
            drawn(&mut harness, click_target),
            6,
            "a tick follows the host even while the selector is disabled"
        );
        assert_eq!(clicking.calls(), vec![], "…without echoing anything back");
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
                WindowEvent::MouseScroll(_, _) | WindowEvent::KeyDown(_, _) => {
                    self.log.borrow_mut().push(format!("{:?}", window_event))
                }
                _ => {}
            });
        }
    }

    /// Builds `selector` as a child of a logging listener; returns the listener's log.
    fn under_a_listener(
        harness: &mut Harness,
        binding: Rc<MemoryBinding>,
    ) -> (Rc<RefCell<Vec<String>>>, Entity) {
        let log = Rc::new(RefCell::new(Vec::new()));
        let parent = Listener::new(log.clone())
            .build(harness.cx(), |_| {})
            .entity();
        let selector = harness.cx().with_current(parent, |cx| {
            Selector::new(cx, Controller::new(binding))
                .unwrap()
                .entity()
        });
        (log, selector)
    }

    #[test]
    fn scrolling_the_selector_does_not_scroll_the_parent() {
        let mut harness = Harness::new();
        let (log, selector) = under_a_listener(&mut harness, presets());
        harness.set_bounds(selector, BoundingBox::from_min_max(0.0, 0.0, 200.0, 40.0));
        harness.set_cursor(50.0, 20.0);
        harness.route(WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(
            drawn(&mut harness, selector),
            1,
            "the wheel stepped the selector itself"
        );
        assert_eq!(
            log.borrow()
                .iter()
                .filter(|entry| entry.starts_with("MouseScroll"))
                .count(),
            0,
            "the selector owns the wheel: inside a scrollable strip an un-consumed \
             scroll turns the control *and* scrolls the page (M8/V5); log: {:?}",
            *log.borrow()
        );
    }

    #[test]
    fn arrow_keys_are_consumed() {
        let mut harness = Harness::new();
        let binding = presets();
        let (log, selector) = under_a_listener(&mut harness, binding.clone());
        harness.cx().with_current(selector, |cx| cx.focus());
        harness.route(WindowEvent::KeyDown(Code::ArrowRight, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(1.0 / 6.0)),
                BindingCall::End
            ],
            "the arrow reached the selector"
        );
        assert_eq!(drawn(&mut harness, selector), 1);
        assert_eq!(
            log.borrow()
                .iter()
                .filter(|entry| entry.starts_with("KeyDown"))
                .count(),
            0,
            "a handled key must not bubble to a parent that would act on it too; \
             log: {:?}",
            *log.borrow()
        );
    }

    #[test]
    fn home_and_end_keys_jump_to_the_ends() {
        let mut harness = Harness::new();
        let binding = presets();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        harness.send(selector, WindowEvent::KeyDown(Code::End, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::MAX),
                BindingCall::End
            ],
            "End is one complete gesture to the last option"
        );
        assert_eq!(drawn(&mut harness, selector), 6);
        harness.send(selector, WindowEvent::KeyDown(Code::Home, None));
        assert_eq!(binding.calls().len(), 6, "Home is one gesture to the first");
        assert_eq!(drawn(&mut harness, selector), 0);
    }

    #[test]
    fn the_wheel_residue_is_cleared_by_the_idle_deadline_even_without_a_sync_tick() {
        let mut harness = Harness::new();
        let binding = presets();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        harness.send(selector, WindowEvent::MouseScroll(0.0, 0.5));
        assert!(
            binding.calls().is_empty(),
            "half a notch is residue, not a gesture"
        );
        std::thread::sleep(SCROLL_IDLE + std::time::Duration::from_millis(100));
        // Any event the selector sees — even one it ignores — fires the idle deadline.
        harness.send(selector, WindowEvent::KeyDown(Code::KeyA, None));
        harness.send(selector, WindowEvent::MouseScroll(0.0, 0.5));
        assert!(
            binding.calls().is_empty(),
            "the residue died with its gesture: a half notch a week later is fresh, \
             not a completed step"
        );
        harness.send(selector, WindowEvent::MouseScroll(0.0, 0.5));
        assert_eq!(
            binding.calls().len(),
            3,
            "only a second half notch completes the gesture"
        );
        assert_eq!(drawn(&mut harness, selector), 1);
    }

    /// A binding that always reports `Unavailable` on `begin_gesture`.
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
    fn an_unavailable_binding_disables_the_selector() {
        let mut harness = Harness::new();
        let inner = presets();
        let reports = Rc::new(RefCell::new(0));
        let counted = Rc::clone(&reports);
        let binding = Rc::new(UnavailableBinding {
            inner: inner.clone(),
        });
        let controller = Controller::new(binding).on_error(move |_| *counted.borrow_mut() += 1);
        let selector = Selector::new(harness.cx(), controller).unwrap().entity();
        harness.send(selector, WindowEvent::KeyDown(Code::ArrowRight, None));
        assert!(
            inner.calls().is_empty(),
            "the refused gesture reaches the binding: nothing"
        );
        harness.sync();
        harness.send(selector, WindowEvent::KeyDown(Code::ArrowRight, None));
        assert_eq!(
            *reports.borrow(),
            1,
            "once unavailable the selector stops trying: one report per binding, \
             not one per key"
        );
        assert_eq!(
            drawn(&mut harness, selector),
            1,
            "a selector step is one atomic gesture, so the refused first step moved \
             the view — but the tick saw the unavailable binding and the second key \
             moved nothing: the selector is disabled"
        );
    }

    #[test]
    fn a_parameter_that_is_not_a_choice_reports_why() {
        // `param_panel`'s issue path cannot be driven through public constructors:
        // `ParamMeta::choice` refuses a degenerate option list (Task 2), so the only
        // `Selector::new` failure a caller can actually meet is this one — the task's
        // stated fallback for the panel test.
        let mut harness = Harness::new();
        let binding = Rc::new(MemoryBinding::new(
            ParamMeta::continuous(
                "wet",
                "Wet",
                ValueRange::linear(0.0, 100.0).unwrap(),
                50.0,
                ValueFormat::Percent { precision: 0 },
            )
            .unwrap(),
        ));
        let Err(error) = Selector::new(harness.cx(), Controller::new(binding)) else {
            panic!("a continuous parameter cannot build a selector");
        };
        assert_eq!(error, SelectorError::NotAChoice);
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

    /// The accessibility node `entity` currently carries, matched with `role`.
    ///
    /// Matched by id *and* role: vizia generates child nodes as `parent_id << 32 |
    /// index`, so a root child's id (`0 << 32 | n`) collides with the id of entity
    /// `n` (`IntoNode for Entity` is just `index()`). Every batch re-emits each
    /// changed node whole, and the backend appends batches without draining them,
    /// so the *last* emission of a node is its current state — nodes a change
    /// left alone are not re-emitted and keep their latest one.
    fn exposed_node(harness: &mut Harness, entity: Entity, role: Role) -> Option<accesskit::Node> {
        harness.backend.process_tree_updates();
        let id = entity.accesskit_id();
        harness
            .cx()
            .tree_updates
            .iter()
            .flatten()
            .flat_map(|update| update.nodes.iter())
            .rfind(|(node_id, node)| *node_id == id && node.role() == role)
            .map(|(_, node)| node.clone())
    }

    /// The selected state of every segment, in tree order: what assistive tech
    /// reads off the radio buttons.
    fn segment_states(harness: &mut Harness, segments: &[Entity]) -> Vec<bool> {
        segments
            .iter()
            .map(|segment| {
                exposed_node(harness, *segment, Role::RadioButton)
                    .expect("the segment's node reaches the accessibility tree")
                    .is_selected()
                    .expect("a radio button carries a selected state")
            })
            .collect()
    }

    #[test]
    fn segments_are_radio_buttons_and_exactly_one_is_selected() {
        let mut harness = Harness::new();
        let binding = routing();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        let segments = with_class(&mut harness, selector, "ui-selector-segment");
        assert_eq!(segments.len(), 5, "five options are five segments");
        assert_eq!(
            segment_states(&mut harness, &segments),
            vec![true, false, false, false, false],
            "exactly the model's option starts selected"
        );
        harness.send(selector, SelectorEvent::Pick(2));
        assert_eq!(
            segment_states(&mut harness, &segments),
            vec![false, false, true, false, false],
            "the selected state follows the pick"
        );
    }

    #[test]
    fn the_group_is_a_radio_group_with_the_parameter_name() {
        let mut harness = Harness::new();
        let binding = routing();
        Selector::new(harness.cx(), Controller::new(binding)).unwrap();
        harness.backend.process_tree_updates();
        assert!(
            harness.cx().tree_updates.iter().flatten().any(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == Role::RadioGroup
                        && node.label() == Some("Routing")
                        && node.supports_action(Action::Focus)
                })
            }),
            "the segmented selector is exposed as a focusable RadioGroup named \
             after the parameter"
        );
    }

    #[test]
    fn clicking_a_segment_via_action_selects_it() {
        let mut harness = Harness::new();
        let binding = routing();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        let segments = with_class(&mut harness, selector, "ui-selector-segment");
        // The platform bridge aims the click at the segment's own node, so the
        // request is delivered straight to the segment entity — never to the group.
        harness.send(segments[2], action(Action::Click, segments[2], None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.5)),
                BindingCall::End
            ],
            "a segment's click action is the same one complete gesture as a press"
        );
        assert_eq!(
            drawn(&mut harness, selector),
            2,
            "the clicked segment is now shown"
        );
        assert!(
            is_checked(&mut harness, segments[2]),
            "the picked segment is the checked one"
        );
    }

    #[test]
    fn the_arrows_have_names() {
        let mut harness = Harness::new();
        let binding = presets();
        let selector = Selector::new(harness.cx(), Controller::new(binding))
            .unwrap()
            .entity();
        let arrows = with_class(&mut harness, selector, "ui-selector-arrow");
        assert_eq!(arrows.len(), 2, "the arrow layout builds two arrows");
        // A `Role::Label` node carries its name in the node's *value* — vizia's
        // accessibility system stores a label's name as its value and other roles'
        // as their label (the slider's `exposed_labels` reads both for this).
        let names: Vec<Option<String>> = arrows
            .iter()
            .map(|arrow| {
                exposed_node(&mut harness, *arrow, Role::Label)
                    .expect("the arrow's node reaches the accessibility tree")
                    .value()
                    .map(str::to_owned)
            })
            .collect();
        assert_eq!(
            names,
            vec![
                Some("Previous Preset".to_owned()),
                Some("Next Preset".to_owned())
            ],
            "both arrows are named after the parameter, in tree order; {names:?}"
        );
    }

    #[test]
    fn increment_and_decrement_actions_move_the_selection() {
        let mut harness = Harness::new();
        let binding = presets();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        harness.send(selector, action(Action::Increment, selector, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(1.0 / 6.0)),
                BindingCall::End
            ],
            "Increment steps like ArrowRight: one complete gesture"
        );
        assert_eq!(drawn(&mut harness, selector), 1, "Increment stepped up");
        harness.send(selector, action(Action::Decrement, selector, None));
        assert_eq!(
            binding.calls().len(),
            6,
            "Decrement is its own gesture: {:?}",
            binding.calls()
        );
        assert_eq!(drawn(&mut harness, selector), 0, "Decrement stepped back");
    }

    #[test]
    fn selection_changes_update_the_nodes() {
        let mut harness = Harness::new();
        let binding = routing();
        let selector = Selector::new(harness.cx(), Controller::new(binding))
            .unwrap()
            .entity();
        let segments = with_class(&mut harness, selector, "ui-selector-segment");
        harness.backend.process_tree_updates();
        let scanned = harness.cx().tree_updates.len();
        harness.send(selector, SelectorEvent::Pick(2));
        // The group: text value = the option's label, numeric value = its position
        // in the range — what a screen reader announces for the RadioGroup itself.
        harness.backend.process_tree_updates();
        assert!(
            harness.cx().tree_updates[scanned..]
                .iter()
                .flatten()
                .any(|update| {
                    update.nodes.iter().any(|(_, node)| {
                        node.role() == Role::RadioGroup
                            && node.value() == Some("Bus 2")
                            && node
                                .numeric_value()
                                .is_some_and(|v| (v - 50.0).abs() < 1e-6)
                    })
                }),
            "the group's text and numeric values follow the pick"
        );
        // The segments: the selected state moved with it. Segments the change
        // left alone are not re-emitted — their last emission still reads back.
        assert_eq!(
            segment_states(&mut harness, &segments),
            vec![false, false, true, false, false],
            "exactly the picked segment is selected after the change"
        );
    }
}
