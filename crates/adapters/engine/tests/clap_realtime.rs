//! The host's audio-thread work on a plugin must not allocate.
//!
//! What this proves: `ClapEffect::process` and `ClapEffect::flush_params` (the host wrapper) allocate
//! nothing, including with a full parameter queue and a plugin that floods its output events.
//!
//! What it cannot prove: that the *plugin's own* code allocates nothing. The plugins are separate
//! `cdylib`s with their own copy of the standard library and their own allocator, which this
//! binary's `assert_no_alloc` allocator never sees. The first-party compressor has its own
//! guard in `plugins/compressor/src/plugin.rs` (`processing_a_block_allocates_nothing`); a
//! third-party plugin is outside any guarantee we can test.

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

/// The block contract is guarded by a debug assertion on the audio thread: a
/// valid block reaches that assertion in a debug build, and the block must not
/// allocate to get there (B7).
#[test]
fn the_block_contract_assertion_does_not_allocate() {
    let CreatedEffect {
        mut effect,
        control: _,
    } = create(COMPRESSOR_ID, 2);
    let (mut left, mut right) = (vec![0.5_f32; 256], vec![-0.5_f32; 256]);
    // The first block starts the plugin (activation work belongs outside the guard).
    effect.process(&mut [&mut left, &mut right]);
    assert_no_alloc(|| {
        for _ in 0..10 {
            effect.process(&mut [&mut left, &mut right]);
        }
    });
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

/// The fixture can emit output events on demand (`Emit`). More of them in one block than the
/// host reserves (`EVENT_CAPACITY`) must not make the audio thread allocate — with a
/// `Vec`-backed output buffer it would grow on the 257th event.
#[test]
fn a_plugin_flooding_output_events_does_not_allocate() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(FIXTURE_ID, 1);
    let mut control = control.unwrap();
    let emit = control
        .params()
        .into_iter()
        .find(|p| p.name == "Emit")
        .unwrap()
        .id;
    let mut block = vec![0.25_f32; 128];
    // The first block starts the plugin while `Emit` is still 0 (activation belongs outside
    // the guard); the queued change is applied at time 0 of the next block.
    effect.process(&mut [&mut block]);
    control.set_param(emit, 4096.0).unwrap();
    assert_no_alloc(|| {
        for _ in 0..3 {
            effect.process(&mut [&mut block]);
        }
    });
    // The flood must still be visible: emitting sets `state_dirty`, which surfaces here.
    assert!(
        control
            .poll()
            .contains(&infamous_adapter_engine::ControlEvent::StateChanged),
        "the plugin's output events must still reach state_dirty"
    );
}

/// The parameter flush is the audio-thread path that delivers changes while the engine runs
/// no audio through the plugin (review finding H-1, Review Focus 3): it must hold the same
/// no-allocation promise as `process`.
#[test]
fn flushing_changes_while_not_processing_never_allocates() {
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
    for round in 0..100 {
        // The queueing side is main-thread work; only the flush runs on the audio thread.
        control.set_param(wet, f64::from(round % 2)).unwrap();
        assert_no_alloc(|| {
            effect.flush_params();
        });
    }
}
