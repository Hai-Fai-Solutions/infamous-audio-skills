# AudioFX — Rust Compressor Plugin Design

Date: 2026-10-14
Status: draft

## Goal

Add a per-stem compressor to the waveform mixer that works identically in browser playback and server-side export, with rotary knob UI, auto-suggested presets, and full change history.

## Architecture

One Rust crate (`audiofx`) compiled to two targets:

| Target | Bridge | Consumer |
|--------|--------|----------|
| WASM | `wasm-bindgen` | Browser (`player.js`) |
| Python | PyO3 | Server (`waveform_routes.py`, `domain/compressor.py`) |

The compressor algorithm lives once in Rust. Both bridges are thin type-conversion layers.

## Project Structure

```
rust/
  audiofx/
    Cargo.toml
    src/
      lib.rs              # crate root, re-exports
      types.rs            # AudioBuffer, CompressorParams, CompressorModel, Preset, SuggestedPreset
      compressor.rs       # VCA feed-forward algorithm
      analysis.rs         # analyze_and_suggest (RMS, dynamic range, transient density, spectral centroid)
      history.rs          # PluginHistory, HistoryEntry
      wasm_bridge.rs      # #[wasm_bindgen] exports
      py_bridge.rs        # #[pymodule] exports
```

Feature flags: `wasm` (builds WASM bundle), `py` (builds Python extension). No feature = plain Rust library for testing.

## Types

```rust
pub struct AudioBuffer {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

pub struct CompressorParams {
    pub model: CompressorModel,  // "vca" (only model for now)
    pub threshold_db: f32,       // -60..0
    pub ratio: f32,              // 1.0..20.0
    pub attack_ms: f32,          // 0.1..100
    pub release_ms: f32,         // 10..1000
    pub makeup_db: f32,          // 0..24 (auto-computed from ratio; user-adjustable override)
    pub wet_pct: f32,            // 0..100 (dry_pct = 100 - wet_pct)
}

pub enum CompressorModel {
    Vca,
    // Optical,      // future
    // Distressor,   // future
}

pub enum Preset {
    Drums,
    Bass,
    Vocals,
    Guitar,
    Master,
}

impl Preset {
    pub fn params(&self) -> CompressorParams { ... }  // returns preset defaults
}
```

## Compressor Algorithm (VCA)

Feed-forward design with soft knee:

1. **Makeup gain** — auto-computed from ratio as `20 * log10((ratio - 1) / ratio)` to keep output level roughly constant when threshold is exceeded. The `makeup_db` field is a user-adjustable override (default: auto value).
2. **Soft knee** — 6 dB range around threshold where curve transitions linearly from 1:1 to target ratio
3. **Envelope follower** — rectify + exponential smoothing (attack/release coefficients from time constants and sample rate)
4. **Gain reduction** — apply knee curve to envelope, compute per-sample gain
5. **Dry/wet blend** — `wet_pct` is the sole user control; `dry_pct = 100 - wet_pct`. Output: `dry_gain * input + wet_gain * compressed_input`

Attack/release implemented as exponential smoothing:

```
attack_coef = exp(-1.0 / (attack_ms * sample_rate / 1000.0))
release_coef = exp(-1.0 / (release_ms * sample_rate / 1000.0))
```

## Analysis and Preset Suggestion

```rust
pub struct AnalysisResult {
    pub rms_db: f32,
    pub peak_db: f32,
    pub dynamic_range_db: f32,  // peak - RMS
    pub transient_density: f32, // 0..1
    pub spectral_centroid: f32, // Hz
}

pub struct SuggestedPreset {
    pub name: String,           // e.g. "Drums"
    pub params: CompressorParams,
}

pub fn analyze_and_suggest(buffer: &AudioBuffer) -> SuggestedPreset
```

**Signal features:**
- RMS / peak: standard loudness math
- Dynamic range: peak minus RMS
- Transient density: count samples where first derivative exceeds threshold, normalized
- Spectral centroid: weighted average of FFT bins (via `rustfft`)

**Preset mapping:**

| Preset | Threshold | Ratio | Attack | Release | Makeup |
|--------|-----------|-------|--------|---------|--------|
| Drums | -20 dB | 4:1 | 5 ms | 100 ms | 6 dB (auto: 6.02) |
| Bass | -24 dB | 3:1 | 30 ms | 150 ms | 4 dB (auto: 4.77) |
| Vocals | -18 dB | 3.5:1 | 10 ms | 100 ms | 5 dB (auto: 5.44) |
| Guitar | -22 dB | 3:1 | 15 ms | 200 ms | 4 dB (auto: 4.77) |
| Master | -16 dB | 2:1 | 25 ms | 300 ms | 3 dB (auto: 3.52) |

## History Tracking

```rust
pub enum HistoryEntry {
    PresetApplied { preset_name: String, params: CompressorParams },
    ManualTweak { changed_keys: Vec<String>, params: CompressorParams },
}

pub struct PluginHistory {
    entries: Vec<HistoryEntry>,
}

impl PluginHistory {
    pub fn push_preset(&mut self, name: &str, params: CompressorParams);
    pub fn push_tweak(&mut self, changed: Vec<String>, params: CompressorParams);
    pub fn entries(&self) -> &[HistoryEntry];
    /// Returns the params at `index` and the full entry for context.
    pub fn revert_to(&self, index: usize) -> Option<(&CompressorParams, &HistoryEntry)>;
}
```

Stored per-stem in `plugins.json`:

```json
{
  "kick.wav": {
    "current": { "model": "vca", "threshold_db": -18.0, "ratio": 4.0, "..." : "..." },
    "history": [
      { "preset": "drums", "params": { "model": "vca", "threshold_db": -20.0, "..." : "..." } },
      { "changes": ["threshold_db"], "params": { "model": "vca", "threshold_db": -18.0, "..." : "..." } }
    ]
  }
}
```

## WASM Bridge

```rust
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
) -> Vec<f32>;

#[wasm_bindgen]
pub fn analyze_and_suggest(samples: &[f32], sample_rate: u32) -> String; // JSON: {"name":"Drums","params":{...}}
```

JS side:
- Load WASM once per page visit
- Compress stems sequentially on the main thread (WASM is single-threaded); show progress: "Compressing stems… 3/8"
- For non-critical-path compression, consider Web Workers to avoid blocking the UI

## Python Bridge

```rust
#[pymodule]
fn audiofx(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(compress, m)?)?;
    m.add_function(wrap_pyfunction!(analyze_and_suggest, m)?)?;
    Ok(())
}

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
) -> PyResult<Vec<f32>>;
```

Python wrapper in `src/infamous_audio/domain/compressor.py`:

```python
from audiofx import compress as _compress
import numpy as np


def apply_compressor(
    samples: np.ndarray,
    sample_rate: int,
    threshold_db: float,
    ratio: float,
    attack_ms: float = 10.0,
    release_ms: float = 100.0,
    makeup_db: float = 0.0,
    wet_pct: float = 0.0,
) -> np.ndarray:
    result = _compress(
        samples.astype(np.float32).ravel().tolist(),
        sample_rate,
        "vca",
        threshold_db,
        ratio,
        attack_ms,
        release_ms,
        makeup_db,
        wet_pct,
    )
    return np.array(result, dtype=np.float32).reshape(samples.shape)
```

## Storage

`PluginStore` in `src/infamous_audio/ui/plugins.py` (same layer as `RegionStore`, which
it follows):

```python
class PluginStore:
    def __init__(self, plugins_path: Path): ...
    def load(self) -> dict[str, CompressorState]: ...
    def save(self, settings: dict[str, CompressorState]) -> None: ...
    def get_compressor(self, stem_name: str) -> CompressorParams | None: ...
    def set_compressor(self, stem_name: str, params: CompressorParams) -> None: ...
    def remove_compressor(self, stem_name: str) -> None: ...
```

`plugins_path` is derived from `ProjectInfo` (same directory as other per-project JSON files, e.g. `plugins.json`). Follows the same pattern as `RegionStore` (reads/writes JSON per project, atomic writes).

Container wiring in `cli/container.py`:

```python
def plugin_store(project: ProjectInfo) -> PluginStore:
    return PluginStore(project.project_dir / "plugins.json")
```

## UI Design

Rotary knobs in a collapsible per-lane panel:

| Knob | Range | Step | Default |
|------|-------|------|---------|
| Wet | 0-100% | 1% | 0% |
| Threshold | -60 to 0 dB | 0.5 dB | -24 dB |
| Ratio | 1:1 to 20:1 | 0.1 | 2:1 |
| Attack | 0.1 to 100 ms | 0.1 ms | 10 ms |
| Release | 10 to 1000 ms | 1 ms | 100 ms |
| Makeup | 0 to 24 dB | 0.5 dB | auto (from ratio) |

Preset dropdown with auto-suggestion. History timeline with click-to-revert.

## Export Integration

In `waveform_routes.py` — `bounce_mix` and `mixdown_region`:

For each stem in the mix loop, before applying gain/pan and summing:

```python
# Inside the per-stem loop (existing code reads soundfile, applies pan+gain)
mix = mix_map[item.stem.name]
data = soundfile.read(str(src), dtype="float32", always_2d=True)[0]
sr = soundfile.read(str(src), dtype="float32", always_2d=True)[1]

# Apply compressor if present
comp = plugin_store(project).get_compressor(item.stem.name)
if comp:
    data = apply_compressor(
        data,
        sr,
        comp.threshold_db,
        comp.ratio,
        comp.attack_ms,
        comp.release_ms,
        comp.makeup_db,
        comp.wet_pct,
    )

# Then apply pan and gain (existing code)
arrays.append(apply_pan(data, mix.pan, compensate_mono=...) * np.float32(mix.gain))
```

Same result as browser playback — compressor runs on the same samples with the same params.

## Build and CI

```yaml
# .github/workflows/rust.yml (new)
- name: Install Rust
  uses: dtolnay/rust-toolchain@stable
- name: Build WASM
  run: wasm-pack build rust/audiofx --target web --features wasm
- name: Build Python extension
  run: maturin build --release --features py -o dist/
```

Artifacts:
- `pkg/` — WASM bundle + JS glue (committed or artifact)
- `dist/*.whl` — Python wheel with PyO3 extension

## Testing

| Layer | Tests |
|-------|-------|
| Rust | Unit tests for compressor algorithm, analysis, history |
| Python | `test_compressor.py` — round-trip, params validation, store persistence |
| WASM | Compressed output matches Python bridge (golden samples) |
| UI | Knob interaction, preset apply, history revert |
| E2E | Bounce with compressor produces same result as browser |

## Scope

**In:** VCA compressor, rotary knobs, presets, history, WASM + Python bridges, export integration, per-project storage.

**Out:** Optical/Distorressor models, multi-band compression, sidechain EQ, third-party plugin formats (VST/LV2), real-time DSP during playback.
