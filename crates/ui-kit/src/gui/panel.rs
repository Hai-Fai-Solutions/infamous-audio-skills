//! A generic panel built from parameter metadata.

use std::rc::Rc;

use vizia_core::prelude::*;

use super::{Dial, Selector, SliderLabels, Toggle, labeled_slider, panel};
use crate::binding::{ParamBinding, ParamKind};
use crate::input::{Controller, ErrorHandler};

/// One control per binding: continuous -> labelled slider, stepped -> stepped dial, toggle ->
/// toggle, choice -> selector. `on_error` receives every binding error.
///
/// A degenerate `Choice` (fewer than two options) is skipped silently: `Selector::new` yields
/// `None`, so that parameter renders no control — graceful (no crash, no leaked gesture) but
/// silent, the v1 trade-off. `ParamMeta::choice` cannot build such a meta; only a hand-built
/// one can reach this arm.
///
/// Errors reach `on_error` without the parameter id — `BindingError` carries none — so a
/// composition root using this shared handler cannot log `ui.param.id` as the spec's logging
/// table asks; a root that needs it must wrap each binding (or handle errors per widget).
pub fn param_panel<'a>(
    cx: &'a mut Context,
    title: &str,
    bindings: Vec<Rc<dyn ParamBinding>>,
    on_error: ErrorHandler,
) -> Handle<'a, VStack> {
    panel(cx, title, move |cx| {
        for binding in bindings {
            let controller = Controller::new(binding.clone()).with_error_handler(on_error.clone());
            match binding.meta().kind().clone() {
                ParamKind::Continuous => {
                    labeled_slider(cx, controller, SliderLabels::default());
                }
                ParamKind::Stepped(_) => {
                    Dial::new(cx, controller);
                }
                ParamKind::Toggle => {
                    Toggle::new(cx, controller);
                }
                ParamKind::Choice(_) => {
                    // A degenerate `Choice` (fewer than two options) also yields `None`: that
                    // parameter renders no control — graceful (no crash, no leaked gesture) but
                    // silent, which is the v1 trade-off; `ParamMeta::choice` cannot build one,
                    // only a hand-built meta can.
                    let _ = Selector::new(cx, controller);
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::{BindingCall, MemoryBinding, ParamBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::{Normalized, Steps, ValueFormat, ValueRange};

    #[test]
    fn every_parameter_kind_gets_a_control() {
        let mut harness = Harness::new();
        let steps = Steps::new([1.0, 3.0, 7.0, 10.0]).unwrap();
        let threshold = Rc::new(MemoryBinding::new(
            ParamMeta::continuous(
                "threshold",
                "Threshold",
                ValueRange::linear(-60.0, 0.0).unwrap(),
                -30.0,
                ValueFormat::Db { precision: 1 },
            )
            .unwrap(),
        ));
        let reduction = Rc::new(MemoryBinding::new(
            ParamMeta::stepped(
                "gr",
                "Reduction",
                steps,
                3.0,
                ValueFormat::Db { precision: 0 },
            )
            .unwrap(),
        ));
        let bindings: Vec<Rc<dyn ParamBinding>> = vec![
            threshold.clone(),
            reduction.clone(),
            Rc::new(MemoryBinding::new(
                ParamMeta::toggle("bypass", "Bypass", false).unwrap(),
            )),
            Rc::new(MemoryBinding::new(
                ParamMeta::choice("mode", "Mode", vec!["A".to_owned(), "B".to_owned()], 0).unwrap(),
            )),
        ];
        let root = param_panel(harness.cx(), "Compressor", bindings, Rc::new(|_| {})).entity();

        // One control per kind, identified by the root class each view attaches.
        for class in ["ui-labeled-slider", "ui-dial", "ui-toggle", "ui-selector"] {
            assert_eq!(
                with_class(&mut harness, root, class).len(),
                1,
                "exactly one `{class}` control in the panel"
            );
        }

        // Those counts alone cannot catch the Continuous and Stepped arms swapped with each
        // other — that still leaves one slider and one dial, just built for the other
        // parameter. Drive each control: the gesture must land on the binding its class
        // promises.
        let track = only(&mut harness, root, "ui-slider-track");
        harness.send(track, WindowEvent::KeyDown(Code::PageUp, None));
        assert_eq!(
            threshold.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.6)),
                BindingCall::End
            ],
            "the labelled slider drives the continuous parameter"
        );
        assert!(
            reduction.calls().is_empty(),
            "and the slider drives nothing else"
        );

        let dial = only(&mut harness, root, "ui-dial");
        harness.send(dial, WindowEvent::KeyDown(Code::PageUp, None));
        assert_eq!(
            reduction.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(2.0 / 3.0)),
                BindingCall::End
            ],
            "the dial drives the stepped parameter"
        );
        assert_eq!(
            threshold.calls().len(),
            3,
            "and the dial drives nothing else"
        );
    }

    /// Every entity in `entity`'s subtree carrying `class`, in tree order.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }

    /// The one entity in `entity`'s subtree carrying `class`.
    fn only(harness: &mut Harness, entity: Entity, class: &str) -> Entity {
        let found = with_class(harness, entity, class);
        assert_eq!(found.len(), 1, "exactly one `{class}` in the panel");
        found[0]
    }
}
