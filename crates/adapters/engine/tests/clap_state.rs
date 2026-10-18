//! Saving and restoring the state of a hosted plugin.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use infamous_adapter_engine::{
    ClapEffectResolver, CreateRequest, CreatedEffect, EffectControl, EffectResolver,
};
use infamous_domain::{EffectKind, EffectSlot, EffectState, PluginId, SlotId};
use infamous_units::SampleRate;
use support::{COMPRESSOR_ID, PathLocator};

fn create(state: Option<EffectState>) -> Result<CreatedEffect, String> {
    let resolver = ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()));
    let slot = EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(COMPRESSOR_ID.to_owned())),
        bypassed: false,
        params: BTreeMap::new(),
        state,
    };
    resolver.create(&CreateRequest {
        slot: &slot,
        rate: SampleRate(48_000),
        channels: 2,
    })
}

fn text_of(control: &mut dyn EffectControl, name: &str) -> String {
    control
        .params()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap()
        .text
}

fn set(control: &mut dyn EffectControl, name: &str, normalized: f64) {
    let id = control
        .params()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap()
        .id;
    control.set_param(id, normalized).unwrap();
}

/// Applies the parameter changes by running one block, as the engine would.
fn settle(effect: &mut dyn infamous_dsp::AudioEffect) {
    let (mut l, mut r) = (vec![0.0_f32; 64], vec![0.0_f32; 64]);
    effect.process(&mut [&mut l, &mut r]);
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/compressor-state-0.11.0.bin")
}

/// Threshold -40 dB, wet 80 %, makeup 6 dB; everything else at its default.
fn make_reference_state() -> Vec<u8> {
    let CreatedEffect {
        mut effect,
        control,
    } = create(None).unwrap();
    let mut control = control.unwrap();
    set(control.as_mut(), "Threshold", 1.0 / 3.0);
    set(control.as_mut(), "Wet", 0.8);
    set(control.as_mut(), "Makeup", 0.25);
    settle(effect.as_mut());
    control.save_state().unwrap()
}

#[test]
fn a_saved_state_restores_the_parameters_in_a_new_instance() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(None).unwrap();
    let mut control = control.unwrap();
    set(control.as_mut(), "Threshold", 1.0 / 3.0);
    settle(effect.as_mut());
    let bytes = control.save_state().unwrap();
    assert!(!bytes.is_empty());

    let restored = create(Some(EffectState::new(bytes))).unwrap();
    let mut restored_control = restored.control.unwrap();
    assert_eq!(text_of(restored_control.as_mut(), "Threshold"), "-40.0 dB");
    assert_eq!(text_of(restored_control.as_mut(), "Wet"), "100 %");
}

#[test]
fn a_state_the_plugin_cannot_read_leaves_a_placeholder_that_keeps_it() {
    let created = create(Some(EffectState::new(b"garbage".to_vec()))).unwrap();
    let mut control = created.control.unwrap();
    assert!(!control.available());
    assert!(control.name().contains("could not be loaded"));
    assert_eq!(control.save_state().unwrap(), b"garbage".to_vec());
}

#[test]
fn the_state_saved_by_an_earlier_release_still_loads() {
    let bytes = std::fs::read(fixture_path()).expect("fixture; see regenerate_the_reference_state");
    let created = create(Some(EffectState::new(bytes))).unwrap();
    let mut control = created.control.unwrap();
    assert_eq!(text_of(control.as_mut(), "Threshold"), "-40.0 dB");
    assert_eq!(text_of(control.as_mut(), "Wet"), "80 %");
    assert_eq!(text_of(control.as_mut(), "Makeup"), "6.0 dB");
}

/// Writes the fixture. Run it only when a release intentionally changes what the state means,
/// and keep the old fixtures:
/// `cargo test -p infamous-adapter-engine --test clap_state -- --ignored`.
#[test]
#[ignore = "writes tests/fixtures/compressor-state-0.11.0.bin"]
fn regenerate_the_reference_state() {
    std::fs::create_dir_all(fixture_path().parent().unwrap()).unwrap();
    std::fs::write(fixture_path(), make_reference_state()).unwrap();
}
