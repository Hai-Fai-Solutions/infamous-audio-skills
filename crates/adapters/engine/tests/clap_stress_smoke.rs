//! A 24-stem graph with real plugin instances loads, plays and stays healthy. The timing side of
//! this lives in `benches/stress.rs` (`cargo bench`); this test makes no timing claim because a
//! debug build says nothing about the 2.67 ms budget.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use infamous_adapter_engine::{EngineEvent, FakeBackend};
use infamous_application::AudioEngine;
use infamous_domain::Channels;
use support::{COMPRESSOR_ID, drive_until_sound, engine, graph, mono_stem, plugin_slot};

const STEMS: u32 = 24;
const PLUGINS: u32 = 6;
const FRAMES: u64 = 100_000;

#[test]
fn twenty_four_stems_with_six_compressors_load_play_and_stay_healthy() {
    let backend = FakeBackend::new(vec![48_000], 48_000);
    let sources: Vec<(String, Channels, Vec<f32>)> = (0..STEMS)
        .map(|n| (format!("s{n}"), Channels::Mono, vec![0.05; FRAMES as usize]))
        .collect();
    let mut e = engine(
        sources
            .iter()
            .map(|(k, c, d)| (k.as_str(), *c, d.clone()))
            .collect(),
        &backend,
    );
    let stems = (0..STEMS)
        .map(|n| {
            let mut stem = mono_stem(n, &format!("s{n}"), FRAMES, 0.0);
            if n < PLUGINS {
                stem.insert_slots = vec![plugin_slot(n * 10 + 1, COMPRESSOR_ID)];
            }
            stem
        })
        .collect();
    e.load(&graph(stems)).unwrap();
    e.play().unwrap();
    drive_until_sound(&backend, 128);
    for _ in 0..200 {
        backend.drive(128);
    }

    let loaded = e.loaded_effects();
    assert_eq!(loaded.len(), PLUGINS as usize);
    assert!(loaded.iter().all(|effect| effect.available), "{loaded:?}");
    let events = e.poll();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, EngineEvent::PluginProcessFailures { .. })),
        "a plugin failed while playing: {events:?}"
    );
}
