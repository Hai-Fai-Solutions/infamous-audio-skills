//! A downstream crate can build a widget and drive it with the exported harness, using public API only.
//!
//! The imports below are the whole dependency list of a downstream panel test: the
//! `infamous-ui-kit` crate and nothing else. The harness reaches the widgets through
//! Vizia's own types, so the crate re-exports the Vizia prelude it hands out.
#![cfg(feature = "test-support")]

use std::rc::Rc;

use infamous_ui_kit::binding::{BindingCall, MemoryBinding, ParamMeta};
use infamous_ui_kit::gui::prelude::BoundingBox;
use infamous_ui_kit::gui::{Toggle, testing::Harness};
use infamous_ui_kit::input::Controller;

#[test]
fn a_downstream_test_can_click_a_toggle() {
    let mut harness = Harness::new();
    let binding = Rc::new(MemoryBinding::new(
        ParamMeta::toggle("bypass", "Bypass", false).unwrap(),
    ));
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
    assert_eq!(binding.calls().first(), Some(&BindingCall::Begin));
}
