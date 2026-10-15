use pyo3::prelude::*;
use crate::types::{AudioBuffer, CompressorParams, CompressorModel};
use crate::compressor::compress as do_compress;
use crate::analysis::analyze_and_suggest as do_analyze;

#[pyfunction]
#[pyo3(signature = (samples, sample_rate, model, threshold_db, ratio, attack_ms, release_ms, makeup_db, wet_pct))]
fn compress(
    samples: Vec<f32>,
    sample_rate: u32,
    model: &str,
    threshold_db: f32,
    ratio: f32,
    attack_ms: f32,
    release_ms: f32,
    makeup_db: f32,
    wet_pct: f32,
) -> PyResult<Vec<f32>> {
    let model = match model {
        "vca" => CompressorModel::Vca,
        _ => return Err(PyErr::new::<pyo3::exceptions::PyValueError, _>(format!("Unknown model: {}", model))),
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
    Ok(do_compress(&samples, &params, sample_rate))
}

#[pyfunction]
fn analyze_and_suggest(samples: Vec<f32>, sample_rate: u32) -> PyResult<String> {
    let buffer = AudioBuffer {
        samples,
        sample_rate,
    };
    let result = do_analyze(&buffer);
    // Format JSON manually to avoid serde dependency for py feature
    let json = format!(
        r#"{{"name":"{}","params":{{"model":"vca","threshold_db":{},"ratio":{},"attack_ms":{},"release_ms":{},"makeup_db":{},"wet_pct":{}}}}}"#,
        result.name,
        result.params.threshold_db,
        result.params.ratio,
        result.params.attack_ms,
        result.params.release_ms,
        result.params.makeup_db,
        result.params.wet_pct
    );
    Ok(json)
}

#[pymodule]
fn audiofx(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(compress, m)?)?;
    m.add_function(wrap_pyfunction!(analyze_and_suggest, m)?)?;
    Ok(())
}
