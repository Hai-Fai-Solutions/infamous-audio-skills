//! Export finalising against the v0.11.0 references (`{case}_final.wav`).

// The helpers below are not `#[test]` functions, so `clippy.toml` does not exempt their `unwrap`.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;

use infamous_adapter_audio_files::WavFileFactory;
use infamous_adapter_engine::{EffectRegistry, MemorySourceOpener, OfflineEngine};
use infamous_application::{CancelToken, OutputFormat, RenderMix, RenderMixRequest};
use infamous_domain::{BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap};
use infamous_dsp::{FinalizeMode, true_peak};
use infamous_units::{FrameCount, SampleRate};

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../crates/adapters/engine/tests/golden")
}

fn read_wav(path: &std::path::Path) -> (u16, Vec<f32>) {
    let mut reader = hound::WavReader::open(path).unwrap();
    let channels = reader.spec().channels;
    (
        channels,
        reader.samples::<f32>().map(Result::unwrap).collect(),
    )
}

fn export_case(case: &str) {
    let meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(golden_dir().join("cases.json")).unwrap())
            .unwrap();
    let case_meta = &meta[case];
    let rate = SampleRate(case_meta["rate"].as_u64().unwrap() as u32);
    let mut spec = GraphSpec::new(rate);
    spec.mono_pan_compensation = case_meta["compensate"].as_bool().unwrap();
    let mut opener = MemorySourceOpener::new();
    for (k, stem) in case_meta["stems"].as_array().unwrap().iter().enumerate() {
        let (channels, samples) = read_wav(&golden_dir().join(format!("{case}_stem{k}.wav")));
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
    let mode = match case_meta["mode"].as_str().unwrap() {
        "loudness" => FinalizeMode::Loudness,
        _ => FinalizeMode::Peak,
    };
    let ceiling = case_meta["ceiling_db"].as_f64().unwrap();
    let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(opener));
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("mix.wav");
    let request = RenderMixRequest {
        spec: &spec,
        start: FrameCount(0),
        end: spec.length(),
        path: &out,
        format: OutputFormat::Float32,
        mode,
        target_lufs: case_meta["target_lufs"].as_f64().unwrap(),
        ceiling_db: ceiling,
        block_frames: 512,
        loop_region: None,
    };
    let outcome = RenderMix::new(&engine, &WavFileFactory)
        .run(&request, &CancelToken::new(), &mut |_, _| {})
        .unwrap();

    let (_, rendered) = read_wav(&out);
    let (_, expected) = read_wav(&golden_dir().join(format!("{case}_final.wav")));
    assert_eq!(rendered.len(), expected.len(), "{case}: length");
    let max_diff = rendered
        .iter()
        .zip(&expected)
        .fold(0.0_f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(
        max_diff < 3e-3,
        "{case}: max difference {max_diff} (gain {} dB)",
        outcome.gain_db
    );

    let (l, r): (Vec<f32>, Vec<f32>) = rendered
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| (f[0], f[1]))
        .unzip();
    let peak_db = 20.0 * f64::from(true_peak(&[&l, &r])).log10();
    assert!(
        peak_db <= ceiling + 0.05,
        "{case}: true peak {peak_db} dBFS above {ceiling}"
    );
}

#[test]
fn peak_mode_matches_v0_11_0() {
    export_case("mono_pan");
    export_case("stereo_balance");
}

#[test]
fn loudness_mode_matches_v0_11_0() {
    export_case("loudness");
    export_case("loudness_clamped");
}
