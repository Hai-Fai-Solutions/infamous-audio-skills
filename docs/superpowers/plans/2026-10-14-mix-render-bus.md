# Mix Render Bus (configurable loudness/peak finalization) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the render bus's "pin every mix at 0.9999" scaling with a configurable finalizer: `"loudness"` mode (default) normalizes the summed bus to target LUFS then true-peak-limits to the ceiling; `"peak"` mode only true-peak-limits down to the ceiling.

**Architecture:** Two pure-DSP domain functions (`true_peak`, `finalize_mix_bus`) carry the math; a new `mix_render_mode` user setting (persisted like `playback_quality`, editable on the settings page) selects the mode; the two render routes replace their inline `0.9999` blocks with one `finalize_mix_bus` call. TDD throughout; every task commits green.

**Tech Stack:** Python 3.11, numpy, scipy (`resample_poly`), pytest, FastAPI TestClient, Jinja templates, mypy --strict + ruff via pre-commit.

**Spec:** `docs/superpowers/specs/2026-10-14-mix-render-bus-design.md` — the decision record this plan implements (mode semantics, defaults, edge-case decisions). Read it first.

**Worktree/branch:** `.worktrees/fix-hot-mixdown` on `fix/hot-mixdown-render` (already set up; baseline: 1143 passed, 4 known pre-existing `audiofx extension not available` failures in `tests/test_compressor.py`).

## Global Constraints

- Default mode is `"loudness"`; alternative is `"peak"`. Exact literals, no others.
- Defaults come from existing settings: `normalize_target_lufs = -23.0`, `normalize_peak_ceiling_db = -1.0` (`ui/settings.py:23-26`). No new numeric settings.
- True peak = 4× oversampling via `scipy.signal.resample_poly(samples, 4, 1, axis=0)`; ceiling compares in dB (`20*log10`).
- Limiter and loudness gain both only ever turn **down** in `peak` mode; `loudness` mode's LUFS gain may go up or down, the limiter after it only turns down.
- Finalizers return `np.float32`; unmeasurable loudness (`lufs is None`) skips the gain step, never the limiter step.
- Domain layer may not import `json`/IO libraries (`tests/test_architecture.py`).
- All hooks green before each commit: `ruff format`, `ruff check`, `mypy --strict`.
- Baseline noise: `tests/test_compressor.py` has 4 pre-existing failures (`RuntimeError: audiofx extension not available`) — ignore them; everything else must stay green.

## Review Focus

Conditions the spec implies but that no single happy-path test covers — each has a pinning test in the task named:

1. **Short/silent mixes** (`< ~400 ms` or silence) measure `lufs=None` — expected: no loudness gain, no crash, limiter still applies. Pinned by `test_finalize_silent_mix_returns_zeros` and `test_finalize_short_dc_fixture_unchanged` (Task 2).
2. **Ceiling-limited boost**: a very quiet mix in `loudness` mode would gain past full scale — expected: limiter caps true peak at the ceiling, LUFS comes out below target. Pinned by `test_finalize_loudness_ceiling_limits_boost` (Task 2).
3. **`loop_count` tiling** in `mixdown_region` doubles the bus — expected: finalize runs *after* tiling, so the tiled file also meets ceiling. Pinned by `test_mixdown_loudness_mode_with_loop_count` (Task 4).
4. **Write-path clipping**: PCM_24 writing clips at ±1.0 — expected: finalized bus ≤ ceiling < 0 dBFS so read-back equals written audio. Pinned by the true-peak assertions in Task 4 route tests (read the file back, measure).
5. **Ceiling set to 0.0 dB** (`PEAK_CEILING_RANGE` allows it) — expected: no crash, file peak ≤ 1.0. Pinned by `test_bounce_peak_mode_ceiling_zero` (Task 4).

---

### Task 1: `true_peak` domain helper

**Files:**
- Modify: `src/infamous_audio/domain/signal.py` (append after `apply_pan`)
- Test: `tests/test_signal.py`

**Interfaces:**
- Consumes: numpy, `scipy.signal.resample_poly` (both already used in domain).
- Produces: `def true_peak(samples: np.ndarray) -> float` — linear inter-sample peak (max abs over 4× oversampled, all channels); `0.0` for empty input. Task 2 uses this exact name/signature.

- [ ] **Step 1: Write the failing tests** (append to `tests/test_signal.py`)

```python
def test_true_peak_dc_matches_sample_peak() -> None:
    assert true_peak(np.full((441, 1), 0.5, dtype=np.float32)) == pytest.approx(0.5, abs=1e-6)


def test_true_peak_catches_inter_sample_peaks() -> None:
    t = np.arange(4800) / 48000.0
    sine = (0.9 * np.sin(2 * np.pi * 0.45 * 48000 * t)).astype(np.float32).reshape(-1, 1)
    assert true_peak(sine) > float(np.abs(sine).max()) + 1e-3


def test_true_peak_maxes_channels() -> None:
    loud = np.full((64, 1), 0.7, dtype=np.float32)
    stereo = np.column_stack([loud, np.full((64, 1), 0.2, dtype=np.float32)])
    assert true_peak(stereo) == pytest.approx(0.7, abs=1e-6)


def test_true_peak_empty_returns_zero() -> None:
    assert true_peak(np.zeros((0, 2), dtype=np.float32)) == 0.0
```

(Import `true_peak` from `infamous_audio.domain.signal` alongside the existing imports; `pytest` and `np` are already imported in this file.)

- [ ] **Step 2: Run to verify they fail**

Run: `uv run pytest tests/test_signal.py -k true_peak -q`
Expected: FAIL/ERROR — `ImportError: cannot import name 'true_peak'`.

- [ ] **Step 3: Implement in `src/infamous_audio/domain/signal.py`**

```python
def true_peak(samples: np.ndarray) -> float:
    """Inter-sample peak: max |x| over a 4x oversampled copy (all channels). 0.0 when empty."""
```
Body: guard `samples.size == 0` → `0.0`; else `up = resample_poly(samples.astype(np.float32), 4, 1, axis=0)` and return `float(np.max(np.abs(up)))`.

- [ ] **Step 4: Run to verify they pass**

Run: `uv run pytest tests/test_signal.py -q`
Expected: PASS (all, including pre-existing).

- [ ] **Step 5: Commit**

```bash
git add src/infamous_audio/domain/signal.py tests/test_signal.py
git commit -m "feat(signal): add 4x-oversampled true_peak helper"
```

---

### Task 2: `finalize_mix_bus` + `MixRenderMode` type

**Files:**
- Modify: `src/infamous_audio/domain/loudness.py` (after `normalization_gain`)
- Test: `tests/test_domain_loudness.py`

**Interfaces:**
- Consumes: `measure_loudness(samples, sample_rate) -> LoudnessStats` (`.lufs: float | None`), `domain.signal.true_peak` (Task 1).
- Produces:
  - `MixRenderMode = Literal["loudness", "peak"]`, `MIX_RENDER_MODES: tuple[MixRenderMode, ...] = ("loudness", "peak")`, `DEFAULT_MIX_RENDER_MODE: MixRenderMode = "loudness"`
  - `def finalize_mix_bus(samples: np.ndarray, sample_rate: int, *, mode: MixRenderMode, target_lufs: float, ceiling_db: float) -> np.ndarray` — returns float32. Tasks 3 and 4 import these exact names.

- [ ] **Step 1: Write the failing tests** (append to `tests/test_domain_loudness.py`)

```python
def _sine(freq: float, amp: float, seconds: float = 2.0, rate: int = 48000) -> np.ndarray:
    t = np.arange(int(rate * seconds)) / rate
    return (amp * np.sin(2 * np.pi * freq * t)).astype(np.float32).reshape(-1, 1)


def test_finalize_loudness_mode_hits_target() -> None:
    mix = np.column_stack([_sine(440.0, 0.5), _sine(220.0, 0.5)])
    out = finalize_mix_bus(mix, 48000, mode="loudness", target_lufs=-23.0, ceiling_db=-1.0)
    stats = measure_loudness(out, 48000)
    assert stats.lufs == pytest.approx(-23.0, abs=0.3)
    assert true_peak(out) <= 10 ** (-1.0 / 20) * 1.001


def test_finalize_loudness_ceiling_limits_boost() -> None:
    out = finalize_mix_bus(
        _sine(440.0, 1e-3), 48000, mode="loudness", target_lufs=-23.0, ceiling_db=-1.0
    )
    assert true_peak(out) == pytest.approx(10 ** (-1.0 / 20), rel=1e-3)
    stats = measure_loudness(out, 48000)
    assert stats.lufs is not None and stats.lufs < -23.0


def test_finalize_peak_mode_down_only() -> None:
    hot = _sine(440.0, 0.95)
    out = finalize_mix_bus(hot, 48000, mode="peak", target_lufs=-23.0, ceiling_db=-1.0)
    assert true_peak(out) == pytest.approx(10 ** (-1.0 / 20), rel=1e-3)
    scale = out / hot  # constant gain, content untouched
    assert float(scale.min()) == pytest.approx(float(scale.max()), rel=1e-6)


def test_finalize_peak_mode_under_ceiling_unchanged() -> None:
    quiet = _sine(440.0, 0.5)
    out = finalize_mix_bus(quiet, 48000, mode="peak", target_lufs=-23.0, ceiling_db=-1.0)
    np.testing.assert_array_equal(out, quiet)


def test_finalize_silent_mix_returns_zeros() -> None:
    zeros = np.zeros((4800, 2), dtype=np.float32)
    for mode in ("loudness", "peak"):
        out = finalize_mix_bus(zeros, 48000, mode=mode, target_lufs=-23.0, ceiling_db=-1.0)
        assert not np.any(out)
        assert out.dtype == np.float32


def test_finalize_short_dc_fixture_unchanged() -> None:
    # The 10 ms route-test fixtures measure lufs=None: no gain, no limiter, bit-identical.
    dc = np.full((441, 1), 0.4, dtype=np.float32)
    out = finalize_mix_bus(dc, 44100, mode="loudness", target_lufs=-23.0, ceiling_db=-1.0)
    np.testing.assert_array_equal(out, dc)
```

(Import `finalize_mix_bus` and the mode type from `infamous_audio.domain.loudness`, and `true_peak` from `infamous_audio.domain.signal`; extend existing imports.)

- [ ] **Step 2: Run to verify they fail**

Run: `uv run pytest tests/test_domain_loudness.py -k finalize -q`
Expected: FAIL/ERROR — `ImportError: cannot import name 'finalize_mix_bus'`.

- [ ] **Step 3: Implement in `src/infamous_audio/domain/loudness.py`**

```python
MixRenderMode = Literal["loudness", "peak"]
MIX_RENDER_MODES: tuple[MixRenderMode, ...] = ("loudness", "peak")
DEFAULT_MIX_RENDER_MODE: MixRenderMode = "loudness"


def finalize_mix_bus(
    samples: np.ndarray,
    sample_rate: int,
    *,
    mode: MixRenderMode,
    target_lufs: float,
    ceiling_db: float,
) -> np.ndarray:
    """Bus-finalize a summed mix: optional loudness gain, then down-only true-peak limiting."""
```
Body order (locked by the spec): empty → return as float32; `stats = measure_loudness(...)`; if `mode == "loudness" and stats.lufs is not None`: multiply by `np.float32(10 ** ((target_lufs - stats.lufs) / 20))`; then `tp = true_peak(out)`; if `tp > 0 and 20 * np.log10(tp) > ceiling_db`: multiply by `np.float32(10 ** ((ceiling_db - 20 * np.log10(tp)) / 20))`; return float32.

- [ ] **Step 4: Run to verify they pass**

Run: `uv run pytest tests/test_domain_loudness.py -q`
Expected: PASS (all, including pre-existing normalization tests).

- [ ] **Step 5: Commit**

```bash
git add src/infamous_audio/domain/loudness.py tests/test_domain_loudness.py
git commit -m "feat(loudness): add finalize_mix_bus with loudness/peak modes"
```

---

### Task 3: `mix_render_mode` user setting (store, validator, settings page)

**Files:**
- Modify: `src/infamous_audio/ui/settings.py` (constants ~line 26, `AppSettings` ~52, `validate_playback_quality` neighbor ~124, `SettingsStore.load` ~274, `.save` ~306, `UserSettings` ~328, `LocalUserSettings` ~345)
- Modify: `src/infamous_audio/ui/app.py` (`save_settings` ~250-305: Form param, validation, `replace(...)`, render context)
- Modify: `src/infamous_audio/ui/templates/settings.html` (Normalize grid ~66-84), `src/infamous_audio/ui/templates/_settings_result.html` (line ~7)
- Test: `tests/test_settings.py`

**Interfaces:**
- Consumes: `MixRenderMode`, `MIX_RENDER_MODES`, `DEFAULT_MIX_RENDER_MODE` from Task 2 (ui → domain import is inward-legal).
- Produces: `AppSettings.mix_render_mode` and `UserSettings.mix_render_mode` (`MixRenderMode`, default `"loudness"`), `validate_mix_render_mode(text: str) -> MixRenderMode` (raises `ValueError` on unknown). Task 4 reads `_current_settings.mix_render_mode` off the object `container.user_settings.load(LOCAL_USER)` returns.

- [ ] **Step 1: Write the failing tests** (append to `tests/test_settings.py`, mirroring the existing store tests' fixtures)

```python
def test_mix_render_mode_defaults_to_loudness(tmp_path: Path) -> None:
    SettingsStore(tmp_path / "settings.json").save(_settings_with_projects_root(tmp_path))
    assert SettingsStore(tmp_path / "settings.json").load().mix_render_mode == "loudness"


def test_mix_render_mode_roundtrips_peak(tmp_path: Path) -> None:
    path = tmp_path / "settings.json"
    store = SettingsStore(path)
    store.save(replace(_settings_with_projects_root(tmp_path), mix_render_mode="peak"))
    assert store.load().mix_render_mode == "peak"


def test_mix_render_mode_invalid_falls_back(tmp_path: Path) -> None:
    path = tmp_path / "settings.json"
    SettingsStore(path).save(_settings_with_projects_root(tmp_path))
    doc = json.loads(path.read_text())
    doc["mix_render_mode"] = "banana"
    path.write_text(json.dumps(doc))
    assert SettingsStore(path).load().mix_render_mode == "loudness"


def test_save_settings_form_persists_mix_render_mode(ui_env: UiEnv) -> None:
    resp = ui_env.client.post(
        "/settings",
        data={"projects_root": str(ui_env.projects_root), "mix_render_mode": "peak"},
    )
    assert resp.status_code == 200
    doc = json.loads(ui_env.settings_path.read_text())
    assert doc["mix_render_mode"] == "peak"
```

Use whatever local helper the file already uses to build a valid `AppSettings` with a projects root (mirror `test_save_and_load_roundtrip`); if none exists, name it `_settings_with_projects_root(root: Path) -> AppSettings` and add it once. The form test asserts persistence on disk via `ui_env.settings_path`.

- [ ] **Step 2: Run to verify they fail**

Run: `uv run pytest tests/test_settings.py -k mix_render_mode -q`
Expected: FAIL — `AppSettings` has no `mix_render_mode` (`AttributeError`/`TypeError`).

- [ ] **Step 3: Implement**

`ui/settings.py`: import the three names from `domain.loudness`; add `mix_render_mode: MixRenderMode = DEFAULT_MIX_RENDER_MODE` to `AppSettings` and `UserSettings`; in `SettingsStore.load` parse like `playback_quality` (string in `MIX_RENDER_MODES`, else default); add `"mix_render_mode": settings.mix_render_mode` to `save`; pass through in `LocalUserSettings.load`/`.save`; add

```python
def validate_mix_render_mode(text: str) -> MixRenderMode:
    raise ValueError(f"Unknown mix render mode: {text!r}")  # when not in MIX_RENDER_MODES
```

next to `validate_playback_quality`.

`ui/app.py` `save_settings`: add `mix_render_mode: Annotated[str, Form()] = ""`; keep current when blank, else `validate_mix_render_mode(...)`; include in the `replace(...)` and the `_settings_result.html` render context.

`templates/settings.html`: in the Normalize grid, add a `<select name="mix_render_mode">` with options `loudness` ("Loudness — bounce hits the target LUFS") and `peak` ("Peak — keep mix level, limit to ceiling"), `selected` per `settings.mix_render_mode`. `_settings_result.html`: `Mix render: <strong>{{ mix_render_mode }}</strong>.`

- [ ] **Step 4: Run to verify they pass**

Run: `uv run pytest tests/test_settings.py -q && uv run mypy --strict src`
Expected: PASS + `Success: no issues found`.

- [ ] **Step 5: Commit**

```bash
git add src/infamous_audio/ui/settings.py src/infamous_audio/ui/app.py src/infamous_audio/ui/templates/settings.html src/infamous_audio/ui/templates/_settings_result.html tests/test_settings.py
git commit -m "feat(settings): add mix_render_mode (loudness|peak, default loudness)"
```

---

### Task 4: Wire the render routes to `finalize_mix_bus`

**Files:**
- Modify: `src/infamous_audio/ui/waveform_routes.py` — `mixdown_region` `0.9999` blocks (~1133-1143: the pre-tiling `peak` block and the post-tiling `peak2` block) and `bounce_mix` block (~1370-1373); extend the `domain.loudness` import (~line 23).
- Test: `tests/test_waveform_routes.py` — update `_Quality` fake (~93-113), add route tests.

**Interfaces:**
- Consumes: `finalize_mix_bus(samples, sample_rate, *, mode, target_lufs, ceiling_db)` (Task 2); `_current_settings.mix_render_mode` (Task 3); the existing `_Quality` fake returns a `SimpleNamespace` from `.load()` — it must gain `mix_render_mode`.
- Produces: bounce and region-mixdown files that meet the spec; no other route changes.

- [ ] **Step 1: Update the `_Quality` fake and write the failing route tests**

In `_Quality.__init__` add `self.mix_render_mode = "loudness"` and include `mix_render_mode=self.mix_render_mode` in the `SimpleNamespace(...)`.

Append (mirror the region-creation pattern of `test_mixdown_pan_zero_matches_no_pan_output` for the region test; the sine-stem helper writes real 48 kHz audio into `analyzed.stems_dir`, replacing the 10 ms DC fixtures):

```python
def _sine_stems(analyzed: Project) -> None:
    t = np.arange(96000) / 48000.0
    sf.write(
        analyzed.stems_dir / "drums.wav",
        (0.5 * np.sin(2 * np.pi * 440 * t)).astype(np.float32),
        48000,
    )
    sf.write(
        analyzed.stems_dir / "bass.wav",
        (0.4 * np.sin(2 * np.pi * 220 * t)).astype(np.float32),
        48000,
    )


def test_bounce_loudness_mode_normalizes_to_target(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    _sine_stems(analyzed)
    out = _bounce(
        client, analyzed, [{"stem": "drums.wav", "gain": 1.0}, {"stem": "bass.wav", "gain": 1.0}]
    )
    y, sr = sf.read(out, dtype="float64", always_2d=True)
    stats = measure_loudness(y, sr)
    assert stats.lufs == pytest.approx(quality.target, abs=0.3)
    assert true_peak(y) <= 10 ** (quality.ceiling / 20) * 1.001  # read-back honors the ceiling


def test_bounce_peak_mode_scales_to_ceiling(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    _sine_stems(analyzed)
    quality.mix_render_mode = "peak"
    out = _bounce(client, analyzed, [{"stem": "drums.wav", "gain": 4.0}])  # hot: 2.0 peak
    y, sr = sf.read(out, dtype="float64", always_2d=True)
    assert true_peak(y) == pytest.approx(10 ** (quality.ceiling / 20), rel=1e-3)


def test_bounce_peak_mode_ceiling_zero(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    _sine_stems(analyzed)
    quality.mix_render_mode, quality.ceiling = "peak", 0.0
    out = _bounce(client, analyzed, [{"stem": "drums.wav", "gain": 4.0}])
    y, _ = sf.read(out, dtype="float64", always_2d=True)
    assert float(np.abs(y).max()) <= 1.0


def test_mixdown_loudness_mode_normalizes_to_target(
    analyzed, region_client_with_sines, quality: _Quality
) -> None:
    # mirror the request body of test_mixdown_pan_zero_matches_no_pan_output, with loop_count=1
    ...
    stats = measure_loudness(y, sr)
    assert stats.lufs == pytest.approx(quality.target, abs=0.3)


def test_mixdown_loudness_mode_with_loop_count(
    analyzed, region_client_with_sines, quality: _Quality
) -> None:
    # same request with loop_count=2: tiled bus must also meet the ceiling on read-back
    ...
    assert true_peak(y) <= 10 ** (quality.ceiling / 20) * 1.001
```

(`measure_loudness` from `infamous_audio.domain.loudness`, `true_peak` from `infamous_audio.domain.signal`; flesh out the two region tests from the existing mixdown test's exact request body — same region, `mixdown` endpoint — rather than inventing a new fixture pattern.)

- [ ] **Step 2: Run to verify they fail**

Run: `uv run pytest tests/test_waveform_routes.py -k "loudness_mode or peak_mode or loop_count" -q`
Expected: FAIL — files come out pinned at 0.9999 (LUFS ≈ target − 3.9 dB off, true peak ≈ +0.02 dBrtp), not at target/ceiling.

- [ ] **Step 3: Implement**

Extend the `domain.loudness` import with `finalize_mix_bus`. In both routes replace the `0.9999` scaling with, **after all summation and after the `loop_count` tile** (delete both old blocks in `mixdown_region`):

```python
mixed = finalize_mix_bus(
    mixed,
    int(rate),
    mode=_current_settings.mix_render_mode,
    target_lufs=_current_settings.normalize_target_lufs,
    ceiling_db=_current_settings.normalize_peak_ceiling_db,
)
```

- [ ] **Step 4: Run to verify they pass — and that old behavior genuinely changed**

Run: `uv run pytest tests/test_waveform_routes.py -q`
Expected: PASS, including every pre-existing pan test (their 10 ms DC fixtures measure `lufs=None` → bit-identical; Task 2 pinned this).

- [ ] **Step 5: Full suite + hooks + commit**

Run: `uv run pytest -q` (expected: only the 4 known `audiofx extension` failures), then:

```bash
git add src/infamous_audio/ui/waveform_routes.py tests/test_waveform_routes.py
git commit -m "feat(routes): finalize mix renders via mix_render_mode (loudness default, true-peak ceiling)"
```

---

### Task 5: Live verification against project `tes` (manual, no commit)

- [ ] **Step 1:** Start the worktree server (`uv run infamous-audio-ui --port 8765 --no-browser`), POST a `warped@179` bounce with normalized gains (mirror the earlier repro payload), and measure the file: `measure_loudness(...).lufs ≈ -23.0`, `true_peak ≈ 10**(-1/20)` (limiter active since the raw sum is +3.9 dBFS), no samples near ±1.0 clipping.
- [ ] **Step 2:** Flip `mix_render_mode` to `peak` in `~/.infamous-audio/settings.json`, re-bounce, verify: LUFS ≈ −26.9 (sum loudness −15.84 minus ceiling trim... whatever the math yields: true peak at −1 dBTP, LUFS = sum's natural −15.84 − (true-peak trim)), then restore the setting and the project's `mixdowns/` directory to its original three files. Stop the server.

---

## Self-review (plan vs spec)

- **Coverage:** every spec section has a task — modes (T2/T3), true-peak limiter in both modes (T2), `lufs=None` skip (T2 tests), settings reuse/defaults (T3), routes + loop tiling (T4), write-path clipping (T4 read-back asserts), 0.0 dB ceiling (T4).
- **Type consistency:** `finalize_mix_bus`, `true_peak`, `MixRenderMode`, `mix_render_mode` identical in every task.
- **Existing-test survival** is itself a pinned test (T2 `test_finalize_short_dc_fixture_unchanged` + T4 Step 4's "pan tests still pass").
