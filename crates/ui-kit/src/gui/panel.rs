//! A generic panel built from parameter metadata.

use std::rc::Rc;

use vizia_core::prelude::*;

use super::{Dial, Selector, SliderLabels, Toggle, labeled_slider, panel};
use crate::binding::{ParamBinding, ParamKind};
use crate::input::{Controller, ErrorHandler};

/// One control per binding: continuous -> labelled slider, stepped -> stepped dial, toggle ->
/// toggle, choice -> selector. `on_error` receives every binding error.
pub fn param_panel<'a>(
    cx: &'a mut Context,
    title: &str,
    bindings: Vec<Rc<dyn ParamBinding>>,
    on_error: ErrorHandler,
) -> Handle<'a, VStack> {
    panel(cx, title, move |cx| {
        for binding in bindings {
            let controller = Controller::new(binding.clone()).with_error_handler(on_error.clone());
            match binding.meta().kind {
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
                    // `Selector::new` returns `None` for a non-choice parameter, which this arm
                    // already excluded; the Option is `#[must_use]`, so bind it explicitly.
                    let _ = Selector::new(cx, controller);
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::{MemoryBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::{Steps, ValueFormat, ValueRange};

    #[test]
    fn every_parameter_kind_gets_a_control() {
        let mut harness = Harness::new();
        let steps = Steps::new([1.0, 3.0, 7.0, 10.0]).unwrap();
        let bindings: Vec<Rc<dyn ParamBinding>> = vec![
            Rc::new(MemoryBinding::new(ParamMeta::continuous(
                "threshold",
                "Threshold",
                ValueRange::linear(-60.0, 0.0).unwrap(),
                -30.0,
                ValueFormat::Db { precision: 1 },
            ))),
            Rc::new(MemoryBinding::new(
                ParamMeta::stepped(
                    "gr",
                    "Reduction",
                    steps,
                    3.0,
                    ValueFormat::Db { precision: 0 },
                )
                .unwrap(),
            )),
            Rc::new(MemoryBinding::new(ParamMeta::toggle(
                "bypass", "Bypass", false,
            ))),
            Rc::new(MemoryBinding::new(
                ParamMeta::choice("mode", "Mode", vec!["A".to_owned(), "B".to_owned()], 0).unwrap(),
            )),
        ];
        param_panel(harness.cx(), "Compressor", bindings, Rc::new(|_| {}));
    }
}
