//! The Vizia view of a dial: a thin shell around [`DialModel`].

use std::time::Instant;

use vizia_core::prelude::*;

use super::sync::{SCROLL_IDLE, SyncTick};
use crate::input::{ControlKey, Controller, DialInput, DialModel};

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
}

impl View for Dial {
    fn element(&self) -> Option<&'static str> {
        Some("dial")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| self.sync());
        event.map(|e: &DialEvent, _| match e {
            DialEvent::ScrollIdle => {
                self.last_scroll = None;
                self.input(DialInput::ScrollIdle);
            }
        });
        event.map(|window_event, _| {
            let fine = cx.modifiers().shift();
            let effects = self.model.set_enabled(!cx.is_disabled());
            self.controller.apply(&effects);
            match window_event {
                WindowEvent::MouseDown(MouseButton::Left) => {
                    // A press starts a fresh gesture; drop any wheel residue so the next
                    // sync tick cannot inject a zombie ScrollIdle into it.
                    self.last_scroll = None;
                    cx.capture();
                    cx.focus_with_visibility(false);
                    self.input(DialInput::PointerDown {
                        y: cx.mouse().cursor_y,
                    });
                }
                WindowEvent::MouseMove(_, y) => self.input(DialInput::PointerMove { y: *y, fine }),
                WindowEvent::MouseUp(MouseButton::Left) => {
                    cx.release();
                    self.input(DialInput::PointerUp);
                }
                WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                    self.input(DialInput::DoubleClick);
                }
                WindowEvent::MouseScroll(_, y) if *y != 0.0 => {
                    self.last_scroll = Some(Instant::now());
                    self.input(DialInput::Scroll { notches: *y, fine });
                }
                WindowEvent::KeyDown(code, _) => {
                    if let Some(key) = control_key(*code) {
                        self.input(DialInput::Key { key, fine });
                    }
                }
                _ => {}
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
    use std::rc::Rc;

    use super::*;
    use crate::binding::{BindingCall, MemoryBinding, ParamBinding, ParamMeta};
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
    fn a_sync_tick_follows_the_host_value() {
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
}
