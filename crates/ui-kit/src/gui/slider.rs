//! The Vizia views of the slider: the interactive track and the labelled composite.

use std::time::Instant;

use vizia_core::prelude::*;

use super::dial::control_key;
use super::sync::{SCROLL_IDLE, SyncTick};
use crate::input::{Controller, SliderInput, SliderModel, track_fraction};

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
            .alignment(Alignment::Right);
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

    fn fraction(&self, cx: &EventContext, x: f32, y: f32) -> f32 {
        let bounds = cx.bounds();
        match self.orientation {
            Orientation::Horizontal => track_fraction(bounds.x, bounds.w, x, false),
            Orientation::Vertical => track_fraction(bounds.y, bounds.h, y, true),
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
}

impl View for SliderTrack {
    fn element(&self) -> Option<&'static str> {
        Some("slider-track")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| self.sync());
        event.map(|e: &SliderEvent, _| match e {
            SliderEvent::ScrollIdle => {
                self.last_scroll = None;
                self.input(SliderInput::ScrollIdle);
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
                    let (x, y) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
                    let fraction = self.fraction(cx, x, y);
                    self.input(SliderInput::PointerDown { fraction, fine });
                }
                WindowEvent::MouseMove(x, y) => {
                    let fraction = self.fraction(cx, *x, *y);
                    self.input(SliderInput::PointerMove { fraction, fine });
                }
                WindowEvent::MouseUp(MouseButton::Left) => {
                    cx.release();
                    self.input(SliderInput::PointerUp);
                }
                WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                    self.input(SliderInput::DoubleClick);
                }
                WindowEvent::MouseScroll(_, y) if *y != 0.0 => {
                    self.last_scroll = Some(Instant::now());
                    self.input(SliderInput::Scroll { notches: *y, fine });
                }
                WindowEvent::KeyDown(code, _) => {
                    if let Some(key) = control_key(*code) {
                        self.input(SliderInput::Key { key, fine });
                    }
                }
                _ => {}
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
    use std::rc::Rc;

    use super::*;
    use crate::binding::{BindingCall, MemoryBinding, ParamBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::{Normalized, ValueFormat, ValueRange};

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
    fn the_labelled_composite_builds_with_default_and_custom_margin_labels() {
        let mut harness = Harness::new();
        let binding = threshold();
        let labels = SliderLabels {
            left: Some("Soft".to_owned()),
            right: None,
        };
        labeled_slider(harness.cx(), Controller::new(binding), labels);
    }
}
