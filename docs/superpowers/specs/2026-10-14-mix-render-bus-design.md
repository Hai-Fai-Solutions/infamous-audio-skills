# Mix Render Bus Design — configurable loudness/peak finalization

**Date:** 2026-10-14 · **Branch:** `fix/hot-mixdown-render` · **Status:** decided

## Problem (measured, not guessed)

Every mix render (project `bounce_mix`, region `mixdown_region`) was retro-scaled so the
file's sample peak lands at exactly `0.9999`:

- All 8 existing bounces of project `tes` sit at −0.0009 dBFS with intersample peaks of
  +0.006…+0.06 dBrtp → every DAW with ISP detection flags the files as clipping.
- Cause: per-stem Normalize raises each stem to −23 LUFS (peaks to −1 dBFS); five such
  stems sum to ≈ +3.9 dBFS; the render bus then squeezes the whole mix down to full scale.
- The webui audition of the identical sum was proven bit-equivalent to the backend model
  (browser `OfflineAudioContext` over the real player graph matched to 6 decimals, pans
  included) and actually clips *harder* at the DAC — the backend does not miscalculate;
  the render-bus policy was the defect.

## Decision

A global user setting, `mix_render_mode`, selects the render-bus policy:

| Mode | Behavior |
|---|---|
| `"loudness"` (default) | Gain the summed bus to `normalize_target_lufs` (−23.0 LUFS default), then true-peak-limit down to `normalize_peak_ceiling_db` (−1.0 dBFS default). Every bounce lands at the same perceived loudness. |
| `"peak"` | Down-only: scale the bus so its **true peak** fits under the ceiling. Mix level preserved; never boosted. |

Both modes finalize with a **true-peak** (4× oversampled, ITU-R BS.1770-style) limiter, so
renders keep the advertised headroom and no longer trip intersample-clipping warnings.

## Semantics pinned by this design

- True peak is measured on the *final* bus, after any gain and after `loop_count` tiling.
- Loudness gain is skipped when integrated loudness is unmeasurable (`lufs is None`: silent,
  or shorter than ~400 ms of gating blocks) — such renders are delivered as summed, still
  true-peak-limited.
- The limiter only ever turns down; under-ceiling mixes pass through bit-identically in
  `peak` mode.
- Settings reuse the existing `normalize_target_lufs` / `normalize_peak_ceiling_db` values
  and ranges; no new numeric settings.
- Domain-layer rule holds: no `json`/IO imports in `domain/` (architecture test).

## Key numbers from the investigation

- `tes` normalized sum: peak +3.905 dBFS, −15.84 LUFS; browser graph peak 1.567621 vs
  backend model 1.567621; panned variant: 9292 over-ceiling samples in both.
- 10 ms DC fixtures used by route tests measure `lufs=None` → new default leaves them
  bit-identical (existing pan assertions survive).
