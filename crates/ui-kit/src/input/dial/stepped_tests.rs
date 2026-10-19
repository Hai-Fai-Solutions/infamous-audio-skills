//! Tests of the stepped dial.

use super::*;
use crate::value::{Steps, ValueFormat};

fn stepped() -> DialModel {
    let steps = Steps::new([1.0, 3.0, 7.0, 10.0]).unwrap();
    DialModel::new(
        ParamMeta::stepped(
            "gr",
            "Reduction",
            steps,
            3.0,
            ValueFormat::Db { precision: 0 },
        )
        .unwrap(),
    )
}

fn sets(effects: &[Effect]) -> Vec<f32> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Set(v) => Some(v.get()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_stepped_dial_snaps_to_the_default_step_and_sits_on_a_tick() {
    let dial = stepped();
    assert!((dial.position().get() - 1.0 / 3.0).abs() < 1e-6);
    assert_eq!(dial.plain(), 3.0);
    assert_eq!(dial.text(), "3 dB");
    assert_eq!(dial.tick_positions().len(), 4);
    assert!((dial.angle_deg() - (-150.0 + 100.0)).abs() < 1e-4);
}

#[test]
fn stepped_drag_moves_one_step_per_24_pixels() {
    let mut dial = stepped();
    dial.handle(DialInput::PointerDown { y: 200.0 });
    let first = dial.handle(DialInput::PointerMove {
        y: 190.0,
        fine: false,
    });
    assert!(first.is_empty(), "10 px is below one step");
    let second = dial.handle(DialInput::PointerMove {
        y: 170.0,
        fine: false,
    });
    assert_eq!(sets(&second).len(), 1);
    assert_eq!(dial.plain(), 7.0);
    let back = dial.handle(DialInput::PointerMove {
        y: 220.0,
        fine: false,
    });
    assert_eq!(sets(&back).len(), 1);
    assert!((sets(&back)[0] - 2.0 / 9.0).abs() < 1e-6);
    assert_eq!(
        dial.plain(),
        3.0,
        "the 6 px left over plus 50 px down is one step down"
    );
    let end = dial.handle(DialInput::PointerMove {
        y: 270.0,
        fine: false,
    });
    assert_eq!(sets(&end).len(), 1);
    assert_eq!(
        dial.plain(),
        1.0,
        "two more steps down are clamped at the first step"
    );
}

#[test]
fn the_stepped_fine_modifier_needs_48_pixels_per_step() {
    let mut dial = stepped();
    dial.handle(DialInput::PointerDown { y: 200.0 });
    assert!(
        dial.handle(DialInput::PointerMove {
            y: 160.0,
            fine: true
        })
        .is_empty()
    );
    assert_eq!(
        sets(&dial.handle(DialInput::PointerMove {
            y: 150.0,
            fine: true
        }))
        .len(),
        1
    );
}

#[test]
fn stepped_keys_scroll_and_ends() {
    let mut dial = stepped();
    dial.handle(DialInput::Key {
        key: ControlKey::Up,
        fine: false,
    });
    assert_eq!(dial.plain(), 7.0);
    dial.handle(DialInput::Scroll {
        notches: 0.5,
        fine: false,
    });
    assert_eq!(dial.plain(), 7.0, "half a notch accumulates");
    dial.handle(DialInput::Scroll {
        notches: 0.5,
        fine: false,
    });
    assert_eq!(dial.plain(), 10.0);
    dial.handle(DialInput::Key {
        key: ControlKey::Home,
        fine: false,
    });
    assert_eq!(dial.plain(), 1.0);
}

#[test]
fn the_binding_receives_the_host_normalised_value_of_a_step() {
    let mut dial = stepped();
    let effects = dial.handle(DialInput::Key {
        key: ControlKey::Up,
        fine: false,
    });
    assert!((sets(&effects)[0] - 6.0 / 9.0).abs() < 1e-6);
    // Index 1 is the only discriminating step: the host value is 2/9, an index
    // fraction would be 1/3 — they differ by 0.111, far outside the tolerance.
    let mut dial = stepped();
    dial.handle(DialInput::Key {
        key: ControlKey::Home,
        fine: false,
    });
    let effects = dial.handle(DialInput::Key {
        key: ControlKey::Up,
        fine: false,
    });
    assert!((sets(&effects)[0] - 2.0 / 9.0).abs() < 1e-6);
}

#[test]
fn stepped_double_click_goes_to_the_nearest_step_of_the_default() {
    let mut dial = stepped();
    dial.handle(DialInput::Key {
        key: ControlKey::End,
        fine: false,
    });
    dial.handle(DialInput::DoubleClick);
    assert_eq!(dial.plain(), 3.0);
    // The reset lands on index 1 and sends the host-normalised value of that step,
    // not its dial position (2/9, not 1/3).
    let mut dial = stepped();
    dial.handle(DialInput::Key {
        key: ControlKey::End,
        fine: false,
    });
    let effects = dial.handle(DialInput::DoubleClick);
    assert!((sets(&effects)[0] - 2.0 / 9.0).abs() < 1e-6);
}

#[test]
fn a_nan_stepped_move_does_not_poison_travel() {
    let mut dial = stepped();
    dial.handle(DialInput::PointerDown { y: 200.0 });
    assert!(
        dial.handle(DialInput::PointerMove {
            y: f32::NAN,
            fine: false
        })
        .is_empty(),
        "the NaN move is dropped"
    );
    let moved = dial.handle(DialInput::PointerMove {
        y: 176.0,
        fine: false,
    });
    assert_eq!(
        sets(&moved).len(),
        1,
        "24 px after the press is still one step"
    );
    assert_eq!(dial.plain(), 7.0);
}

#[test]
fn disabling_clears_the_pending_scroll_residue() {
    let mut dial = stepped();
    let first = dial.handle(DialInput::Scroll {
        notches: 0.75,
        fine: false,
    });
    assert!(first.is_empty(), "0.75 notches is below one step");
    assert_eq!(dial.set_enabled(false), vec![]);
    dial.set_enabled(true);
    let second = dial.handle(DialInput::Scroll {
        notches: 0.75,
        fine: false,
    });
    assert!(
        second.is_empty(),
        "the residue was cleared across the disable"
    );
    assert_eq!(dial.plain(), 3.0);
}
