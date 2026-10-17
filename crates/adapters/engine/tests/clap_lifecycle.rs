//! Latency, restarts and failures of a hosted plugin, with the test fixture.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use infamous_adapter_engine::{
    ClapEffectResolver, ControlEvent, CreateRequest, CreatedEffect, EffectControl, EffectResolver,
};
use infamous_domain::{EffectKind, EffectSlot, EffectState, PluginId, SlotId};
use infamous_units::SampleRate;
use support::{FIXTURE_ID, PathLocator};

fn create(state: Option<EffectState>) -> CreatedEffect {
    let resolver = ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()));
    let slot = EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(FIXTURE_ID.to_owned())),
        bypassed: false,
        params: BTreeMap::new(),
        state,
    };
    resolver
        .create(&CreateRequest {
            slot: &slot,
            rate: SampleRate(48_000),
            channels: 1,
        })
        .unwrap()
}

fn param_id(control: &mut dyn EffectControl, name: &str) -> u32 {
    control
        .params()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap()
        .id
}

/// A one-sample impulse followed by silence.
fn impulse(len: usize) -> Vec<f32> {
    let mut block = vec![0.0; len];
    block[0] = 1.0;
    block
}

#[test]
fn a_latency_change_asks_for_a_restart_and_the_new_instance_reports_it() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(None);
    let mut control = control.unwrap();
    assert_eq!(effect.latency(), 0);
    assert!(control.poll().is_empty());

    // Latency 128 of a range of 0..=4096.
    let latency = param_id(control.as_mut(), "Latency");
    control.set_param(latency, 128.0).unwrap();
    let mut block = vec![0.0_f32; 64];
    effect.process(&mut [&mut block]);
    assert!(control.poll().contains(&ControlEvent::RestartRequested));
    // The running instance keeps its old latency until it is rebuilt.
    assert_eq!(effect.latency(), 0);

    let state = EffectState::new(control.save_state().unwrap());
    let rebuilt = create(Some(state));
    assert_eq!(rebuilt.effect.latency(), 128);
    assert_eq!(rebuilt.control.unwrap().latency(), 128);
}

/// A slot that carries parameter values but no saved state — a project whose plugin could
/// not be snapshotted, for example because it lacks the CLAP `state` extension — must come
/// up with those values applied, not with the plugin's defaults (review finding M4).
#[test]
fn slot_parameters_are_applied_when_no_saved_state_exists() {
    let resolver = ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()));
    let slot = EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(FIXTURE_ID.to_owned())),
        bypassed: false,
        params: BTreeMap::from([("Gain".to_owned(), 0.25_f32)]),
        state: None,
    };
    let CreatedEffect {
        mut effect,
        control,
    } = resolver
        .create(&CreateRequest {
            slot: &slot,
            rate: SampleRate(48_000),
            channels: 1,
        })
        .unwrap();
    let mut control = control.unwrap();
    // One block delivers the queued change; afterwards the plugin's *own* value must be the
    // carried-over one (the default sits at 60/84 of the travel; the slot asks for 0.25).
    effect.process(&mut [&mut [0.0_f32; 16]]);
    let gain = control
        .params()
        .into_iter()
        .find(|p| p.name == "Gain")
        .unwrap();
    assert_eq!(gain.value, 0.25, "the slot's parameters were not applied");
}

#[test]
fn the_reported_latency_is_the_real_delay() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(None);
    let mut control = control.unwrap();
    let latency = param_id(control.as_mut(), "Latency");
    control.set_param(latency, 100.0).unwrap();
    effect.process(&mut [&mut [0.0_f32; 16]]);
    let state = EffectState::new(control.save_state().unwrap());

    let mut delayed = create(Some(state)).effect;
    assert_eq!(delayed.latency(), 100);
    let mut out = impulse(256);
    delayed.process(&mut [&mut out]);
    let at = out.iter().position(|v| v.abs() > 0.5).unwrap();
    assert_eq!(at, 100);
}

#[test]
fn a_failing_plugin_passes_audio_through_and_reports_the_failure_once() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(None);
    let mut control = control.unwrap();
    let gain = param_id(control.as_mut(), "Gain");
    // Minimum gain (-60 dB), so that processing is clearly different from pass-through.
    control.set_param(gain, 0.0).unwrap();
    let fail = param_id(control.as_mut(), "Fail");
    control.set_param(fail, 1.0).unwrap();

    let input: Vec<f32> = (0..64).map(|n| n as f32 / 64.0).collect();
    let mut out = input.clone();
    effect.process(&mut [&mut out]);
    assert_eq!(out, input);
    let mut again = input.clone();
    effect.process(&mut [&mut again]);
    assert_eq!(again, input);
    assert_eq!(
        control.poll(),
        vec![ControlEvent::ProcessFailed { count: 2 }]
    );
    assert!(control.poll().is_empty());

    // Once the plugin works again, its gain applies (minimum gain: -60 dB).
    control.set_param(fail, 0.0).unwrap();
    let mut recovered = input.clone();
    effect.process(&mut [&mut recovered]);
    assert!(
        recovered
            .iter()
            .zip(&input)
            .all(|(a, b)| a.abs() <= b.abs())
    );
    assert!(recovered[63] < 0.01);
}
