## v0.11.0 (2026-10-15)

### Feat

- **ui**: fix compressor panel open and wire up real presets
- **routes**: finalize mix renders via mix_render_mode (loudness default, true-peak ceiling)
- **settings**: add mix_render_mode (loudness|peak, default loudness)
- **loudness**: add finalize_mix_bus with loudness/peak modes
- **signal**: add 4x-oversampled true_peak helper
- compressor detail panel + wasm bridge (WIP, known broken)
- **audiofx**: add Python domain layer, plugin store, UI routes, tests
- **audiofx**: add analysis, history, wasm bridge, py bridge
- **audiofx**: implement VCA compressor algorithm with tests
- add stub modules for audiofx crate
- scaffold audiofx crate with type definitions

### Fix

- **ci**: build audiofx Rust artifacts in check and e2e jobs
- **architecture**: keep json out of the domain layer
- add chrome debug browser skill
- **audiofx**: alias compress import in py_bridge to avoid redefinition

## v0.10.0 (2026-10-14)

### Feat

- **ui**: render file picker from INPUT_SUFFIXES
- **ui**: route uploads through ImportAudio with rejection notices
- **cli**: wire DecodingAudioFiles via audio_files() factory
- **cli**: wire DecodingAudioFiles and fix WarpTake output suffix
- **adapters**: add DecodingAudioFiles decorator
- **adapters**: add AudioFileImporter
- **adapters**: add AudioImporter port and transcode core
- **application**: add ImportAudio use case
- **domain**: add accepted and writable audio suffixes

### Fix

- **ui**: serve mpeg as audio/mpeg and preview undecodable formats

## v0.9.0 (2026-10-08)

### Feat

- **ui**: custom caret and touch-size buttons on group headers
- **ui**: put the download-all buttons on the group header rows

## v0.8.0 (2026-10-08)

### Feat

- **waveforms**: build bounce and mixdown payloads from one helper
- **waveforms**: show auditioned channel count per lane
- **waveforms**: pan slider with localStorage persistence
- **player**: per-lane stereo panner with mono compensation
- **waveforms**: apply stem pan in the region mixdown
- **waveforms**: apply stem pan in the project bounce
- **waveforms**: report source channel count per lane
- **settings**: add mono_pan_compensation and expose it to the mixer
- **domain**: add W3C stereo panner curve as apply_pan
- **ui**: download all button on region and per-tempo groups
- **ui**: download all button on each tempo group in outputs
- **ui**: consent-based helper install, update banner and version management
- **separation**: add the separator release workflow
- **separation**: sign the separator manifest with the real public key
- **separation**: add the infamous-audio-separate helper package
- **ui**: configure stem separation in settings
- **ui**: separate stems and remove instruments from the Files page
- **separation**: download, verify and manage helper installs
- **separation**: run the separator helper as a subprocess
- **separation**: add separator port, records and SeparateMix use case
- **separation**: verify a signed separator manifest
- **jobs**: add a small background job runner
- **domain**: add stem separation types

### Fix

- **domain**: compute the pan-zero mono gain in float64
- **ui**: keep group zip names ascii and cover the download-all routes
- **separation**: never replace a file the separation did not make
- **separation**: honest job outcomes, device setting, helper env and consent guard
- **separation**: trust the owner's actual signing key
- **ui**: tell the truth about cancelled installs and never activate during a separation
- **separation**: lock numpy and torch for every platform and harden the signing job
- **ui**: harden separation settings parsing and share the manifest url rule
- **ui**: allow one separation per project at a time
- **separation**: keep concurrent installs from sweeping each other's staging
- **separation**: lock installs, refuse redirect downgrades and harden activation
- **separation**: tolerate PermissionError when signalling an exited process group
- **separation**: kill the helper's whole process group on cancel
- **separation**: single-source the record suffix and tighten result validation
- **separation**: validate the separator result before publishing
- **separation**: validate manifest fields and harden version ordering
- **jobs**: never leave a key busy and report cancelling until the thread exits
- **domain**: make HelperVersion.is_compatible a property

### Refactor

- **separation**: model entries list their files

## v0.7.0 (2026-10-06)

### Feat

- **ui**: pitch fields and pitch-aware warped outputs
- **tempo**: shift pitch while warping, or on its own
- **adapters**: record warps in a JSON sidecar
- **stretching**: pass pitch shift to rubberband
- **domain**: add Pitch and WarpedName value objects

### Fix

- **ui**: trust the warp sidecar over the name and ignore orphan sidecars

## v0.6.1 (2026-10-05)

### Fix

- **ci**: run the e2e task without the unit-test coverage gate
- **ui**: answer 404 when an output vanishes while its peaks are computed

## v0.6.0 (2026-10-05)

### Feat

- **ui**: commit request-scoped workspaces after successful responses
- **ui**: add ServerConfig and UiContainer with local composition root
- **settings**: add per-user settings port with local adapter
- **storage**: add ProjectStorage port and local filesystem adapter
- **domain**: add project, org and user id types and storage errors

### Fix

- **hooks**: stop pre-commit and Entire hook wrappers from looping
- **ui**: log commit failures and keep list_all out of the request scope

### Refactor

- **ui**: build server config explicitly and reload through the app factory
- **ui**: replace module globals with create_app and UiContainer

## v0.5.0 (2026-10-05)

### Feat

- **security**: scan pushed commits and pushes to main for secrets
- **security**: add gitleaks secret scanning to pre-commit and CI

### Fix

- **security**: keep pre-push gitleaks command on one line

## v0.4.0 (2026-10-05)

### Feat

- **docs**: add MkDocs site with deployment research, served by the UI at /manual

## v0.3.3 (2026-10-05)

### Refactor

- **ui**: define mixdown orange as a theme token

## v0.3.2 (2026-10-04)

### Fix

- **ci**: only bootstrap baseline tag when no release tag exists

## v0.3.1 (2026-10-04)

### Fix

- **ci**: backfill missing tags and push annotated release tags

## v0.3.0 (2026-10-04)

### Feat

- **ui**: categorize outputs, add mixdowns section, play and preview output wavs
- **ui**: metadata filenames and embedded markers for region exports
- **ui**: track headers, regions track and per-stem normalize
- **ui**: add waveforms, regions, playback, settings and shortcuts
- **ui**: launch in browser; ship UI as subcommand and binary
- **ui**: add local web UI with project sidebar

### Fix

- **ci**: bootstrap baseline tag so commitizen can bump
- **security**: copy exports inside an explicit allow-list guard
- **security**: restrict export folders, add host/origin guard, name redirects
- **ui**: check redirect targets for host and scheme
- **ui**: validate project names and sanitize paths and redirects

## v0.2.0 (2026-10-04)

### Feat

- **cli**: add --no-report and --md flags to tempo analyze
- **skills**: add `infamous-audio skills install` CLI command

### Fix

- **ci**: set relative_files = true in coverage config
- **ci**: add uv to mise tools so CI runner can install it
- **types**: resolve all mypy --strict errors (37 → 0)

### Refactor

- rename infrastructure → adapters with clean architecture
