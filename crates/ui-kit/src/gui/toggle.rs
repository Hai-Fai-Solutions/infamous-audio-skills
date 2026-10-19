//! The Vizia view of a toggle and of the bypass variant.

use vizia_core::prelude::*;

use super::sync::SyncTick;
use crate::input::Controller;
use crate::model::{ToggleInput, ToggleModel};

/// An on/off switch; `bypass` styling marks "on" as a warning state.
pub struct Toggle {
    model: ToggleModel,
    controller: Controller,
    on: Signal<bool>,
    /// Set by a key-down of an activation key, consumed by the matching key-up (P7).
    key_armed: bool,
}

impl Toggle {
    /// A plain toggle labelled with the parameter name.
    pub fn new(cx: &mut Context, controller: Controller) -> Handle<'_, Self> {
        Self::build_view(cx, controller, false)
    }

    /// A bypass button: on means bypassed.
    pub fn bypass(cx: &mut Context, controller: Controller) -> Handle<'_, Self> {
        Self::build_view(cx, controller, true)
    }

    fn build_view(cx: &mut Context, controller: Controller, bypass: bool) -> Handle<'_, Self> {
        let controller = controller.widget("toggle");
        let binding = controller.binding().clone();
        let mut model = ToggleModel::new(false);
        model.set_host_value(binding.normalized());
        let on = Signal::new(model.is_on());
        let label = binding.meta().name().to_owned();
        let name = label.clone();

        Self {
            model,
            controller,
            on,
            key_armed: false,
        }
        .build(cx, move |cx| {
            Label::new(cx, label)
                .class("ui-toggle-label")
                .hoverable(false);
        })
        .class("ui-toggle")
        .toggle_class("bypass", bypass)
        .checked(on)
        .navigable(true)
        .role(Role::Switch)
        .name(name)
        // Percent of range like the siblings (a switch's range is off..on) and the
        // human-readable state, both from the one `on` signal.
        .numeric_value(on.map(|on| if *on { 100.0 } else { 0.0 }))
        .text_value(on.map(|on| {
            if *on {
                "on".to_owned()
            } else {
                "off".to_owned()
            }
        }))
    }

    fn toggle(&mut self) {
        let effects = self.model.handle(ToggleInput::Toggle);
        self.controller.apply(&effects);
        self.refresh();
    }

    /// Pushes the model into the drawing/accessibility signal.
    ///
    /// Compare-then-set: `Signal::set` has no equality short-circuit, and the sync tick runs
    /// 30 times a second, so an unconditional write would re-run the `checked` binding 30×/s
    /// while the toggle sits idle.
    fn refresh(&self) {
        let on = self.model.is_on();
        if self.on.get() != on {
            self.on.set(on);
        }
    }

    fn sync(&mut self) {
        self.model
            .set_host_value(self.controller.binding().normalized());
        self.refresh();
    }

    /// Re-reads the view's and the binding's availability and enables the model to
    /// match, so a toggle disabled or made unavailable stops accepting input on the
    /// next event or tick instead of acting from stale state.
    fn reconcile(&mut self, cx: &mut EventContext) {
        self.model
            .set_enabled(!cx.is_disabled() && !self.controller.is_unavailable());
    }
}

/// The keys a switch activates on; `NumpadEnter` is Vizia's activation key too.
fn is_activation_key(code: Code) -> bool {
    matches!(code, Code::Space | Code::Enter | Code::NumpadEnter)
}

impl View for Toggle {
    fn element(&self) -> Option<&'static str> {
        Some("toggle")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| {
            self.reconcile(cx);
            self.sync();
        });
        event.map(|window_event, meta| {
            self.reconcile(cx);
            match window_event {
                // The toggle acts on Vizia's `Press` — synthesized from the mouse-up
                // path — like the selector's `on_press` buttons: a second press within
                // `double_click_interval` at the same pixel becomes a
                // `MouseDoubleClick` that consumes the `MouseDown` (V1), but the
                // release still presses, so a fast second click flips again instead
                // of being swallowed.
                WindowEvent::Press { mouse: true } => {
                    // Gate like `on_press`'s action model: the press must have started
                    // on this very view, and a disabled view never acts.
                    if cx.mouse().left.pressed == cx.current()
                        && meta.target == cx.current()
                        && !cx.is_disabled()
                    {
                        cx.focus_with_visibility(false);
                        self.toggle();
                        // The toggle owns the press now (M8): it must not bubble to a
                        // parent that would act on it too.
                        meta.consume();
                    }
                }
                // Keys stay a `KeyDown`/`KeyUp` pair with the arm (P7): auto-repeat
                // key-downs never toggle, and a release whose matching key-down
                // happened elsewhere (focus arrived mid-press) is not a gesture.
                WindowEvent::KeyDown(code, _) if is_activation_key(*code) => {
                    self.key_armed = true;
                    meta.consume();
                }
                WindowEvent::KeyUp(code, _) if is_activation_key(*code) => {
                    if self.key_armed {
                        self.key_armed = false;
                        self.toggle();
                    }
                    meta.consume();
                }
                // Assistive tech flips the switch through an action request (I3):
                // the same complete gesture a press or an activation key makes,
                // through the same `toggle()` path — and a disabled toggle answers
                // no action, so the binding never sees it either.
                WindowEvent::ActionRequest(request) if request.action == Action::Click => {
                    if !cx.is_disabled() {
                        self.toggle();
                    }
                    // The request was addressed to this toggle (M8): it must not
                    // bubble to a parent that would act on it too.
                    meta.consume();
                }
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
    use crate::value::Normalized;
    use vizia_core::backend::IntoNode;

    fn bypass_binding() -> Rc<MemoryBinding> {
        Rc::new(MemoryBinding::new(
            ParamMeta::toggle("bypass", "Bypass", false).unwrap(),
        ))
    }

    /// The state a click, a key or a sync tick must have pushed into the built view.
    fn drawn(harness: &mut Harness, entity: Entity) -> bool {
        harness.cx().with_current(entity, |cx| {
            cx.try_data::<Toggle>()
                .expect("the toggle view is registered under its entity")
                .on
                .get()
        })
    }

    /// Whether the built model still accepts input (what reconcile derives from the
    /// view's disabled state and the binding's availability).
    fn accepts_input(harness: &mut Harness, entity: Entity) -> bool {
        harness.cx().with_current(entity, |cx| {
            cx.try_data::<Toggle>()
                .expect("the toggle view is registered under its entity")
                .model
                .is_enabled()
        })
    }

    /// What the stylesheet and the accessibility tree read back: the `:checked` pseudo-class.
    fn is_checked(harness: &mut Harness, entity: Entity) -> bool {
        EventContext::new_with_current(harness.cx(), entity).is_checked()
    }

    /// Whether `entity` currently carries `class` (what the stylesheet matches on).
    fn has_class(harness: &mut Harness, entity: Entity, class: &str) -> bool {
        EventContext::new_with_current(harness.cx(), entity)
            .get_entities_by_class(class)
            .contains(&entity)
    }

    /// Whether the view holds keyboard focus, which `focus_with_visibility` hands it.
    fn is_focused(harness: &mut Harness, entity: Entity) -> bool {
        EventContext::new_with_current(harness.cx(), entity).is_focused()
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
                WindowEvent::Press { mouse: true }
                | WindowEvent::KeyDown(Code::Space, _)
                | WindowEvent::KeyUp(Code::Space, _) => {
                    self.log.borrow_mut().push(format!("{:?}", window_event))
                }
                _ => {}
            });
        }
    }

    /// Builds a toggle under `parent`, for the consumption test.
    fn toggle_under(harness: &mut Harness, parent: Entity, binding: &Rc<MemoryBinding>) -> Entity {
        harness.cx().with_current(parent, |cx| {
            Toggle::bypass(cx, Controller::new(binding.clone())).entity()
        })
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
    fn a_single_click_turns_it_on() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone())).entity();
        assert!(
            has_class(&mut harness, toggle, "bypass"),
            "the bypass build carries the class its warning-coloured `:checked` hangs on"
        );
        // Focus 7: the switch reaches assistive tech as a Switch named for the parameter,
        // carrying both value shapes — percent-of-range and human text — off first.
        harness.backend.process_tree_updates();
        assert!(
            harness.cx().tree_updates.iter().flatten().any(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == Role::Switch
                        && node.label() == Some("Bypass")
                        && node.value() == Some("off")
                        && node.numeric_value() == Some(0.0)
                })
            }),
            "the toggle is exposed as a Switch named after the parameter, off"
        );
        harness.set_bounds(
            toggle,
            BoundingBox {
                x: 0.0,
                y: 0.0,
                w: 80.0,
                h: 24.0,
            },
        );
        harness.click_at(10.0, 10.0);
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::MAX),
                BindingCall::End
            ]
        );
        assert!(drawn(&mut harness, toggle), "the click turned the view on");
        assert!(
            is_checked(&mut harness, toggle),
            "the click also drove `:checked`, what the CSS and the a11y tree read"
        );
        assert!(
            is_focused(&mut harness, toggle),
            "the click took keyboard focus, without the focus-visible ring"
        );
        // The click also pushed the new value shapes to assistive tech.
        harness.backend.process_tree_updates();
        assert!(
            harness.cx().tree_updates.iter().flatten().any(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == Role::Switch
                        && node.value() == Some("on")
                        && node.numeric_value() == Some(100.0)
                })
            }),
            "the click pushed the on text and numeric values to assistive tech"
        );
    }

    #[test]
    fn two_quick_clicks_flip_the_toggle_twice() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone())).entity();
        harness.set_bounds(
            toggle,
            BoundingBox {
                x: 0.0,
                y: 0.0,
                w: 80.0,
                h: 24.0,
            },
        );
        harness.click_at(10.0, 10.0);
        harness.click_at(10.0, 10.0); // within 500 ms, same pixel: Vizia's double-click path
        assert!(
            !is_checked(&mut harness, toggle),
            "two clicks must net to off"
        );
        assert_eq!(
            binding
                .calls()
                .iter()
                .filter(|c| **c == BindingCall::Begin)
                .count(),
            2,
            "each click is its own gesture"
        );
    }

    #[test]
    fn a_click_on_a_disabled_toggle_does_nothing() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone()))
            .disabled(true)
            .entity();
        assert!(
            EventContext::new_with_current(harness.cx(), toggle).is_disabled(),
            "the toggle really was built disabled"
        );
        harness.set_bounds(
            toggle,
            BoundingBox {
                x: 0.0,
                y: 0.0,
                w: 80.0,
                h: 24.0,
            },
        );
        harness.click_at(10.0, 10.0);
        assert!(
            binding.calls().is_empty(),
            "a disabled toggle turns the click into nothing"
        );
        assert!(
            !drawn(&mut harness, toggle) && !is_checked(&mut harness, toggle),
            "and never turns on"
        );
    }

    #[test]
    fn space_pressed_and_released_toggles_once() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::new(harness.cx(), Controller::new(binding.clone())).entity();
        assert!(
            !has_class(&mut harness, toggle, "bypass"),
            "the plain build has no `bypass` class"
        );
        assert!(
            !is_checked(&mut harness, toggle),
            "a toggle built from an off host value starts unchecked"
        );
        // A held key is one KeyDown plus auto-repeats (~30/s); a switch flips once per
        // gesture, so the key-downs arm the toggle and the release — which never
        // repeats — consumes the arm exactly once.
        for _ in 0..5 {
            harness.send(toggle, WindowEvent::KeyDown(Code::Space, None));
        }
        assert_eq!(
            binding.calls().len(),
            0,
            "auto-repeat key-downs never reach the binding"
        );
        assert!(
            !drawn(&mut harness, toggle) && !is_checked(&mut harness, toggle),
            "so a held Space has toggled nothing yet"
        );
        harness.send(toggle, WindowEvent::KeyUp(Code::Space, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::MAX),
                BindingCall::End
            ]
        );
        assert_eq!(
            binding.normalized(),
            Normalized::MAX,
            "the Space release wrote 1 back"
        );
        assert!(
            drawn(&mut harness, toggle),
            "the Space release turned the view on"
        );
        assert!(
            is_checked(&mut harness, toggle),
            "`:checked` follows the signal on"
        );
        // A second whole gesture toggles back — a release alone never does (P7).
        harness.send(toggle, WindowEvent::KeyDown(Code::Space, None));
        harness.send(toggle, WindowEvent::KeyUp(Code::Space, None));
        assert_eq!(
            binding.calls().len(),
            6,
            "the second Space gesture toggles back"
        );
        assert!(
            !drawn(&mut harness, toggle) && !is_checked(&mut harness, toggle),
            "the second Space turned it off"
        );
        harness.send(toggle, WindowEvent::KeyDown(Code::Enter, None));
        harness.send(toggle, WindowEvent::KeyUp(Code::Enter, None));
        assert!(
            drawn(&mut harness, toggle) && is_checked(&mut harness, toggle),
            "an Enter gesture activates too"
        );
        harness.send(toggle, WindowEvent::KeyDown(Code::NumpadEnter, None));
        harness.send(toggle, WindowEvent::KeyUp(Code::NumpadEnter, None));
        assert_eq!(binding.calls().len(), 12, "NumpadEnter activates as well");
        assert_eq!(
            binding.normalized(),
            Normalized::MIN,
            "and wrote 0 back for off"
        );
        assert!(
            !drawn(&mut harness, toggle) && !is_checked(&mut harness, toggle),
            "the numpad's Enter closes the Focus-7 hole"
        );
        // The first tick after the gesture must match the written value to close the
        // settle window; a later host change then reaches the view.
        binding.set_from_host(Normalized::MIN);
        harness.sync();
        binding.set_from_host(Normalized::MAX);
        harness.sync();
        assert!(
            drawn(&mut harness, toggle),
            "the sync tick pulled the host's on state into the view"
        );
        assert!(
            is_checked(&mut harness, toggle),
            "and `:checked` followed it back on"
        );
        assert_eq!(binding.calls().len(), 12, "the sync tick adds no calls");
    }

    #[test]
    fn space_released_without_a_prior_press_does_nothing() {
        // P7: focus can arrive mid-press (Tab held while Space is released), so a
        // release whose own key-down never armed the toggle must not activate it.
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(toggle, WindowEvent::KeyUp(Code::Space, None));
        assert!(
            binding.calls().is_empty(),
            "a bare release is not a gesture"
        );
        assert!(
            !drawn(&mut harness, toggle) && !is_checked(&mut harness, toggle),
            "and toggles nothing"
        );
    }

    #[test]
    fn handled_events_are_consumed() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let log = Rc::new(RefCell::new(Vec::new()));
        let parent = Listener::new(log.clone())
            .build(harness.cx(), |_| {})
            .entity();
        let toggle = toggle_under(&mut harness, parent, &binding);
        harness.set_bounds(
            toggle,
            BoundingBox {
                x: 0.0,
                y: 0.0,
                w: 80.0,
                h: 24.0,
            },
        );
        harness.click_at(10.0, 10.0);
        harness.route(WindowEvent::KeyDown(Code::Space, None));
        harness.route(WindowEvent::KeyUp(Code::Space, None));
        let seen = log.borrow().len();
        assert_eq!(
            seen,
            0,
            "the parent view saw none of the events the toggle handled; log: {:?}",
            *log.borrow()
        );
    }

    #[test]
    fn an_unavailable_binding_disables_it() {
        let mut harness = Harness::new();
        let inner = bypass_binding();
        let binding = Rc::new(UnavailableBinding {
            inner: inner.clone(),
        });
        let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone())).entity();
        harness.set_bounds(
            toggle,
            BoundingBox {
                x: 0.0,
                y: 0.0,
                w: 80.0,
                h: 24.0,
            },
        );
        harness.click_at(10.0, 10.0);
        assert!(
            inner.calls().is_empty(),
            "the refused gesture reaches the host as nothing"
        );
        harness.sync();
        assert!(
            !accepts_input(&mut harness, toggle),
            "the unavailable binding disabled the toggle on the next tick"
        );
        harness.click_at(40.0, 10.0);
        assert!(
            inner.calls().is_empty(),
            "a disabled toggle never reaches the binding again"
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

    #[test]
    fn a_click_action_flips_the_toggle() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(toggle, action(Action::Click, toggle, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::MAX),
                BindingCall::End
            ],
            "a screen reader's click is one complete gesture, like a mouse press"
        );
        assert!(drawn(&mut harness, toggle), "the click action turned it on");
        assert!(
            is_checked(&mut harness, toggle),
            "and drove `:checked`, what the CSS and the a11y tree read"
        );
        harness.send(toggle, action(Action::Click, toggle, None));
        assert_eq!(
            binding.calls().len(),
            6,
            "a second click action flips back: one gesture each"
        );
        assert!(
            !drawn(&mut harness, toggle) && !is_checked(&mut harness, toggle),
            "the second click action turned it off"
        );
    }

    #[test]
    fn a_click_action_on_a_disabled_toggle_does_nothing() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone()))
            .disabled(true)
            .entity();
        harness.send(toggle, action(Action::Click, toggle, None));
        assert!(
            binding.calls().is_empty(),
            "a disabled toggle answers no action: {:?}",
            binding.calls()
        );
        assert!(
            !drawn(&mut harness, toggle) && !is_checked(&mut harness, toggle),
            "and never turns on"
        );
    }
}
