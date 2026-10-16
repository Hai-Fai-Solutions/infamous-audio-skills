//! Plugin effects inside the running engine: parameters, state and missing plugins.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use infamous_adapter_engine::FakeBackend;
use infamous_application::AudioEngine;
use infamous_domain::{Channels, EffectState, SlotId};
use support::{COMPRESSOR_ID, drive_until_sound, engine, graph, mono_stem, plugin_slot};

fn backend() -> FakeBackend {
    FakeBackend::new(vec![48_000], 48_000)
}

/// Left channel of interleaved stereo output.
fn left(out: &[f32]) -> Vec<f32> {
    out.chunks(2).map(|frame| frame[0]).collect()
}

#[test]
fn a_plugin_effect_lists_its_parameters_and_changes_them_while_playing() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 400_000])], &backend);
    let mut stem = mono_stem(1, "a", 400_000, 0.0);
    stem.insert_slots = vec![plugin_slot(1, COMPRESSOR_ID)];
    e.load(&graph(vec![stem])).unwrap();
    e.play().unwrap();

    let compressed = left(&drive_until_sound(&backend, 512));
    assert!(*compressed.last().unwrap() < 0.19, "{compressed:?}");

    let params = e.effect_params(SlotId(1)).unwrap();
    assert_eq!(params.len(), 6);
    let wet = params.iter().find(|p| p.name == "Wet").unwrap();
    let updated = e.set_effect_param(SlotId(1), wet.id, 0.0).unwrap();
    assert_eq!(updated.text, "0 %");

    for _ in 0..8 {
        backend.drive(512);
    }
    let dry = left(&backend.drive(512));
    assert!((dry.last().unwrap() - 0.2).abs() < 1e-3, "{dry:?}");
}

#[test]
fn loaded_effects_and_saved_state_describe_the_running_plugins() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 100_000])], &backend);
    let mut stem = mono_stem(1, "a", 100_000, 0.0);
    stem.insert_slots = vec![plugin_slot(7, COMPRESSOR_ID)];
    e.load(&graph(vec![stem])).unwrap();

    let loaded = e.loaded_effects();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].slot, SlotId(7));
    assert_eq!(loaded[0].name, "Infamous Compressor");
    assert_eq!(loaded[0].plugin.as_ref().unwrap().0, COMPRESSOR_ID);
    assert!(loaded[0].available);
    assert_eq!(loaded[0].latency, 0);

    let state = e.effect_state(SlotId(7)).unwrap();
    assert!(!state.as_bytes().is_empty());
    assert!(e.effect_params(SlotId(99)).is_err());
    assert!(e.effect_state(SlotId(99)).is_err());
    assert!(e.set_effect_param(SlotId(99), 1, 0.5).is_err());
}

#[test]
fn a_missing_plugin_loads_as_a_pass_through_that_keeps_its_state() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 100_000])], &backend);
    let mut stem = mono_stem(1, "a", 100_000, 0.0);
    let mut slot = plugin_slot(1, "com.example.gone");
    slot.state = Some(EffectState::new(vec![9, 9, 9]));
    stem.insert_slots = vec![slot];
    e.load(&graph(vec![stem])).unwrap();
    e.play().unwrap();

    let out = left(&drive_until_sound(&backend, 512));
    assert!((out.last().unwrap() - 0.2).abs() < 1e-6);
    let loaded = e.loaded_effects();
    assert!(!loaded[0].available);
    assert_eq!(e.effect_state(SlotId(1)).unwrap().as_bytes(), &[9, 9, 9]);
    assert!(e.set_effect_param(SlotId(1), 1, 0.5).is_err());
}

#[test]
fn a_graph_without_plugins_has_no_loaded_effects() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 1_000])], &backend);
    assert!(e.loaded_effects().is_empty());
    e.load(&graph(vec![mono_stem(1, "a", 1_000, 0.0)])).unwrap();
    assert!(e.loaded_effects().is_empty());
}
