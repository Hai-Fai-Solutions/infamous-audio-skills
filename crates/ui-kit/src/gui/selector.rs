//! The Vizia view of a selector: segmented buttons or previous/next arrows.

use vizia_core::prelude::*;

use super::dial::control_key;
use super::sync::SyncTick;
use crate::binding::ParamKind;
use crate::input::{ControlKey, Controller};
use crate::model::{SelectorInput, SelectorModel};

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
}

impl Selector {
    /// Builds a selector for a `Choice` parameter; `None` for a parameter of another kind, or
    /// for a `Choice` with fewer than two options (the model refuses those).
    pub fn new(cx: &mut Context, controller: Controller) -> Option<Handle<'_, Self>> {
        let meta = controller.binding().meta().clone();
        let ParamKind::Choice(options) = meta.kind() else {
            return None;
        };
        let options = options.clone();
        let mut model = SelectorModel::new(options.clone(), 0)?;
        model.set_host_value(controller.binding().normalized());
        let index = Signal::new(model.index());
        let segmented = model.is_segmented();
        let caption = meta.name().to_owned();
        let name = caption.clone();
        // Percent-of-range denominator and the option labels for the text value; the
        // model refuses fewer than two options, so `steps` cannot be zero.
        let steps = (options.len() - 1) as f64;
        let text_labels = options.clone();

        Some(
            Self {
                model,
                controller,
                index,
            }
            .build(cx, move |cx| {
                Label::new(cx, caption)
                    .class("ui-selector-caption")
                    .hoverable(false);
                HStack::new(cx, move |cx| {
                    if segmented {
                        for (position, option) in options.iter().enumerate() {
                            Label::new(cx, option.clone())
                                .class("ui-selector-segment")
                                .checked(index.map(move |i| *i == position))
                                .on_press(move |cx| cx.emit(SelectorEvent::Pick(position)));
                        }
                    } else {
                        let labels = options.clone();
                        Label::new(cx, "<")
                            .class("ui-selector-arrow")
                            .on_press(|cx| cx.emit(SelectorEvent::Previous));
                        Label::new(cx, index.map(move |i| labels[*i].clone()))
                            .class("ui-selector-label")
                            .hoverable(false);
                        Label::new(cx, ">")
                            .class("ui-selector-arrow")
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
            .text_value(index.map(move |i| text_labels[*i].clone())),
        )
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
        self.refresh();
    }
}

impl View for Selector {
    fn element(&self) -> Option<&'static str> {
        Some("selector")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| self.sync());
        event.map(|e: &SelectorEvent, meta| {
            self.model.set_enabled(!cx.is_disabled());
            match e {
                SelectorEvent::Pick(position) => self.input(SelectorInput::Pick(*position)),
                SelectorEvent::Next => self.input(SelectorInput::Next),
                SelectorEvent::Previous => self.input(SelectorInput::Previous),
            }
            meta.consume();
        });
        event.map(|window_event, _| {
            // No `MouseDown` arm: a press lands on a segment or an arrow, whose `on_press`
            // Vizia gates on the press's own target (`cx.current == meta.target`), so a
            // bubbled press can never act on the wrong option.
            self.model.set_enabled(!cx.is_disabled());
            match window_event {
                WindowEvent::MouseScroll(_, y) if *y != 0.0 => {
                    self.input(SelectorInput::Scroll(*y));
                }
                // Arrow keys step, and auto-repeat on purpose — each repeated step is one
                // complete three-call gesture — so unlike a toggle's activation keys
                // (which fire on release, never repeats) `KeyDown` is correct here.
                WindowEvent::KeyDown(code, _) => match control_key(*code) {
                    Some(ControlKey::Up) => self.input(SelectorInput::Next),
                    Some(ControlKey::Down) => self.input(SelectorInput::Previous),
                    _ => {}
                },
                _ => {}
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::binding::{BindingCall, MemoryBinding, ParamBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::Normalized;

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
}
