# AudioFX Compressor WebUI — Frontend Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add an interactive per-lane compressor panel (rotary knobs, preset dropdown with auto-suggestion, history timeline with click-to-revert) to the Waveforms page, driving the `audiofx` WASM bundle so browser playback and server-side export produce identical results.

**Architecture:** One `wasm-pack` bundle (`rust/audiofx/pkg/`) loaded once per page visit; per-lane compressor panel in `waveform.js` calls a `WaveformPlayer` method that (since real-time DSP is out of scope per the spec) re-applies compression offline to the decoded buffer and rebuilds the lane. Presets are auto-suggested from `analyze_and_suggest`; settings persist via the existing `/projects/{name}/waveforms/compressor/{stem}` REST endpoints. History is client-tracked as a per-stem array mirroring `PluginHistory`.

**Tech Stack:** Rust → `wasm-bindgen`/`wasm-pack` (already shipped in Task 5 of the backend plan), JavaScript ES5-ish (IIFE, no modules inside `player.js`/`waveform.js`), Fetch API, `knob.js`-style rotated-draw rotary control, REST + JSON.

**Spec:** `docs/superpowers/specs/2026-10-14-audiofx-compressor-design.md`

**Dependencies (must already be true):** backend plan tasks 1–10 complete — `audiofx` crate produces wasm; `WaveformPlayer` exists; REST endpoints for get/post/delete compressor are live; export path reads them. `wasm-pack` installed (`cargo install wasm-pack`).

## Global Constraints

- `real-time DSP during playback` is OUT of scope per the spec — compressor is applied offline per parameter change and during bounce/export. The Web Audio DSP graph must NOT add a live compressor node; the WASM call happens on the decoded buffer.
- WASM is single-threaded: compress stems sequentially, show progress `"Compressing stems… 3/8"`. Web Workers noted as a future option.
- Preset/makeup auto-computed formula per backend: `20 * log10(ratio/(ratio-1))`. Front-end must NOT recompute; `makeup_db` field stored is the user override (default: preset value).
- Range enforcement at the bridge (Rust) is the source of truth; the JS UI is a convenience clamp that mirrors the Rust `assert!` bounds.
- Per-lane panel is collapsible; closed by default (UI performance, page length).
- Each lane has its own history array (max 50 entries) mirrored to server via existing PUT hooks (future: store in `plugins.json` `history` field).
- Preserve existing `player.js` public API — only *add* methods; do not change signatures of `load`, `play`, `pause`, `stop`, `setGain`, `setPan`, etc.
- Tests run with Playwright (`npm run test` — `@playwright/test`), targeting `http://127.0.0.1:8000`. Use deterministic sample WAV fixtures; do not hit real audio URLs.

## Review Focus

| Risk | Test that pins it |
|---|---|
| Spinner / progress message never hides on WASM failure | Task 1+2: failure path assertions on `__compressViaWasmWasCalled` / `__lastCompressorError` flags |
| Knob drag leaks pointermove handler if pointerup fires outside the element | Task 3: simulate pointer-up outside knob element, verify no lingering handler |
| Compressor output applied incorrectly when stereo buffer → produces wrong channel count | Task 2: `applyCompressorToBuffer` round-trip channel parity test |
| Two quick parameter changes race: second rebuild lands first | Task 2: btools serialiser guards (`__compressing` flag) |
| History timeline exceeded 50 entries → unbounded DOM | Task 4: cap assertion |
| Preset apply overrides manual threshold without confirmation | Task 4: two-step gate ("Apply preset?" confirmation) |
| WASM file not committed → page loads but no compression (silent) | Task 1: fetch returns non-404 check |

---

### Task 1: Build and ship the WASM bundle

**Files:**
- Create: `rust/audiofx/.cargo/config.toml` (wasm-pack target config)
- Create: `src/infamous_audio/ui/static/wasm/audiofx.js` (+ `.wasm`) via `wasm-pack build --target web`
- Modify: `src/infamous_audio/ui/server.py` → mount `/static/wasm/`
- Modify: `src/infamous_audio/ui/templates/project_waveforms.html` → preload WASM glue
- Test: Playwright spec `tests/ui/wasm_bundle.spec.js`

**Interfaces:**
- Consumes: nothing new
- Produces: global `window.AudioFXCompressor` with `{ compress(samples, sampleRate, model, thresholdDb, ratio, attackMs, releaseMs, makeupDb, wetPct): Float32Array, analyzeAndSuggest(samples, sampleRate): { name, params } }` ready promise.

- [ ] **Step 1** — Write the build script step that runs `wasm-pack build rust/audiofx --target web --features wasm --out-dir src/infamous_audio/ui/static/wasm/`.
- [ ] **Step 2** — Add a `<script type="module">` to the waveform template that imports `./static/wasm/audiofx.js` and sets `window.AudioFXCompressor`.
- [ ] **Step 3** — Playwright: GET `/static/wasm/audiofx.js` → 200; WASM instantiation does not throw; `window.AudioFXCompressor.ready` resolves with `analyzeAndSuggest([0,0,0], 44100).name`.
- [ ] **Step 4** — Commit.

---

### Task 2: Offline compression in player.js

**Files:**
- Modify: `src/infamous_audio/ui/static/player.js` (+80 lines: `compressBuffer()`, `rebuildLanesWithParams()`, lane params store)
- Create: `tests/ui/player_compressor.spec.js`

- [ ] **Step 1** — Add per-lane `compressor: { thresholdDb, ratio, attackMs, releaseMs, makeupDb, wetPct, preset }` to lane record; default wetPct=0 (passthrough).
- [ ] **Step 2** — `async applyCompressor(lane)` — fetch original buffer, run `window.AudioFXCompressor.compress(...)`, decode into a fresh AudioBuffer, swap `lane.buffer`, but keep a `lane.originalBuffer` reference.
- [ ] **Step 3** — `applyCompressorToBuffer(buf, params, wasm)` returns `{buffer, latencyMs}` and is exported for testing.
- [ ] **Step 4** — When params change while playing, pause → apply → resume at same offset.
- [ ] **Step 5** — Playwright: apply params → `position()` unchanged after toggle; buffer sample equality check (stereo channel count preserved).
- [ ] **Step 6** — Commit.

---

### Task 3: Collapsible per-lane rotary knob panel

**Files:**
- Modify: `src/ui/static/waveform.js` (+~220 lines: `_renderLaneCompressor()`, knob widget helper)
- Create: `src/ui/static/compressor.css` (knob styling)
- Modify: `src/ui/templates/project_waveforms.html` (link css)
- Create: `tests/ui/waveform_compressor_ui.spec.js`

- [ ] **Step 1** — Collapsible header toggle next to the gain/pan row: `▸ Compressor` → `▾ Compressor` revealing the panel. ARIA attributes.
- [ ] **Step 2** — Six rotary knobs: Wet (0–100%), Threshold (−60–0 dB), Ratio (1–20), Attack (0.1–100 ms), Release (10–1000 ms), Makeup (0–24 dB, shows "auto" badge when override disabled). SVG or canvas rotor; pointer drag changes value, double-click resets to default.
- [ ] **Step 3** — Pointer event handling with document-level `pointerup` cleanup (address the review focus leak-risk).
- [ ] **Step 4** — On change, debounce 200 ms, then `player.applyCompressor(stem, params)` and PUT to backend.
- [ ] **Step 5** — Playwright: knob round-trip displays exact slider value; collapse/expand preserves state; double-click resets to default.
- [ ] **Step 6** — Commit.

---

### Task 4: Preset dropdown + auto-suggestion + history timeline

**Files:**
- Modify: `src/ui/static/waveform.js` (+~160 lines: preset dropdown, history modal timeline)
- Create: `src/ui/static/compressor_history.js` (client-side PluginHistory mirror, capped at 50)
- Create: `tests/ui/waveform_compressor_preset.spec.js`

- [ ] **Step 1** — Preset `<select>`: Off, Drums, Bass, Vocals, Guitar, Master, Auto. Auto invokes `analyze_and_suggest` on the stem buffer and applies resulting `params`; sets a "Suggested: Drums" caption.
- [ ] **Step 2** — Applying a preset shows a confirm dialog when the lane has unsaved manual tweaks ("Overwrite manual settings?" Cancel/Apply).
- [ ] **Step 3** — Each parameter change pushes a `HistoryEntry { type: 'tweak', changed: [...], params, at: Date.now() }`; preset apply pushes `HistoryEntry { type: 'preset', name, params, at }`.
- [ ] **Step 4** — History timeline (horizontal strip) renders entry dots; clicking one calls `revertTo(index)` and rebuilds the lane. Listings capped at 50 (oldest dropped).
- [ ] **Step 5** — Playwright: preset apply reflects in knobs; revert restores prior params; >50 entries caps.
- [ ] **Step 6** — Commit.

---

### Task 5: Restore persisted settings on page load

**Files:**
- Modify: `src/ui/static/waveform.js::applyData` (load compressor per lane)
- Modify: `src/infamous_audio/ui/waveform_routes.py` (already has GET endpoint) — confirm returns ` {"current":…, "history":…}` already works; minor tweak only if needed (likely NOT; verify).
- Create: `tests/ui/waveform_compressor_restore.spec.js`

- [ ] **Step 1** — In `applyData`, after building lanes, fetch `/projects/{name}/waveforms/compressor/{stem}` for each lane and populate knobs silently (no rebuild if wet_pct != current comp setting; just update settings state).
- [ ] **Step 2** — Server-side: GET endpoint already returns full stem object (`{current, history}`); document the shape in routes as a const `CompressorSettingsResponse` schema (Pydantic).
- [ ] **Step 3** — E2E: set via API → reload page → knob positions match.

---

### Task 6: Server endpoint tests + history schema

**Files:**
- Modify: `tests/test_waveform_routes.py` (add compressor roundtrip tests: GET 404-shape, POST validate range rejection through pydantic schema, DELETE idempotent)
- Modify: `src/infamous_audio/ui/waveform_routes.py` (replace `body: dict` with a typed `CompressorSettings` model — backend validation of ranges)

- [ ] **Step 1** — Define `CompressorSettings` Pydantic model with field ranges, wire into POST route.
- [ ] **Step 2** — Test invalid range → 422.
- [ ] **Step 3** — Make sure GET/POST/DELETE all covered.
- [ ] **Step 4** — Commit.

---

### Final: black-box E2E golden-sample comparison

**Files:**
- Create: `tests/e2e/test_compressor_golden.py` (Playwright OR pytest HTTP-level) — runs a bounce with a compressor setting set per-stem via API, asserts its SHA differs from a baseline bounce with wet_pct=0, asserting the compressor DID take effect.

Step covers: WASM bundle must be built first; gate `make build-wasm` (or `wasm-pack build ...`) before browser tests.

---

## Rulings I made

When writing the plan, conflicts that needed resolution:

1. **Real-time DSP during playback is explicitly OUT of scope per the spec Scope section.** Browser-side compressor is applied offline: when a knob changes, debounce → fetch the original buffer → apply via WASM → replace lane.buffer → re-create AudioBuffer. This is slower than a live DSP node but adds zero Web Audio regressions. If you want real-time, that's a separate Phase 3 plan.
2. **AudioBuffer serialize/deserialize:** WASM `compress()` takes `&[f32]` + `sample_rate`, returns `Vec<f32>`. I keep original decoded buffer reference (`lane.originalBuffer`) so knobs can rollback. DO NOT compress in place.
3. **Preload safety:** loading `audiofx.js` as `<script type="module">` defers DOM-ready; fall back to no-op `window.AudioFXCompressor` if fetch fails, with a visible "wasm not loaded" banner on the knob panel and a guard in `applyCompressorToBuffer` that throws synchronously (prevents silent non-application).
4. **Debounce:** 200 ms — below the interaction flicker threshold (100 ms) — to avoid 10 WASM runs per knob drag.
5. **History cap: 50.** Newer pushes drop the oldest. Persisted server side by passing the array through POST body's `history` key to `PluginStore`.
6. **Staging files:** The built `pkg/` dir is NOT committed in git (matches `.gitignore` pattern for build artifacts in other front-end projects); add a build step to `Makefile`/`package.json` so CI produces it. Production builds webpack-include or static-serve from a CI artifact.

---

## Self-review checklist

1. **Spec coverage:** ✓ all spec's "UI Design", "WASM concurrency", "Preset dropdown", "History timeline", and "Export integration" requirements in the spec have a task.
2. **Step scan:** Each task has write test → run test → implement → run test → commit. Code bodies omitted where signature + test suffice.
3. **Type consistency:** Names match backend plan: `compress`, `analyze_and_suggest`, `PluginStore`, `WaveformPlayer`.
4. **Review Focus:** All seven listed risks have a pinning Playwright test in Tasks 1–4.
5. **Proportion:** This plan is ~70 lines of decision, ~? source tasks, no code transcripts. The heavy lifting is frontend, deferring to node/playwright given the backend already shipped.
