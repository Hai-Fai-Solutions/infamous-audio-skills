# Stem separation and removal from mixdowns — design

Date: 2026-10-06
Status: approved in conversation, awaiting written-spec review

## Goal

Let a user take a stereo file or downmix and either:

1. **Separate** it into stems (drums, bass, vocals, other) that land in the project's
   `stems/` and flow through the existing tempo and drums/bass → MIDI steps, or
2. **Remove** one instrument, producing a "minus X" backing track in `mixdowns/`.

Both are one feature: removal is separation with a different output mode.

Out of scope: slicing a time range out of a file (separate, simpler feature), cloud
separation (the port leaves room for a hosted adapter), training or tuning models.
This is the "stem removal from stereo mixdowns" sub-project noted in the pitch-correction
spec.

## Decisions taken

- **Runs locally and offline-capable.** No audio or project data leaves the machine.
- **Nothing ML ships in the main binary.** PyTorch plus a model is roughly 0.5-2 GB, and
  the main binary is a PyInstaller `--onefile` build. `docs/deployment/constraints.md`
  also states the base app has no ML framework.
- **A separate helper executable** (`infamous-audio-separate`) holds torch and demucs. The
  main app runs it as a subprocess, as it already does for `rubberband-r3`.
- **Auto-download with consent.** The app downloads the helper and model on first use,
  after an explicit confirmation dialog.
- **Helper and models update independently of the app**, tied together by an integer
  `protocol` version.
- **Configurable and transparent.** Update checks are explicit by default; everything
  contacted is disclosed in settings.
- **Default model `htdemucs`** (4 stems, about 80 MB). It is the only model of the first
  release. `htdemucs_ft` (higher quality, 4 models in a bag, several times the download) is a
  planned follow-up: the app can select only models that the signed manifest publishes, so
  adding it is a manifest and `models.json` change, not an app change.
- **Removal** uses the helper's `--two-stems <kind>` mode, which yields the kind and a
  `no_<kind>` track. Demucs builds `no_<kind>` by summing the other stems, so this is
  equivalent to mixing them and needs no separate mixing code in the app.
- Originals are never modified.

The name "sidecar" already means the JSON file next to a warped output
(`adapters/audio/warp_records_json.py`). This spec calls the executable the **helper**.

## Design

### 1. Domain and ports (no I/O in domain)

Domain types are dataclasses or typed entities. No `dict[str, ...]`.

- `StemKind`: drums, bass, vocals, other.
- `ModelRef`: model id and revision.
- `HelperVersion`: version string and protocol integer.
- `SeparationMode`: `All` or `Remove(kind: StemKind)`.
- `SeparationRecord`: source file, mode, helper version, model ref, created time. Written
  next to each output, like warp records, behind a port so a hosted setup can store it
  elsewhere.

Ports in `application/ports.py`:

- `StemSeparator.separate(source, out_dir, model, mode, on_progress) -> SeparationResult`.
  `SeparationResult` lists the output files. Cancellation is by cancelling the call.
- `SeparationInstaller`: `check()`, `install(version)`, `activate(version)`,
  `remove(version)`, `installed()`.

Use cases in `application/` call only the ports. They know nothing about subprocesses,
torch, URLs or checksums.

### 2. Helper and protocol

- `infamous-audio-separate --input mix.wav --out DIR --model htdemucs --revision REV --models-dir DIR [--two-stems bass]`.
- `--version` prints `{version, protocol}`.
- Output is one JSON object per line on stdout: `progress` (percent), `done` (files),
  `error` (code and message). A non-zero exit code accompanies `error`.
- The helper loads weights from `<models-dir>/<model>/<revision>/` and never downloads them.
  The app's installer downloads the weights from the manifest (pinned sha256), so the UI
  can show the download as its own step. (The spike found demucs normally fetches weights
  from Hugging Face; the helper must be pointed at the local copy instead.)
- The helper lazy-imports torch and demucs. `--version` still takes about 7 s because the
  onefile binary unpacks itself, so the app caches the result per file (path, mtime, size).
- It is a separate PyInstaller build; torch appears only in that artifact.

`protocol` is an integer constant in the main app. The app accepts any helper whose
`protocol` equals it. Changing the JSON line format or CLI flags bumps `protocol`. On a
mismatch the UI says whether the separator or the app needs updating, and disables the
action.

### 3. Subprocess adapter

`adapters/separation/subprocess_separator.py` implements `StemSeparator`.

- Locates the helper only through the install directory's `active` file. There is no
  fallback to a sibling of the main binary or to `PATH`: the app runs only a helper it
  installed itself, from a verified manifest.
- Starts it with `Popen`, reads progress lines, maps `error` and non-zero exits to
  `AudioWorkflowError`.
- Cancel terminates the process and deletes partial output.

### 4. Manifest and installer

- A `separation-manifest.json` is published as a release asset (URL configurable). It
  lists helper builds per platform (version, protocol, url, sha256, size) and models (id,
  revision, license, quality note, and a list of files, each with name, url, sha256, size).
  A model is several files (for htdemucs: a `.yaml` and a `.safetensors`).
- The manifest is signed. A public key pinned in the app verifies it before anything is
  trusted, because the app runs the downloaded executable. Signing is required.
- Install layout:
  - `~/.infamous-audio/separation/<version>/` for helpers.
  - `~/.infamous-audio/models/<id>/<revision>/` for weights.
- Downloads are resumable, go to a temp path, and move into place only after the sha256
  matches. Activation switches the active version only after verification.
- Keep the active version plus one previous. Removal is manual and shows the space freed.
  Nothing is deleted automatically.

### 5. Update awareness and settings

- Updates are checked on "Check for updates" in Settings → Separation or when a
  separation starts. A launch-time check is available but off by default.
- A banner on Settings and Files shows when a newer helper or model exists
  ("Separator 1.2 available, you have 1.1 - what's new - Update"). Updates are never
  applied while a job is running.
- Settings (using the existing settings machinery): auto-check, notify-only, manifest URL
  (for mirrors), install directory, default model, device (auto, CPU, MPS; the helper ships CPU-only torch, so CUDA is not offered), and an
  offline switch that makes checks and downloads refuse to run. Environment variables
  override settings, as with `INFAMOUS_AUDIO_ALLOWED_HOSTS`.
- Advanced: a version dropdown over installed helpers for rolling back, and a model
  choice per run among the models the manifest publishes (`htdemucs` in the first release).
- Settings states plainly what is contacted and when, and that no audio or project data is
  sent.

### 6. UI flow and jobs

- First use shows a consent dialog: what is downloaded, size, source URL, license,
  location. **Download** or **Cancel**. Nothing downloads without the click.
- Separation takes minutes, so it runs as a background job with progress and cancel. The
  existing analysis and stretch routes run synchronously inside the request; this feature
  needs a small job runner (start, poll, cancel). It should be a reusable piece, since
  `constraints.md` already says analysis and stretching must become background jobs for
  hosting.
- Output goes to `stems/` (separate) or `mixdowns/` (remove). File names include source,
  model and kind, for example `mix__htdemucs__bass.wav`. A `SeparationRecord` is written
  next to each output so results can be traced to a helper version and model revision.

### 7. Errors

Each gets a clear message and leaves no partial files:

- helper missing, or protocol mismatch
- checksum or signature failure
- no network, or the offline switch on
- job failed or cancelled
- disk full

### 8. Testing

- Adapter and job tests use a fake helper script that emits canned JSON lines. No model or
  GPU in CI.
- Installer tests use a local HTTP server and a test signing key.
- Domain and use-case tests are plain unit tests over the ports with fakes.
- A Playwright flow covers consent and the first run using the fake helper.
- A real-model smoke test is opt-in only.
- `mypy --strict` stays clean because the adapter only wraps a subprocess.

## Risks

- **PyInstaller with torch** is fiddly (hidden imports, large builds, slow cold start).
  This is the biggest unknown and should be proven by a spike before the plan commits to
  the helper design.
- **macOS Gatekeeper** and an unsigned helper. Downloading it from the app should avoid
  the quarantine attribute, but this needs checking on a real machine.
- **Weights license** must be confirmed for the specific file before it is listed in the
  manifest.
- **Release matrix** grows by one artifact per platform.

## Sequence (for the implementation plan)

1. Spike: build a working torch plus demucs helper with PyInstaller on macOS arm64.
2. Domain types, ports, fake helper, subprocess adapter.
3. Job runner, then the Separate action with the fake helper.
4. Manifest, signing, installer, consent dialog.
5. Settings, update banner, version management.
6. Release workflow for the helper and the manifest.
