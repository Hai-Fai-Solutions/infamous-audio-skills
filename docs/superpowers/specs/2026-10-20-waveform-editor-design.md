# Waveform Editor — waveform lanes, regions, region export (sub-project 5)

**Date:** 2026-10-20 · **Branch:** `design/waveform-editor` (from `design/rust-rewrite`) · **Status:** implemented; see the review (`docs/superpowers/reviews/2026-10-20-subproject-5-waveform-editor-review.md`, 2026-10-23)
**Depends on:** sub-project 3 (`ui-kit`, merged), sub-project 4 (app shell, `feat/app-shell`, **must be
merged before this plan starts**)
**Plan:** [`plans/2026-10-20-waveform-editor/`](../plans/2026-10-20-waveform-editor/README.md)

## Goal

Milestone M2 "Edit it", first half: see every stem as a waveform, mark named sections (regions), jump
to them, loop them for practice, and export a region as a mixdown or as stems — optionally repeated N
times as a practice track. Regions are markers over the timeline; the audio itself is never edited.

## Scope

In: the Editor tab (time ruler, region bar, one waveform lane per stem, playhead, own zoom and scroll);
region create/rename/recolour/move/resize/delete with undo; free loop on the ruler; region loop;
region export (mixdown, stems, repetitions); peak files in `cache/` with backfill; `project.json`
format version 2; legacy import of old regions; a `TextField` in ui-kit; stem rename (follow-up F7 of
sub-project 4, stem part only).

Out (named so nobody builds them by accident):

- **Audio editing** — clips, cuts, trims, fades, moving audio on the timeline.
- **Beat grid, snapping to beats, warped source** — sub-project 6. Regions are stored in frames so
  they stay valid when a tempo map arrives.
- Markers (cue chunks) embedded in exported WAVs — follow-up, most useful with a beat grid.
- Per-region mute/solo or mix snapshots; region playlists.
- Sample-level zoom (closer than one peak bucket per pixel).
- Region control over MCP (overview D9).
- The vertical meter deferred here by the ui-kit spec (D1) — nothing in this sub-project needs it;
  deferred again.
- Hiding or folding individual lanes.
- Input-slot UI and polarity switch (the rest of F7).

## Decisions

| # | Decision | Rationale |
|---|---|---|
| W1 | **Use: practise and listen, mark and export.** No audio editing | Chosen by the user; keeps the engine untouched |
| W2 | **Regions are stored in project frames**, not beats. A beat grid and snapping are added by sub-project 6 on top | Tempo (6) comes after this sub-project; time does not move when a tempo map appears |
| W3 | **Region export: mixdown or stems, with repetitions 1–16.** Markers and the warped source are not in v1 | Chosen by the user; `RenderMix` already takes a frame range |
| W4 | **A region's stem set selects stems for export only.** Playback always follows the mixer | Chosen by the user; same as the old app; no engine change |
| W5 | **Bottom area with two tabs: Editor and Rack.** The editor zooms and scrolls on its own, independent of the mixer | Chosen by the user (layout option C). Opening a stem's effects (M ▾) switches to the Rack tab |
| W6 | **One transport loop.** A region's loop button sends the existing `SetLoop(Some(span))` (saved and undoable since sub-project 4); a free loop can still be dragged on the ruler | Chosen by the user; no engine change, no new command |
| W7 | **Peaks are a persisted multi-resolution file per cache entry** (`cache/<key>.peaks`). **One peaks job per cache entry** is started whenever a stem becomes ready (after an import, a prepare, an open); it loads the file, or builds it from the cache entry when it is missing or damaged | Opening a project shows waveforms at once without reading the decoded audio (≈115 MB per 5-minute stereo stem) |
| W8 | **Generic timeline views live in ui-kit** (`Viewport`, `Waveform`, `Ruler`, `RegionBar`, `Playhead`); they know frames and slices, never domain types | ui-kit's role (reuse in plugin editors); headless testable; ui-kit spec deferred waveform display to here |
| W9 | **Regions may overlap.** Sorted by start, then id | Old app allowed it ("verse" and "first line of the verse") |
| W10 | **An empty stem set means all stems** | A new region exports everything without ticking boxes |
| W11 | **Every region change is a `Command` with undo** (sub-project 4 S2: undo = `Project` snapshots). A drag is one gesture = one undo step | Same path as the mixer |
| W12 | **All lanes are always shown**, scrolling vertically; one lane height for all lanes (compact/normal/tall or drag a lane's bottom edge). Viewport and lane height are view state, never saved or undone | Chosen by the user (A plus B); avoids a "hidden" state that could be mistaken for mute |
| W13 | **ui-kit gets a `TextField`** wrapping Vizia's `Textbox` with theme tokens and a commit (Enter, focus loss) / cancel (Esc) model. It is used for region names and stem names | Region names need text entry (ui-kit U16 had none); stem rename (F7) is then one command |
| W14 | **Stereo is folded to one waveform by min of mins and max of maxes**, not by mean | A mean can cancel out-of-phase channels and show silence that is audible |

## 1. Pieces

| Crate | New or changed |
|---|---|
| `domain` | `RegionId`, `Region`, `RegionColour`, region rules on `Project`, `next_region_id` |
| `dsp` | `PeakPyramid::build(interleaved, channels)` — pure, no allocation beyond the result |
| `application` | region commands, `CancelGesture`, `PeakStore` port and the peaks job, `ExportRegion` job, offline render with a loop, `ProjectRepository::export_path`, `Event::PeaksReady`/`PeaksFailed`, `Event::RegionsChanged`; legacy plan carries regions |
| `dsp` (also) | `FinalizeMode::Unity` (gain 1, for stem exports) |
| `adapters/engine` | the offline render honours a loop region (the voices already take one) |
| `adapters/audio-files` | peak file writer and reader (implements `PeakStore`) |
| `adapters/storage` | DTO v2 (`regions`, `next_region_id`), v1 read |
| `adapters/legacy-import` | old `regions.json` → regions or report lines |
| `ui-kit` | `Viewport`, `Waveform`, `Ruler`, `RegionBar`, `Playhead`, `TextField` |
| `apps/desktop` | bottom-area tabs, Editor tab, region strip, region export dialog, editable stem names |

The dependency rules of the architecture overview are unchanged: ui-kit depends on no crate of ours;
the desktop app maps domain values to ui-kit inputs.

## 2. Domain

```rust
pub struct RegionId(pub u32);

pub struct Region {
    pub id: RegionId,
    pub name: RegionName,        // 1–64 chars after trimming
    pub colour: RegionColour,    // index 0..8 into a fixed palette (theme tokens)
    pub start: FrameCount,       // inclusive
    pub end: FrameCount,         // exclusive, end > start
    pub looping: bool,           // export default: repetitions offered and preset to 4
    pub stems: BTreeSet<StemId>, // ticked for export; empty = all stems (W10)
}
```

Rules, checked in the domain (a failed rule changes nothing):

- `end > start`; at most 256 regions; `start` may be anywhere ≥ 0.
- On **create, move and resize**, `end ≤ project length` (longest *prepared* stem; with no prepared
  stem, any length is accepted). Existing regions are never clipped automatically (see section 7).
- `next_region_id` only grows during a session, like the stem and slot counters
  (`Project::keep_ids_above` covers it).
- Default name `Region N` with N = the new id; default colour = id mod 8.
- Removing a stem removes it from every region's set; Undo restores both (snapshot undo).
- Stem names follow the same rule as region names: 1–64 chars after trimming.

## 3. Commands and events

| Command | Effect | Undo |
|---|---|---|
| `AddRegion { start, end }` | new region, selected | yes |
| `RenameRegion { id, name }` | | yes |
| `SetRegionColour { id, colour }` | | yes |
| `SetRegionLooping { id, looping }` | | yes |
| `SetRegionStems { id, stems }` | | yes |
| `MoveRegion { id, start }` | keeps the length | yes, gesture |
| `ResizeRegion { id, start, end }` | | yes, gesture |
| `RemoveRegion { id }` | | yes |
| `SetLoop(Some(span))` (exists) | the region's ⟲ button | yes (sub-project 4) |
| `RenameStem { stem, name }` (exists) | now also checks the name rule | yes |
| `CancelGesture` | restores the project from before the open gesture | no step |
| `ExportRegion { id, kind: Mixdown \| Stems, repetitions: 1..=16 }` | starts a job | no |

Drags use the existing `BeginGesture … EndGesture`; Esc during a drag sends `CancelGesture`: the project from before the gesture is restored and no undo step is recorded.

Events: `RegionsChanged(Vec<Region>)` (the model rebuilds the region bar), `PeaksReady { key, peaks }`,
`PeaksFailed { key, reason }` — keyed by `CacheKey`, so an undo that brings a stem back finds its
peaks again, and the existing job events for the export.

The region selection and the viewport are UI state in the desktop `AppModel`, not in the session.

## 4. Peaks

**File `cache/<key>.peaks`** (little-endian):

| Field | Type |
|---|---|
| magic | `b"IAPK"` |
| version | u16 = 1 |
| channels | u16 (peaks are already folded, W14; kept for checks) |
| frames | u64 |
| base bucket | u32 = 128 frames |
| levels | u16; level *n* has bucket `128 · 4ⁿ`, up to the level with ≤ 1 bucket |
| data | per level, `ceil(frames / bucket)` pairs of i16 `(min, max)` |

A 5-minute stem at 48 kHz is about 600 KB. The file is written to a temp name and renamed. A missing
file, wrong magic, unknown version, or a length that does not match the header is treated as
**missing** and rebuilt — never an error dialog.

**Flow:**

```
stem ready (import / prepare / open) ── peaks job: PeakStore::peaks(cache_dir, key)
      └─ file valid? load it : read cache/<key> → PeakBuilder → write cache/<key>.peaks ── Event::PeaksReady
pump (30 Hz) ── events → AppModel ── Editor redraws that lane
```

`PeakStore::peaks` returns an owned `PeakPyramid`; the peaks job wraps it in the
`Arc<PeakPyramid>` that `Event::PeaksReady` hands to the UI, so the UI reads it without
locks or copies. *(Reconciled by the sub-project 5 review, round 6: the port is named
`peaks`, not `load`, and returns the owned pyramid — the no-locks-no-copies intent above is
what holds.)* Peak building
runs only on job threads; nothing touches the audio thread.

## 5. ui-kit views

All generic: frame numbers, slices of `(i16, i16)`, colours from theme tokens; no domain types.

- **`Viewport`** — `start: u64`, `frames_per_px: f64` clamped to `[128, fit]`; `zoom_at(px, factor)`
  keeps the frame under the pointer fixed; `scroll(px)`; `fit(total_frames, width)`; pure and unit
  tested.
- **`Waveform`** — draws only the visible columns from the coarsest level whose bucket ≤
  `frames_per_px`; empty/"preparing…"/"no waveform" states. Target: < 2 ms per redraw for 8 lanes at
  1920 px (measured in a bench, not asserted in CI).
- **`Ruler`** — `M:SS.mmm` labels with a tick step from {10 ms … 10 min} so labels never overlap;
  shows the loop range.
- **`RegionBar`** — coloured spans with names; hit test returns body, left edge, right edge (6 px) or
  empty; overlapping spans stack in rows (max 3 visible rows, then "+N").
- **`Playhead`** — vertical line from the pump's position.
- **`TextField`** — single line, max length, commit on Enter or focus loss, cancel on Esc; keyboard
  shortcuts of the app are suspended while it has focus.

## 6. Editor tab

```
┌ [Editor] [Rack] ─────────────── zoom − + Fit · Follow ☑ · lanes S M L ┐
│ ruler       0:00      0:30      1:00     [loop░░░░]                     │
│ regions        [Verse 1    ][Chorus      ]                              │
│ drums   ▁▃▇▅▃▁▃▇▅▃▁▃▇▅▃▁▃▇▅                                              │
│ bass    ▂▃▄▃▂▃▄▃▂▃▄▃▂▃▄▃▂                                                │
│ …       (lanes scroll vertically)                                       │
├ region: [Chorus     ] ● colour  ⟲ loop  stems ☑☑☐  Export…  🗑          ┤
└──────────────────────────────────────────────────────────────────────────┘
```

| Where | Gesture | Result |
|---|---|---|
| ruler | click | seek |
| ruler | drag | free loop range |
| region bar | drag on empty space | `AddRegion` |
| region bar | drag body / edge | `MoveRegion` / `ResizeRegion` (gesture); Esc cancels |
| region bar | click | select and seek to start |
| region bar | double-click a region | `SetLoop(Some(span))` (the region strip's ⟲ does the same) |
| waveform | click | seek |
| timeline area | wheel / Shift+wheel | horizontal / vertical scroll |
| timeline area | Ctrl/Cmd+wheel | zoom around the pointer |
| lane header | double-click name | `TextField` → `RenameStem` |
| region strip | name field, colour, loop, stems, Export…, delete | the matching command |
| export dialog | kind (Mixdown \| Stems), repetitions 1–16, file format | the export runs with these; mode, loudness target and ceiling stay the export settings' |
| keyboard | Delete with a region selected | `RemoveRegion` |

Lane headers dim when the stem is not audible. **Follow**: when the playhead leaves the view, the view
pages so the playhead is at the left edge. The mixer strip names become editable the same way.

*(Reconciled by the sub-project 5 review, round 12: the wheel rows above said "anywhere",
but the implemented behaviour is the **timeline area** — only the lanes area handles
`MouseScroll`; a wheel over the ruler, the region bar, the editor header or the blank
space below a short lane list does nothing. A panel-level fallback for unconsumed wheels is
a possible follow-up, but a wheel over the region strip's own controls must never become a
timeline scroll, so such a fallback needs a target allow-list rather than a blanket panel
handler.)*

## 7. Region export

`ExportRegion` reuses the export job of sub-project 4 (graph snapshot with live plugin state, render
on a worker thread):

- **Mixdown**: master chain with limiter, frames `start..end`, repeated N times.
- **Stems**: one file per stem in the set (empty = all), each through its own chain and fader, no
  master section and no finalise gain (`FinalizeMode::Unity`), so the files line up when stacked.
- **Repetitions**: the range is rendered N times in one continuous render, so effect tails carry
  across the joins like a played loop.
- Names: `exports/<project>-<region-slug>.wav` or `…-<region-slug>-<stem-slug>.wav`; an existing file
  gets `-2`, `-3`, … instead of being overwritten (`ProjectRepository::export_path`). The finalise
  mode — and, for the mixdown, the loudness target and the ceiling — = the export settings (32-bit
  float or 24-bit PCM WAV). The file format starts on the export settings' one too, and the dialog
  may override it for the single export (§6's dialog row; amended round 13, which also corrected
  the plan's citation of §6 for it).
- The repetitions use the offline engine's loop: the render runs from `start` for N × length frames
  with the loop set to the region.
- The part of a region beyond the current project length renders as silence.

## 8. Storage and legacy import

**`project.json` v2**: adds `regions: [{id, name, colour, start, end, looping, stems}]` and
`next_region_id`. Reading v1 yields no regions; writing always writes v2; an older build refuses v2
with its existing "newer format" error. A region that breaks a rule on load (end ≤ start, duplicate id,
counter not above the ids) makes the file damaged, as for stems.

**Legacy import** (each mapping verified against the v0.11.0 sources before coding, as Task 22 of
sub-project 4 did): old `regions.json` entries carry `start_beat`, `end_beat`, optional
`anchor_start_seconds`/`anchor_end_seconds` and `beats_fingerprint`; `beats.json` carries the beat
times. In order:

1. `beats.json` readable with at least 2 beats → interpolate the beat positions (as
   `beat_position_seconds` did; the beats are what a region is defined on);
2. else anchor seconds present → use them;
3. else the region is left behind with the reason "no tempo data".

A region's `stems` holds old **file names** (`drums.wav`); they are matched to the files the import
carries over, and the stem ids are filled in as each import job lands.

Colours map to the nearest palette entry; an unknown stem file is
dropped from the set with a report line; `loop` → `looping`. `regions.json` leaves the "left behind"
list; `beats.json` stays there with the reason "tempo arrives with sub-project 6; regions were
converted to seconds".

## 9. Failure behaviour

| Situation | Behaviour |
|---|---|
| Peak file missing, damaged or of another version | rebuilt in the background; lane shows "preparing…" |
| Peak file cannot be written (disk full) | the waveform is shown from memory, a warning is logged, the file is rebuilt next time |
| Peak job fails (cache entry missing or unreadable) | lane shows "no waveform"; playback and regions unaffected |
| Region beyond the project length (a stem was removed) | kept, drawn dimmed (Vizia CSS has no pattern fill); export renders silence there |
| Export target not writable | job fails with the path; temp file removed, nothing half-written |
| Invalid region command (end ≤ start, unknown id, too many) | typed error, project unchanged, no undo step |
| Old project region without tempo data | listed in the import report, the rest imports |

## 10. Testing

Test-first everywhere.

| Area | Tests |
|---|---|
| domain | region rules, overlap allowed, counter after undo, stem removal from sets, name rules |
| dsp | pyramid against brute-force min/max on random input, stereo fold (out-of-phase input is not silent), empty and odd lengths, level count |
| application | every command and its undo, a move gesture = one step, cancelled gesture = no step, region export through the fakes, peaks job after import/prepare/open, `PeaksReady`/`PeaksFailed`, `CancelGesture` |
| audio-files | peak file round trip, damaged/short/other-version files read as missing, atomic write |
| storage | v1 read, v2 round trip, damaged region data refused |
| legacy-import | the three conversion paths; a golden test from a real v0.11.0 project's `regions.json` and `beats.json` |
| ui-kit | viewport math (zoom at point, fit, clamps), level choice, ruler tick steps, region hit testing and row stacking, `TextField` commit/cancel — headless |
| desktop | headless walk: import → add region → rename → move → loop → export with repetitions → save → reopen; window smoke test opens the Editor tab |

## 11. Follow-ups

| # | Follow-up | Why not now |
|---|---|---|
| G1 | Beat grid and snapping | sub-project 6 |
| G2 | Cue markers in exported WAVs | most useful with G1 |
| G3 | Sample-level zoom | reads decoded audio, not peaks |
| G4 | Region control over MCP | overview D9 |
| G5 | Vertical meter | nothing needs it yet (ui-kit D1) |
| G6 | Input-slot UI, polarity switch | rest of app-shell F7 |
