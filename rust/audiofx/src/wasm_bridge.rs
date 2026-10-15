use wasm_bindgen::prelude::*;
use crate::types::{CompressorParams, CompressorModel, AudioBuffer};
use crate::compressor::compress as apply_compress;
use crate::analysis::analyze_and_suggest as analyze;

#[wasm_bindgen]
pub fn compress(
    samples: &[f32],
    sample_rate: u32,
    model: &str,
    threshold_db: f32,
    ratio: f32,
    attack_ms: f32,
    release_ms: f32,
    makeup_db: f32,
    wet_pct: f32,
) -> Vec<f32> {
    let model = match model {
        "vca" => CompressorModel::Vca,
        _ => panic!("Unknown model: {}", model),
    };
    let params = CompressorParams {
        model,
        threshold_db,
        ratio,
        attack_ms,
        release_ms,
        makeup_db,
        wet_pct,
    };
    apply_compress(samples, &params, sample_rate)
}

#[wasm_bindgen]
pub fn analyze_and_suggest(samples: &[f32], sample_rate: u32) -> String {
    let buffer = AudioBuffer {
        samples: samples.to_vec(),
        sample_rate,
    };
    let result = analyze(&buffer);
    serde_json::to_string(&result).unwrap_or_default()
}
