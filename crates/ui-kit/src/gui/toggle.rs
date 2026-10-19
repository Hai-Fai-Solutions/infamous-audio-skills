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
        let binding = controller.binding().clone();
        let mut model = ToggleModel::new(false);
        model.set_host_value(binding.normalized());
        let on = Signal::new(model.is_on());
        let label = binding.meta().name.clone();
        let name = label.clone();

        Self {
            model,
            controller,
            on,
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
}

impl View for Toggle {
    fn element(&self) -> Option<&'static str> {
        Some("toggle")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| self.sync());
        event.map(|window_event, _| {
            self.model.set_enabled(!cx.is_disabled());
            match window_event {
                WindowEvent::MouseDown(MouseButton::Left) => {
                    cx.focus_with_visibility(false);
                    self.toggle();
                }
                WindowEvent::KeyDown(Code::Space | Code::Enter, _) => self.toggle(),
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

    fn bypass_binding() -> Rc<MemoryBinding> {
        Rc::new(MemoryBinding::new(ParamMeta::toggle(
            "bypass", "Bypass", false,
        )))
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

    #[test]
    fn a_click_toggles_through_a_whole_gesture() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(toggle, WindowEvent::MouseDown(MouseButton::Left));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::MAX),
                BindingCall::End
            ]
        );
        assert!(drawn(&mut harness, toggle), "the click turned the view on");
    }

    #[test]
    fn space_toggles_back_and_a_sync_tick_follows_the_host() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(toggle, WindowEvent::KeyDown(Code::Space, None));
        harness.send(toggle, WindowEvent::KeyDown(Code::Space, None));
        assert_eq!(binding.normalized(), Normalized::MIN);
        assert!(
            !drawn(&mut harness, toggle),
            "the second Space turned it off"
        );
        binding.set_from_host(Normalized::MAX);
        harness.sync();
        assert!(
            drawn(&mut harness, toggle),
            "the sync tick pulled the host's on state into the view"
        );
        assert_eq!(binding.calls().len(), 6, "the sync tick adds no calls");
    }
}
