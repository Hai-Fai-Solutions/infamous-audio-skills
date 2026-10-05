# Cloud-ready foundations 1a Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a workspace-based `ProjectStorage` port, an app factory with an explicit container, and a server-config / per-user-settings split, with desktop behaviour unchanged.

**Architecture:** Pure org/project/user id types in `domain/`; `ProjectStorage` and `Workspace` ports in `application/ports.py`; a local filesystem adapter in `adapters/storage/`. `ui/app.py` becomes `create_app(container)`; routes receive a `UiContainer` through `Depends(get_container)`. A request-scoped workspace scope commits workspaces after successful responses (a no-op locally).

**Tech Stack:** Python 3.11, FastAPI/Starlette, uvicorn, pytest, mypy `--strict`, ruff, Playwright (e2e).

**Spec:** `docs/superpowers/specs/2026-10-05-cloud-ready-storage-seam-design.md`

**Branch:** work on `feat/cloud-ready-1a`, created from `docs/cloud-ready-1a-spec`. `main` rejects direct commits (pre-commit `no-commit-to-branch`). Commits are conventional (commitizen runs in `commit-msg`).

## Global Constraints

- The local build works with **zero configuration and no cloud dependencies installed**.
- No new runtime dependencies in `pyproject.toml`.
- `ui/` and `cli/` must not import `infamous_audio.adapters.cloud` (enforced by a test in Task 8).
- `settings.json` keeps its current format (keys: `projects_root`, `playback_quality`, `shortcuts`, `normalize_target_lufs`, `normalize_peak_ceiling_db`, `export_roots`).
- No `dict[str, ...]` anywhere; use dataclasses, `TypedDict` or typed entities.
- `mypy --strict` clean (`mise run typecheck`); ruff clean; layer rules in `tests/test_architecture.py` hold.
- Local project id equals the project folder name; the local org is `LOCAL_ORG = OrgId("local")`; the local user is `LOCAL_USER = UserId("local")`.
- Existing unit tests and the Playwright e2e suite keep passing, edited only where they patched `ui_app._store` / `ui_app._settings`.

## Review Focus

Failure modes the spec implies but no task's main tests cover; each has a pinning test in the named task.

1. Two overlapping requests must each commit only their own workspaces (Task 7).
2. Legacy `settings.json` shapes: only `projects_root`, unknown extra keys, wrong types, corrupt JSON all load as today (Task 3).
3. After the Settings page changes the projects folder, the very next request lists projects from the new folder and the export allow-list uses it (Task 5).
4. A failing `commit()` on a mutating request returns 500, never a 2xx (Task 7).
5. `INFAMOUS_AUDIO_ALLOWED_HOSTS` with blanks, spaces and mixed case parses as today, and importing `infamous_audio.ui.app` creates no folders under `HOME` (Tasks 4 and 5).

## File Structure

| File | Responsibility |
|---|---|
| `domain/projects.py` (new) | Ids, `ProjectRef`, `ProjectInfo`, `LOCAL_*`, name validation |
| `domain/errors.py` | Add `InvalidProjectName`, `ProjectNotFound`, `UnknownOrg` |
| `application/ports.py` | Add `Workspace`, `ProjectStorage` |
| `adapters/storage/safe_paths.py` (new) | `direct_child`, `safe_child` (moved from `ui/projects.py`) |
| `adapters/storage/local.py` (new) | `LocalWorkspace`, `LocalProjectStorage` |
| `ui/settings.py` | Add `UserSettings`, `UserSettingsRepository`, `LocalUserSettings` |
| `ui/config.py` (new) | `ServerConfig` |
| `ui/container.py` | Add `UiContainer`, `get_container`, `ContainerDep`, `local_container` |
| `ui/projects.py` | `ProjectStore` becomes a facade over `ProjectStorage` |
| `ui/app.py`, `ui/waveform_routes.py`, `ui/zip_routes.py` | Routers plus `create_app`; no module-level state |
| `ui/server.py`, `ui/__main__.py` | Build config, reload via factory |
| `ui/workspace_scope.py` (new) | Request-scoped workspace registry and commit middleware |
| `tests/helpers.py` (new) | `local_container_for(tmp_path)`, `local_store(root)` |

---

### Task 1: Domain types and errors

**Files:**
- Create: `src/infamous_audio/domain/projects.py`, `tests/test_domain_projects.py`
- Modify: `src/infamous_audio/domain/errors.py`, `src/infamous_audio/ui/projects.py` (import `is_valid_project_name`, `MAX_NAME_LENGTH`, `VALID_NAME_CHARS` from the domain; keep the names importable from `ui.projects`)

**Interfaces:**
- Produces (`domain/projects.py`): `OrgId`, `ProjectId`, `UserId` (`NewType` of `str`); `LOCAL_ORG`, `LOCAL_USER`; frozen `ProjectRef(org_id: OrgId, project_id: ProjectId)`; frozen `ProjectInfo(ref: ProjectRef, name: str)`; `VALID_NAME_CHARS: frozenset[str]`; `MAX_NAME_LENGTH = 100`; `is_valid_project_name(name: str) -> bool` (same rules as today).
- Produces (`domain/errors.py`): `InvalidProjectName(AudioWorkflowError, ValueError)`, `ProjectNotFound(AudioWorkflowError)`, `UnknownOrg(AudioWorkflowError)`.

- [ ] **Step 1: Write failing tests** in `tests/test_domain_projects.py`: parametrized `test_valid_names` (`"my-session"`, `"A b_1"`), `test_invalid_names` (`""`, `"."`, `".."`, `" x"`, `"x "`, `"a/b"`, `"a\x00b"`, `"x" * 101`), `test_project_ref_is_hashable_and_equal`, `test_local_ids` (`LOCAL_ORG == "local"`, `LOCAL_USER == "local"`), `test_invalid_project_name_is_a_value_error`.
- [ ] **Step 2: Run** `uv run pytest --no-cov -q tests/test_domain_projects.py` — expect FAIL (module missing).
- [ ] **Step 3: Implement** the module and errors above; move the name-validation code out of `ui/projects.py` (leave an import so `from infamous_audio.ui.projects import is_valid_project_name` still works).
- [ ] **Step 4: Run** `uv run pytest --no-cov -q` and `uv run mypy src` — expect all pass.
- [ ] **Step 5: Commit** `feat(domain): add project, org and user id types and storage errors`.

### Task 2: Storage ports and local adapter

**Files:**
- Create: `src/infamous_audio/adapters/storage/__init__.py`, `safe_paths.py`, `local.py`, `tests/test_project_storage_contract.py`
- Modify: `src/infamous_audio/application/ports.py`, `src/infamous_audio/ui/projects.py` (import `direct_child` / `safe_child`; keep `_safe_child` and `_project_dir` importable from `ui.projects`)

**Interfaces:**
- Consumes: Task 1 types and errors.
- Produces (`ports.py`): `Workspace` Protocol (`path` property -> `Path`; `commit() -> None`); `ProjectStorage` Protocol: `list_projects(org: OrgId) -> list[ProjectInfo]`, `get_project(ref: ProjectRef) -> ProjectInfo | None`, `create_project(org: OrgId, name: str) -> ProjectInfo`, `delete_project(ref: ProjectRef) -> None`, `open_workspace(ref: ProjectRef) -> AbstractContextManager[Workspace]`.
- Produces (`safe_paths.py`): `direct_child(base: Path, name: str) -> Path | None`, `safe_child(base: Path, filename: str) -> Path | None` — the existing `_direct_child` / `_safe_child` logic, unchanged.
- Produces (`local.py`): `LocalProjectStorage(root: Path)` with a settable `root` property, implementing `ProjectStorage` for `LOCAL_ORG` only; its workspace is the project folder and `commit()` does nothing.

- [ ] **Step 1: Write the contract tests** in `tests/test_project_storage_contract.py`, parametrized over a `storage` fixture that returns `LocalProjectStorage(tmp_path / "projects")` (a list of factories, so spec 4 adds one): `test_create_then_get_and_list` (sorted by name), `test_create_is_idempotent`, `test_invalid_names_raise_invalid_project_name` (`""`, `".."`, `"a/b"`, `"a\x00b"`, `" lead"`, 101 chars), `test_get_rejects_traversal_returns_none` (`"../x"`, `"a/../b"`, `"a/b"`), `test_get_missing_returns_none`, `test_list_ignores_files_and_invalid_names`, `test_delete_removes_project`, `test_delete_refuses_symlink` (symlink to an outside folder; folder and its contents survive), `test_workspace_is_project_folder_and_commit_is_noop`, `test_workspace_of_missing_project_raises_project_not_found`, `test_other_org_is_empty` (list `[]`, get `None`, create and open raise `UnknownOrg`).
- [ ] **Step 2: Run** `uv run pytest --no-cov -q tests/test_project_storage_contract.py` — expect FAIL.
- [ ] **Step 3: Add the Protocols** to `ports.py` and implement `safe_paths.py` and `local.py`, porting the logic from `ui/projects.py` (`ProjectStore` list/get/create/delete, `_direct_child`, `_safe_child`, `_project_dir`). `create_project` raises `InvalidProjectName` for invalid names. `ProjectInfo.ref.project_id` is the folder name.
- [ ] **Step 4: Run** `uv run pytest --no-cov -q`, `uv run mypy src` and `uv run pytest --no-cov -q tests/test_architecture.py` — expect pass.
- [ ] **Step 5: Commit** `feat(storage): add ProjectStorage port and local filesystem adapter`.

### Task 3: User settings port

**Files:**
- Modify: `src/infamous_audio/ui/settings.py`, `src/infamous_audio/ui/export_roots.py`
- Test: `tests/test_settings.py`

**Interfaces:**
- Consumes: `UserId`, `LOCAL_USER` (Task 1); existing `AppSettings`, `SettingsStore`.
- Produces (`ui/settings.py`): frozen `UserSettings` (fields of `AppSettings` except `projects_root`, same defaults); `UserSettingsRepository` Protocol: `load(user: UserId) -> UserSettings`, `save(user: UserId, settings: UserSettings) -> None`; `LocalUserSettings(store: SettingsStore)` — single-user adapter (ignores `user`). `save` preserves the stored `projects_root`.
- Produces: `allowed_export_roots(settings: UserSettings, store_root: Path, picked: Iterable[str])` (type change only).
- The port lives in `ui/settings.py` because `UserSettings` holds `ShortcutBinding` (a `ui` type); moving shortcuts inward is out of scope.

- [ ] **Step 1: Write failing tests** in `tests/test_settings.py`: `test_local_user_settings_round_trip`; `test_save_preserves_projects_root`; `test_written_file_keeps_format` (exact key set listed in Global Constraints); `test_legacy_file_with_only_projects_root_loads_defaults`; `test_unknown_keys_are_ignored`; `test_wrong_types_fall_back_to_defaults`; `test_corrupt_json_loads_defaults`.
- [ ] **Step 2: Run** `uv run pytest --no-cov -q tests/test_settings.py` — expect new tests FAIL.
- [ ] **Step 3: Implement** `UserSettings`, the Protocol and `LocalUserSettings` (wraps `SettingsStore`; map by `dataclasses.replace` onto the loaded `AppSettings`); update `export_roots.py` types.
- [ ] **Step 4: Run** `uv run pytest --no-cov -q` and `uv run mypy src` — pass.
- [ ] **Step 5: Commit** `feat(settings): add per-user settings port with local adapter`.

### Task 4: Server config and container

**Files:**
- Create: `src/infamous_audio/ui/config.py`, `tests/helpers.py`, `tests/test_ui_config.py`
- Modify: `src/infamous_audio/ui/container.py`

**Interfaces:**
- Consumes: Tasks 2 and 3.
- Produces (`ui/config.py`): frozen `ServerConfig(data_dir: Path = Path.home() / ".infamous-audio", allowed_hosts: frozenset[str] = frozenset())` with `settings_path` property (`data_dir / "settings.json"`), `default_projects_root` property (`data_dir / "projects"`) and classmethod `from_env() -> ServerConfig` that parses `INFAMOUS_AUDIO_ALLOWED_HOSTS` (comma separated, stripped, lower-cased, blanks dropped).
- Produces (`ui/container.py`, alongside the existing re-exports): frozen `UiContainer(config: ServerConfig, storage: ProjectStorage, user_settings: UserSettingsRepository, local_storage: LocalProjectStorage | None = None)`; `local_container(config: ServerConfig) -> UiContainer` (storage root = `projects_root` from `settings.json` if the file exists, else `config.default_projects_root`; `local_storage` is the same object as `storage`); `get_container(request: Request) -> UiContainer` (reads `request.app.state.container`); `ContainerDep = Annotated[UiContainer, Depends(get_container)]`.
- Produces (`tests/helpers.py`): `local_container_for(tmp_path: Path) -> UiContainer` (data dir `tmp_path / "data"`, hosts `{"testserver"}`); `local_store(root: Path) -> ProjectStore` is added in Task 5.

- [ ] **Step 1: Write failing tests** in `tests/test_ui_config.py`: `test_from_env_parses_hosts` (`" Studio.LAN , ,b "` -> `{"studio.lan", "b"}`), `test_from_env_empty`, `test_paths_derive_from_data_dir`, `test_fresh_data_dir_uses_default_projects_root`, `test_existing_settings_projects_root_wins`, `test_local_container_exposes_same_storage_object`, `test_building_container_creates_no_folders` (fresh `tmp_path`, nothing created until a project is).
- [ ] **Step 2: Run** `uv run pytest --no-cov -q tests/test_ui_config.py` — expect FAIL.
- [ ] **Step 3: Implement** `config.py` and the container additions. Building a container must not touch the filesystem.
- [ ] **Step 4: Run** `uv run pytest --no-cov -q` and `uv run mypy src` — pass.
- [ ] **Step 5: Commit** `feat(ui): add ServerConfig and UiContainer with local composition root`.

### Task 5: App factory, facade and test migration (atomic)

This task cannot be split: the module-level globals are replaced everywhere at once and every test that patches them moves to the new fixture.

**Files:**
- Modify: `src/infamous_audio/ui/projects.py`, `src/infamous_audio/ui/app.py`, `src/infamous_audio/ui/waveform_routes.py`, `src/infamous_audio/ui/zip_routes.py`, `tests/conftest.py`, `tests/e2e/conftest.py`, `tests/helpers.py`, and the tests listed below
- Tests touched: `tests/test_ui.py`, `tests/test_artifact_tree.py`, `tests/test_project_model.py`, `tests/test_security.py`, `tests/test_settings.py`, `tests/test_guard.py`, `tests/test_manual.py`, `tests/test_zip_routes.py`, `tests/test_waveform_routes.py`

**Interfaces:**
- Consumes: Tasks 2 to 4.
- Produces (`ui/projects.py`): `ProjectStore(storage: ProjectStorage, org: OrgId = LOCAL_ORG)` with `list_all() -> list[Project]`, `get(name: str) -> Project | None`, `create(name: str) -> Project`, `delete(name: str) -> None`; no `root`. `Project(name, path)` is unchanged. `get` builds the `Project` from the storage workspace path.
- Produces (`ui/app.py`): `create_app(container: UiContainer) -> FastAPI`, `create_default_app() -> FastAPI` (`create_app(local_container(ServerConfig.from_env()))`), module-level `app = create_default_app()`. All routes live on `APIRouter`s; `create_app` sets `app.state.container`, `app.state.allowed_hosts` (a mutable `set[str]` from `config.allowed_hosts`) and `app.state.picked_export_roots` (`set[str]`), and adds `HostOriginGuard`, the routers, `/static` and the manual mount.
- Produces: every route takes `container: ContainerDep` and uses `ProjectStore(container.storage)` and `container.user_settings.load(LOCAL_USER)`; routes that change the projects folder use `container.local_storage` and return the existing error partial when it is `None`. `waveform_routes._project` becomes `_project(container: UiContainer, name: str) -> Project`.
- Produces (`tests/helpers.py`): `local_store(root: Path) -> ProjectStore` and fixture-style `make_app(tmp_path) -> tuple[FastAPI, UiContainer]`.

- [ ] **Step 1: Write the new fixture and one failing test** — in `tests/conftest.py` add `ui_env(tmp_path)` returning a small frozen dataclass `UiEnv(app, client, container, projects_root, settings_path)` built from `create_app(local_container_for(tmp_path))` with `picked_export_roots` seeded as today. Add `tests/test_app_factory.py::test_two_apps_do_not_share_state` (two `create_app` calls with different temp data dirs; a project created in one is absent in the other) and `test_importing_app_module_creates_no_folders` (subprocess with a temp `HOME`, import `infamous_audio.ui.app`, assert `HOME` stays empty).
- [ ] **Step 2: Run** `uv run pytest --no-cov -q tests/test_app_factory.py` — expect FAIL.
- [ ] **Step 3: Convert `ProjectStore`** to the facade, then convert `app.py`: replace `@app.get/post` with `@router.get/post`, build the app inside `create_app`, and replace every `_store.*` and `_settings.*` use with the container (`root` uses become `container.local_storage.root`). Make `static` mounting and `mkdir` happen inside `create_app`, not at import. Convert `waveform_routes.py` and `zip_routes.py` to `ContainerDep` and delete their `from infamous_audio.ui import app as ui_app` imports.
- [ ] **Step 4: Migrate tests** — replace `ProjectStore(root=X)` with `local_store(X)`; replace `patch.object(ui_module, "_store", …)` / `monkeypatch.setattr(ui_app, "_settings", …)` fixtures with `ui_env`; point `ui_app.app` users at `ui_env.app` where they need isolation; `tests/e2e/conftest.py` builds `create_app(local_container_for(...))` and serves that app. Keep the allowed-hosts and `picked_export_roots` seeding behaviour.
- [ ] **Step 5: Add the Settings-folder test** `tests/test_settings.py::test_changing_projects_folder_applies_to_next_request`: save a new folder through the route; the next `GET /` lists projects from the new folder; an export to a path under it passes the allow-list.
- [ ] **Step 6: Run** `uv run pytest --no-cov -q`, `uv run mypy src`, `uv run ruff check src tests` — expect pass. Then `mise run e2e` — expect all 18 pass.
- [ ] **Step 7: Commit** `refactor(ui): replace module globals with create_app and UiContainer`.

### Task 6: Entry points

**Files:**
- Modify: `src/infamous_audio/ui/server.py`, `tests/test_ui_server.py`

**Interfaces:**
- Consumes: Task 5 (`create_app`, `create_default_app`, `local_container`).
- Produces: `serve(host, port, *, reload, open_browser)` and `main(argv)` keep their signatures. `serve` builds `ServerConfig(allowed_hosts=…)` from `--host` (via the existing `_extra_host`) merged with `ServerConfig.from_env()`, and passes `create_app(local_container(config))` to `uvicorn.run`. It no longer assigns `os.environ`. With `reload=True` it calls `uvicorn.run("infamous_audio.ui.app:create_default_app", factory=True, host=…, port=…, reload=True)`, passing the extra host to the reload child through `INFAMOUS_AUDIO_ALLOWED_HOSTS` in the child environment only.

- [ ] **Step 1: Update tests** in `tests/test_ui_server.py`: `test_main_starts_server_and_opens_browser` asserts the app passed to `uvicorn.run` is a `FastAPI` instance whose `state.container` is a `UiContainer`; `test_main_no_browser_flag_skips_opening` asserts the factory import string and `factory=True`; add `test_custom_host_is_allowed_without_touching_environ` (`os.environ` unchanged after `main(["--host", "studio.lan"])` with `uvicorn.run` patched; the app's `state.allowed_hosts` contains `"studio.lan"`).
- [ ] **Step 2: Run** `uv run pytest --no-cov -q tests/test_ui_server.py` — expect FAIL.
- [ ] **Step 3: Implement** the change in `server.py`; `__main__.py` and `cli/app.py`'s `ui` command need no signature change.
- [ ] **Step 4: Run** `uv run pytest --no-cov -q`, then start `uv run python -m infamous_audio.ui --no-browser --reload --port 18999` in the background, `curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18999/` expecting `200`, and stop it.
- [ ] **Step 5: Commit** `refactor(ui): build server config explicitly and reload through the app factory`.

### Task 7: Request-scoped workspaces and commit-on-success

**Files:**
- Create: `src/infamous_audio/ui/workspace_scope.py`, `tests/test_workspace_scope.py`
- Modify: `src/infamous_audio/ui/projects.py`, `src/infamous_audio/ui/app.py`

**Interfaces:**
- Consumes: Tasks 2 and 5.
- Produces (`workspace_scope.py`): `WorkspaceScope` (holds an `ExitStack` and the entered `Workspace` list; `enter(cm: AbstractContextManager[Workspace]) -> Workspace`, `commit_all() -> None`, `close() -> None`); `current_scope: ContextVar[WorkspaceScope | None]`; `WorkspaceScopeMiddleware(app: ASGIApp)` (pure ASGI): creates a scope per HTTP request, holds back `http.response.start`, and for status below 400 runs `commit_all()` before forwarding it; if `commit_all()` raises it sends a `500` text response instead; always calls `close()`.
- `ProjectStore.get` enters its workspace through the active scope when one exists, and otherwise through a transient `with` block (local behaviour as before).

- [ ] **Step 1: Write failing tests** in `tests/test_workspace_scope.py` using a `RecordingStorage` fake (records opened, committed and closed refs) behind a small FastAPI app wrapped by the middleware: `test_commit_called_after_2xx`, `test_no_commit_after_404`, `test_no_commit_after_unhandled_exception`, `test_commit_failure_returns_500` (a `commit()` that raises; response is `500`, never 2xx), `test_workspace_closed_in_all_cases`, `test_overlapping_requests_commit_only_their_own_workspaces` (two concurrent requests via `httpx.AsyncClient` with `asyncio.gather`; each fake workspace is committed exactly once and only by its own request).
- [ ] **Step 2: Run** `uv run pytest --no-cov -q tests/test_workspace_scope.py` — expect FAIL.
- [ ] **Step 3: Implement** the scope and middleware; register the middleware in `create_app` inside `HostOriginGuard`; update `ProjectStore.get`.
- [ ] **Step 4: Run** `uv run pytest --no-cov -q` and `uv run mypy src` — pass; `mise run e2e` — pass.
- [ ] **Step 5: Commit** `feat(ui): commit request-scoped workspaces after successful responses`.

### Task 8: Guards, golden test, smoke test, docs, final verification

**Files:**
- Create: `tests/test_local_compat.py`, `tests/fixtures/legacy_home/` (a `.infamous-audio/projects/Demo Session/{beats.json,warped/,midi/}` tree plus a `settings.json` with only `projects_root`)
- Modify: `tests/test_architecture.py`, `ARCHITECTURE.md`, `docs/superpowers/specs/2026-10-05-cloud-ready-storage-seam-design.md` (status line only)

- [ ] **Step 1: Add the guard test** `test_local_path_never_imports_cloud_adapters` to `tests/test_architecture.py`: AST-scan `ui/` and `cli/` and fail on any import of `infamous_audio.adapters.cloud`. It passes trivially now and protects spec 4.
- [ ] **Step 2: Add `tests/test_local_compat.py`**: `test_legacy_home_lists_and_opens_project` (copy the fixture tree into a temp data dir; the project `Demo Session` appears on `/`, its overview renders, `beats.json` status shows analysis done); `test_zero_config_smoke` (a subprocess with a fresh `HOME` imports the default app, creates a project via `POST /projects/new`, and the folder exists under `HOME/.infamous-audio/projects`).
- [ ] **Step 3: Update `ARCHITECTURE.md`** with a short section on ports `ProjectStorage` / `Workspace`, `UiContainer` and the composition roots; set the spec status to "implemented".
- [ ] **Step 4: Run the full gate** — `mise run check` (lint, typecheck, coverage) and `mise run e2e`; expect green and no drop below the coverage `fail_under`.
- [ ] **Step 5: Build the UI binary** — `uv run --with pyinstaller pyinstaller --onefile --name infamous-audio-ui --collect-all infamous_audio --collect-all librosa --collect-all soundfile --collect-all uvicorn --hidden-import scipy._lib.messagestream scripts/pyinstaller_ui_entry.py`; start `dist/infamous-audio-ui --no-browser --port 18998` in the background and `curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18998/` expecting `200`; record the binary size against the last release. Delete `build/`, `dist/` and the `.spec`.
- [ ] **Step 6: Commit** `test(ui): add local compatibility, import-boundary and smoke tests` and `docs: describe storage seam and composition roots`.
