//! The engine's pan law against the reference renders captured from v0.11.0.

// The helpers below are not `#[test]` functions, so `clippy.toml` does not exempt their `unwrap`.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;

use infamous_adapter_engine::{EffectRegistry, MemorySourceOpener, OfflineEngine};
use infamous_application::{CancelToken, OfflineRenderer, PortError, RenderRequest, RenderSink};
use infamous_domain::{BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap};
use infamous_units::{FrameCount, SampleRate};

struct VecSink(Vec<f32>);

impl RenderSink for VecSink {
    fn write(&mut self, block: &[f32]) -> Result<(), PortError> {
        self.0.extend_from_slice(block);
        Ok(())
    }
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn read_wav(name: &str) -> (u16, Vec<f32>) {
    let mut reader = hound::WavReader::open(golden_dir().join(name)).unwrap();
    let spec = reader.spec();
    let samples: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
    (spec.channels, samples)
}

/// Renders the case's stems with the engine and compares with `{case}_mix.wav`.
fn check_case(case: &str) {
    let meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(golden_dir().join("cases.json")).unwrap())
            .unwrap();
    let case_meta = &meta[case];
    let rate = SampleRate(case_meta["rate"].as_u64().unwrap() as u32);
    let mut spec = GraphSpec::new(rate);
    spec.mono_pan_compensation = case_meta["compensate"].as_bool().unwrap();
    let mut opener = MemorySourceOpener::new();
    for (k, stem) in case_meta["stems"].as_array().unwrap().iter().enumerate() {
        let (channels, samples) = read_wav(&format!("{case}_stem{k}.wav"));
        let layout = Channels::from_count(usize::from(channels)).unwrap();
        let key = CacheKey(format!("{case}-{k}"));
        let frames = (samples.len() / layout.count()) as u64;
        opener.insert(key.clone(), layout, rate, samples);
        spec.stems.push(StemSpec {
            id: StemId(k as u32),
            name: format!("stem {k}"),
            source: key,
            channels: layout,
            frames: FrameCount(frames),
            output: BusId::Master,
            mix: StemMix {
                pan: stem["pan"].as_f64().unwrap() as f32,
                ..StemMix::default()
            },
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        });
    }
    let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(opener));
    let mut sink = VecSink(Vec::new());
    let request = RenderRequest {
        spec: &spec,
        start: FrameCount(0),
        end: spec.length(),
        block_frames: 256,
        loop_region: None,
    };
    engine
        .render(&request, &mut sink, &CancelToken::new(), &mut |_| {})
        .unwrap();

    let (channels, expected) = read_wav(&format!("{case}_mix.wav"));
    assert_eq!(channels, 2);
    assert_eq!(sink.0.len(), expected.len(), "{case}: length");
    let max_diff = sink
        .0
        .iter()
        .zip(&expected)
        .fold(0.0_f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(max_diff < 1e-5, "{case}: max difference {max_diff}");
}

#[test]
fn mono_pan_matches_v0_11_0() {
    check_case("mono_pan");
}

#[test]
fn stereo_balance_matches_v0_11_0() {
    check_case("stereo_balance");
}

#[test]
fn mixed_layouts_match_v0_11_0() {
    check_case("loudness");
    check_case("loudness_clamped");
}
