//! A real CLAP plugin running as an engine effect.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use infamous_adapter_engine::{ClapEffectResolver, CreateRequest, EffectResolver};
use infamous_domain::{EffectKind, EffectSlot, PluginId, SlotId};
use infamous_dsp::{ChannelSupport, Compressor, CompressorSettings};
use infamous_units::SampleRate;
use support::{COMPRESSOR_ID, PathLocator};

const RATE: SampleRate = SampleRate(48_000);

fn resolver() -> ClapEffectResolver {
    ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()))
}

fn slot(plugin: &str) -> EffectSlot {
    EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(plugin.to_owned())),
        bypassed: false,
        params: BTreeMap::new(),
        state: None,
    }
}

fn request(slot: &EffectSlot, channels: usize) -> CreateRequest<'_> {
    CreateRequest {
        slot,
        rate: RATE,
        channels,
    }
}

fn signal(len: usize, seed: u32) -> Vec<f32> {
    let mut state = seed;
    (0..len)
        .map(|n| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = ((state >> 8) as f32 / 8_388_608.0 - 1.0) * 0.1;
            let tone = (n as f32 * 0.05).sin() * if (n / 4_000) % 2 == 0 { 0.8 } else { 0.05 };
            tone + noise
        })
        .collect()
}

/// The plugin's defaults: the DSP defaults, fully wet.
fn default_settings() -> CompressorSettings {
    CompressorSettings {
        wet_pct: 100.0,
        ..CompressorSettings::default()
    }
}

#[test]
fn the_hosted_compressor_matches_the_dsp_compressor_in_stereo() {
    let slot = slot(COMPRESSOR_ID);
    let mut hosted = resolver().create(&request(&slot, 2)).unwrap().effect;
    assert_eq!(hosted.channel_support(), ChannelSupport::Either);
    assert_eq!(hosted.latency(), 0);

    let (left, right) = (signal(12_000, 2), signal(12_000, 3));
    let (mut want_l, mut want_r) = (left.clone(), right.clone());
    Compressor::new(RATE, default_settings()).process_stereo(&mut want_l, &mut want_r);
    let (mut got_l, mut got_r) = (left, right);
    for (l, r) in got_l.chunks_mut(100).zip(got_r.chunks_mut(100)) {
        hosted.process(&mut [l, r]);
    }
    for (a, b) in got_l.iter().zip(&want_l).chain(got_r.iter().zip(&want_r)) {
        assert!((a - b).abs() < 1e-6);
    }
    assert!(
        want_l
            .iter()
            .zip(&signal(12_000, 2))
            .any(|(a, b)| (a - b).abs() > 0.05)
    );
}

#[test]
fn the_hosted_compressor_matches_the_dsp_compressor_in_mono() {
    let slot = slot(COMPRESSOR_ID);
    let mut hosted = resolver().create(&request(&slot, 1)).unwrap().effect;
    // A mono chain gets a mono instance: nothing is widened.
    assert_eq!(hosted.channel_support(), ChannelSupport::Either);

    let input = signal(24_000, 1);
    let mut expected = input.clone();
    Compressor::new(RATE, default_settings()).process_mono(&mut expected);
    let mut actual = input;
    for block in actual.chunks_mut(256) {
        hosted.process(&mut [block]);
    }
    let worst = actual
        .iter()
        .zip(&expected)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-6, "worst difference {worst}");
}

#[test]
fn the_block_size_does_not_change_the_result() {
    let slot = slot(COMPRESSOR_ID);
    let input = (signal(8_192, 4), signal(8_192, 5));
    let render = |block: usize| {
        let mut effect = resolver().create(&request(&slot, 2)).unwrap().effect;
        let (mut l, mut r) = input.clone();
        for (l, r) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
            effect.process(&mut [l, r]);
        }
        (l, r)
    };
    assert_eq!(render(64), render(4_096));
}

#[test]
fn a_plugin_that_is_not_installed_becomes_a_pass_through_that_keeps_its_state() {
    let mut slot = slot("com.example.missing");
    slot.state = Some(infamous_domain::EffectState::new(vec![7, 7, 7]));
    let created = resolver().create(&request(&slot, 2)).unwrap();
    let mut effect = created.effect;
    let mut control = created.control.unwrap();
    assert!(!control.available());
    assert!(control.name().contains("com.example.missing"));
    assert_eq!(control.save_state().unwrap(), vec![7, 7, 7]);

    let (mut l, mut r) = (vec![0.5_f32; 32], vec![-0.5_f32; 32]);
    effect.process(&mut [&mut l, &mut r]);
    assert!(l.iter().all(|v| *v == 0.5) && r.iter().all(|v| *v == -0.5));
}

#[test]
fn a_kind_that_is_not_a_plugin_is_an_error() {
    let mut slot = slot(COMPRESSOR_ID);
    slot.kind = EffectKind("gain".into());
    assert!(resolver().create(&request(&slot, 2)).is_err());
}

#[test]
fn the_control_reports_the_plugin_name_and_latency() {
    let slot = slot(COMPRESSOR_ID);
    let created = resolver().create(&request(&slot, 2)).unwrap();
    let mut control = created.control.unwrap();
    assert!(control.available());
    assert_eq!(control.name(), "Infamous Compressor");
    assert_eq!(control.latency(), 0);
    assert!(control.poll().is_empty());
}

/// The block contract is checked in debug builds (review finding P9): a block above
/// `MAX_FRAMES` is a bug worth catching, not something to truncate silently. In release the
/// same path returns early, so a too-large block is still never handed over truncated.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "the engine must never hand a hosted plugin more frames than")]
fn a_block_larger_than_the_plugin_limit_is_a_bug_not_a_truncation() {
    let slot = slot(COMPRESSOR_ID);
    let mut hosted = resolver().create(&request(&slot, 2)).unwrap().effect;
    let (mut l, mut r) = (vec![0.0_f32; 4_097], vec![0.0_f32; 4_097]);
    hosted.process(&mut [&mut l, &mut r]);
}

/// A plugin is built for one channel layout; being handed another is a bug (it used to be a
/// silent no-op), caught in debug builds and returned early in release (P9).
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a hosted plugin is built for a fixed channel layout")]
fn a_channel_count_the_plugin_was_not_built_for_is_a_bug_not_a_no_op() {
    let slot = slot(COMPRESSOR_ID);
    let mut hosted = resolver().create(&request(&slot, 1)).unwrap().effect;
    let (mut l, mut r) = (vec![0.0_f32; 8], vec![0.0_f32; 8]);
    hosted.process(&mut [&mut l, &mut r]);
}

/// Release builds (`cargo test --release`): the same two violations are not silent any more.
/// The block passes through untouched and each violation is counted for `poll` to report (M2).
#[cfg(not(debug_assertions))]
mod release_contract {
    use infamous_adapter_engine::{ControlEvent, CreatedEffect, EffectResolver};

    use super::{COMPRESSOR_ID, request, resolver, slot};

    #[test]
    fn a_block_larger_than_the_plugin_limit_is_counted_and_passed_through_in_release() {
        let slot = slot(COMPRESSOR_ID);
        let CreatedEffect {
            mut effect,
            control,
        } = resolver().create(&request(&slot, 2)).unwrap();
        let mut control = control.unwrap();
        let (mut l, mut r) = (vec![0.25_f32; 4_097], vec![-0.25_f32; 4_097]);
        effect.process(&mut [&mut l, &mut r]);
        assert!(l.iter().all(|v| *v == 0.25) && r.iter().all(|v| *v == -0.25));
        assert!(
            control
                .poll()
                .contains(&ControlEvent::ProcessFailed { count: 1 }),
            "the violation was ignored"
        );
    }

    #[test]
    fn a_channel_count_the_plugin_was_not_built_for_is_counted_in_release() {
        let slot = slot(COMPRESSOR_ID);
        let CreatedEffect {
            mut effect,
            control,
        } = resolver().create(&request(&slot, 1)).unwrap();
        let mut control = control.unwrap();
        let (mut l, mut r) = (vec![0.25_f32; 8], vec![0.25_f32; 8]);
        effect.process(&mut [&mut l, &mut r]);
        assert!(l.iter().all(|v| *v == 0.25));
        assert!(
            control
                .poll()
                .contains(&ControlEvent::ProcessFailed { count: 1 }),
            "the violation was ignored"
        );
    }
}
