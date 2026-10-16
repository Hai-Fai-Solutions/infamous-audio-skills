//! The audio thread's work on a hosted plugin must not allocate.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use assert_no_alloc::assert_no_alloc;
use infamous_adapter_engine::{ClapEffectResolver, CreateRequest, CreatedEffect, EffectResolver};
use infamous_domain::{EffectKind, EffectSlot, PluginId, SlotId};
use infamous_units::SampleRate;
use support::{COMPRESSOR_ID, FIXTURE_ID, PathLocator};

/// `assert_no_alloc` aborts when code inside its guard allocates; elsewhere this behaves like the
/// system allocator. Debug builds only: the guard is a no-op in release.
#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

fn create(plugin: &str, channels: usize) -> CreatedEffect {
    let resolver = ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()));
    let slot = EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(plugin.to_owned())),
        bypassed: false,
        params: BTreeMap::new(),
        state: None,
    };
    resolver
        .create(&CreateRequest {
            slot: &slot,
            rate: SampleRate(48_000),
            channels,
        })
        .unwrap()
}

#[test]
fn processing_with_parameter_changes_never_allocates() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(COMPRESSOR_ID, 2);
    let mut control = control.unwrap();
    let wet = control
        .params()
        .into_iter()
        .find(|p| p.name == "Wet")
        .unwrap()
        .id;
    let (mut left, mut right) = (vec![0.5_f32; 256], vec![-0.5_f32; 256]);
    // The first block starts the plugin (activation work belongs outside the guard).
    effect.process(&mut [&mut left, &mut right]);
    for round in 0..200 {
        control.set_param(wet, f64::from(round % 2)).unwrap();
        assert_no_alloc(|| {
            effect.process(&mut [&mut left, &mut right]);
        });
    }
}

#[test]
fn a_failing_plugin_does_not_allocate_either() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(FIXTURE_ID, 1);
    let mut control = control.unwrap();
    let fail = control
        .params()
        .into_iter()
        .find(|p| p.name == "Fail")
        .unwrap()
        .id;
    control.set_param(fail, 1.0).unwrap();
    let mut block = vec![0.25_f32; 128];
    effect.process(&mut [&mut block]);
    assert_no_alloc(|| {
        for _ in 0..100 {
            effect.process(&mut [&mut block]);
        }
    });
}
