# Stem panning in the waveform mixer — design

Date: 2026-10-06
Status: approved

## Goal

Let a user place each stem anywhere from hard left to hard right while auditioning in the
waveform view, and have every rendered mix — the project bounce and the region mixdown —
match what they heard.

Success criteria:

1. A pan control per lane moves that stem in the stereo field during playback.
2. Bounced and region-mixdown files reflect the same pan position.
3. Pan survives a reload, like volume and trim do today.
4. With no pan set (the default), rendered output is unchanged from today's bytes.
5. Every lane header shows whether mono or stereo is being auditioned, so the pan
   behavior (and the compensation setting) is never a mystery.

Out of scope: server-side mix persistence (a follow-up — mix state stays in browser
`localStorage`), dual-trace stereo waveform drawing (per-channel peaks, new cache
format — the channel badge below is its cheap alternative), the region "export stems"
path (it writes one file per stem and never mixes), mid-track pan automation,
balance/width controls.

## Decisions taken

- **One pan model, three surfaces.** Live playback, `POST /waveforms/bounce` and
  `POST /regions/{id}/mixdown` all implement the same curve. Region stem export does not
  mix and is untouched.
- **The W3C Web Audio 1.1 spec §6.3.3 (`StereoPannerNode`) is the single source of
  truth.** The browser plays that algorithm natively; the server replicates it in numpy.
  This is what makes "what you hear is what bounces" true rather than aspirational.
- **The spec has two different curves.** Stereo input gets *balance* behavior (center is
  bit-identical passthrough, so today's output is preserved); mono input gets
  *equal-power* panning, which sits 3 dB below passthrough at center.
- **The mono 3 dB dip is compensated by default, behind a setting.**
  `mono_pan_compensation` (bool, default ON) scales mono-input pan gains by √2 so center
  is unity — matching today's level, matching the stereo curve at center, and matching
  preview playback to full-quality playback for the same pan position. Users who want
  spec-exact equal-power behavior switch it off. The setting is global user settings,
  next to playback quality and normalize targets.
- **The server is authoritative for renders.** `bounce_mix` and `mixdown_region` read the
  setting from `container.user_settings` themselves; the client never sends it, so a
  stale page cannot make the bounce disagree with the setting.
- **The client is told the setting once**, in the `waveform_data` response, exactly like
  `playback_quality` and the normalize targets. A settings change takes effect on the
  next page load.
- **Pan state lives in `localStorage`** inside the existing mix record (`ia-wf-mix:<project>`),
  alongside volume and trim. Cross-device mix sync is the separately-scoped follow-up.
- **A mono/stereo badge on each lane** shows what is actually being auditioned — preview
  lanes audition a mono downmix even when the source file is stereo — with a tooltip
  naming the applicable curve. It reads a new `Lane.channels` field (source channel
  count) plus the lane's `audio_quality`; the words `mono`/`stereo` are used, not M/S,
  because the lane header already has M and S mute/solo buttons.
- **`pan = 0` is a no-op everywhere**: numpy identity (to float precision), browser
  center-passthrough for stereo, √2 · 0.7071 = 1 for compensated mono, and mono stays
  mono. With the default setting on, existing tests and existing bounces keep passing
  unchanged; with it off, mono keeps the spec's center dip — browser and bounce alike.

## Design

### 1. Domain: `apply_pan`

`domain/signal.py` gains one pure function next to `sum_signals`:

```python
def apply_pan(samples: np.ndarray, pan: float, *, compensate_mono: bool = False) -> np.ndarray
```

- Input is 2-D `(frames, channels)`, as `soundfile.read(always_2d=True)` produces.
- `pan` is clamped to `[-1, 1]` (the spec clamps; endpoints already validate).
- **Mono (1 channel), `pan ≠ 0`:** `x = (pan + 1) / 2`, `gainL = cos(x·π/2)`,
  `gainR = sin(x·π/2)`; output is `(frames, 2)` — a mono source cannot stay mono once it
  is placed in a field. With `compensate_mono=True` both gains are multiplied by √2.
- **Mono, `pan == 0`:** the output stays `(frames, 1)` — unchanged when compensated
  (unity is the point of the flag), scaled by `1/√2` when not. Keeping it mono is what
  preserves Goal 4 for mono-only mixes: a default bounce of mono stems keeps today's
  channel count *and* today's bytes, while spec-exact mode keeps the browser's center
  dip on both sides.
- **Stereo (2 channels):** balance curve —
  `pan ≤ 0: x = pan + 1; outL = inL + inR·cos(x·π/2); outR = inR·sin(x·π/2)`
  `pan > 0: x = pan; outL = inL·cos(x·π/2); outR = inR + inL·sin(x·π/2)`
  The general case evaluates `cos(π/2) ≈ 6e-17` at center, which would nudge silent
  samples off zero — so **`pan == 0.0` short-circuits to the input unchanged**. That is
  the contract of Goal 4: a center pan is exactly today's output, byte for byte.
- **More than 2 channels:** the curve is applied to the first two channels; the rest pass
  through unchanged (no spec for >2; today's code passes them through too).
- Arithmetic runs in float64 and the result is cast back to float32 (what the renders
  write). Compensated mono at `pan = 0` is exact by construction: `√2·cos(π/4)` differs
  from 1 by ~1e-16, below the float32 ulp, and `0 × anything = 0`. Uncompensated mono at
  center is `1/√2` per channel by design — that is what the setting turns off, and the
  browser applies the same dip, so playback and bounce still agree.
- The function is settings-free: the caller passes `compensate_mono`. Domain imports only
  numpy (`tests/test_architecture.py`'s inward-deps rule holds).

### 2. Setting: `mono_pan_compensation`

- `ui/settings.py`: `mono_pan_compensation: bool = True` on `AppSettings` and
  `UserSettings`; `SettingsStore.save/load` round-trips it through the existing
  `_stored_bool` lenient parse (a `settings.json` without the key loads as `True`,
  a non-bool value falls back to `True`); `LocalUserSettings` forwards it like
  `playback_quality`.
- Settings page (`templates/settings.html`, Playback card): a checkbox named
  `mono_pan_compensation` (`value="1"`, checked from the setting) under a one-line
  explanation — "Match mono preview loudness when panning".
- `POST /settings` (`app.py:save_settings`) reads
  `mono_pan_compensation: Annotated[str, Form()] = ""` and stores `== "1"` — the exact
  shape of the separation page's `auto_check` (a checked box submits `1`, an unchecked
  one is absent). Known casualty of the house pattern: a form rendered before this
  feature existed would POST without the field and store `False`; only a stale open tab
  is affected, and the page is re-rendered like any other.

### 3. Live playback: `player.js`

- Per lane in `load()`, when `ctx.createStereoPanner` exists: build
  `comp → panner → gain → destination`, where `comp` is a per-lane `GainNode` created
  only for **mono** buffers; it holds `√2` when compensation is on and `1` when off. The
  node a source connects to is `lane.input = comp || panner || gain`. Stereo lanes skip
  `comp` (the balance curve needs no compensation); browsers without a panner keep
  today's `source → gain` chain exactly.
- The √2 lives in its own node **before** the panner, not folded into the volume fader:
  `_applyGains()`'s `lane.gain.gain.value = audible ? m.vol : 0` stays untouched, so the
  fader keeps meaning "user volume", `_debug().gain` keeps meaning what it says, and
  every existing e2e gain assertion stays valid unmodified. Net level at center:
  `√2 × cos(π/4) = 1` — same as today.
- `_mixOf(stem)` entries gain `pan: 0`. `setPan(stem, value)` clamps to `[-1, 1]` like
  `setGain` clamps to `[0, 16]`.
- `_applyGains()` also writes `lane.panner.pan.value = m.pan` when a panner exists.
  Mute/solo keep priority (the gain sits after the panner): a silenced lane is silent
  regardless of pan.
- The player gains `setMonoCompensation(on)`: it stores the flag and writes each lane's
  `comp` node (`√2` for mono lanes when on, `1` otherwise). `waveform.js` calls it from
  `syncPlayerMix()`, which runs at player creation and after every audio load; the flag
  defaults to on, so playback is correct even before the first sync.
- `_debug()` lanes gain `pan` (the panner's value, 0 without one) and `comp` (the comp
  node's value, 1 without one) so the e2e tests can see both.
- A stored pan is re-applied on every `_applyGains()`, so it survives source reloads and
  quality switches without extra plumbing.

### 4. UI state and controls: `waveform.js`

- State: `state.pan[]` of `{stem, pan}` with `pan` an integer in `[-100, 100]`
  (percent-style, like volume). `panOf(stem)` defaults to 0; `setPan(stem, v)` clamps,
  stores, pushes to `player.setPan(stem, v / 100)`, calls `saveMix()`.
- Persistence: `getMix()`/`restoreMix()` gain a `pan` array, validated the same way
  `trim` is (drop entries with non-finite or non-string stems, clamp to range).
- Control: a new row in the lane header — a `range` slider `-100..100` plus a label
  reading `C`, `L42` or `R17`; double-click resets to center (volume's pattern), and
  `syncStemButtons()` keeps input and label in sync like it does for volume and trim.
  Fits: `LANE_H = 100`, four rows with `gap-1`.
- Channel badge: the filename row gains a small chip reading what is actually
  auditioned — in preview quality every lane is a mono downmix, so it reads `mono`; at
  full quality it follows the source: `mono`, `stereo`, or `Nch` above two channels.
  Derivation: `audio_quality === "preview" ? 1 : channels`, from the new `Lane.channels`
  field. The tooltip tells the whole story: "Mono source — pan uses equal-power",
  "Mono preview of a stereo source — full quality pans the stereo image", or
  "Stereo source — pan is a balance control". The header is rebuilt from
  `waveform_data` on every load, so a quality switch updates the badge.
- Payload: the identical "audible lanes → `{stem, gain}`" expression appears twice today
  (`bounceMix` and the region-mixdown dialog). It becomes one `buildMix()` helper
  returning `{stem, gain, pan}` for every audible lane — pan rides along even when it is 0.
- `syncPlayerMix()` additionally pushes `pan` and the compensation flag.

### 5. Server renders: `waveform_routes.py`

- `waveform_data` gains two fields: `WaveformData.mono_pan_compensation` mirrors the
  stored setting (the client's one-time read), and `Lane.channels: int = 1` carries the
  source file's channel count from a header-only `soundfile.info` read, guarded with a
  fallback of 1. `applyData` stores the flag as `state.monoPanComp`.
- `StemMix` gains `pan: float = Field(0.0, ge=-1, le=1)`. Both `BounceRequest` and
  `RegionMixRequest` carry `list[StemMix]`, so both endpoints gain pan from one change.
  `pan > 1` or `< -1` is a 422 from the existing Pydantic validation.
- Both `bounce_mix` and `mixdown_region` change one line each:
  `data * gain` → `apply_pan(data, pan, compensate_mono=settings.mono_pan_compensation) * gain`
  (`apply_pan` applies compensation only for mono input). Settings come from
  `container.user_settings.load(LOCAL_USER)` — the same read `waveform_data` does.
- Ordering: pan first, then gain (a scalar, so they commute); channel padding
  (`np.repeat` to `out_ch`), length padding, summation and the >1.0 peak normalize are
  untouched. `gain_map` filtering (`gain != 0.0`) still decides which stems are included;
  pan does not mute.
- Existing helper `gain_map = {m.stem: m.gain …}` becomes a map of the whole `StemMix`
  (or `(gain, pan)` tuples) so pan travels with the gain.

### 6. Errors and edge cases

- Pan out of range → 422 (Pydantic), surfaced by the existing `api()` error path.
- Mono and stereo stems in one mix: each is panned by its own curve, then summed — the
  existing `out_ch` padding handles the mixed channel counts.
- Hard-panned compensated mono reaches √2 ≈ +3 dB on one side; live playback has no
  limiter today (volume already goes to 150%), and both renders peak-normalize above
  1.0. No new failure mode.
- Browsers without `StereoPannerNode`: pan control is still shown and stored, playback
  simply ignores it (renders still apply it). Acceptable: the API is universal since
  Safari 14.1 / Chrome 55.

### 7. Testing

Python (pytest, TDD — each written and watched to fail before implementation):

- Domain (`tests/test_signal.py`): pan 0 identity — stereo unchanged exactly (including
  a silent channel and >2-channel tails), compensated mono unchanged and still mono,
  uncompensated mono still mono and scaled by 1/√2; mono at a non-zero pan expands to
  two channels and follows the equal-power gains (checked at −0.5 with and without
  compensation); hard-left stereo gives `(inL+inR, 0)` exactly, hard-right stereo puts
  everything right (left residue < 1e-6, as `cos(π/2)` demands); hard-left compensated
  mono gives `(√2, 0)`; pan outside `[-1, 1]` clamps; >2-channel tail passes through;
  output dtype is float32.
- Settings (`tests/test_settings.py`): default on, round-trip off, legacy file without
  the key → True, non-bool stored value → True, page checkbox renders checked and
  saves both ways, `LocalUserSettings` forwards the field.
- Routes (`tests/test_waveform_routes.py`): `waveform_data` exposes the flag (both
  values) and per-lane `channels` (real stereo file → 2, unreadable legacy stub → 1
  fallback); bounce with `pan=-1` puts a mono source entirely in the left channel;
  flag off → center mono is 1/√2, flag on → unity; a stereo stem hard right stays
  stereo; a mixed mono+stereo mix renders; `pan=1.5` → 422; a `pan=0` bounce and a
  `pan=0` region mixdown are byte-identical to the no-pan output.

JavaScript has no unit harness, but the Playwright suite already drives the mixer:
`tests/e2e/test_mix.py` asserts mute/solo/volume through `window.waveformApp` and
`player._debug()`. It grows pan coverage: slider ↔ panner value, the `C`/`L42`/`R17`
label, persistence across reload, corrupt storage falling back to center (and legacy
storage without a pan array), `setMonoCompensation` flipping the comp node, the channel
badge under preview and full quality, and the bounce request body carrying `pan`. The
`_debug()` lanes gain `pan` and `comp` fields to make that possible. A short manual
listening pass remains — automation cannot hear the pan — recorded in the plan's final
task.

## Risks

- **Curve divergence** between browser and numpy is the whole risk of this feature; it is
  contained by copying the spec's formulas into both sides and pinning them with the same
  test vectors (center, ±0.5, hard pan) on the Python side, plus the manual pass on the
  browser side.
- **The √2 compensation is a deviation from the spec**, deliberately, and is what the
  `mono_pan_compensation` setting exists to make reversible. If preview and full quality
  ever disagree audibly, the setting's plumbing (Sections 2-3) is where to look.
- **No JS unit tests** would leave `player.js`/`waveform.js` regressions to the manual
  pass alone; the Playwright e2e (Section 7) is the mitigation, plus keeping the JS delta
  mechanical: one graph extension, one state array, one badge, one payload helper. The
  listening pass still covers what e2e cannot — actual audibility.
- **Mono preview ≠ stereo full per-pan position**: equal-power (mono) and balance
  (stereo) curves have different intermediate shapes — identical at center and at the
  extremes, different halfway. This is inherent to the spec's two curves and is accepted;
  the compensation only fixes the center-level mismatch.

## Sequence (for the implementation plan)

1. Domain `apply_pan` with its tests.
2. The `mono_pan_compensation` setting: model, store, page, save route, exposed through
   `waveform_data` (the `_Quality` test fake gains the field in the same change).
3. `Lane.channels` in `waveform_data`.
4. `StemMix.pan` in the project bounce.
5. `StemMix.pan` in the region mixdown.
6. `player.js`: panner, comp node, `setPan`/`setMonoCompensation`, `_debug` fields.
7. `waveform.js`: pan state, slider, persistence, player sync.
8. The mono/stereo channel badge.
9. `buildMix()` so both render payloads carry pan.
10. Full suites (pytest, ruff, mypy, Playwright) and the manual listening pass.
