//! Plugin effects inside the running engine: parameters, state and missing plugins.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::time::{Duration, Instant};

use infamous_adapter_engine::{EngineEvent, FakeBackend, NativeEngine};
use infamous_application::AudioEngine;
use infamous_domain::{Channels, EffectState, SlotId};
use support::{
    COMPRESSOR_ID, FIXTURE_ID, drive_until_sound, engine, graph, mono_stem, plugin_slot,
};

fn backend() -> FakeBackend {
    FakeBackend::new(vec![48_000], 48_000)
}

/// Left channel of interleaved stereo output.
fn left(out: &[f32]) -> Vec<f32> {
    out.chunks(2).map(|frame| frame[0]).collect()
}

/// An engine with `plugin` in slot 1 of a single mono stem, over `frames` frames of source.
fn plugin_engine(plugin: &str, backend: &FakeBackend, frames: u64) -> NativeEngine<FakeBackend> {
    let mut e = engine(
        vec![("a", Channels::Mono, vec![0.2; frames as usize])],
        backend,
    );
    let mut stem = mono_stem(1, "a", frames, 0.0);
    stem.insert_slots = vec![plugin_slot(1, plugin)];
    e.load(&graph(vec![stem])).unwrap();
    e
}

/// The id of the parameter called `name` in `slot`.
fn param_id(e: &mut NativeEngine<FakeBackend>, slot: SlotId, name: &str) -> u32 {
    e.effect_params(slot)
        .unwrap()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("no parameter called {name}"))
        .id
}

/// Makes the fixture in `slot` emit output events on the next blocks. The host turns output
/// events into its `state_dirty` flag — the plugin-side signal this engine sees, since
/// neither first-party plugin ever calls CLAP's `mark_dirty` itself.
fn fixture_marks_its_state_dirty(
    e: &mut NativeEngine<FakeBackend>,
    backend: &FakeBackend,
    slot: SlotId,
) {
    let emit = param_id(e, slot, "Emit");
    e.set_effect_param(slot, emit, 4.0).unwrap();
    for _ in 0..4 {
        backend.drive(512);
    }
}

/// Drives the device until `at_least` process failures of `slot` have been reported.
fn wait_until_failures_are_reported(
    e: &mut NativeEngine<FakeBackend>,
    backend: &FakeBackend,
    at_least: u64,
) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let events = e.poll();
        if events
            .iter()
            .any(|ev| matches!(ev, EngineEvent::PluginProcessFailures { count, .. } if *count >= at_least))
        {
            return;
        }
        assert!(Instant::now() < deadline, "no process failure was reported");
        backend.drive(512);
        std::thread::sleep(Duration::from_millis(2));
    }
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

#[test]
fn a_plugin_side_state_change_reaches_the_caller() {
    let backend = backend();
    let mut e = plugin_engine(FIXTURE_ID, &backend, 400_000);
    e.play().unwrap();
    drive_until_sound(&backend, 512);
    // The fixture marks its own state dirty on the next blocks (see the helper).
    fixture_marks_its_state_dirty(&mut e, &backend, SlotId(1));
    let events = e.poll();
    assert!(
        events
            .iter()
            .any(|ev| matches!(ev, EngineEvent::PluginStateChanged { slot } if *slot == SlotId(1))),
        "{events:?}"
    );
}

#[test]
fn a_restart_request_rebuilds_the_slot_and_keeps_its_state() {
    let backend = backend();
    let mut e = plugin_engine(FIXTURE_ID, &backend, 400_000);
    e.play().unwrap();
    drive_until_sound(&backend, 512);
    // A value the plugin keeps in its state, delivered before anything restarts.
    let gain = param_id(&mut e, SlotId(1), "Gain");
    e.set_effect_param(SlotId(1), gain, 0.5).unwrap();
    // The fixture re-announces its latency from `process` once the parameter differs from
    // what it last told the host — that announcement asks for the restart.
    let latency = param_id(&mut e, SlotId(1), "Latency");
    e.set_effect_param(SlotId(1), latency, 128.0).unwrap();
    for _ in 0..8 {
        backend.drive(512);
    }
    let before = e.effect_state(SlotId(1)).unwrap();
    let events = e.poll();
    assert!(
        events
            .iter()
            .any(|ev| matches!(ev, EngineEvent::PluginRestarted { slot } if *slot == SlotId(1))),
        "{events:?}"
    );
    // The rebuilt plugin was handed the saved state back.
    let after = e.effect_state(SlotId(1)).unwrap();
    assert_eq!(after.as_bytes(), before.as_bytes());
    // …and the new control reports the latency that state carries; the old instance
    // reported 0, so this only holds when the controls were swapped to the rebuild.
    assert_eq!(e.loaded_effects()[0].latency, 128);
    // The rebuild itself re-announced that latency from `activate`; that announcement is
    // already absorbed, so the next poll must not start another rebuild loop.
    let quiet = e.poll();
    assert!(
        !quiet
            .iter()
            .any(|ev| matches!(ev, EngineEvent::PluginRestarted { .. })),
        "{quiet:?}"
    );
}

#[test]
fn repeated_process_failures_are_counted_and_reported_once_per_batch() {
    let backend = backend();
    let mut e = plugin_engine(FIXTURE_ID, &backend, 400_000);
    let fail = param_id(&mut e, SlotId(1), "Fail");
    e.set_effect_param(SlotId(1), fail, 1.0).unwrap();
    e.play().unwrap();
    wait_until_failures_are_reported(&mut e, &backend, 1);
    // A second poll with no further failures stays quiet: the count is edge-triggered.
    let quiet = e.poll();
    assert!(
        !quiet
            .iter()
            .any(|ev| matches!(ev, EngineEvent::PluginProcessFailures { .. })),
        "{quiet:?}"
    );
}

#[test]
fn a_parameter_change_while_stopped_is_delivered_before_it_is_saved() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 100_000])], &backend);
    let mut stem = mono_stem(1, "a", 100_000, 0.0);
    stem.insert_slots = vec![plugin_slot(1, COMPRESSOR_ID)];
    e.load(&graph(vec![stem])).unwrap();
    // No `play`: the transport stays in its paused phase, so the chain runs no audio
    // through the plugin and its `process` never drains the parameter queue.
    let wet = e
        .effect_params(SlotId(1))
        .unwrap()
        .into_iter()
        .find(|p| p.name == "Wet")
        .unwrap();
    e.set_effect_param(SlotId(1), wet.id, 0.0).unwrap();
    // The device stream runs from `load` onwards even while stopped; the next callback
    // must deliver the change although no audio is processed.
    backend.drive(512);
    let saved = e.effect_state(SlotId(1)).unwrap();

    // Reopen the saved bytes the way a project reload would: a fresh graph whose slot
    // carries the saved state, and a plugin instance created from it.
    let mut restored_slot = plugin_slot(1, COMPRESSOR_ID);
    restored_slot.state = Some(saved);
    let mut restored_stem = mono_stem(1, "a", 100_000, 0.0);
    restored_stem.insert_slots = vec![restored_slot];
    let reopened_device = FakeBackend::new(vec![48_000], 48_000);
    let mut reopened = engine(
        vec![("a", Channels::Mono, vec![0.2; 100_000])],
        &reopened_device,
    );
    reopened.load(&graph(vec![restored_stem])).unwrap();
    let restored = reopened
        .effect_params(SlotId(1))
        .unwrap()
        .into_iter()
        .find(|p| p.name == "Wet")
        .unwrap();
    assert_eq!(
        restored.text, "0 %",
        "the change made while stopped was lost"
    );
}

#[test]
fn a_change_while_the_device_is_lost_is_rejected_instead_of_queued() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 100_000])], &backend);
    let mut stem = mono_stem(1, "a", 100_000, 0.0);
    stem.insert_slots = vec![plugin_slot(1, COMPRESSOR_ID)];
    e.load(&graph(vec![stem])).unwrap();
    let wet = e
        .effect_params(SlotId(1))
        .unwrap()
        .into_iter()
        .find(|p| p.name == "Wet")
        .unwrap();
    // With the device gone no callback runs, so nothing could ever deliver a queued
    // change: the caller must be told instead of filling a queue that recovery drops.
    backend.lose_device();
    let error = e.set_effect_param(SlotId(1), wet.id, 0.0).unwrap_err();
    assert!(error.0.contains("device"), "{error}");
    // The engine recovers when the app asks for it, and the same change is accepted
    // again.
    e.poll();
    e.recover_device();
    assert!(e.set_effect_param(SlotId(1), wet.id, 0.0).is_ok());
}

/// The user-visible form of review finding I1: edit a real plugin, pull the plug, and the
/// edit is still there after the engine recovered onto the next device.
#[test]
fn device_recovery_keeps_the_edited_plugin_values() {
    let backend = backend();
    let mut e = plugin_engine(COMPRESSOR_ID, &backend, 400_000);
    let wet = param_id(&mut e, SlotId(1), "Wet");
    e.set_effect_param(SlotId(1), wet, 0.0).unwrap();
    // The audio thread delivers the queued change on its next callback (paused or playing).
    backend.drive(512);
    backend.lose_device();
    let events = e.poll();
    assert!(events.contains(&EngineEvent::DeviceLost), "{events:?}");
    // The recovery is not part of the poll: the app asks for it separately.
    let events = e.recover_device();
    assert!(
        events
            .iter()
            .any(|ev| matches!(ev, EngineEvent::DeviceRecovered { .. })),
        "{events:?}"
    );
    let wet_after = e
        .effect_params(SlotId(1))
        .unwrap()
        .into_iter()
        .find(|p| p.name == "Wet")
        .unwrap();
    assert_eq!(
        wet_after.text, "0 %",
        "the edit was lost by the device recovery"
    );
}

/// Guard (green before the fix too): a placeholder for a missing plugin keeps the state it
/// was given through a recovery; the snapshot must not overwrite it with nothing.
#[test]
fn a_missing_plugin_keeps_its_saved_state_through_device_recovery() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 100_000])], &backend);
    let mut stem = mono_stem(1, "a", 100_000, 0.0);
    let mut slot = plugin_slot(1, "com.example.gone");
    slot.state = Some(EffectState::new(vec![9, 9, 9]));
    stem.insert_slots = vec![slot];
    e.load(&graph(vec![stem])).unwrap();
    backend.lose_device();
    e.poll();
    assert_eq!(e.effect_state(SlotId(1)).unwrap().as_bytes(), &[9, 9, 9]);
}

#[test]
fn a_plugin_process_failure_reaches_engine_health() {
    let backend = backend();
    let mut e = plugin_engine(FIXTURE_ID, &backend, 400_000);
    let fail = param_id(&mut e, SlotId(1), "Fail");
    e.set_effect_param(SlotId(1), fail, 1.0).unwrap();
    e.play().unwrap();
    wait_until_failures_are_reported(&mut e, &backend, 1);
    assert!(
        e.health().plugin_failures >= 1,
        "the failure was reported as an event but not in health"
    );
}
