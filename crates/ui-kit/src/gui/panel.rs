//! A generic panel built from parameter metadata.

use std::cell::RefCell;
use std::rc::Rc;

use vizia_core::prelude::*;

use super::{Dial, Selector, SliderLabels, Toggle, labeled_slider, panel};
use crate::binding::{ParamBinding, ParamKind};
use crate::input::{Controller, ErrorHandler};

/// A parameter [`param_panel`] could not build a control for, with the reason it was
/// skipped. The panel still builds; the caller decides how to surface the issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelIssue {
    /// The bound parameter's id.
    pub param_id: String,
    /// Why the parameter has no control (the [`SelectorError`](crate::model::SelectorError)
    /// message, in this version's only fallible arm).
    pub reason: String,
}

/// One control per binding: continuous -> labelled slider, stepped -> stepped dial, toggle ->
/// toggle, choice -> selector. `on_error` receives every binding failure with the parameter id,
/// widget name and gesture phase.
///
/// A parameter the panel cannot build a control for is not silently dropped: it is skipped
/// and returned in the issues alongside the panel root, so the composition root can log or
/// render the gap (`Selector::new` is the only fallible builder).
pub fn param_panel<'a>(
    cx: &'a mut Context,
    title: &str,
    bindings: Vec<Rc<dyn ParamBinding>>,
    on_error: ErrorHandler,
) -> (Handle<'a, VStack>, Vec<PanelIssue>) {
    let issues = Rc::new(RefCell::new(Vec::new()));
    let collected = Rc::clone(&issues);
    let root = panel(cx, title, move |cx| {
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
                    if let Err(error) = Selector::new(cx, controller) {
                        collected.borrow_mut().push(PanelIssue {
                            param_id: binding.meta().id().to_owned(),
                            reason: error.to_string(),
                        });
                    }
                }
            }
        }
    });
    // The build closure ran to completion inside `panel`, so its handle to the cell is
    // gone; a surviving clone would mean something else still holds it, and an empty
    // issue list is the graceful answer rather than a panic.
    let issues = Rc::try_unwrap(issues)
        .map(|cell| cell.into_inner())
        .unwrap_or_default();
    (root, issues)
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
        let (root, issues) = param_panel(harness.cx(), "Compressor", bindings, Rc::new(|_| {}));
        let root = root.entity();
        assert!(
            issues.is_empty(),
            "a well-formed panel reports no issues; got {issues:?}"
        );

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
