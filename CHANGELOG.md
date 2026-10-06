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
