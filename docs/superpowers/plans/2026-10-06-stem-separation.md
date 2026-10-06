# Stem separation and removal Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Separate a stereo mix into stems, or remove one instrument from it, using a separately downloaded helper executable that holds the ML model.

**Architecture:** The main app gets a `StemSeparator` port whose adapter runs `infamous-audio-separate` as a subprocess and reads JSON lines. A signed manifest and an installer adapter download the helper and model on consent. A small job runner makes the minutes-long work non-blocking. Helper and app are tied only by an integer `protocol`.

**Tech Stack:** Python 3.11, FastAPI + HTMX + DaisyUI, pytest, Playwright, mypy --strict, `cryptography` (Ed25519, new main dependency), stdlib `urllib`/`hashlib`/`subprocess`/`threading`. The helper alone uses torch + demucs + PyInstaller.

**Spec:** `docs/superpowers/specs/2026-10-06-stem-separation-design.md`

## Global Constraints

- Layer rule (`tests/test_architecture.py`): `domain` and `application` import none of `librosa`, `soundfile`, `typer`, `subprocess`, `tempfile`, `json`, nor outer layers. `adapters` import no `cli` or `typer`.
- No `dict[str, ...]` anywhere; use dataclasses, TypedDict or typed entities. `mypy --strict` stays clean (`mise run typecheck`).
- Nothing ML in the main app or main binary. torch and demucs appear only under `separator/`.
- No audio or project data leaves the machine. The only network calls are manifest and download fetches.
- Update checks are explicit (button, or when a separation starts); launch-time check exists but defaults off. Nothing downloads without a consent click. Updates never apply during a running job.
- Helper accepted iff `helper.protocol == SEPARATION_PROTOCOL` (an int constant in the main app). Changing the JSON line format or CLI flags bumps it.
- Install layout: `<data_dir>/separation/<version>/` (helpers), `<data_dir>/models/<id>/<revision>/` (weights). Keep the active version plus one previous. Never delete automatically.
- Downloads: temp path, sha256 verified against the signed manifest, then moved into place; activation only after verification.
- Default model `htdemucs`, the only model of the first release; `htdemucs_ft` is a planned follow-up (only manifest-published models are selectable).
- Output naming: `<source-stem>__<model-id>__<kind>.wav` in `stems/`; removal gives `<source-stem>__<model-id>__no_<kind>.wav` in `mixdowns/`. Records go in `<output>.separation.json` (not `.json`, which warp records use).
- Originals are never modified. Conventional commits (commitizen hook). Work on a feature branch, never `main`.

## Review Focus

Inputs the spec implies but its tasks would not otherwise exercise, most likely first:

1. **Helper writes non-JSON on stdout** (torch and demucs print warnings): the adapter ignores unparseable lines and still finishes. Pinned in Task 4.
2. **Helper dies without a `done` line** (OOM kill, crash): error includes the stderr tail, no partial files remain. Pinned in Task 4.
3. **Same source separated twice at once**: the second request is refused with "already running", not queued silently. Pinned in Task 5.
4. **Re-running on the same source and model**: outputs are replaced whole, never left half-old half-new. Pinned in Task 3.
5. **Source names with spaces, unicode or a leading `-`**: passed as argv after `--`, never through a shell. Pinned in Task 4.

Known limit, not tested here: the job thread outlives the request's workspace scope. This is fine for local storage (a stable path); a hosted storage adapter will need the job to open its own workspace.

---

### Task 1: Spike - can a torch + demucs helper be built and shipped?

Gate for everything else. Output is an answer, not shipped code.

**Files:**
- Create: `separator/spike/` (throwaway; delete after), `docs/superpowers/spikes/2026-10-06-separator-pyinstaller.md`

- [ ] **Step 1:** Write `separator/spike/main.py` that lazy-imports `demucs.api` (or `demucs.separate`), separates a 10 s fixture with `htdemucs`, and prints a JSON line.
- [ ] **Step 2:** Build with `uv run --with pyinstaller pyinstaller --onefile` on macOS arm64. Record: build time, binary size, cold-start time of `--version`, hidden imports needed.
- [ ] **Step 3:** Run the binary on a clean directory with weights in a custom cache dir (`TORCH_HOME`). Confirm separation works offline after weights exist.
- [ ] **Step 4:** Check the license text of the `htdemucs` weights and of demucs (or the fork actually used). Record the exact source.
- [ ] **Step 5:** On macOS, download the built binary through `curl` and via a Python `urllib` fetch; record whether Gatekeeper quarantines each.
- [ ] **Step 6:** Write findings and a go/no-go to the spike doc. If no-go, stop and bring the findings back before Task 2. Commit the doc only.

```bash
git add docs/superpowers/spikes/2026-10-06-separator-pyinstaller.md
git commit -m "docs(spike): record separator PyInstaller findings"
```

---

### Task 2: Separation domain types

**Files:**
- Create: `src/infamous_audio/domain/separation.py`, `src/infamous_audio/domain/jobs.py`, `tests/test_domain_separation.py`

**Interfaces:**
- Produces (`domain/separation.py`):
  - `SEPARATION_PROTOCOL: int = 1`
  - `class StemKind(StrEnum)`: `DRUMS`, `BASS`, `VOCALS`, `OTHER` (values `"drums"` and so on)
  - `ModelRef(id: str, revision: str)`, `HelperVersion(version: str, protocol: int)` with `is_compatible -> bool`
  - `SeparateAll()`, `RemoveKind(kind: StemKind)`, `SeparationMode = SeparateAll | RemoveKind`
  - `SeparationRecord(source: str, mode: SeparationMode, helper: HelperVersion, model: ModelRef, created: datetime)`
  - `output_name(source_stem: str, model: ModelRef, kind: StemKind, removed: bool) -> str`
- Produces (`domain/jobs.py`): `CancelToken` with `cancel() -> None` and `cancelled -> bool` (wraps `threading.Event`); `JobState = Literal["running","done","failed","cancelled"]`; `JobStatus(id: str, state: JobState, progress: float, message: str)`.

- [ ] **Step 1:** Write failing tests in `tests/test_domain_separation.py`:
  - `test_output_name_for_stem`: `output_name("mix", ModelRef("htdemucs","1"), StemKind.BASS, False) == "mix__htdemucs__bass"`
  - `test_output_name_for_removal`: same with `removed=True` gives `"mix__htdemucs__no_bass"`
  - `test_helper_compatible_only_on_equal_protocol`
  - `test_cancel_token_starts_clear_and_latches`
- [ ] **Step 2:** Run `uv run pytest tests/test_domain_separation.py --no-cov -v`. Expected: FAIL (module missing).
- [ ] **Step 3:** Implement the types above. Names carry no extension.
- [ ] **Step 4:** Run the tests, then `mise run typecheck`. Expected: PASS and clean.
- [ ] **Step 5:** Commit `feat(domain): add stem separation types`.

---

### Task 3: Ports, record store and `SeparateMix` use case

**Files:**
- Modify: `src/infamous_audio/application/ports.py`
- Create: `src/infamous_audio/application/separation.py`, `src/infamous_audio/adapters/separation/__init__.py`, `src/infamous_audio/adapters/separation/records_json.py`, `tests/test_separation_use_case.py`, `tests/test_separation_records.py`

**Interfaces:**
- Consumes: Task 2 types; `AudioFiles` and the `WarpRecordStore` pattern in `ports.py`; follow how `WarpTake` in `application/tempo.py` is structured.
- Produces (`ports.py`):
  - `SeparationOutput(kind: StemKind, removed: bool, path: Path)`
  - `SeparationResult(helper: HelperVersion, outputs: tuple[SeparationOutput, ...])`
  - `StemSeparator.separate(source: Path, out_dir: Path, model: ModelRef, mode: SeparationMode, on_progress: Callable[[float], None], cancel: CancelToken) -> SeparationResult`
  - `SeparationRecordStore.save(record: SeparationRecord, audio_path: Path) -> None` and `.load(audio_path: Path) -> SeparationRecord | None`
- Produces (`application/separation.py`): `SeparateMix(separator: StemSeparator, records: SeparationRecordStore, clock: Callable[[], datetime])` with `.run(source: Path, project_dir: Path, model: ModelRef, mode: SeparationMode, on_progress, cancel) -> tuple[Path, ...]` returning the final paths.
- Produces (`records_json.py`): `JsonSeparationRecordStore`, `separation_sidecar_path(audio_path: Path) -> Path` = name + `.separation.json`.

- [ ] **Step 1:** Write failing tests with a fake `StemSeparator` that writes tiny WAVs into `out_dir`:
  - `test_separate_all_moves_stems_into_stems_dir_with_names`: outputs `stems/mix__htdemucs__{drums,bass,vocals,other}.wav`
  - `test_remove_writes_no_kind_into_mixdowns`: `mixdowns/mix__htdemucs__no_bass.wav`, nothing in `stems/`
  - `test_records_written_next_to_each_output` (helper version and model in the record)
  - `test_rerun_replaces_outputs_whole` (Review 4): pre-existing `bass.wav` with different bytes is replaced; if the fake separator raises midway, the old files are untouched and no temp files remain
  - `test_cancel_removes_temp_output_and_raises` (`AudioWorkflowError`)
  - `test_record_store_round_trip` and `test_record_store_returns_none_for_missing_or_corrupt`
- [ ] **Step 2:** Run them. Expected: FAIL.
- [ ] **Step 3:** Implement the ports, the record store, and `SeparateMix`. The use case runs the separator into a temp dir under `project_dir`, then moves finished files into place only once all succeeded (replace semantics), then saves records. Temp-dir and move handling use `pathlib`/`shutil` only (the application layer may not import `tempfile`; take a `workdir: Path` parameter derived from `project_dir / ".separation-work"` and remove it in `finally`).
- [ ] **Step 4:** Run tests and typecheck. Expected: PASS.
- [ ] **Step 5:** Commit `feat(separation): add separator port, records and SeparateMix use case`.

---

### Task 4: Subprocess separator adapter

**Files:**
- Create: `src/infamous_audio/adapters/separation/subprocess_separator.py`, `tests/fake_helper.py` (a stand-in executable), `tests/test_subprocess_separator.py`

**Interfaces:**
- Consumes: `StemSeparator`, `SeparationResult`, `SEPARATION_PROTOCOL`, `CancelToken`.
- Produces: `SubprocessStemSeparator(helper: Path)` implementing `StemSeparator`; `read_helper_version(helper: Path) -> HelperVersion` (runs `--version`, raises `AudioWorkflowError` on garbage or timeout); `class HelperIncompatible(AudioWorkflowError)` carrying `.helper` and `.app_protocol`.
- Helper contract: argv `--input SRC --out DIR --model ID --revision REV --models-dir DIR [--two-stems KIND] --` ; stdout JSON lines `{"event":"progress","pct":float}`, `{"event":"done","files":[{"kind":str,"removed":bool,"path":str}]}`, `{"event":"error","code":str,"message":str}`; `--version` prints `{"version":str,"protocol":int}`. Use TypedDicts for the line shapes.

- [ ] **Step 1:** `tests/fake_helper.py` is a Python script (shebang with `sys.executable` written at test time) driven by an env var scenario: `ok`, `noisy` (non-JSON lines interleaved), `crash` (exits 137 after progress, no `done`), `error`, `slow` (sleeps until killed), `old_protocol`.
- [ ] **Step 2:** Write failing tests:
  - `test_progress_and_done_become_result_and_callbacks`
  - `test_noisy_stdout_lines_are_ignored` (Review 1)
  - `test_crash_without_done_raises_with_stderr_tail_and_no_files` (Review 2)
  - `test_error_event_becomes_audio_workflow_error_with_message`
  - `test_cancel_terminates_process_and_removes_partial_output`
  - `test_incompatible_protocol_raises_helper_incompatible_before_running`
  - `test_awkward_source_names_pass_as_argv` (Review 5): sources named `-rf x.wav`, `mix é 1.wav`, `a b.wav` arrive intact at the helper, and the `--` guard is present
  - `test_missing_helper_raises_clear_error`
- [ ] **Step 3:** Run. Expected: FAIL.
- [ ] **Step 4:** Implement with `subprocess.Popen` (list argv, no shell), line-wise stdout reading on the calling thread, stderr drained on a daemon thread into a bounded buffer, a cancel watcher that calls `terminate()` then `kill()` after a grace period. Map `--two-stems` from `RemoveKind`.
- [ ] **Step 5:** Run tests and typecheck. Expected: PASS.
- [ ] **Step 6:** Commit `feat(separation): run the separator helper as a subprocess`.

---

### Task 5: Job runner

**Files:**
- Create: `src/infamous_audio/application/jobs.py`, `tests/test_jobs.py`

**Interfaces:**
- Consumes: `CancelToken`, `JobStatus`, `JobState`.
- Produces: `JobRunner` with `start(key: str, work: Callable[[Callable[[float], None], CancelToken], str]) -> str` (returns job id; `work` returns a final message), `status(job_id: str) -> JobStatus | None`, `cancel(job_id: str) -> None`, `active_for(key: str) -> str | None`; `class JobAlreadyRunning(AudioWorkflowError)`. Uses `threading` only.

- [ ] **Step 1:** Write failing tests (use `threading.Event` gates, no sleeps):
  - `test_job_reports_progress_then_done_with_message`
  - `test_exception_becomes_failed_with_message`
  - `test_cancel_sets_token_and_state_cancelled`
  - `test_same_key_refused_while_running` (Review 3) and `test_key_free_again_after_finish`
  - `test_different_keys_run_concurrently`
  - `test_unknown_job_id_returns_none`
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement with daemon threads and a lock-protected dict of typed job records. Keep finished jobs for 1 hour or the last 50, whichever drops first.
- [ ] **Step 4:** Run tests and typecheck. Expected: PASS.
- [ ] **Step 5:** Commit `feat(jobs): add a small background job runner`.

---

### Task 6: Separate and Remove on the Files page

**Files:**
- Modify: `src/infamous_audio/ui/container.py`, `src/infamous_audio/ui/config.py`, `src/infamous_audio/ui/app.py`, `src/infamous_audio/ui/templates/project_files.html`, `tests/helpers.py`
- Create: `src/infamous_audio/ui/separation_routes.py`, `src/infamous_audio/ui/templates/_separation_job.html`, `tests/test_separation_routes.py`

**Interfaces:**
- Consumes: Tasks 3-5; `ServerConfig.data_dir`; the `router`/`ContainerDep` pattern in `ui/app.py`.
- Produces:
  - `ServerConfig.separation_dir -> Path` (`data_dir / "separation"`), `models_dir -> Path`
  - `UiContainer` gains `jobs: JobRunner` and `separator_factory: Callable[[], StemSeparator | None]` (None when no compatible helper is installed); `local_container` wires the real ones.
  - Routes: `POST /projects/{name}/separate` (form: `stem`, `mode` = `all`|`remove`, `kind`, `model`) returns the job partial; `GET /projects/{name}/jobs/{job_id}` returns the partial (polls via `hx-trigger="every 1s"` while running); `POST /projects/{name}/jobs/{job_id}/cancel`.
  - When `separator_factory()` is None the POST returns the "install the separator" partial from Task 10 instead of starting a job (stub it here as a plain message).

- [ ] **Step 1:** Write failing tests in `tests/test_separation_routes.py` using `ui_env` with a fake helper installed under `container.config.separation_dir/1.0.0/` (reuse `tests/fake_helper.py`) and `separation_dir/active` pointing to it:
  - `test_separate_all_creates_stems_and_files_page_lists_them`
  - `test_remove_creates_mixdown_listed_in_outputs`
  - `test_job_partial_polls_while_running_and_stops_when_done`
  - `test_second_start_for_same_source_returns_already_running_message`
  - `test_unknown_stem_or_project_is_404_and_path_traversal_rejected` (reuse `_safe_child`)
  - `test_no_helper_installed_shows_install_message_not_500`
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement. In the Files page list, each stem row gets a "Separate…" menu (Separate into stems / Remove instrument ▸ drums, bass, vocals, other) beside the delete button. The route resolves `project.path` and the source before starting the job (see "Known limit" above), and builds `SeparateMix` inside the job.
- [ ] **Step 4:** Run the new tests, then `mise run check`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(ui): separate stems and remove instruments from the Files page`.

---

### Task 7: Signed manifest

**Files:**
- Create: `src/infamous_audio/domain/separation_manifest.py`, `src/infamous_audio/adapters/separation/manifest.py`, `tests/test_separation_manifest.py`
- Modify: `pyproject.toml` (add `cryptography` to `dependencies`), `uv.lock`

**Interfaces:**
- Produces (domain): `HelperBuild(version: str, protocol: int, platform: str, url: str, sha256: str, size: int)`, `ModelEntry(id: str, revision: str, files: tuple[ModelFile, ...], license: str, note: str)` with `ModelFile(name: str, url: str, sha256: str, size: int)` and `ModelEntry.size` = sum of file sizes (Task 8 step 0 migrates Task 7's single-url shape), `Manifest(helpers: tuple[HelperBuild, ...], models: tuple[ModelEntry, ...])`, `current_platform() -> str` (e.g. `macos-arm64`, `linux-x86_64`, `windows-x86_64`).
- Produces (adapter): `parse_manifest(signed: bytes, signature: bytes, public_key: bytes) -> Manifest` raising `ManifestInvalid(AudioWorkflowError)` on a bad signature, bad JSON or missing fields; `PUBLIC_KEY: bytes` in `adapters/separation/public_key.py`, set to a clearly marked test key until Task 11 replaces it.
- Wire format: two files, `separation-manifest.json` and `separation-manifest.json.sig` (raw Ed25519 signature).

- [ ] **Step 1:** Write failing tests with a key generated in the test:
  - `test_valid_signature_parses_to_manifest`
  - `test_tampered_manifest_is_rejected` and `test_wrong_key_is_rejected`
  - `test_missing_field_or_negative_size_is_rejected`
  - `test_unknown_extra_fields_are_ignored` (forward compatibility)
  - `test_best_helper_for_platform_picks_highest_compatible_protocol_match`
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement; verify the signature before parsing the JSON.
- [ ] **Step 4:** `uv sync`, run tests, run `mise run licenses` (must stay green) and typecheck.
- [ ] **Step 5:** Commit `feat(separation): verify a signed separator manifest`.

---

### Task 8: Installer adapter

**Files:**
- Create: `src/infamous_audio/adapters/separation/installer.py`, `tests/test_separation_installer.py`
- Modify: `src/infamous_audio/application/ports.py`

**Interfaces:**
- Consumes: Task 7 types; `ServerConfig.separation_dir` and `models_dir`.
- Produces (`ports.py`): `InstalledHelper(version: str, protocol: int, path: Path, active: bool)`; `UpdateStatus(helper: HelperBuild | None, models: tuple[ModelEntry, ...], reachable: bool, message: str)`; `SeparationInstaller` with `installed() -> tuple[InstalledHelper, ...]`, `active() -> InstalledHelper | None`, `check(manifest_url: str) -> UpdateStatus`, `install_helper(build: HelperBuild, on_progress: Callable[[float], None], cancel: CancelToken) -> None`, `install_model(entry: ModelEntry, on_progress, cancel) -> None`, `activate(version: str) -> None`, `remove(version: str) -> None`, `installed_models() -> tuple[ModelEntry, ...]`.
- Produces (adapter): `LocalSeparationInstaller(separation_dir: Path, models_dir: Path, public_key: bytes, offline: Callable[[], bool])`.

- [ ] **Step 0 (rulings 11-14 + Task 7 minors):** migrate `ModelEntry` to `files: tuple[ModelFile, ...]` in `domain/separation_manifest.py` and `adapters/separation/manifest.py` with tests (each file's name must pass the ident rule; sizes > 0; at least one file); reject whitespace/control characters in manifest `url` values (`\t \r \n`, space, NUL); `read_helper_version`-style caching is Task 4's.
- [ ] **Step 1:** Write failing tests against a local `http.server` thread serving a helper file, model files (two files per model) and a signed manifest:
  - `test_install_downloads_verifies_and_moves_into_place`
  - `test_checksum_mismatch_leaves_nothing_behind_and_keeps_active`
  - `test_interrupted_download_resumes_with_range_request`
  - `test_activate_switches_only_after_install_and_keeps_previous`
  - `test_remove_refuses_the_active_version` and `test_remove_old_reports_freed_bytes`
  - `test_cancel_stops_download_and_cleans_temp`
  - `test_offline_switch_makes_check_and_install_refuse_without_network_calls`
  - `test_unreachable_manifest_returns_status_not_exception`
  - `test_installed_helper_made_executable_on_unix`
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement with `urllib.request` (Range header for resume), `hashlib.sha256` streaming, temp file beside the target, `os.replace` into place. The active version is a small `active` text file in `separation_dir`, written atomically. Retention keeps active plus one previous; `prune_candidates()` is not called automatically.
- [ ] **Step 4:** Run tests and typecheck. Expected: PASS.
- [ ] **Step 5:** Commit `feat(separation): download, verify and manage helper installs`.

---

### Task 9: Settings

**Files:**
- Modify: `src/infamous_audio/ui/settings.py`, `src/infamous_audio/ui/config.py`, `src/infamous_audio/ui/app.py`, `src/infamous_audio/ui/templates/_settings_tabs.html`
- Create: `src/infamous_audio/ui/templates/settings_separation.html`, `tests/test_separation_settings.py`

**Interfaces:**
- Produces: `SeparationSettings(auto_check: bool = False, manifest_url: str = DEFAULT_MANIFEST_URL, install_dir: Path | None = None, default_model: str = "htdemucs", device: Literal["auto","cpu","mps"] = "auto", offline: bool = False)` added to `AppSettings` and `UserSettings` and round-tripped by `SettingsStore` and `LocalUserSettings` with the existing lenient parsing (bad values fall back to defaults). `ServerConfig` gains `separation_offline: bool | None`, `separation_manifest_url: str | None`, `separation_dir_override: Path | None`, read in `from_env` from `INFAMOUS_AUDIO_SEPARATION_OFFLINE`, `INFAMOUS_AUDIO_SEPARATION_MANIFEST_URL`, `INFAMOUS_AUDIO_SEPARATION_DIR`; `effective_separation(config, settings) -> SeparationSettings` applies env over stored values. Route `GET/POST /settings/separation`.
- Behaviour: the page lists what is contacted and when, and states that no audio or project data is sent. No separate notify-only switch: updates are never applied automatically, so notify-only is the only mode.

- [ ] **Step 1:** Write failing tests:
  - `test_defaults_round_trip_through_settings_store`
  - `test_invalid_stored_values_fall_back_to_defaults` (bad device, non-http URL, relative dir)
  - `test_env_overrides_stored_settings`
  - `test_settings_page_shows_disclosure_text_and_saves_changes`
  - `test_manifest_url_must_be_http_or_https`
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement following `validate_*` helpers and the `_settings_tabs.html` pattern.
- [ ] **Step 4:** Run `tests/test_settings.py tests/test_ui_config.py tests/test_separation_settings.py` and typecheck. Expected: PASS, with existing settings tests untouched.
- [ ] **Step 5:** Commit `feat(ui): configure stem separation in settings`.

---

### Task 10: Consent, install flow, update banner, version management

**Files:**
- Create: `src/infamous_audio/ui/separation_install_routes.py`, templates `_separation_consent.html`, `_separation_banner.html`, `_separation_versions.html`, `tests/test_separation_install_routes.py`
- Modify: `src/infamous_audio/ui/app.py` (include router), `settings_separation.html`, `project_files.html`, `src/infamous_audio/ui/container.py` (add `installer: SeparationInstaller`)

**Interfaces:**
- Consumes: Tasks 5, 8, 9.
- Produces routes: `POST /separation/consent` (partial: what is downloaded, sizes, source URL, license, location; **Download** and **Cancel**), `POST /separation/install` (starts an install job via `JobRunner`, key `"install"`), `POST /separation/check` (updates banner partial), `POST /separation/activate`, `POST /separation/remove-old`, `GET /separation/versions`.
- Rules: `POST /separation/install` must come from the consent form (a hidden token echoed from the consent partial), so a click is always required. The banner shows "Separator X available, you have Y" and is never shown while offline. Install and activate are refused while any separation job is running.

- [ ] **Step 1:** Write failing tests with the Task 8 local server:
  - `test_consent_lists_size_source_license_and_location`
  - `test_install_without_consent_token_is_rejected`
  - `test_first_use_flow_installs_helper_and_model_then_separation_works`
  - `test_check_shows_banner_when_newer_helper_exists_and_not_when_current`
  - `test_banner_never_shown_when_offline_and_no_network_call_made`
  - `test_activate_refused_while_job_running`
  - `test_remove_old_keeps_active_and_previous_and_reports_freed_space`
  - `test_protocol_mismatch_shows_which_side_needs_updating_and_disables_action`
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement. When `separator_factory()` is None the Task 6 stub is replaced by the consent partial. The advanced version dropdown and the per-run model choice live in `_separation_versions.html` and the separate menu. A launch-time check runs only if `auto_check` is set and the network is allowed.
- [ ] **Step 4:** Run the new tests and `mise run check`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(ui): consent-based helper install, update banner and version management`.

---

### Task 11: The real helper, its release workflow and docs

**Files:**
- Create: `separator/pyproject.toml` (own project; deps torch, demucs, pyinstaller as a build group), `separator/src/infamous_audio_separate/{__init__,cli,protocol,run}.py`, `separator/tests/test_protocol.py`, `separator/tests/test_cli.py`, `.github/workflows/separator-release.yml`, `scripts/build_manifest.py`, `tests/test_build_manifest.py`
- Modify: `src/infamous_audio/adapters/separation/public_key.py` (real key), `docs/deployment/constraints.md`, `ARCHITECTURE.md`, `mkdocs.yml` and a new `docs/separation.md` page for users

**Interfaces:**
- Consumes: the helper contract in Task 4 and Task 1's build recipe.
- Produces: `infamous-audio-separate` honoring the contract exactly; `infamous_audio_separate.protocol.PROTOCOL: int`; `scripts/build_manifest.py` with `build_manifest(artifacts: Sequence[ArtifactInfo], models: Sequence[ModelInfo]) -> bytes` and `sign(manifest: bytes, private_key: bytes) -> bytes`.

- [ ] **Step 1:** Write failing tests:
  - `separator/tests/test_protocol.py::test_protocol_matches_main_app_constant` (reads both constants)
  - `separator/tests/test_cli.py`: `--version` prints `{"version","protocol"}` without importing torch; with demucs mocked, a run emits progress then exactly one `done`; failures emit one `error` and exit non-zero; `--two-stems bass` yields `bass` and `no_bass`
  - `tests/test_build_manifest.py::test_signed_manifest_verifies_with_main_app_parser` (round trip through Task 7's `parse_manifest`)
- [ ] **Step 2:** Run both suites. Expected: FAIL.
- [ ] **Step 3:** Implement the helper CLI (lazy torch imports; weights loaded from `<models-dir>/<id>/<revision>/` — verify demucs can load a local repo, else set `HF_HOME=<models-dir>` and `HF_HUB_OFFLINE=1`; NO `--download-only`, the app installer downloads weights) and `build_manifest`.
- [ ] **Step 4:** `separator-release.yml`: matrix over Linux, macOS arm64 and Windows like `release.yml`; builds with the Task 1 recipe; uploads helper assets named `infamous-audio-separate-<version>-<platform>`; a final job runs `scripts/build_manifest.py`, signs with the `SEPARATOR_SIGNING_KEY` secret and uploads manifest and signature.
- [ ] **Step 5:** **Manual, needs the owner:** generate the Ed25519 key pair, store the private key as the `SEPARATOR_SIGNING_KEY` repo secret, and commit the public key to `public_key.py`. Do not generate or store the private key in the repo.
- [ ] **Step 6:** Docs: user page explaining what gets downloaded, where, how to update, offline use and mirrors; update `constraints.md` (the helper keeps the base app ML-free) and `ARCHITECTURE.md` (new port, adapter and helper boundary).
- [ ] **Step 7:** Run `mise run check` and `uv run mkdocs build --strict` (or the repo's `mise run docs-build`). Expected: PASS.
- [ ] **Step 8:** Commit `feat(separation): ship the separator helper with a signed release`.

---

### Task 12: End-to-end

**Files:**
- Create: `tests/e2e/test_separation.py`
- Modify: `tests/e2e/conftest.py` (fixture serving a local manifest, helper binary and model, and starting the app with `INFAMOUS_AUDIO_SEPARATION_MANIFEST_URL` and the test public key)

- [ ] **Step 1:** Write the e2e flows against the fake helper (no model, no network beyond localhost):
  - `test_first_use_consent_then_install_then_separate`: click Separate, see consent with size and source, Cancel leaves nothing installed, Download installs, the job completes and four stems appear on the Files page
  - `test_remove_instrument_appears_in_outputs_mixdowns`
  - `test_update_banner_appears_after_check_and_old_version_removal_frees_space`
  - `test_cancel_running_job_leaves_no_files`
- [ ] **Step 2:** Run `mise run e2e`. Expected: FAIL, then PASS after fixture work.
- [ ] **Step 3:** Run `mise run check` and `mise run e2e` in full. Expected: all green.
- [ ] **Step 4:** Commit `test(e2e): cover consent, install, separation and update flows`.

---

## Self-review

- **Spec coverage:** domain/ports (T2-3), helper contract and protocol (T4, T11), adapter (T4), signed manifest (T7), installer, retention and rollback (T8, T10), update awareness and settings (T9, T10), consent and jobs (T5, T6, T10), errors (T3, T4, T8, T10), testing strategy (all, with a fake helper and local server; real-model smoke test is the Task 1 spike, opt-in), release and risks (T1, T11). The spec's "notify-only" switch is deliberately dropped (noted in Task 9).
- **Spec correction:** Demucs's `--two-stems` builds "no X" by summing the other stems, so removal quality equals mixing them yourself. The spec's claim that the model's mode is "cleaner" is wrong and is fixed in the spec alongside this plan. No fallback mixing code is needed.
- **Type consistency:** `StemSeparator.separate`, `SeparationResult`, `SeparationOutput`, `CancelToken`, `JobRunner.start/status/cancel/active_for`, `SeparationInstaller` methods and `HelperBuild`/`ModelEntry` are used with identical names and signatures across Tasks 3-10.
- **Proportion:** signatures, test names and the helper contract only; no function bodies.
