# Pitch correction in the warp flow Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let `tempo warp` (CLI and UI) shift a whole take's pitch by semitones plus cents, with or without a tempo change.

**Architecture:** Pure `Pitch` and `WarpedName` in `domain/`; `TimeStretcher` gains a `pitch` argument (Rubber Band `--pitch`); a `WarpRecordStore` port with a JSON-sidecar adapter records every warp; `WarpTake` gains `pitch` and `keep_tempo`. UI and CLI parse names only through `WarpedName`.

**Tech Stack:** Python 3.11, rubberband-r3 CLI, FastAPI + HTMX/Jinja, Typer, pytest, Playwright, mypy `--strict`, ruff.

**Spec:** `docs/superpowers/specs/2026-10-05-pitch-correction-design.md`

**Branch:** create `feat/pitch-correction` from the current branch (the spec commit `ac4ec88` is on `fix/e2e-suite`). `main` rejects direct commits; commits are conventional (commitizen).

## Global Constraints

- Pitch range: semitones -12..+12, cents -50..+50, both integers; out of range raises `AudioWorkflowError`.
- `total_semitones = semitones + cents / 100`.
- Pitch label format: `{semitones:+d}st{cents:+d}c` (e.g. `+2st+15c`, `-1st-30c`, `+0st+20c`); zero pitch has an empty label.
- Warped stem name (without extension): `<stem>[_<bpm:g>bpm][_<pitch label>]`; legacy `<stem>_<bpm>bpm` keeps parsing.
- Sidecar: `<warped file name>.json` next to the audio, e.g. `kick_120bpm.wav.json`.
- Pitch-only uses an identity time map; if rubberband-r3 rejects it, skip `--timemap` and `-D` in that case only.
- No `dict[str, ...]`; use dataclasses or `TypedDict`. `domain/` and `application/` import no `json`, `soundfile`, `subprocess` (enforced by `tests/test_architecture.py`).
- `mypy --strict`, ruff and the existing unit and e2e suites stay green. Defaults (no pitch flags) behave exactly as today.

## Review Focus

Failure modes the spec implies but no main test covers; each has a pinning test in the named task.

1. A source stem that contains `bpm` or looks like a name part (`take_120bpm_final`) must round-trip through `WarpedName` unchanged (Task 1).
2. `--semitones 0 --cents 0` is identical to no pitch: same filename, no `--pitch` argument (Tasks 1, 2).
3. Mixed signs (`+2st-30c`) give total 1.7 and parse back with both signs (Task 1).
4. `--keep-tempo` together with `--bpm`, or with zero pitch, is rejected with a clear error instead of silently copying audio (Task 4).
5. Sidecar `.json` files never appear as stems, downloads, exports or waveform sources, and are deleted with their audio (Task 5).

---

### Task 1: `Pitch`, `WarpedName`, identity time map

**Files:**
- Create: `src/infamous_audio/domain/pitch.py`
- Modify: `src/infamous_audio/domain/time_map.py` (add `identity_time_map`)
- Test: `tests/test_pitch.py`, `tests/test_time_map.py` (add to existing if present, else create)

**Interfaces:**
- Produces:
  - `@dataclass(frozen=True) class Pitch: semitones: int = 0; cents: int = 0` with `__post_init__` validation, `total_semitones: float` (property), `label: str` (property), `is_zero: bool` (property), class attribute `Pitch.NONE`.
  - `@dataclass(frozen=True) class WarpedName: stem: str; bpm: float | None; pitch: Pitch` with `format(self) -> str` and `@staticmethod parse(name: str) -> WarpedName | None` (`name` is the file stem without extension; returns `None` when it has neither a BPM nor a pitch part).
  - `identity_time_map(sample_rate: int, frames: int) -> TimeMap` in `domain/time_map.py`.

- [ ] **Step 1: Write failing tests** in `tests/test_pitch.py`:
  - `test_total_semitones_mixed_signs`: `Pitch(2, -30).total_semitones == pytest.approx(1.7)`.
  - `test_label`: `Pitch(2, 15).label == "+2st+15c"`, `Pitch(-1, -30).label == "-1st-30c"`, `Pitch(0, 20).label == "+0st+20c"`, `Pitch.NONE.label == ""`.
  - `test_out_of_range_rejected`: `Pitch(13, 0)`, `Pitch(0, 51)` raise `AudioWorkflowError`.
  - `test_format_parse_round_trip` parametrised over `WarpedName("kick", 120.0, Pitch.NONE)` → `kick_120bpm`; `("kick", 97.5, Pitch(2, 15))` → `kick_97.5bpm_+2st+15c`; `("kick", None, Pitch(-1, 0))` → `kick_-1st+0c`; `("take_120bpm_final", 100.0, Pitch.NONE)` → `take_120bpm_final_100bpm`. Assert `format()` equals the string and `WarpedName.parse(string) == original`.
  - `test_parse_plain_name_is_none`: `WarpedName.parse("drums") is None`.
  - In the time-map test file: `identity_time_map(48000, 96000)` has anchors `((0, 0), (96000, 96000))`, `target_duration == 2.0`, both ratios `1.0`, `first_beat == 0.0`.
- [ ] **Step 2: Run** `uv run pytest tests/test_pitch.py tests/test_time_map.py -v`. Expected: FAIL (import errors).
- [ ] **Step 3: Implement** `domain/pitch.py` and `identity_time_map`. `parse` anchors two regexes on the end of the name: pitch `_(?P<st>[+-]\d+)st(?P<c>[+-]\d+)c$`, then `_(?P<bpm>\d+(?:\.\d+)?)bpm$` on what remains. An out-of-range parsed pitch makes `parse` return `None`.
- [ ] **Step 4: Run** the same command. Expected: PASS. Then `mise run typecheck`.
- [ ] **Step 5: Commit** `feat(domain): add Pitch and WarpedName value objects`.

### Task 2: Stretcher port and Rubber Band adapter take a pitch

**Files:**
- Modify: `src/infamous_audio/application/ports.py:78-79`, `src/infamous_audio/adapters/stretching/rubberband.py:21-43`, `tests/test_application.py:102-104` (the `_Stretcher` fake gets the new parameter)
- Test: `tests/test_rubberband.py` (create)

**Interfaces:**
- Consumes: `Pitch` (Task 1).
- Produces: `TimeStretcher.stretch(self, clip: AudioClip, time_map: TimeMap, linked_stereo: bool, pitch: Pitch = Pitch.NONE) -> AudioClip`.

- [ ] **Step 1: Write failing tests** in `tests/test_rubberband.py`, patching `RubberbandStretcher._run` and `shutil.which` to capture the command (the patched `_run` writes a valid wav to the last argument so `sf.read` works, or patches `sf.read` too):
  - `test_no_pitch_has_no_pitch_argument`: command lacks `--pitch`.
  - `test_pitch_passes_total_semitones`: `Pitch(2, 15)` yields `--pitch` followed by `2.15`.
  - `test_zero_pitch_equals_no_pitch`: `Pitch(0, 0)` lacks `--pitch`.
- [ ] **Step 2: Run** `uv run pytest tests/test_rubberband.py -v`. Expected: FAIL.
- [ ] **Step 3: Implement** the new parameter in the port and adapter (`["--pitch", f"{pitch.total_semitones:g}"]` only when `not pitch.is_zero`).
- [ ] **Step 4: Run** `uv run pytest tests/test_rubberband.py tests/test_application.py -v`. Expected: PASS.
- [ ] **Step 5: Manual check (needs rubberband-r3 installed):** write a 2 s sine wav, run the adapter with `identity_time_map` and `Pitch(2, 0)`, assert the output length equals the input length and the dominant frequency rose by about 12.2%. If rubberband rejects the identity map, implement the fallback from Global Constraints and add `test_identity_map_skips_timemap` asserting `--timemap` is absent when the map is identity.
- [ ] **Step 6: Commit** `feat(stretching): pass pitch shift to rubberband`.

### Task 3: `WarpRecord`, `WarpRecordStore`, JSON adapter

**Files:**
- Modify: `src/infamous_audio/application/ports.py` (add record and port)
- Create: `src/infamous_audio/adapters/audio/warp_records_json.py`
- Test: `tests/test_warp_records.py`

**Interfaces:**
- Consumes: `Pitch`.
- Produces:
  - `@dataclass(frozen=True) class WarpRecord: source_stem: str; target_bpm: float | None; pitch: Pitch; created: datetime` in `ports.py`.
  - `class WarpRecordStore(Protocol): def save(self, record: WarpRecord, audio_path: Path) -> None; def load(self, audio_path: Path) -> WarpRecord | None`.
  - `class JsonWarpRecordStore` implementing it; sidecar path is `audio_path.with_name(audio_path.name + ".json")`.

- [ ] **Step 1: Write failing tests:** `test_save_then_load_round_trips` (bpm and pitch, and a pitch-only record with `target_bpm=None`); `test_load_missing_returns_none`; `test_load_corrupt_json_returns_none`; `test_sidecar_path` asserts `kick_120bpm.wav.json` exists beside the wav after `save`.
- [ ] **Step 2: Run** `uv run pytest tests/test_warp_records.py -v`. Expected: FAIL.
- [ ] **Step 3: Implement** the dataclass, port and adapter (serialise through a `TypedDict`, ISO-8601 for `created`).
- [ ] **Step 4: Run** the test file plus `tests/test_architecture.py`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(adapters): record warps in a JSON sidecar`.

### Task 4: `WarpTake` use case, container, CLI, report

**Files:**
- Modify: `src/infamous_audio/application/tempo.py:166-260` (`WarpResult`, `WarpTake`), `src/infamous_audio/cli/container.py:57-64`, `src/infamous_audio/cli/app.py:97-119`, `src/infamous_audio/cli/reports.py:162-175`
- Test: `tests/test_application.py` (WarpTake tests), `tests/test_cli.py:316-345` (existing warp tests, new cases)

**Interfaces:**
- Consumes: `Pitch`, `WarpedName`, `identity_time_map`, `TimeStretcher` (new signature), `WarpRecordStore`, `WarpRecord`.
- Produces:
  - `WarpResult` fields become `target_bpm: float | None`, `grid_fit: GridFit | None`; other fields unchanged; add `pitch: Pitch`.
  - `WarpTake.__init__(self, audio, stretcher, repository, verify, records: WarpRecordStore)`.
  - `WarpTake.execute(self, beats_path: Path, files: Sequence[Path], output_dir: Path, target_bpm: float | None, stereo_pairs: Sequence[tuple[Path, Path]], beats_per_anchor: int, pitch: Pitch = Pitch.NONE, keep_tempo: bool = False) -> WarpResult`.
  - CLI options `--semitones INT` (default 0), `--cents INT` (default 0), `--keep-tempo` (flag) on `tempo warp`.

- [ ] **Step 1: Write failing tests** with the existing fake ports in `tests/test_application.py` (extend `_Stretcher` to record the `pitch` it received; add an in-memory `WarpRecordStore` fake):
  - `test_warp_with_pitch_names_files_and_records`: pitch `Pitch(2, 15)`, bpm 120 → outputs named `<stem>_120bpm_+2st+15c.wav`, stretcher saw that pitch, one record per output with `target_bpm == 120` and the pitch.
  - `test_warp_without_pitch_keeps_legacy_names`: names `<stem>_120bpm.wav`.
  - `test_keep_tempo_pitch_only`: `keep_tempo=True, pitch=Pitch(-1, 0)` → outputs `<stem>_-1st+0c.wav`, stretcher received an identity time map (anchors `((0,0),(frames,frames))`), `result.target_bpm is None`, `result.grid_fit is None`, records have `target_bpm is None`. The beats file is not required to be loaded (a repository that raises on `load` must not be hit).
  - `test_keep_tempo_with_bpm_rejected`, `test_keep_tempo_without_pitch_rejected`: both raise `AudioWorkflowError`.
  - `test_stereo_pair_receives_pitch`: pair path passes `pitch` through with `linked_stereo=True`.
  - CLI (`tests/test_cli.py`): `test_tempo_warp_passes_pitch` asserts the mock `execute` is called with `pitch=Pitch(2, 15)` for `--semitones 2 --cents 15`; `test_tempo_warp_keep_tempo_flag` asserts `keep_tempo=True`; `test_tempo_warp_pitch_out_of_range_exits_1` for `--semitones 13`.
- [ ] **Step 2: Run** `uv run pytest tests/test_application.py tests/test_cli.py -v -k "warp"`. Expected: FAIL.
- [ ] **Step 3: Implement** the use case. File naming goes through `WarpedName(path.stem, bpm_or_None, pitch).format() + path.suffix`. Validation of `keep_tempo` happens first. Pitch-only builds `identity_time_map(reference.sample_rate, reference.frames)` and skips `VerifyGrid`. Save one `WarpRecord` per output. Update `cli/container.py` to build `JsonWarpRecordStore()`; update `reports.warp` to print `pitch <label>` when non-zero and to skip the BPM and grid lines when `target_bpm is None`.
- [ ] **Step 4: Run** `mise run check`. Expected: PASS (fix `ui/` callers of `WarpResult` only if mypy flags them; Task 5 owns the templates).
- [ ] **Step 5: Commit** `feat(tempo): shift pitch while warping, or on its own`.

### Task 5: UI model, routes and form

**Files:**
- Modify: `src/infamous_audio/ui/projects.py` (`_WARPED_STEM_RE`, `_warped_bpm`, `warped_stems:212`, `warped_tree:269`), `src/infamous_audio/ui/waveform_routes.py` (`_WARPED_NAME`, `parse_warped_name:279`, `warped_file_for:287`), `src/infamous_audio/ui/app.py` (`tempo_stretch:486-511`, `delete_artifact:736-753`), `src/infamous_audio/ui/templates/project_tempo.html`, `src/infamous_audio/ui/templates/_stretch_result.html`
- Test: `tests/test_ui.py:116-123`, `tests/test_waveform_routes.py:157-172`, `tests/test_artifact_tree.py`, `tests/test_project_model.py`

**Interfaces:**
- Consumes: `WarpedName`, `Pitch`, `WarpTake.execute(..., pitch, keep_tempo)`, `WarpResult` (optional bpm and grid fit).
- Produces:
  - `Project.warped_stems()` returns only files whose suffix is in `_AUDIO_EXTS`.
  - `Project.warped_tree()` groups by `(bpm, pitch)`: group order is original-tempo groups first, then ascending BPM, pitch ascending within each; labels `120 BPM`, `120 BPM · +2st+15c`, `Original tempo · -1st+0c`; unparsable files stay in a trailing `Other` group (`bpm=None`).
  - `parse_warped_name(path) -> tuple[str, float] | None` keeps its signature and returns a value only for unshifted BPM warps. `warped_file_for` and `tempo_groups` therefore keep serving unshifted warps only; pitched and pitch-only outputs are not waveform sources in this iteration.
  - Form fields on `POST /projects/{name}/tempo/stretch`: `bpm`, `semitones`, `cents`, `keep_tempo`.

- [ ] **Step 1: Write failing tests:**
  - `test_warped_stems_ignores_sidecars`: a `warped/` dir with `a.wav`, `a.wav.json` lists only `a.wav`.
  - `test_warped_tree_separates_pitch`: files `kick_120bpm.wav`, `kick_120bpm_+2st+15c.wav`, `kick_-1st+0c.wav`, `notes.txt.wav` give groups with the labels and order above.
  - `test_parse_warped_name_ignores_pitched`: `parse_warped_name(Path("kick_120bpm_+2st+15c.wav")) is None`; existing expectations still hold.
  - `test_stretch_route_passes_pitch`: posting `semitones=2&cents=15&bpm=120` calls the patched `warp_take().execute` with `pitch=Pitch(2, 15)`; posting `keep_tempo=on&semitones=-1` passes `keep_tempo=True, target_bpm=None`; non-numeric `semitones` returns the `_error.html` message.
  - `test_download_warped_rejects_sidecar`: `GET /projects/p/warped/a.wav.json` returns 404.
  - `test_delete_removes_sidecar`: deleting `a_120bpm.wav` also removes `a_120bpm.wav.json`.
  - `test_stretch_result_renders_pitch_only`: rendering `_stretch_result.html` with `target_bpm=None` shows the pitch badge and no BPM badge.
- [ ] **Step 2: Run** `uv run pytest tests/test_ui.py tests/test_waveform_routes.py tests/test_artifact_tree.py tests/test_project_model.py -v`. Expected: new tests FAIL.
- [ ] **Step 3: Implement** the model and route changes (`delete_artifact` also unlinks `artifact.path.with_name(artifact.path.name + ".json")` for the `tempo` group, next to the existing regions case). Form: add number inputs `semitones` (step 1, -12..12) and `cents` (step 1, -50..50), and a "Keep original tempo" checkbox `keep_tempo`, to the Tempo Stretch form in `project_tempo.html`; show the pitch in `_stretch_result.html`. Grep the templates for other uses of `TempoGroup.bpm` and keep them working.
- [ ] **Step 4: Run** the same command plus `mise run check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(ui): pitch fields and pitch-aware warped outputs`.

### Task 6: End-to-end and final verification

**Files:**
- Modify: `tests/e2e/conftest.py:166` (the `warp_mock` patch, only if its signature breaks), `tests/e2e/test_multi_tempo.py`
- Test: `tests/e2e/test_pitch_warp.py` (create)

**Interfaces:**
- Consumes: the stretch form fields from Task 5.

- [ ] **Step 1: Write failing e2e tests** following the helpers in `tests/e2e/test_multi_tempo.py`: `test_warp_with_pitch_shows_labelled_group` (fill BPM 120, semitones 2, cents 15, submit; the warped list shows a group `120 BPM · +2st+15c` and a file `*_120bpm_+2st+15c.wav`) and `test_pitch_only_warp_shows_original_tempo_group` (tick "Keep original tempo", semitones -1; a group `Original tempo · -1st+0c` appears; no `.json` file is listed).
- [ ] **Step 2: Run** `mise run e2e -- tests/e2e/test_pitch_warp.py`. Expected: FAIL.
- [ ] **Step 3: Fix** whatever the e2e run exposes in templates or the mock; do not weaken the assertions.
- [ ] **Step 4: Run** `mise run check` and `mise run e2e`. Expected: all PASS, mypy and ruff clean.
- [ ] **Step 5: Commit** `test(e2e): cover pitch-shifted and pitch-only warps`.
