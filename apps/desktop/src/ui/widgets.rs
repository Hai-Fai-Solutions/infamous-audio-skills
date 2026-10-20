//! The widgets the panels of the window share.
//!
//! The panels are built by several modules, and a widget that two of them use must
//! look the same and behave the same: it lives here, once.

use std::rc::Rc;

use infamous_ui_kit::binding::{BindingError, ParamBinding, ParamMeta};
use infamous_ui_kit::gui;
use infamous_ui_kit::input::Controller;
use infamous_ui_kit::value::Normalized;
use vizia::prelude::*;

use crate::flows::RATES;

/// The sample rate of a new project, as a parameter the ui-kit's selector can drive.
///
/// The three rates are a choice, so the selector shows them as three segments. The
/// binding is the draft's own rate index: the selector writes it, and the window
/// reads it when the project is created.
pub fn rate_selector(cx: &mut Context, index: Signal<usize>) {
    let labels: Vec<String> = RATES.iter().copied().map(rate_label).collect();
    let count = labels.len();
    let Ok(meta) = ParamMeta::choice("rate", "Sample rate", labels, 1) else {
        tracing::error!("the sample rate is not a choice of options");
        return;
    };
    let binding = Rc::new(RateBinding { meta, count, index });
    let controller = Controller::new(binding).on_error(report);
    if let Err(error) = gui::Selector::new(cx, controller) {
        tracing::warn!(%error, "the sample rate selector could not be built");
    }
}

/// The label of a sample rate: "44.1 kHz", "48 kHz", "96 kHz".
fn rate_label(rate: u32) -> String {
    let khz = f64::from(rate) / 1000.0;
    if khz.fract() == 0.0 {
        format!("{khz:.0} kHz")
    } else {
        format!("{khz:.1} kHz")
    }
}

/// The sample rate of a new project, as a parameter the ui-kit's selector can drive.
///
/// The normalised value of option `i` is `i / (len - 1)`, exactly what the ui-kit's
/// selector expects.
struct RateBinding {
    /// The parameter the selector shows.
    meta: ParamMeta,
    /// How many rates there are.
    count: usize,
    /// The chosen rate, as the index of the rate.
    index: Signal<usize>,
}

impl ParamBinding for RateBinding {
    fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    fn normalized(&self) -> Normalized {
        let last = (self.count - 1) as f32;
        Normalized::new(self.index.get() as f32 / last)
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        let last = (self.count - 1) as f32;
        let index = (value.get() * last).round() as usize;
        self.index.set(index.min(self.count - 1));
        Ok(())
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }
}

/// Reports a binding failure of a panel of the window.
pub fn report(failure: &infamous_ui_kit::binding::BindingFailure) {
    tracing::warn!(
        ui.param = %failure.param_id,
        ui.widget = failure.widget,
        ui.phase = ?failure.phase,
        ui.error.type = %failure.error,
        "a panel of the window could not follow the widget"
    );
}
