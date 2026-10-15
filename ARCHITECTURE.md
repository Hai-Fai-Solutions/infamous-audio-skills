# Architecture

The codebase follows a ports-and-adapters (hexagonal) style: domain logic at the centre,
application use cases around it, I/O adapters on the outside, and the CLI as the entry point
that wires everything together. Dependencies point inward only — each layer may import from
layers closer to the centre but never from layers further out.

```
┌─────────────────────────────────────────┐
│  cli/          entry point, wiring      │
│  ┌───────────────────────────────────┐  │
│  │  adapters/   I/O implementations  │  │
│  │  ┌─────────────────────────────┐  │  │
│  │  │  application/  use cases    │  │  │
│  │  │  ┌───────────────────────┐  │  │  │
│  │  │  │  domain/  pure logic  │  │  │  │
│  │  │  └───────────────────────┘  │  │  │
│  │  └─────────────────────────────┘  │  │
│  └───────────────────────────────────┘  │
└─────────────────────────────────────────┘
```

`tests/test_architecture.py` enforces the dependency direction at test time.

---

## domain/

Pure computation — no file I/O, no audio library calls, no printing. numpy and scipy are
allowed as numeric vocabulary; everything else is plain Python. Thresholds and constants live
here so they can be tested without touching the filesystem.

| Module | Responsibility |
|---|---|
| `beats.py` | Beat and tempo-curve data types, suspect-interval detection |
| `grid.py` | Constant-tempo grid arithmetic, offset and drift calculations |
| `time_map.py` | Variable-tempo time maps used to drive the stretcher |
| `tempo_map.py` | Converting a beat sequence into a per-bar tempo map |
| `signal.py` | `AudioClip`, `MonoSignal`, `AudioInfo` value types |
| `spectrum.py` | `Spectrogram` value type |
| `midi.py` | `Song`, `Track`, `Note` — a minimal MIDI song model |
| `drums/` | Onset detection, hit classification, kit layout, drum transcription |
| `bass.py` | Pitch track value types |
| `speed.py` | Sample-rate mismatch detection logic |
| `skill.py` | `Skill` value type (name + content bytes) |
| `errors.py` | `AudioWorkflowError` — the one expected-failure type |
| `separation.py` | `StemKind`, `ModelRef`, `SeparationMode`, `SeparationRecord`, `SEPARATION_PROTOCOL` and output naming |
| `separation_manifest.py` | Signed-manifest value types (`HelperBuild`, `ModelEntry`, `ModelFile`) and helper selection by platform and protocol |

## application/

Orchestrates the domain through `Protocol` ports. Use cases accept ports as constructor
arguments and return result dataclasses; they never print and never import adapters directly.

### ports.py

Every external capability the use cases need is declared here as a `Protocol`:

| Port | Provided by |
|---|---|
| `AudioFiles` | `adapters/audio/soundfile_files.py`, `adapters/audio/decoding_files.py` |
| `AudioImporter` | `adapters/audio/audio_importer.py` |
| `BeatTracker` | `adapters/analysis/librosa_analysis.py` |
| `SignalAnalyzer` | `adapters/analysis/librosa_analysis.py` |
| `PitchTracker` | `adapters/analysis/librosa_analysis.py` |
| `AttackDetector` | `adapters/analysis/librosa_analysis.py` |
| `TimeStretcher` | `adapters/stretching/rubberband.py` |
| `MidiFiles` | `adapters/midi/standard_midi.py` |
| `BeatsRepository` | `adapters/audio/beats_json.py` |
| `DrumMapper` | `adapters/midi/drum_maps/*.py` |
| `SkillSource` | `adapters/skills/package_source.py` |
| `SkillInstaller` | `adapters/skills/claude_code.py` |
| `StemSeparator` | `adapters/separation/subprocess_separator.py` |
| `SeparationInstaller` | `adapters/separation/installer.py` |
| `SeparationRecordStore` | `adapters/separation/records_json.py` |

### Use cases

| Module | Use cases |
|---|---|
| `tempo.py` | `AnalyzeTake`, `CompareSpeed`, `WarpTake`, `ExportTempoMap`, `VerifyGrid` |
| `transcription.py` | `TranscribeDrums`, `TranscribeBass` |
| `skill_install.py` | `InstallSkills` |
| `separation.py` | `SeparateMix` (separate or remove one stem, then store results and records) |
| `import_audio.py` | `ImportAudio` (probe-and-copy, or transcode to WAV at upload time) |

## adapters/

Implementations of the ports. Swapping a library means writing one new adapter file; nothing
else changes.

| Adapter | Library | Implements |
|---|---|---|
| `analysis/librosa_analysis.py` | librosa | `BeatTracker`, `SignalAnalyzer`, `PitchTracker`, `AttackDetector` |
| `audio/soundfile_files.py` | soundfile | `AudioFiles` (direct soundfile access) |
| `audio/decoding_files.py` | soundfile, ffmpeg | `AudioFiles` (decorator: transcodes undecodable formats) |
| `audio/transcode.py` | ffmpeg | Shared transcode core (`transcode_to_wav`) |
| `audio/audio_importer.py` | soundfile, ffmpeg | `AudioImporter` (probe-and-copy, transcode fallback) |
| `audio/beats_json.py` | stdlib json | `BeatsRepository` |
| `stretching/rubberband.py` | rubberband CLI | `TimeStretcher` |
| `midi/standard_midi.py` | midiutil | `MidiFiles` |
| `midi/drum_maps/gm.py` | — | `DrumMapper` (General MIDI) |
| `midi/drum_maps/bfd3.py` | — | `DrumMapper` (BFD3) |
| `midi/drum_maps/sd3.py` | — | `DrumMapper` (Superior Drummer 3) |
| `midi/drum_maps/ez.py` | — | `DrumMapper` (EZDrummer) |
| `skills/package_source.py` | importlib | `SkillSource` |
| `skills/claude_code.py` | stdlib | `SkillInstaller` |
| `separation/layout.py` | pathlib | — (where helpers live on disk; shared by installer and runner) |
| `separation/subprocess_separator.py` | subprocess | `StemSeparator` (runs the helper, reads its JSON lines) |
| `separation/installer.py`, `manifest.py`, `public_key.py` | urllib, cryptography | `SeparationInstaller` (downloads, verifies the signed manifest and sha256) |
| `separation/records_json.py` | stdlib json | `SeparationRecordStore` |

## cli/

The entry point. Parses arguments with [Typer](https://typer.tiangolo.com/), wires adapters to
use cases in `container.py`, and formats results for the terminal in `reports.py`. The CLI
layer is the only place that prints.

| File | Responsibility |
|---|---|
| `app.py` | Typer command definitions |
| `container.py` | Composition root — constructs adapters and injects them into use cases |
| `reports.py` | Terminal and Markdown report formatting |

## Storage seam and the web UI

The web UI (`ui/`) is a second entry point alongside `cli/`. Project state sits behind two
ports in `application/ports.py`:

| Port | Responsibility | Local adapter |
|---|---|---|
| `ProjectStorage` | List, get, create and delete projects for an organisation; hand out a `Workspace` per project | `adapters/storage/local.py` (`LocalProjectStorage`, a folder tree under the projects root) |
| `Workspace` | A local folder (`path`) holding one project's files while a request works on it; `commit()` persists changes back to the backend | the project folder itself (`commit()` is a no-op) |

Per-user settings sit behind `UserSettingsRepository` (`ui/settings.py`; `LocalUserSettings`
reads and writes `settings.json`). Storage value types (`OrgId`, `UserId`, `ProjectRef`,
`ProjectInfo`) live in `domain/projects.py`.

Composition roots:

- `ServerConfig` (`ui/config.py`) is a frozen dataclass holding the data directory and allowed
  hosts; `ServerConfig.from_env()` builds it from the environment.
- `UiContainer` (`ui/container.py`) bundles the config, `ProjectStorage` and
  `UserSettingsRepository`. `local_container(config)` is the local composition root and creates
  no folders.
- `create_app(container)` (`ui/app.py`) builds an isolated FastAPI app from a container, so apps
  share no module-level state. `create_default_app()` wires `ServerConfig.from_env()` and
  `local_container` for uvicorn; `ui/server.py` is the launcher.
- `WorkspaceScope` (`ui/workspace_scope.py`) opens workspaces per request and commits them only
  after a successful response.

`tests/test_architecture.py` also guarantees `ui/` and `cli/` never import
`infamous_audio.adapters.cloud`, so the local path cannot depend on a hosted backend.

## The separator helper boundary

Stem separation needs PyTorch and Demucs, which the base app must not carry (it ships as a small
PyInstaller binary and `docs/deployment/constraints.md` promises it stays ML-free). They live in
a second program, `separator/` (`infamous-audio-separate`), with its own `pyproject.toml`, tests
and release workflow. The two sides meet at one narrow, versioned seam:

```
 app (this package)                                  helper (separator/, optional download)
 ┌────────────────────────────┐   argv + JSON lines   ┌──────────────────────────────────┐
 │ StemSeparator port         │ ───────────────────▶ │ infamous_audio_separate.cli      │
 │  └ SubprocessStemSeparator │  stdout: progress,    │  └ run.py (lazy torch + demucs)  │
 │ SeparationInstaller port   │          done, error  │ weights: <models-dir>/<id>/<rev>/│
 │  └ downloads + verifies    │                       └──────────────────────────────────┘
 └────────────────────────────┘
```

- The contract is the CLI flags plus the JSON line format, identified by an integer
  `SEPARATION_PROTOCOL` (`domain/separation.py`). The helper reports its own `PROTOCOL`
  (`separator/src/infamous_audio_separate/protocol.py`); the app accepts only an equal number, and a
  test keeps the two constants equal. Changing a flag or a line format bumps both.
- The helper never downloads weights. The app's `SeparationInstaller` fetches the helper and the
  model files named in `separation-manifest.json`, verifies the Ed25519 signature (public key in
  `adapters/separation/public_key.py`) and each file's sha256, and only then activates them.
- `scripts/build_manifest.py` builds and signs the manifest in the release workflow
  (`.github/workflows/separator-release.yml`); `scripts/separator_keys.py` manages the key pair. See
  [Releasing the separator](docs/separation-release.md).
- Helper tests inject a fake `demucs`, so neither `mise run check` nor `mise run separator-test`
  installs torch. User docs: [Stem separation](docs/separation.md).

## Adding a new feature

1. Add value types or logic to `domain/` — keep it pure.
2. If it needs a new external capability, add a `Protocol` to `application/ports.py`.
3. Implement the protocol in a new or existing adapter under `adapters/`.
4. Write a use case in `application/` that accepts the port and calls the domain.
5. Add a Typer command in `cli/app.py`, wire it in `cli/container.py`, and add formatting to
   `cli/reports.py`.

## Rust workspace (rewrite in progress)

The Rust rewrite lives in a Cargo workspace at the repo root and replaces the Python
implementation (hard rewrite; the last Python version is tag `v0.11.0`). Design: `docs/superpowers/specs/2026-10-15-rust-architecture-overview-design.md`.

| Crate | Layer | May depend on |
|---|---|---|
| `crates/domain` | domain | nothing of ours |
| `crates/dsp` | realtime DSP | nothing of ours |
| `crates/mir` | analysis | `dsp` |
| `crates/application` | use cases, commands, middleware, ports | `domain`, `dsp`, `mir` |
| `crates/adapters/*` | port implementations | `application`, `domain`, `dsp`, `mir` |
| `apps/*` | composition roots | everything |

`cargo xtask arch-check` enforces the table in CI; `cargo deny check` enforces the licence
policy (no GPL). `rust/audiofx` is outside the workspace until it is split into `dsp` and a
plugin.

Every action is a `Command` executed by `Application::execute` through a middleware chain
(`TracingMiddleware`, `MetricsMiddleware`). Logs are JSON Lines files with OpenTelemetry field
names:

```sh
infamous-audio logs query --level warn            # readable
infamous-audio logs query --command-id 12 --json  # for scripts and AI tools
infamous-audio logs settings
```

Default log directory: `~/.local/state/infamous-audio/logs` (Linux),
`~/Library/Logs/infamous-audio` (macOS). OTLP export is off unless `--otel-endpoint` is given;
`mise run observability-up` starts a local Grafana stack for it.

Checks: `mise run rs-check`.
