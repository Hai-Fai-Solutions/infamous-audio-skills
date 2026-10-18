//! Listing and changing the parameters of a hosted plugin.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use infamous_adapter_engine::{
    ClapEffectResolver, CreateRequest, CreatedEffect, EffectControl, EffectResolver, FakeBackend,
    NativeEngine,
};
use infamous_application::{AudioEngine, EffectParam};
use infamous_domain::{Channels, EffectKind, EffectSlot, PluginId, SlotId};
use infamous_dsp::{Compressor, CompressorSettings};
use infamous_units::{Db, SampleRate};
use support::{
    COMPRESSOR_ID, FIXTURE_ID, PathLocator, drive_until_sound, engine, graph, mono_stem,
    plugin_slot,
};

const RATE: SampleRate = SampleRate(48_000);

fn create_of(plugin: &str) -> CreatedEffect {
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
            rate: RATE,
            channels: 1,
        })
        .unwrap()
}

fn create() -> CreatedEffect {
    create_of(COMPRESSOR_ID)
}

fn named(control: &mut dyn EffectControl, name: &str) -> EffectParam {
    control
        .params()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("no parameter called {name}"))
}

fn loud_noise(len: usize) -> Vec<f32> {
    let mut state = 99_u32;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((state >> 8) as f32 / 8_388_608.0 - 1.0) * 0.9
        })
        .collect()
}

#[test]
fn the_compressor_lists_its_six_parameters_with_their_text() {
    let mut control = create().control.unwrap();
    let params = control.params();
    let mut names: Vec<_> = params.iter().map(|p| p.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["Attack", "Makeup", "Ratio", "Release", "Threshold", "Wet"]
    );
    let threshold = named(control.as_mut(), "Threshold");
    assert_eq!(threshold.text, "-24.0 dB");
    assert!((threshold.default - threshold.value).abs() < 1e-9);
    assert!(threshold.min < threshold.max);
    assert!(!threshold.stepped);
}

#[test]
fn setting_a_parameter_returns_it_as_it_now_stands() {
    let mut control = create().control.unwrap();
    let threshold = named(control.as_mut(), "Threshold");
    // The plugin's range is normalised: -40 dB of -60..0 is one third.
    let updated = control.set_param(threshold.id, 1.0 / 3.0).unwrap();
    assert_eq!(updated.text, "-40.0 dB");
    assert!((updated.value - 1.0 / 3.0).abs() < 1e-9);
    assert_eq!(named(control.as_mut(), "Threshold").text, "-40.0 dB");
}

#[test]
fn a_changed_parameter_changes_the_sound_exactly_like_the_dsp_setting() {
    let CreatedEffect {
        mut effect,
        control,
    } = create();
    let mut control = control.unwrap();
    let threshold = named(control.as_mut(), "Threshold");
    control.set_param(threshold.id, 1.0 / 3.0).unwrap();

    let input = loud_noise(4_096);
    let mut hosted = input.clone();
    effect.process(&mut [&mut hosted]);

    let mut expected = input;
    let settings = CompressorSettings {
        threshold: Db(-40.0),
        wet_pct: 100.0,
        ..CompressorSettings::default()
    };
    Compressor::new(RATE, settings).process_mono(&mut expected);
    let worst = hosted
        .iter()
        .zip(&expected)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-5, "worst difference {worst}");
}

#[test]
fn the_last_change_before_a_block_wins() {
    let CreatedEffect {
        mut effect,
        control,
    } = create();
    let mut control = control.unwrap();
    let wet = named(control.as_mut(), "Wet");
    control.set_param(wet.id, 0.0).unwrap();
    control.set_param(wet.id, 1.0).unwrap();
    let mut out = loud_noise(2_048);
    let before = out.clone();
    effect.process(&mut [&mut out]);
    // Wet 100 % compresses; wet 0 % would have left the signal alone.
    assert!(out.iter().zip(&before).any(|(a, b)| (a - b).abs() > 0.05));
}

#[test]
fn values_are_clamped_and_bad_requests_are_errors() {
    let mut control = create().control.unwrap();
    let ratio = named(control.as_mut(), "Ratio");
    let clamped = control.set_param(ratio.id, 7.5).unwrap();
    assert!((clamped.value - ratio.max).abs() < 1e-9);
    assert!(control.set_param(ratio.id, f64::NAN).is_err());
    let error = control.set_param(12_345, 0.5).unwrap_err();
    assert!(error.0.contains("12345"), "{error}");
}

#[test]
fn a_full_queue_is_an_error_instead_of_a_wait() {
    let mut control = create().control.unwrap();
    let wet = named(control.as_mut(), "Wet");
    let mut failed = false;
    for n in 0..1_000 {
        if control.set_param(wet.id, f64::from(n % 2)).is_err() {
            failed = true;
            break;
        }
    }
    assert!(failed, "no block ran, so the queue must fill up");
}

/// `check_param` is the all-or-none gate: it fails exactly when `set_param` would, and it
/// never queues anything itself.
#[test]
fn check_param_fails_on_a_full_queue_without_changing_anything() {
    let CreatedEffect {
        mut effect,
        control,
    } = create();
    let mut control = control.unwrap();
    let wet = named(control.as_mut(), "Wet");
    assert!(control.check_param(wet.id, 0.5).is_ok());
    assert!(control.check_param(12_345, 0.5).is_err(), "an unknown id");
    assert!(
        control.check_param(wet.id, f64::NAN).is_err(),
        "a non-finite value"
    );

    // Fill the queue: no block runs, so nothing drains it.
    let mut queued = 0;
    while control.set_param(wet.id, f64::from(queued % 2)).is_ok() {
        queued += 1;
        assert!(queued < 10_000, "the queue never filled up");
    }
    assert!(
        control.check_param(wet.id, 0.5).is_err(),
        "the queue is full"
    );
    // A check that failed queued nothing and a check that passes would not either: after one
    // block drains the queue, checks pass again and `set_param` succeeds.
    let mut block = vec![0.1_f32; 256];
    effect.process(&mut [&mut block]);
    assert!(control.check_param(wet.id, 0.5).is_ok());
    assert!(control.set_param(wet.id, 0.5).is_ok());
}

/// An engine with the compressor loaded in slot 1 of a single mono stem.
fn compressor_engine(backend: &FakeBackend) -> NativeEngine<FakeBackend> {
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 100_000])], backend);
    let mut stem = mono_stem(1, "a", 100_000, 0.0);
    stem.insert_slots = vec![plugin_slot(1, COMPRESSOR_ID)];
    e.load(&graph(vec![stem])).unwrap();
    e
}

/// After a change has been delivered, the plugin's own value is the authority: CLAP values
/// are doubles but the plugin stores them as `f32`, so its number is the `f32` round-trip of
/// what the host queued — never the host's optimistic `f64` (review finding P2).
#[test]
fn the_plugin_owns_the_value_after_it_is_applied() {
    let backend = FakeBackend::new(vec![48_000], 48_000);
    let mut e = compressor_engine(&backend);
    e.play().unwrap();
    drive_until_sound(&backend, 512);
    let params = e.effect_params(SlotId(1)).unwrap();
    let threshold = params.iter().find(|p| p.name == "Threshold").unwrap();
    // The normalised value of -12.0 dB on the plugin's -60..0 dB range; not representable
    // exactly in `f32`, which is how the plugin's number differs from the host's.
    let requested = 0.8;
    e.set_effect_param(SlotId(1), threshold.id, requested)
        .unwrap();
    // Give the audio thread blocks in which to consume the queued change, then let the
    // main-thread heartbeat expire whatever was queued for it.
    for _ in 0..8 {
        backend.drive(512);
    }
    e.poll();
    let after = e
        .effect_params(SlotId(1))
        .unwrap()
        .into_iter()
        .find(|p| p.id == threshold.id)
        .unwrap();
    assert_eq!(
        after.value,
        f64::from(requested as f32),
        "the host is reporting its own value instead of the plugin's"
    );
    assert_eq!(after.text, "-12.0 dB");
}

/// Review finding M9: a stepped parameter takes whole steps only. A value between two steps is
/// rounded to the nearer one (so `.6` goes up and `.4` goes down — floor or ceil alone would
/// fail one of them), a value past the end is clamped first, and the control reports the
/// value it will really apply, not the one it was given.
#[test]
fn a_stepped_parameter_rounds_to_a_whole_step_and_reports_the_plugins_own_value() {
    let mut control = create_of(FIXTURE_ID).control.unwrap();
    let latency = named(control.as_mut(), "Latency");
    assert!(
        latency.stepped,
        "the fixture's integer parameter must be reported as stepped: {latency:?}"
    );
    // A step in the middle of the range, whatever the units.
    let base = (latency.min + ((latency.max - latency.min) / 2.0).floor()).floor();

    let up = control.set_param(latency.id, base + 0.6).unwrap();
    assert_eq!(up.value, base + 1.0, "0.6 of a step must round up: {up:?}");
    let down = control.set_param(latency.id, base + 0.4).unwrap();
    assert_eq!(down.value, base, "0.4 of a step must round down: {down:?}");

    let top = control.set_param(latency.id, latency.max + 10.0).unwrap();
    assert_eq!(
        top.value, latency.max,
        "past the end clamps to the last step"
    );
    assert_eq!(top.value.fract(), 0.0);

    // What the control reports and what a fresh listing reports agree.
    assert_eq!(named(control.as_mut(), "Latency").value, latency.max);

    // A continuous parameter of the same plugin is not rounded.
    let gain = named(control.as_mut(), "Gain");
    assert!(!gain.stepped);
    let target = gain.min + (gain.max - gain.min) * 0.123_456;
    let set = control.set_param(gain.id, target).unwrap();
    assert!((set.value - target).abs() < 1e-9, "{set:?} vs {target}");
}
