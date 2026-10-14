# Audio input formats — design

Date: 2026-10-14
Status: approved in conversation, awaiting written-spec review

## Goal

Let the web UI and the CLI accept audio files beyond today's hardcoded allow-list. Today the
picker's `accept=` attribute (`ui/templates/project_files.html`) and the stem filter
`Project._AUDIO_EXTS` (`ui/projects.py`) are two separate hardcoded lists
`.wav .mp3 .flac .aiff .aif .ogg .m4a`, so an uploaded `.mpeg` is written to `stems/` and then
silently hidden from the file list. The formats the product must accept:

- **MPEG family**: `.mpeg .mpg .mpga .mp2`
- **Apple variants**: `.wave .aifc .mp4 .aac .m4a`
- **Legacy**: `.wma .ra`
- **Modern extras**: `.opus .webm .amr`

## Problem

Empirical probe with the installed decoder (soundfile 0.14 / libsndfile 1.2.2), real files
encoded by ffmpeg:

| Extension | Decodes with soundfile today | Notes |
|---|---|---|
| `.mp3 .mpeg .mpg .mpga` | yes | libsndfile sniffs content, ignores the extension |
| `.mp2` | yes | MPEG Layer II |
| `.wave .aifc .caf .opus .flac` | yes | |
| `.m4a .mp4 .aac` | no | `Format not recognised` |
| `.wma` | no | `Format not recognised` |
| `.webm .amr .ra` | no | `Format not recognised` |

Two further facts:

1. `.m4a` is already in `_AUDIO_EXTS` but is **not decodable** today — a pre-existing gap
   this work closes (it will be converted at import like the other undecodable formats).
2. `.mpeg` would also be served to the browser with `Content-Type: video/mpeg`, because
   Python's `mimetypes` maps it to `video/mpeg`, which breaks playback.

The read path in the application layer is uniform: every use case (`AnalyzeTake`,
`CompareSpeed`, `VerifyGrid`, `WarpTake`, `ExtractRegion`, `RenderPreview`, `ComputeWaveform`,
`DetectOnsets`) reads input audio through the `AudioFiles` port. The lone
`librosa.load(path)` helper in `adapters/analysis/librosa_analysis.py` has no callers.

## Decisions taken

- **Decodable files keep their format and name** — uploaded `.mp3`/`.mpeg`/`.opus` files are
  copied as-is, so nothing bloats to WAV when it already works. Only formats the app cannot
  decode are converted.
- **Undecodable formats are transcoded to WAV at import** (web UI upload). The file lands in
  `stems/` as `<stem>.wav` (e.g. `kick.wma` → `kick.wav`), overwriting on name collision
  exactly as today's upload does. Downstream — peaks, analysis, playback, separation helper,
  the raw-bytes "full" quality path — needs no changes because every stem is decodable.
- **ffmpeg is an optional external binary** (`brew install ffmpeg` / `apt install ffmpeg`),
  matching the existing rubberband and separator-helper pattern. Everything decodable today
  keeps working with no ffmpeg; formats that need it reject with a clear per-file reason
  when ffmpeg is missing.
- **The CLI reads through the same decode capability**: an `AudioFiles` decorator that
  transcodes on read, so `infamous-audio tempo analyze take.m4a` works with no new command,
  flag or import step.
- **Browser playability is a separate axis**, handled by the existing preview mechanism
  (`ui/waveform_routes.py`): files the browser cannot play at "full" quality force the
  WAV preview path; the media-type map gains the MPEG family so `.mpeg` is served as
  `audio/mpeg`.
- **`tempo warp` outputs follow WAV when the source suffix is not writable by libsndfile**;
  `.mp3 → .mp3` stays as today.
- **The accepted extension list lives in the domain** as one pure constant, so the picker,
  the stem listing and the importer cannot drift apart again.

## Design

### 1. Domain — `domain/audio_formats.py` (new, pure)

- `INPUT_SUFFIXES: frozenset[str]` — every extension the product accepts as input (the list
  in Goal). Pure data, no I/O, testable without audio.
- `WRITABLE_SUFFIXES: frozenset[str]` — extensions libsndfile can *encode*
  (`.wav .mp3 .flac .ogg .opus .aiff .aif .aifc .caf …`; the test pins the exact set). Used by
  `WarpTake` to pick the output suffix: keep the source suffix when writable, else `.wav`.
  Only needed when the warp change lands.

### 2. Application — port and use case

`application/ports.py` gains:

```python
class AudioImporter(Protocol):
    def import_file(self, source: Path, dest_dir: Path) -> Path:
        """Store `source` under `dest_dir` so every reader in the app can decode it.
        Raises AudioWorkflowError when the file cannot be imported."""
```

`application/import_audio.py` (new): `ImportAudio` use case.

- `execute(sources, dest_dir) -> ImportResult` where `ImportResult` carries
  `imported: tuple[ImportedAudio, ...]` and `rejected: tuple[RejectedAudio, ...]`
  (`RejectedAudio(path, reason)`).
- Suffix check against `INPUT_SUFFIXES` before calling the port; per-file
  `AudioWorkflowError` becomes a rejection with the reason. No `soundfile`, `subprocess`,
  `json` or `tempfile` imports here (the architecture test enforces this).

### 3. Adapters — the formats live here

- `adapters/audio/transcode.py` (new): the shared decode core.
  - `available() -> bool` — `shutil.which("ffmpeg")`.
  - `transcode(source, dest, timeout=...) -> Path` — `ffmpeg -y -i <source> -c:a pcm_s16le
    <dest>`, raising `AudioWorkflowError` with an install hint when ffmpeg is missing or the
    file is not audio.
  - In-process memo keyed by `(resolved path, mtime_ns, size)` → decoded path, files in a
    `tempfile.mkdtemp` created once and removed at exit — the same module-level cache pattern
    as `_version_cache` in `adapters/separation/subprocess_separator.py`.
- `adapters/audio/importer.py` (new): `AudioFileImporter` implements `AudioImporter`.
  Try soundfile (`sf.info` probe, then copy bytes); on failure transcode via `transcode.py`.
- `adapters/audio/decoding_files.py` (new): `DecodingAudioFiles` implements the existing
  `AudioFiles` port. Delegates to `SoundfileAudioFiles`; when the probe fails, transcodes
  through `transcode.py` and delegates there. `write_clip` always delegates. This is the
  CLI's path to every new format.

### 4. Web UI

- `ui/container.py` — `UiContainer` gains an `importer: AudioImporter` field, wired in
  `local_container` (the same pattern as `separator_factory_for`), so the route and the
  factories it re-exports from `cli/container.py` share one instance.
- `ui/app.py` — upload route (`POST /projects/{name}/upload`) calls `ImportAudio` via the
  container, then redirects to the files page with `?notice=<rejected reasons>` when any
  file was rejected.
- `ui/app.py` — `project_files` route passes the accepted suffix list into the template
  (`_render_page` gains an `**extra` hook).
- `ui/templates/project_files.html` — the file input's `accept=` attribute and the hint
  line are rendered from `INPUT_SUFFIXES` instead of being hardcoded twice.
- `ui/projects.py` — the module-private `_AUDIO_EXTS` is replaced by the imported
  `INPUT_SUFFIXES` constant (line 218 is its only use).
- `ui/waveform_routes.py` — `_media_type` gains `.mpeg/.mpg/.mpga/.mp2` → `audio/mpeg`,
  `.wave` → `audio/wav`; `_UNDECODABLE` gains `.mp2 .caf .aifc` (decodable by us, not by
  browsers) so those files take the existing WAV preview path at "full" quality.

### 5. CLI

- `cli/container.py` — one `audio_files()` factory returning
  `DecodingAudioFiles(SoundfileAudioFiles())`, replacing the ten `SoundfileAudioFiles()`
  construction sites. `ui/container.py` re-exports these factories, so the UI reads get the
  same capability for free.
- `application/tempo.py` — `WarpTake.target()` keeps the source suffix only when it is in
  `WRITABLE_SUFFIXES`, else writes `.wav` (`tempo warp kick.wma` → `warped-120bpm__kick.wav`).
  Every other writer already receives an explicit `.wav` target from its caller.
- No new subcommand, flag or validation change; `AudioFilesArg --help` mentions that any
  format FFmpeg can decode is accepted.

### 6. Docs

- `README.md` — install line for ffmpeg next to the rubberband one; a "Supported input
  formats" note in the Web UI section (no such list exists today); CLI section notes the
  accepted formats.
- `CONTRIBUTING.md` — ffmpeg in test prerequisites (transcoding tests skip without it).
- `ARCHITECTURE.md` — `AudioImporter` row in the ports table; `audio/importer.py` /
  `audio/transcode.py` / `audio/decoding_files.py` rows in the adapters table.
- `docs/deployment/constraints.md` — ffmpeg as a second external binary under "Compute is
  CPU-only but shells out".
- `docs/deployment/recommendation.md` — container image / Dockerfile gains `ffmpeg`.
- `docs/deployment/platforms.md` — ARM repo note alongside `rubberband-cli` (optional).
- Skill docs that take audio (`tempo-align`, `drums-to-midi`, `bass-to-midi`) — ffmpeg note
  beside their existing rubberband note.
- `CHANGELOG.md` — no manual edit; commitizen generates it from the commit
  (`feat(ui): accept more audio input formats`).

## Alternatives considered

- **Accept only what we decode today** — widest possible picker with no new dependency, but
  `.wma .ra .m4a .mp4 .webm .amr` stay broken, which is what the user asked for.
- **Lazy conversion to a cache** — keep originals, convert on first read. Preserves the
  original file, but every read path (including raw-bytes playback, the separation helper and
  the direct `soundfile.info` calls in `ui/waveform_routes.py`) must route through the cache.
- **Import-time conversion (chosen)** — one place to change, and afterwards every consumer —
  including the browser and the separator helper — sees a decodable file. Costs disk space
  for the converted file, which the preview cache already does.

## Testing (TDD, test first, watch it fail)

1. `tests/test_domain_audio_formats.py` — `INPUT_SUFFIXES` contains the intended extensions,
   rejects nothing in the set, case-insensitive lookup helper if used.
2. `tests/test_import_audio.py` (new) — use case with a stub importer: accepts a valid file,
   rejects an unknown suffix with a reason, converts nothing itself.
3. `tests/test_audio_importer.py` (new) — soundfile path copies a real tiny WAV; ffmpeg
   path transcodes a real `.wma`/`.mp4` (marked `skipif not shutil.which("ffmpeg")`);
   raises `AudioWorkflowError` with the install hint when ffmpeg is missing.
4. `tests/test_decoding_files.py` (new) — delegates on decodable input, falls back to the
   transcoder otherwise, `write_clip` always delegates.
5. `tests/test_application.py` — `WarpTake` output suffix: `.mp3` kept, `.wma` → `.wav`.
6. Route tests — upload converts an undecodable file to `.wav` in `stems/`; junk uploads
   produce the `?notice=`; the rendered `accept=` list matches `INPUT_SUFFIXES`.
7. `tests/test_architecture.py` — stays green (layer directions unchanged).

## Scope

In: upload route, file picker, stem listing, `AudioFiles` read path (CLI + UI), `WarpTake`
output naming, media types, docs.

Out: cloud storage/separation adapters, new CLI commands, transcoding on the export/bounce
path (outputs are already WAV), persistent transcoding cache (the in-process memo covers a
command run), changes to the separator helper.

## Risks

- **ffmpeg build quality** — Homebrew/Debian ffmpeg handles `.wma .ra .amr` via bundled
  decoders; minimal builds may not. The tests pin the formats we claim; a weaker ffmpeg is
  caught by the route tests.
- **Upload size and time** — a large `.wma` is converted once at upload; on weak machines this
  is slower than the current blind copy. The upload is synchronous today, so this matches
  existing behaviour.
- **Wrong content, right extension** — a `.mp3` that is actually video: soundfile's probe
  fails, ffmpeg fails, and the user gets the rejection notice. That is today's silent-write
  behaviour improved, not new.
