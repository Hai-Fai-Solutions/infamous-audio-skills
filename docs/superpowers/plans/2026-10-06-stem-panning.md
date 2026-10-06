# Stem panning in the waveform mixer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Per-stem stereo pan — an L–R slider in each waveform lane header that affects live playback, the project bounce and the region mixdown identically — plus a mono/stereo badge showing what each lane actually auditions.

**Architecture:** One pure domain function `apply_pan` replicates the W3C Web Audio 1.1 §6.3.3 `StereoPannerNode` curves (balance for stereo, equal-power for mono, √2-compensated by default; `pan = 0` is an exact no-op). The server calls it in `bounce_mix` and `mixdown_region` with the user setting `mono_pan_compensation` (read server-side, never sent by the client); the browser uses real `StereoPannerNode`s with a per-lane √2 `GainNode` *ahead* of the panner, so the volume fader keeps meaning "user volume" and every existing e2e gain assertion stays valid. Pan percent lives in the existing `ia-wf-mix:<project>` localStorage record and rides the existing `StemMix` payloads as a new `pan` field.

**Tech Stack:** Python 3.11, FastAPI + HTMX + DaisyUI, pytest, Playwright (`tests/e2e/test_mix.py`), mypy --strict, numpy, vanilla JS (no build step).

**Spec:** `docs/superpowers/specs/2026-10-06-stem-panning-design.md`

## Global Constraints

- Layer rule (`tests/test_architecture.py`): `domain` imports none of `librosa`, `soundfile`, `typer`, `subprocess`, `tempfile`, `json`, nor outer layers. `apply_pan` may add nothing beyond numpy (stdlib `math` is fine).
- `mise run typecheck` (mypy --strict) and `mise run lint` (ruff) stay clean.
- Conventional commits (commitizen hook). Work on a feature branch, never `main`.
- `pan = 0` with default settings must produce **byte-identical** renders (Goal 4): stereo short-circuits to the input; compensated mono stays mono; do not weaken these into tolerances.
- The client never sends `mono_pan_compensation`; both render endpoints read `container.user_settings.load(LOCAL_USER)` per request.
- Fader semantics: `lane.gain.gain.value = audible ? m.vol : 0` stays untouched; √2 lives in its own node before the panner. Pre-existing e2e assertions must pass **unmodified**.
- Pan never mutes: the server keeps `gain != 0.0` as the inclusion rule; the client keeps `isAudible()`.
- No JS build step; follow the existing `h()`/`laneButton` DOM patterns in `waveform.js` and the file's existing style in `player.js`.
- Playwright tasks need chromium: `uv run playwright install --with-deps chromium` if missing.

## Review Focus

Inputs the spec implies but its tasks would not otherwise exercise, most likely first:

1. **`pan = 0` byte identity** — stereo short-circuit, compensated mono staying mono: a mono-only bounce must not silently become a stereo file. Pinned in Task 1 (domain), Task 4 (`test_bounce_pan_zero_matches_no_pan_output`) and Task 5 (`test_mixdown_pan_zero_matches_no_pan_output`).
2. **Audition = render at every pan and both flag states** — the same formula on both sides; the browser's √2 sits *before* the panner so center level is unity exactly like the server, and flag-off dips 3 dB on both sides. Pinned in Task 1 (equal-power vectors), Task 4 (flag on/off center tests), Task 6 (comp-node e2e).
3. **Fader semantics survive** — if any pre-existing e2e gain assertion needs editing, the √2 was folded into the wrong node; fix the graph, not the tests. Pinned by running `test_mix.py`, `test_playback.py`, `test_normalize.py` unmodified in Tasks 6 and 10.
4. **Legacy and corrupt mix storage** — an `ia-wf-mix` record without a `pan` array, or with junk entries, must leave sliders centered (or clamped) without crashing. Pinned in Task 7.
5. **422 before audio** — `pan = 1.5` is rejected by Pydantic validation, never reaching `apply_pan`; `gain = 0` still excludes a stem even when pan is set. Pinned in Task 4.
6. **The `_Quality` test fake** gains `mono_pan_compensation` in the same commit that first reads it — otherwise every settings-driven route test errors at once. Pinned in Task 2.

Known limit, not tested here: nothing automated proves *audibility* — the listening checklist in Task 10 covers that.

---

### Task 1: Domain `apply_pan`

**Files:**
- Modify: `src/infamous_audio/domain/signal.py`
- Modify: `tests/test_signal.py`

**Interfaces:**
- Produces (`domain/signal.py`):
  - `def apply_pan(samples: np.ndarray, pan: float, *, compensate_mono: bool = False) -> np.ndarray`
  - 2-D input `(frames, channels)`; output always float32; `pan` clamped to `[-1, 1]`.
  - `pan == 0`: ≥2 channels → input unchanged; 1 channel → unchanged when `compensate_mono`, else `× 1/√2`, still 1 channel.
  - mono, `pan ≠ 0` → `(frames, 2)`, equal-power gains `x = (pan + 1) / 2`, `gainL = cos(x·π/2)`, `gainR = sin(x·π/2)`, both × √2 when compensated.
  - stereo → W3C balance curve (`pan ≤ 0: x = pan + 1, outL = inL + inR·cos(x·π/2), outR = inR·sin(x·π/2)`; `pan > 0: x = pan, outL = inL·cos(x·π/2), outR = inR + inL·sin(x·π/2)`).
  - >2 channels → curve on the first two, remaining columns untouched.
  - Arithmetic in float64, result cast to float32.

- [ ] **Step 1:** Write failing tests in `tests/test_signal.py` (match the file's plain, untyped style; import `apply_pan` alongside the existing names):
  - `test_pan_zero_leaves_stereo_unchanged`: float32 stereo whose left channel is exactly 0 — `np.array_equal(apply_pan(data, 0.0), data)` is True, shape and dtype unchanged; same assertion for a `(n, 4)` array.
  - `test_pan_zero_leaves_compensated_mono_mono`: `(8, 1)` of 0.5, `compensate_mono=True` → `np.array_equal` True, shape still `(8, 1)`.
  - `test_pan_zero_uncompensated_mono_scales_by_equal_power`: `(8, 1)`, `compensate_mono=False` → shape `(8, 1)`, values `== pytest.approx(np.sqrt(0.5))`.
  - `test_mono_expands_to_stereo_at_nonzero_pan`: mono column of 1.0 at `pan=-0.5` → shape `(8, 2)`; with `compensate_mono=True`, L ≈ `√2·cos(π/8)` ≈ 1.306563, R ≈ `√2·sin(π/8)` ≈ 0.541196; without, L ≈ 0.923880, R ≈ 0.382683.
  - `test_hard_left_mono_compensated_puts_signal_left`: `pan=-1.0`, compensated → L ≈ `√2 × input`, R `== 0` exactly (`sin(0)`).
  - `test_hard_left_stereo_balance`: `pan=-1.0` → `outL == pytest.approx(inL + inR)`, `outR == 0` exactly.
  - `test_hard_right_stereo_balance`: `pan=1.0` → `outR == pytest.approx(inR + inL)`, `abs(outL).max() < 1e-6` (the `cos(π/2)` residue the browser has too).
  - `test_pan_is_clamped`: `apply_pan(x, 2.0)` equals `apply_pan(x, 1.0)`; `apply_pan(x, -3.0)` equals `apply_pan(x, -1.0)`.
  - `test_extra_channels_pass_through`: `(n, 4)` at `pan=-1.0` → first two channels balanced, columns 2-3 `np.array_equal` unchanged.
  - `test_output_is_float32`: `apply_pan(...).dtype == np.float32`.
- [ ] **Step 2:** Run `uv run pytest tests/test_signal.py --no-cov -v`. Expected: FAIL (ImportError).
- [ ] **Step 3:** Implement `apply_pan` in `domain/signal.py` next to `sum_signals`, with the docstring naming the W3C §6.3.3 source. Short-circuit `pan == 0.0` exactly per the interface above; no imports beyond numpy (and `math` if preferred).
- [ ] **Step 4:** Run `uv run pytest tests/test_signal.py --no-cov`, then `mise run typecheck && mise run lint`. Expected: PASS and clean.
- [ ] **Step 5:** Commit `feat(domain): add W3C stereo panner curve as apply_pan`.

---

### Task 2: `mono_pan_compensation` end to end (store → page → client)

**Files:**
- Modify: `src/infamous_audio/ui/settings.py`
- Modify: `src/infamous_audio/ui/templates/settings.html`
- Modify: `src/infamous_audio/ui/app.py`
- Modify: `src/infamous_audio/ui/waveform_routes.py` (`WaveformData`, `waveform_data`)
- Modify: `tests/test_settings.py`, `tests/test_waveform_routes.py`

**Interfaces:**
- Produces: `AppSettings.mono_pan_compensation: bool = True` (directly after `playback_quality`); the same field on `UserSettings`; `SettingsStore.load` → `mono_pan_compensation=_stored_bool(doc, "mono_pan_compensation", True)` in the `return AppSettings(...)`; `SettingsStore.save` adds `"mono_pan_compensation": settings.mono_pan_compensation`; `LocalUserSettings.load/save` forward it like `playback_quality`.
- Produces: `save_settings` gains `mono_pan_compensation: Annotated[str, Form()] = ""` and passes `mono_pan_compensation=mono_pan_compensation == "1"` into the existing `replace(...)` (house `auto_check` pattern: absent field → False).
- Produces: checkbox in the Playback card of `templates/settings.html`, after the quality radios:
  `<input type="checkbox" name="mono_pan_compensation" value="1" class="checkbox checkbox-sm" {% if settings.mono_pan_compensation %}checked{% endif %} />` plus a one-line explanation ("Match mono preview loudness when panning").
- Produces: `WaveformData.mono_pan_compensation: bool = True`; `waveform_data` returns `mono_pan_compensation=_current_settings.mono_pan_compensation` (settings already loaded at line 543).
- **Hidden dependency:** `tests/test_waveform_routes.py::_Quality.__init__` gains `self.mono_pan_comp = True` and its `load()` namespace gains `mono_pan_compensation=self.mono_pan_comp` — in the **same commit** as the `waveform_data` change, or every route test using the fake breaks.

- [ ] **Step 1:** Failing tests in `tests/test_settings.py` (mirror the neighbouring names/patterns):
  - `test_mono_pan_compensation_defaults_on`: `AppSettings().mono_pan_compensation is True`.
  - `test_mono_pan_compensation_missing_key_loads_on`: write a settings.json containing only `projects_root` → `store.load().mono_pan_compensation is True`.
  - `test_mono_pan_compensation_non_bool_falls_back_on`: stored value `"yes"` → True.
  - `test_mono_pan_compensation_round_trip`: `SettingsStore.save(AppSettings(..., mono_pan_compensation=False))` → `load()` → False.
  - `test_settings_page_has_mono_pan_compensation_checkbox`: GET /settings body contains `name="mono_pan_compensation"` and renders `checked` when the stored value is True.
  - `test_save_settings_route_toggles_mono_pan_compensation`: POST /settings with `projects_root=str(tmp_path)` + `mono_pan_compensation="1"` → stored True; a second POST without the field → False.
  - `test_local_user_settings_forwards_mono_pan_compensation`: mirror `test_local_user_settings_round_trip`.
- [ ] **Step 2:** Failing test in `tests/test_waveform_routes.py`: `test_data_exposes_mono_pan_compensation` — following `test_data_lane_audio_fields`, default GET → `body["mono_pan_compensation"] is True`; then `quality.mono_pan_comp = False`, refetch → False.
- [ ] **Step 3:** Run `uv run pytest tests/test_settings.py tests/test_waveform_routes.py --no-cov -v`. Expected: FAIL (field missing).
- [ ] **Step 4:** Implement all of the Interfaces in one pass: settings model + store + forwarding, checkbox, `save_settings`, `WaveformData` field, and the `_Quality` fake extension.
- [ ] **Step 5:** Run those two test files, then `mise run typecheck && mise run lint`. Expected: PASS — including every pre-existing route test, which proves the fake was extended in time.
- [ ] **Step 6:** Commit `feat(settings): add mono_pan_compensation and expose it to the mixer`.

---

### Task 3: `Lane.channels`

**Files:**
- Modify: `src/infamous_audio/ui/waveform_routes.py` (`Lane`, `waveform_data`)
- Modify: `tests/test_waveform_routes.py`

**Interfaces:**
- Produces: `Lane.channels: int = 1`; in the `waveform_data` loop, guarded header-only read:
  `channels = 1; try: channels = soundfile.info(str(item.file)).channels; except Exception: ...` (lazy `import soundfile` at the top of the function, the house pattern). Reads the **source** file's count regardless of `audio_quality` — the badge derives what is auditioned (Task 8).
- Nothing else consumes it yet; the JS side lands in Task 8.

- [ ] **Step 1:** Failing test `test_data_lanes_expose_source_channels`: in the `analyzed` project overwrite `drums.wav` with `sf.write(str(...), np.full((64, 2), 0.1, dtype=np.float32), 44100)` (2-D data → stereo file); GET `/projects/song/waveforms/data`; find the lane by `stem == "drums.wav"` (**do not rely on index**) → `channels == 2`; `bass.wav` (still the `b"x"` stub) → `channels == 1` via the fallback.
- [ ] **Step 2:** Run. Expected: FAIL (key missing).
- [ ] **Step 3:** Implement `Lane.channels` + the guarded read.
- [ ] **Step 4:** Run `uv run pytest tests/test_waveform_routes.py --no-cov`, `mise run typecheck`, `mise run lint`. Expected: PASS (pre-existing lane tests unaffected — the field defaults to 1).
- [ ] **Step 5:** Commit `feat(waveforms): report source channel count per lane`.

---

### Task 4: Pan in the project bounce

**Files:**
- Modify: `src/infamous_audio/ui/waveform_routes.py` (`StemMix`, `bounce_mix`)
- Modify: `tests/test_waveform_routes.py`

**Interfaces:**
- Produces: `StemMix.pan: float = Field(0.0, ge=-1, le=1)` — both `BounceRequest` and `RegionMixRequest` carry `list[StemMix]`, so the model change lands for both endpoints (mixdown uses it in Task 5).
- Produces: `bounce_mix` reads `_current_settings = container.user_settings.load(LOCAL_USER)` once near the top; `gain_map = {m.stem: m.gain …}` becomes `mix_map = {m.stem: m for m in body.mix if m.gain != 0.0}` (membership rules unchanged); the load line becomes
  `arrays.append(apply_pan(data, mix.pan, compensate_mono=_current_settings.mono_pan_compensation) * np.float32(mix.gain))`
  with `from infamous_audio.domain.signal import apply_pan` added to the module imports.
- Unchanged: `gain != 0.0` selection, channel/length padding, summation, >1.0 peak normalize, filenames, versioning.

- [ ] **Step 1:** Failing tests in `tests/test_waveform_routes.py` (this endpoint has **no** Python tests today — these also pin its existing gain behavior). First give the `analyzed` project real audio at 44100 (the `FakeCompute.sample_rate`): `sf.write(drums, np.full(441, 0.4, dtype=np.float32), 44100)` (mono) and `sf.write(bass, np.column_stack([np.full(441, 0.3), np.full(441, 0.1)]).astype(np.float32), 44100)` (stereo). POST to `/projects/song/waveforms/bounce`; resolve each output via `sorted(analyzed.mixdowns_dir.glob("*.wav"))[-1]` (bounces are versioned, so the newest is the one just written) and capture bytes before the next POST:
  - `test_bounce_pan_zero_matches_no_pan_output`: same mix with explicit `pan=0.0` vs. without the field → byte-identical files (pins both Goal 4 and field optionality).
  - `test_bounce_hard_left_mono_pans_left`: mono stem, `pan=-1.0`, `gain=1.0` → stereo output; right channel max abs `== 0` exactly; left ≈ `√2 × input` (0.4·√2 < 1, so no peak normalize kicks in).
  - `test_bounce_mono_center_follows_compensation_setting`: default setting → both channels ≈ input; then `quality.mono_pan_comp = False`, refetch → both channels ≈ `0.7071 × input`.
  - `test_bounce_stereo_hard_right_keeps_right_sum`: stereo stem, `pan=1.0` → left `abs().max() < 1e-6`, right ≈ `inL + inR`.
  - `test_bounce_rejects_pan_out_of_range`: `pan=1.5` and `pan=-1.5` → 422.
  - `test_bounce_mixes_mono_and_stereo_with_pan`: both stems, mono `pan=-1.0` / stereo `pan=0.0` → 2-channel file without error, right channel ≈ stereo stem only (mixed channel counts round through `out_ch` padding).
- [ ] **Step 2:** Run `uv run pytest tests/test_waveform_routes.py --no-cov -v -k bounce`. Expected: FAIL — the `pan` field does not exist yet (Pydantic ignores it), so outputs are unpanned and `pan=1.5` returns 200.
- [ ] **Step 3:** Implement `StemMix.pan` and the `bounce_mix` change.
- [ ] **Step 4:** Run the whole file plus `mise run typecheck && mise run lint`. Expected: PASS, including all pre-existing tests (the `pan = 0` path is identity).
- [ ] **Step 5:** Commit `feat(waveforms): apply stem pan in the project bounce`.

---

### Task 5: Pan in the region mixdown

**Files:**
- Modify: `src/infamous_audio/ui/waveform_routes.py` (`mixdown_region`)
- Modify: `tests/test_waveform_routes.py`

**Interfaces:**
- Consumes: `StemMix.pan` (Task 4).
- Produces: `mixdown_region` mirrors `bounce_mix`: read `_current_settings` once, `gain_map` → `mix_map` of `StemMix` objects (keep the `gain != 0.0` filter and the `in gain_map` membership check), and
  `arrays.append(apply_pan(data, mix.pan, compensate_mono=_current_settings.mono_pan_compensation) * np.float32(mix.gain))`.

- [ ] **Step 1:** Failing tests (region creation the way `test_region_crud` does: `client.post("/projects/song/regions", json={"start_beat": 0, "end_beat": 4}).json()["id"]`; real audio written as in Task 4; output resolved from `resp.json()["files"][0]["name"]` under `analyzed.regions_dir` — same name for identical spans, so read the file's bytes after the first POST before issuing the second):
  - `test_mixdown_pan_zero_matches_no_pan_output`: with `pan=0.0` vs. without → byte-identical.
  - `test_mixdown_hard_left_mono_pans_left`: right channel 0, left ≈ `√2 × input`.
  - `test_mixdown_mono_center_follows_compensation_setting`: default → unity; `quality.mono_pan_comp = False` → `0.7071 ×` dip.
  - `test_mixdown_rejects_pan_out_of_range`: `pan=1.5` → 422.
- [ ] **Step 2:** Run `-k mixdown`. Expected: FAIL (unpanned output, 200 for bad pan).
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the whole file, `mise run typecheck`, `mise run lint`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(waveforms): apply stem pan in the region mixdown`.

---

### Task 6: `player.js` — panner, comp node, debug fields

**Files:**
- Modify: `src/infamous_audio/ui/static/player.js`
- Modify: `tests/e2e/test_mix.py`

**Interfaces:**
- Produces (per lane, in `load()` where the `GainNode` is built today):
  - `panner = (typeof ctx.createStereoPanner === "function") ? ctx.createStereoPanner() : null`
  - `comp = (panner && r.buffer.numberOfChannels === 1) ? ctx.createGain() : null`, initialized `comp.gain.value = this._monoComp ? Math.SQRT2 : 1`
  - chain: `gain.connect(ctx.destination)` stays; if a panner → `panner.connect(gain)`, `if (comp) comp.connect(panner)`; source entry node = `lane.input = comp || panner || gain`; store `lane.panner` / `lane.comp` on the lane object.
  - `play()` changes `src.connect(lane.gain)` → `src.connect(lane.input)`.
  - The existing `old.gain.disconnect()` cleanup still severs old chains (it drops all outgoing edges) — no extra cleanup needed.
- Produces: `_mixOf` default entries gain `pan: 0`; `setPan(stem, value)` clamps to `[-1, 1]` exactly like `setGain` clamps to `[0, 16]`.
- Produces: `_applyGains()` additionally writes `if (lane.panner) lane.panner.pan.value = m.pan;` — **the gain line itself is not changed** (mute/solo still `audible ? m.vol : 0`, gain sits after the panner so muting wins).
- Produces: `setMonoCompensation(on)` → `this._monoComp = !!on` and loop lanes writing `if (lane.comp) lane.comp.gain.value = on ? Math.SQRT2 : 1` (comp exists only on mono lanes with a panner — stereo lanes are never compensated); constructor sets `this._monoComp = true`.
- Produces: `_debug()` lanes gain `pan: l.panner ? l.panner.pan.value : 0` and `comp: l.comp ? l.comp.gain.value : 1`.

- [ ] **Step 1:** Failing e2e tests in `tests/e2e/test_mix.py` (reuse the module's fixtures and the `_open_pb`/`_play`/`_debug` helpers it already imports from `test_playback`):
  - `test_player_set_pan_reaches_the_panner`: after `_play`, `page.evaluate("waveformApp.player.setPan('drums.wav', -0.5)")` → the `drums.wav` lane in `_debug()["lanes"]` reports `pan == -0.5`; defaults to 0; clamping: `5 → 1`, `-9 → -1`.
  - `test_player_mono_compensation_node`: default → the mono lane reports `comp == approx(Math.SQRT2)`; `setMonoCompensation(false)` → 1; `setMonoCompensation(true)` → `√2` again.
- [ ] **Step 2:** Run `uv run pytest tests/e2e/test_mix.py -v --no-cov`. Expected: FAIL (`setPan`/`comp` absent).
- [ ] **Step 3:** Implement per the Interfaces.
- [ ] **Step 4:** Run `tests/e2e/test_mix.py` **and** `uv run pytest tests/e2e/test_playback.py tests/e2e/test_normalize.py --no-cov` **unmodified**. If any pre-existing gain assertion fails, the √2 leaked into the fader — fix the graph, never the tests (Review Focus 3).
- [ ] **Step 5:** Commit `feat(player): per-lane stereo panner with mono compensation`.

---

### Task 7: `waveform.js` — pan state, slider, persistence

**Files:**
- Modify: `src/infamous_audio/ui/static/waveform.js`
- Modify: `tests/e2e/test_mix.py`

**Interfaces:**
- Produces: `state.pan: []` with a comment in the style of `volume`/`trim` (`// Per-stem pan in percent (-100..100) as {stem, pan}; absent = center`); `state.monoPanComp: true` default.
- Produces: `panOf(stem)` → entry or 0; `panText(stem)` → `"C"` / `"L42"` / `"R17"`; `setPan(stem, percent)` → `clamp(round, -100, 100)`, drop the entry when 0 (the `trim` pattern), `if (player) player.setPan(stem, v / 100)` (guard exactly like `setVolume`), `syncStemButtons()`, `saveMix()`.
- Produces: `getMix()` gains `pan: state.pan.map((p) => ({ stem: p.stem, pan: p.pan }))`; `restoreMix()` parses it like `trim` (drop non-string stems and non-finite values, clamp to `[-100, 100]`, drop zeros).
- Produces: a new header row directly after the volume row: `input[type=range].wf-pan` (`min="-100" max="100" step="1"`, `data-stem`, `aria-label: "Pan " + stem`, `title: "Pan (double-click to center)"`) + `span.wf-pan-label` (same `min-width`/`font-mono` classes as the volume label); `input` → `setPan(l.stem, Number(panEl.value))`, `dblclick` on slider or label → `setPan(l.stem, 0)`; store `panInput`/`panLabel` on the state lane object; `syncStemButtons()` updates both from `panOf`/`panText` (mirror the `volInput`/`volLabel` lines).
- Produces: `syncPlayerMix()` pushes `player.setPan(stem, panOf(stem) / 100)` inside the loop and calls `player.setMonoCompensation(state.monoPanComp !== false)` once at the top; `applyData` sets `state.monoPanComp = d.mono_pan_compensation !== false` next to the `playback_quality` line.
- Produces: `window.waveformApp` gains `setPan: setPan` (mirrors `setVolume`).

- [ ] **Step 1:** Failing e2e tests in `tests/e2e/test_mix.py`. Add a `_set_pan(page, stem, value)` helper mirroring the module's `_set_slider` (evaluate: set `el.value`, dispatch `input`).
  - `test_pan_slider_updates_label_and_player`: initial value `"0"`, label `C`; set `-60` → label `L60` and `_debug()` reports `pan == approx(-0.6)` for that lane (after `_play`); set `17` → label `R17`.
  - `test_pan_recenters_on_double_click`: set `-50`, dblclick the slider → value `"0"`, label `C`, `waveformApp.getMix().pan` has no entries.
  - `test_pan_persists_across_reload`: set `-50`, reload with the same `expect_response` pattern `_open_pb` uses → slider reads `-50` / label `L50`; after `_play` the panner is at `-0.5`.
  - `test_pan_restores_from_legacy_and_corrupt_storage`: seed `localStorage` with the mix key (a) containing no `pan` array → all sliders `"0"`; (b) `{"pan": [{"stem": "drums.wav", "pan": 999}, {"stem": 9, "pan": 5}]}` → drums slider `"100"` (clamped), other stems `"0"`, no console errors.
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the full `tests/e2e/test_mix.py --no-cov` module — all pre-existing volume/mute/solo tests included. Expected: PASS.
- [ ] **Step 5:** Commit `feat(waveforms): pan slider with localStorage persistence`.

---

### Task 8: Mono/stereo channel badge

**Files:**
- Modify: `src/infamous_audio/ui/static/waveform.js`
- Modify: `tests/e2e/test_mix.py`

**Interfaces:**
- Consumes: `Lane.channels` (Task 3), `l.audio_quality`.
- Produces: in the filename row of the header build (after `wf-name`, before the mute button): `span.wf-channels` (`class: "wf-channels badge badge-xs badge-outline"`, `data-stem`), text derived from `channels = l.audio_quality === "preview" ? 1 : (l.channels || 1)`:
  - `1` → `"mono"`; `2` → `"stereo"`; `>2` → `"6ch"`-style text.
  - `title`: source `l.channels > 1` and preview → `"Mono preview of a stereo source — full quality pans the stereo image"`; source 1 → `"Mono source — pan uses equal-power"`; full + 2 → `"Stereo source — pan is a balance control"`; `>2` → `"N channels — pan applies to the first two"`.
  - The words, not M/S: the header already has M mute and S solo buttons. The header rebuilds from `waveform_data` on every load, so a quality switch updates the badge.

- [ ] **Step 1:** Failing e2e tests:
  - `test_channel_badge_reads_mono_for_seed_lanes`: every `.wf-channels` chip under `.wf-header` reads `mono` (preview quality + mono seeds) and its `title` contains `equal-power`.
  - `test_channel_badge_follows_source_and_quality`: `sf.write` a stereo `wide.wav` into the e2e project's `stems/` (projects root comes from the `e2e_server` fixture tuple; sample rate `SR` from `test_waveforms`), reload → the wide lane's chip reads `mono` with a `title` containing `preview`; POST `/settings` via `page.request` with `projects_root=str(root)` **and** `playback_quality="full"` (the route validates an absolute root), reload → `waveformApp.state.playbackQuality === "full"`, wide chip `stereo` with a `title` containing `balance control`, drums chip still `mono`; in `finally:` POST `playback_quality=preview` back so later tests keep the default.
- [ ] **Step 2:** Run. Expected: FAIL (no chip rendered).
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the module. Expected: PASS.
- [ ] **Step 5:** Commit `feat(waveforms): show auditioned channel count per lane`.

---

### Task 9: `buildMix()` — both render payloads carry pan

**Files:**
- Modify: `src/infamous_audio/ui/static/waveform.js`
- Modify: `tests/e2e/test_mix.py`

**Interfaces:**
- Produces: `buildMix()` — the exact expression duplicated today at `bounceMix` (line ~673) and the region-mixdown dialog (line ~1845) — returning `{ stem, gain: effectiveGain(stem), pan: panOf(stem) / 100 }` for every audible lane (`isAudible` filter unchanged); both call sites use it.

- [ ] **Step 1:** Failing e2e `test_bounce_request_carries_pan`: set drums pan to `-60`; wrap the `#wf-bounce` click in `page.expect_request(lambda r: "/waveforms/bounce" in r.url)`; assert `request.post_data_json["mix"]` — the `drums.wav` entry has `pan == -0.6`, **every** entry has both `gain` and `pan` keys, and all other entries have `pan == 0`. (The POST really runs; the module's `_cleanup_projects` fixture removes `mix-*` afterwards.)
- [ ] **Step 2:** Run. Expected: FAIL (payload has no `pan`).
- [ ] **Step 3:** Implement `buildMix()` and swap both call sites (bounce and region dialog).
- [ ] **Step 4:** Run the module; grep `waveform.js` to confirm the old duplicated expression is gone from both sites. Expected: PASS.
- [ ] **Step 5:** Commit `feat(waveforms): build bounce and mixdown payloads from one helper`.

---

### Task 10: Full verification and manual listening pass

- [ ] **Step 1:** `mise run check` (lint, typecheck, coverage tests, separator tests). Expected: all green.
- [ ] **Step 2:** `mise run e2e`. Expected: the full Playwright suite green — **including every test that existed before this feature, unmodified**.
- [ ] **Step 3:** Manual pass (`mise run ui`, a project with at least one stereo stem):
  - Play and pan a stem hard left / center / hard right — audibly follows the slider; double-click recenters; label reads `C`/`L42`/`R17`.
  - Badge: mono file → `mono`; stereo file → `mono` in preview and `stereo` after switching to full quality; tooltips name the curve.
  - Reload — pan, label and badge restored from localStorage. Hand-corrupt `ia-wf-mix` — sliders centered, no console errors.
  - Uncheck "Match mono preview loudness when panning" in settings, reload: mono stems sit ~3 dB quieter at center in playback *and* in a new bounce (flip it back afterwards).
  - Bounce with a stem panned hard left; inspect the file with `soundfile` (right channel ≈ 0) and confirm it matches what was heard; repeat for a region mixdown.
  - Mute a panned stem → silent; solo another → unaffected by the panned stem's position.
- [ ] **Step 4:** Report results (test counts, listening checklist) and open the follow-up noted in the spec if not already tracked: server-side mix persistence.
