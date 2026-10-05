# Pitch correction in the warp flow — design

Date: 2026-10-05
Status: approved in conversation, awaiting written-spec review

## Goal

Let a user shift the pitch of a take by whole semitones plus fine tuning in cents,
as part of the existing tempo-warp flow. Pitch can be combined with a tempo warp or
applied alone (tempo unchanged).

Related but separate sub-project (own spec): stem removal from stereo mixdowns.

## Decisions taken

- **Scope:** one take-wide shift applied to every track, so the band stays in tune
  with itself. No per-track offsets.
- **Flow:** lives inside warp (CLI `tempo warp`, `WarpTake`, `TimeStretcher` port,
  UI warp form). No separate pitch feature.
- **Pitch-only is allowed:** tempo is left unchanged.
- **Naming:** the pitch is encoded in the output filename.
- **Metadata:** a sidecar record is written next to each output, behind a port, so
  the cloud setup can replace the JSON file with a database table.
- Originals are never modified (unchanged from warp today).

## Design

### 1. Domain (pure, no I/O)

- `Pitch` value object: `semitones: int`, `cents: int`.
  - Range: semitones -12..+12, cents -50..+50; out-of-range raises `AudioWorkflowError`.
  - `total_semitones -> float` = `semitones + cents / 100` (what Rubber Band takes).
  - `label -> str`, e.g. `+2st+15c`, `-1st-30c`, `+0st+20c`. Zero pitch has no label.
  - `Pitch.NONE` is the zero shift.
- `WarpedName`: `format` and `parse` for `<stem>[_<bpm>bpm][_<pitch label>]`.
  - Single source of truth. Replaces `_WARPED_STEM_RE` (`ui/projects.py`) and
    `parse_warped_name`, `warped_file_for`, `tempo_groups` matching
    (`ui/waveform_routes.py`).
  - Pitch-only: `kick_+2st+15c`. Legacy names without a pitch part keep parsing.
  - A stem that itself contains `_120bpm` or a pitch-like suffix must not confuse
    the parser; the parser anchors on the end of the name.

### 2. Port and adapter

- `TimeStretcher.stretch(clip, time_map, linked_stereo, pitch)`.
- `RubberbandStretcher` appends `--pitch <total_semitones>` when pitch is non-zero.
- Pitch-only uses an identity time map (anchors `0 0` and `n n`, target duration
  equal to source duration) so there is one code path. Implementation must verify
  that rubberband-r3 accepts an identity map; if not, skip `--timemap`/`-D` in that
  case only.
- `WarpRecord` dataclass: source stem, target bpm (`float | None` for original
  tempo), `Pitch`, creation time.
- `WarpRecordStore` port in `application/ports.py`: `save(record, audio_path)` and
  `load(audio_path)`.
- `JsonWarpRecordStore` adapter writes `<name>.json` beside the wav (same pattern as
  the regions sidecar). A database adapter can implement the same port later with no
  use-case changes.

### 3. Use case, CLI, UI

- `WarpTake.execute` gains `pitch: Pitch` and `keep_tempo: bool`. Defaults keep
  current behaviour.
- CLI `tempo warp`: `--semitones`, `--cents`, `--keep-tempo`. `--bpm` combined with
  `--keep-tempo` is an error.
- UI warp form: semitone and cents inputs and a "Keep original tempo" checkbox.
  Pitch-only outputs appear in an "Original tempo" group (`TempoGroup.bpm` is already
  `float | None`). Same-BPM outputs with different pitch are separate groups.
- Wiring in `cli/container.py` (re-exported by `ui/container.py`).

### 4. Known risks

- `Project.warped_stems()` lists every file in `warped/`, so sidecar `.json` files
  would appear as stems. It must filter by audio extension. Check other callers of
  `warped_stems` (`ui/app.py`, `ui/waveform_routes.py`, export) for the same
  assumption.
- Tempo grouping tolerance currently looks at BPM only; it must also key on pitch.
- Export and region features read warped files by name; they must go through
  `WarpedName`.

### 5. Testing

- Unit: `Pitch` validation, label and total_semitones; `WarpedName` round-trips
  (BPM only, BPM + pitch, pitch only, legacy, awkward stem names);
  `JsonWarpRecordStore` save and load.
- Adapter: fake-subprocess test asserting rubberband arguments for tempo-only,
  tempo + pitch, and pitch-only.
- Application: `WarpTake` with pitch and with `keep_tempo`, using fake ports.
- UI: warp form posts pitch and writes the expected file and record; sidecars do
  not show up as stems.
- e2e (Playwright): warp with pitch; pitch-only warp.
- mypy --strict clean; no `dict[str, ...]` (use dataclasses or TypedDict).
