# Cloud-ready foundations, spec 1a: storage seam, app factory, config

Status: draft for review. Date: 2026-10-05.
Context: [Web UI deployment research](../../deployment/index.md).

## Purpose

Public users with persistent accounts are an eventual goal. Hosting is blocked by code, not by
platform: the UI assumes one user, a local disk, and import-time global state. This spec adds the
seams that make a hosted variant possible **without changing the desktop experience**. It
deliberately builds no cloud, auth or database code.

## Roadmap this belongs to

| # | Spec | Delivers |
|---|---|---|
| **1a** | **Seam and config (this spec)** | Storage port with workspaces, project ids, org-scoped keys, app factory, config and settings split |
| 1b | Tenancy and authorization | User, Org, Project, Membership, Role (admin, editor, viewer), `can()`, metadata port, implicit local org and admin |
| 2 | Admin UI | Orgs, members, project grants, roles |
| 3 | Hosted auth | Managed identity provider (Google, GitHub, email/password; Meta later), sessions, personal org on first login, refusing default credentials off loopback |
| 4 | Cloud adapters | Object-store storage, managed database, signed URLs, job runner, Dockerfile, `hosted` mode flag, desktop-only route flags |
| 5 | Abuse and cost controls | Quotas, upload and rate limits, retention |

## Hard constraint

**The local build must work with zero configuration and no cloud dependencies installed.** One
codebase and one set of routes, with two composition roots (`local` now, `hosted` in spec 4).
Cloud SDKs live in an optional extra, are imported lazily by the hosted root only, and are
excluded from the PyInstaller binaries. A test enforces that nothing on the local path imports
`adapters.cloud`.

## Current state (what this changes)

- `ui/app.py` builds `app`, `_store` and `_settings` at import time. `server.py` sets
  `INFAMOUS_AUDIO_ALLOWED_HOSTS` in `os.environ` for `app.py` to read.
- `waveform_routes.py` and `zip_routes.py` import `ui_app` back to reach `ui_app._store` and
  `ui_app._settings`.
- `Project` is a bundle of `Path` properties (about 35 route sites use them). librosa, soundfile
  and the `rubberband` subprocess need real files on disk.
- `AppSettings` mixes a server concern (`projects_root`) with per-user ones (shortcuts,
  normalize targets, export roots).

## Design

### A. Ports, ids and the workspace

New pure types in `domain/` (frozen dataclasses or `NewType`; no `dict[str, ...]`): `OrgId`,
`ProjectId`, `ProjectRef(org_id, project_id)`, `ProjectInfo(ref, name)`.

New port in `application/ports.py`:

```python
class Workspace(Protocol):
    @property
    def path(self) -> Path: ...  # a real local folder laid out like a project today
    def commit(self) -> None: ...  # persist changes; no-op for the local adapter


class ProjectStorage(Protocol):
    def list_projects(self, org: OrgId) -> list[ProjectInfo]: ...
    def get_project(self, ref: ProjectRef) -> ProjectInfo | None: ...
    def create_project(self, org: OrgId, name: str) -> ProjectInfo: ...
    def delete_project(self, ref: ProjectRef) -> None: ...
    def open_workspace(self, ref: ProjectRef) -> AbstractContextManager[Workspace]: ...
```

Why workspaces and not byte streams: the audio code needs real files, so a stream-based port
would rewrite the domain, use cases and adapters. A workspace gives the code a local folder; the
adapter decides how it is filled and persisted.

Storage is keyed by **org and project id**, never by user: `orgs/<org_id>/projects/<project_id>/`.
Access is decided separately by memberships (spec 1b). Ids, not names, form the key so a rename
never moves files.

**Local adapter** (`adapters/storage/local.py`):

- `project_id` is the existing folder name; the org is the constant `LOCAL_ORG`. No files move,
  and existing URLs (`/projects/{name}`) keep working.
- The workspace is the project folder itself; `commit()` does nothing; nothing is copied.
- The path-safety code (`_direct_child`, `_safe_child`, the name whitelist, no symlink delete)
  moves here unchanged, with its tests.
- `root` stays settable, because the Settings page edits the projects folder in local mode.

**Routes.** `Project` stays the `Path`-based view it is today, so the domain, use cases and route
bodies do not change. A FastAPI dependency opens the workspace, builds the `Project` from
`workspace.path`, and calls `commit()` after a successful mutation.

### B. App factory, config and settings

```python
@dataclass(frozen=True)
class UiContainer:
    config: ServerConfig
    storage: ProjectStorage
    user_settings: UserSettingsRepository


def create_app(container: UiContainer) -> FastAPI: ...
```

- The container lives on `app.state` and routes receive it via `Depends(get_container)`. The
  waveform and zip routers use that dependency, which removes the `ui_app` back-reference.
- `ui/container.py` gains `local_container(config)`, the only composition root in 1a.
- **Config splits in two.**
    - `ServerConfig` (frozen, from CLI args and env): `data_dir` (default `~/.infamous-audio`)
      and `allowed_hosts`. It replaces the `PROJECTS_ROOT` and `SETTINGS_PATH` constants and the
      env read in `app.py`.
    - `UserSettings`: `playback_quality`, `shortcuts`, `normalize_*`, `export_roots`, behind a
      `UserSettingsRepository` port keyed by `UserId`. The local adapter is today's
      `settings.json` with one fixed user, so **the file format is unchanged**.
    - `projects_root` moves into the local storage adapter's config.
- **Entry points.** `server.py` builds `ServerConfig` from its args and passes it in; it no longer
  mutates `os.environ`. `--reload` needs an import string, so uvicorn uses `factory=True` with
  `create_default_app()`, which reads the config from env (reload child only). Module-level `app`
  remains a thin `create_default_app()` call so `python -m infamous_audio.ui` and existing imports
  keep working.
- **Not in 1a:** a `mode` flag. Only one composition root exists, so nothing needs selecting.

### C. Migration, errors, testing

**Migration: none.** Project ids equal folder names, the org is `LOCAL_ORG`, and no new files are
written on desktop. `settings.json` is read and written in the same format.

**Errors.** The storage port raises domain errors (for example `InvalidProjectName`) instead of
bare `ValueError`; `get_project` returns `None` for "not found". Routes map them to today's
responses. If `commit()` fails the route reports the error and does not show success (a no-op
locally, required by the cloud adapter later).

**Testing.**

- A `ProjectStorage` **contract suite**, parametrized over adapters. Only the local adapter exists
  in 1a; the cloud adapter in spec 4 must pass the same suite.
- Path-safety tests move to the adapter with their cases intact.
- Architecture tests: new domain types stay pure; `ui/` and `cli/` must not import
  `adapters.cloud`.
- A `create_app(test_container(tmp_path))` fixture replaces patching of `_store` and `_settings`
  (about 59 references). The existing unit tests and the Playwright e2e suite must pass with edits
  only where they patched those globals.
- A golden test opens a fixture project folder laid out exactly as today.
- A zero-config smoke test: a fresh `HOME` starts the UI, creates a project and runs analysis.

## Exit criteria

1. `mise run check` and `mise run e2e` are green.
2. Desktop behaviour is identical; existing `~/.infamous-audio` projects and settings load
   untouched.
3. No new runtime dependencies.
4. `ui/app.py` has no module-level mutable state beyond the default `app`, and the routers no
   longer import `ui_app`.
5. The release binaries build as before, with no size change beyond noise.

## Out of scope

Cloud or object-store code, signed URLs, authentication, a database, background jobs, an admin UI,
a `mode` flag, URL changes, and any change to the audio domain or use cases.

## Open questions deferred to later specs

- Project URL scheme once ids are not folder names (1b or 4).
- Which managed identity provider and which managed database (specs 3 and 4).
- Whether hosted analysis and stretching must become asynchronous jobs, pending a benchmark of a
  real 16-stem project.
