//! Hostile input through a hosted plugin: random block sizes, random parameter values, samples
//! that are not numbers (review finding M17). Deterministic: fixed seeds, no wall clock.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use infamous_adapter_engine::{ClapEffectResolver, CreateRequest, CreatedEffect, EffectResolver};
use infamous_domain::{EffectKind, EffectSlot, PluginId, SlotId};
use infamous_units::SampleRate;
use support::{COMPRESSOR_ID, FIXTURE_ID, PathLocator};

/// The most frames the host ever hands a plugin (`clap::MAX_FRAMES`).
const MAX_FRAMES: usize = 4_096;

/// xorshift64: deterministic, dependency-free.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    /// A sample in [-1, 1).
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 8_388_608.0 - 1.0
    }
}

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

/// A block length in 1..=`MAX_FRAMES`; the two extremes are hit on a fixed schedule, because a
/// uniform draw reaches the upper bound only once in 4096 blocks.
fn block_len(rng: &mut Rng, round: usize) -> usize {
    match round % 10 {
        0 => 1,
        1 => MAX_FRAMES,
        _ => 1 + rng.below(MAX_FRAMES),
    }
}

/// A block that is anything but well-behaved.
fn hostile(rng: &mut Rng) -> f32 {
    match rng.below(8) {
        0 => f32::NAN,
        1 => f32::INFINITY,
        2 => f32::NEG_INFINITY,
        3 => f32::MAX,
        4 => f32::MIN_POSITIVE / 4.0, // subnormal
        5 => 1.0e20,
        _ => rng.unit(),
    }
}

#[test]
fn random_blocks_and_parameters_never_break_the_host_path() {
    for (seed, plugin) in [
        (0x9E37_79B9_7F4A_7C15_u64, COMPRESSOR_ID),
        (0xD1B5_4A32_D192_ED03, FIXTURE_ID),
    ] {
        for channels in [1_usize, 2] {
            let CreatedEffect {
                mut effect,
                control,
            } = create(plugin, channels);
            let mut control = control.unwrap();
            let params = control.params();
            assert!(!params.is_empty());
            let mut rng = Rng(seed ^ channels as u64);
            for round in 0..300 {
                if rng.below(3) == 0 {
                    let param = &params[rng.below(params.len())];
                    let span = param.max - param.min;
                    let value = match rng.below(6) {
                        0 => f64::NAN,
                        1 => param.max + span, // out of range: must clamp, not break
                        2 => param.min - span,
                        _ => param.min + f64::from(rng.unit() * 0.5 + 0.5) * span,
                    };
                    let _ = control.set_param(param.id, value); // an error is fine, a panic is not
                }
                if round % 20 == 0 {
                    let _ = control.poll();
                }
                let frames = block_len(&mut rng, round);
                let mut block: Vec<Vec<f32>> = (0..channels)
                    .map(|_| (0..frames).map(|_| rng.unit()).collect())
                    .collect();
                let mut views: Vec<&mut [f32]> = block.iter_mut().map(Vec::as_mut_slice).collect();
                effect.process(&mut views);
                for channel in &block {
                    assert_eq!(channel.len(), frames);
                    assert!(
                        channel.iter().all(|v| v.is_finite() && v.abs() < 1_000.0),
                        "{plugin} with {channels} channel(s) produced a non-finite or huge sample in round {round}"
                    );
                }
            }
        }
    }
}

/// The host must survive garbage: whatever the plugin makes of it, the block keeps its length
/// and nothing panics, aborts or hangs. (What the plugin recovers to is tested in the plugin.)
#[test]
fn non_finite_and_huge_samples_do_not_break_the_host() {
    for plugin in [COMPRESSOR_ID, FIXTURE_ID] {
        let CreatedEffect { mut effect, .. } = create(plugin, 2);
        let mut rng = Rng(0xA076_1D64_78BD_642F);
        for round in 0..100 {
            let frames = block_len(&mut rng, round);
            let mut left: Vec<f32> = (0..frames).map(|_| hostile(&mut rng)).collect();
            let mut right: Vec<f32> = (0..frames).map(|_| hostile(&mut rng)).collect();
            effect.process(&mut [&mut left, &mut right]);
            assert_eq!(left.len(), frames);
            assert_eq!(right.len(), frames);
        }
    }
}
