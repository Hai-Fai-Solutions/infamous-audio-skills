"""FastAPI web UI — same application layer as the CLI, different delivery mechanism."""

from __future__ import annotations

import os
import platform
import shutil
import subprocess
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Annotated
from urllib.parse import quote, urlparse

from fastapi import APIRouter, FastAPI, File, Form, HTTPException, Request, UploadFile
from fastapi.responses import FileResponse, HTMLResponse, RedirectResponse
from fastapi.staticfiles import StaticFiles
from fastapi.templating import Jinja2Templates
from pydantic import BaseModel
from starlette.responses import Response

from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.pitch import Pitch
from infamous_audio.domain.projects import LOCAL_USER
from infamous_audio.ui import container as ui_container
from infamous_audio.ui.config import ServerConfig, effective_separation
from infamous_audio.ui.container import ContainerDep, UiContainer, local_container
from infamous_audio.ui.export_roots import allowed_export_roots
from infamous_audio.ui.folder_picker import PickerUnavailable, pick_folder
from infamous_audio.ui.guard import HostOriginGuard
from infamous_audio.ui.manual import mount_manual
from infamous_audio.ui.projects import (
    Project,
    ProjectStore,
    _safe_child,
    is_valid_project_name,
)
from infamous_audio.ui.separation_install_routes import (
    launch_check_enabled,
    model_choices,
)
from infamous_audio.ui.separation_install_routes import router as separation_install_router
from infamous_audio.ui.separation_routes import router as separation_router
from infamous_audio.ui.separation_routes import running_jobs
from infamous_audio.ui.settings import (
    SEPARATION_DEVICES,
    SettingsStore,
    UserSettings,
    validate_device,
    validate_export_roots,
    validate_install_dir,
    validate_manifest_url,
    validate_mix_render_mode,
    validate_model_id,
    validate_normalize_target,
    validate_peak_ceiling,
    validate_playback_quality,
    validate_projects_root,
)
from infamous_audio.ui.shortcuts import (
    ACTIONS,
    ShortcutBinding,
    effective_bindings,
    find_conflicts,
    is_known_action,
    normalize_key,
)
from infamous_audio.ui.waveform_routes import router as waveform_router
from infamous_audio.ui.workspace_scope import WorkspaceScopeMiddleware
from infamous_audio.ui.zip_routes import router as zip_router

_TEMPLATES = Path(__file__).parent / "templates"
_STATIC = Path(__file__).parent / "static"

templates = Jinja2Templates(directory=str(_TEMPLATES))
templates.env.globals["separation_launch_check"] = launch_check_enabled
templates.env.globals["separation_models"] = model_choices
templates.env.globals["separation_running"] = running_jobs
router = APIRouter()

_TRUTHY = ("1", "true", "on", "yes")
_DRUM_KITS = frozenset({"gm", "bfd3", "sd3", "ez"})
_PAGES = frozenset({"overview", "files", "tempo", "drums", "bass", "outputs", "waveforms"})


def _redirect(path: str, status_code: int = 303) -> RedirectResponse:
    """Redirect only to same-site absolute paths; anything else falls back to home."""
    target = path.replace("\\", "")
    parts = urlparse(target)
    unsafe = (
        target != path
        or not target.startswith("/")
        or target.startswith("//")
        or any(c in target for c in "\r\n\x00")
        or bool(parts.netloc)
        or bool(parts.scheme)
    )
    return RedirectResponse("/" if unsafe else target, status_code=status_code)


_PAGE_ROUTES = {
    "overview": "project_overview",
    "files": "project_files",
    "tempo": "project_tempo",
    "drums": "project_drums",
    "bass": "project_bass",
    "outputs": "project_outputs",
    "waveforms": "project_waveforms",
}


def _route_path(request: Request, route: str, **params: str) -> str:
    """Path of a named route from the app's own route table (path params percent-encoded)."""
    quoted = {key: quote(value, safe="") for key, value in params.items()}
    return str(request.app.url_path_for(route, **quoted))


def _render(request: Request, template: str, **ctx: object) -> HTMLResponse:
    return templates.TemplateResponse(request, template, ctx)


def _projects(container: UiContainer) -> ProjectStore:
    return ProjectStore(container.storage)


def _local_root(container: UiContainer) -> Path:
    """Folder holding the projects, for the folder picker and the export allow-list."""
    if container.local_storage is not None:
        return container.local_storage.root
    return container.config.default_projects_root


def _user_settings(container: UiContainer) -> UserSettings:
    return container.user_settings.load(LOCAL_USER)


def _render_page(
    request: Request, container: ContainerDep, name: str, template: str, active: str
) -> Response:
    store = _projects(container)
    project = store.get(name)
    if project is None:
        return _render(
            request, "index.html", projects=store.list_all(), error=f"Project '{name}' not found."
        )
    return _render(
        request,
        template,
        project=project,
        beats=project.beats_info(),
        stems=project.stems(),
        steps=project.steps(),
        next_step=project.next_step(),
        active=active,
    )


def _partial(
    request: Request, template: str, project: Project, active: str, **ctx: object
) -> HTMLResponse:
    return _render(
        request,
        template,
        project=project,
        beats=project.beats_info(),
        steps=project.steps(),
        active=active,
        oob=True,
        **ctx,
    )


def _parse_path_list(items: list[str]) -> list[Path]:
    paths: list[Path] = []
    for item in items:
        for line in item.splitlines():
            if line.strip():
                paths.append(Path(line.strip()))
    return paths


def _parse_whole(text: str, what: str) -> int:
    stripped = text.strip()
    if not stripped:
        return 0
    try:
        return int(stripped)
    except ValueError:
        raise AudioWorkflowError(f"{what} must be a whole number, got '{stripped}'") from None


def _parse_float(text: str, default: float | None = None) -> float | None:
    stripped = text.strip()
    if not stripped:
        return default
    try:
        return float(stripped)
    except ValueError:
        return default


# ---------------------------------------------------------------------------
# Home — project list
# ---------------------------------------------------------------------------


@router.get("/", response_class=HTMLResponse, name="home")
def home(request: Request, container: ContainerDep) -> Response:
    return _render(request, "index.html", projects=_projects(container).list_all())


# ---------------------------------------------------------------------------
# Settings
# ---------------------------------------------------------------------------


@router.get("/settings", response_class=HTMLResponse)
def settings_page(request: Request, container: ContainerDep) -> Response:
    current = _user_settings(container)
    return _render(
        request,
        "settings.html",
        settings=current,
        projects_root=_local_root(container),
        project_count=len(_projects(container).list_all()),
    )


@router.post("/settings/pick-folder", response_class=HTMLResponse)
def pick_projects_folder(
    request: Request, container: ContainerDep, projects_root: Annotated[str, Form()] = ""
) -> Response:
    if container.local_storage is None:
        return _render(
            request, "_error.html", message="The projects folder is managed by the server."
        )
    current = container.local_storage.root
    candidate = os.path.normpath(os.path.expanduser(projects_root.strip()))
    if projects_root.strip() and "\x00" not in candidate and os.path.isabs(candidate):
        current = Path(candidate)
    error = ""
    try:
        chosen = pick_folder(current)
    except PickerUnavailable as exc:
        chosen = None
        error = f"Folder picker unavailable: {exc} Type the path instead."
    value = str(chosen) if chosen is not None else projects_root
    return _render(request, "_projects_root_field.html", value=value, error=error)


@router.post("/settings", response_class=HTMLResponse)
def save_settings(
    request: Request,
    container: ContainerDep,
    projects_root: Annotated[str, Form()] = "",
    playback_quality: Annotated[str, Form()] = "",
    mono_pan_compensation: Annotated[str, Form()] = "",
    normalize_target_lufs: Annotated[str, Form()] = "",
    normalize_peak_ceiling_db: Annotated[str, Form()] = "",
    mix_render_mode: Annotated[str, Form()] = "",
    export_roots: Annotated[str | None, Form()] = None,
) -> Response:
    local_storage = container.local_storage
    if local_storage is None:
        return _render(
            request, "_error.html", message="The projects folder is managed by the server."
        )
    settings_store = SettingsStore(container.config.settings_path)
    current = settings_store.load()
    try:
        root = validate_projects_root(projects_root)
        quality = current.playback_quality
        if playback_quality.strip():
            quality = validate_playback_quality(playback_quality.strip())
        target = current.normalize_target_lufs
        if normalize_target_lufs.strip():
            target = validate_normalize_target(normalize_target_lufs)
        ceiling = current.normalize_peak_ceiling_db
        if normalize_peak_ceiling_db.strip():
            ceiling = validate_peak_ceiling(normalize_peak_ceiling_db)
        mix_mode = current.mix_render_mode
        if mix_render_mode.strip():
            mix_mode = validate_mix_render_mode(mix_render_mode.strip())
        extra_roots = current.export_roots
        if export_roots is not None:
            extra_roots = validate_export_roots(export_roots)
        settings_store.save(
            replace(
                current,
                export_roots=extra_roots,
                projects_root=root,
                playback_quality=quality,
                mono_pan_compensation=mono_pan_compensation == "1",
                normalize_target_lufs=target,
                normalize_peak_ceiling_db=ceiling,
                mix_render_mode=mix_mode,
            )
        )
    except (ValueError, OSError) as exc:
        return _render(request, "_error.html", message=str(exc))
    local_storage.root = root
    return _render(
        request,
        "_settings_result.html",
        projects_root=root,
        playback_quality=quality,
        normalize_target_lufs=target,
        normalize_peak_ceiling_db=ceiling,
        mix_render_mode=mix_mode,
        export_roots=extra_roots,
        project_count=len(_projects(container).list_all()),
    )


class ShortcutOut(BaseModel):
    action: str
    key: str
    label: str
    group: str


_ACTION_LABELS = {a.id: a for a in ACTIONS}


def _shortcut_rows(overrides: tuple[ShortcutBinding, ...]) -> list[ShortcutOut]:
    return [
        ShortcutOut(
            action=b.action,
            key=b.key,
            label=_ACTION_LABELS[b.action].label,
            group=_ACTION_LABELS[b.action].group,
        )
        for b in effective_bindings(overrides)
    ]


@router.get("/settings/shortcuts", response_class=HTMLResponse)
def shortcuts_page(request: Request, container: ContainerDep) -> Response:
    rows = _shortcut_rows(_user_settings(container).shortcuts)
    groups = list(dict.fromkeys(r.group for r in rows))
    return _render(
        request,
        "shortcuts.html",
        rows=rows,
        groups=groups,
        defaults=[(a.id, a.default) for a in ACTIONS],
    )


@router.get("/settings/shortcuts.json")
def shortcuts_json(response: Response, container: ContainerDep) -> list[ShortcutOut]:
    response.headers["Cache-Control"] = "no-store"
    return _shortcut_rows(_user_settings(container).shortcuts)


@router.post("/settings/shortcuts", response_class=HTMLResponse)
def save_shortcuts(
    request: Request,
    container: ContainerDep,
    action: Annotated[list[str] | None, Form()] = None,
    key: Annotated[list[str] | None, Form()] = None,
    reset: Annotated[str, Form()] = "",
) -> Response:
    current = _user_settings(container)
    if reset == "all":
        overrides: tuple[ShortcutBinding, ...] = ()
    else:
        actions, keys = action or [], key or []
        if len(actions) != len(keys):
            return _render(request, "_error.html", message="Mismatched shortcut fields.")
        try:
            parsed: list[ShortcutBinding] = []
            for action_id, raw in zip(actions, keys, strict=True):
                if not is_known_action(action_id):
                    raise ValueError(f"Unknown action: {action_id}")
                parsed.append(ShortcutBinding(action_id, normalize_key(raw)))
        except ValueError as exc:
            return _render(request, "_error.html", message=str(exc))
        merged = effective_bindings(parsed)
        conflicts = find_conflicts(merged)
        if conflicts:
            first, second = conflicts[0]
            shared = next(b.key for b in merged if b.action == first)
            return _render(
                request,
                "_error.html",
                message=(
                    f"Conflict: '{_ACTION_LABELS[first].label}' and "
                    f"'{_ACTION_LABELS[second].label}' both use {shared}."
                ),
            )
        overrides = tuple(b for b in merged if b.key != _ACTION_LABELS[b.action].default)
    container.user_settings.save(LOCAL_USER, replace(current, shortcuts=overrides))
    message = "Shortcuts reset to defaults." if reset == "all" else "Shortcuts saved."
    return _render(request, "_shortcuts_result.html", message=message)


@dataclass(frozen=True)
class _EnvLock:
    """Which separation fields an environment variable currently overrides."""

    offline: bool
    manifest_url: bool
    install_dir: bool


def _env_lock(config: ServerConfig) -> _EnvLock:
    return _EnvLock(
        offline=config.separation_offline is not None,
        manifest_url=config.separation_manifest_url is not None,
        install_dir=config.separation_dir_override is not None,
    )


@router.get("/settings/separation", response_class=HTMLResponse)
def separation_settings_page(request: Request, container: ContainerDep) -> Response:
    stored = _user_settings(container).separation
    return _render(
        request,
        "settings_separation.html",
        stored=stored,
        shown=effective_separation(container.config, stored),
        lock=_env_lock(container.config),
        devices=SEPARATION_DEVICES,
        default_dir=container.config.data_dir,
    )


@router.post("/settings/separation", response_class=HTMLResponse)
def save_separation_settings(
    request: Request,
    container: ContainerDep,
    auto_check: Annotated[str, Form()] = "",
    offline: Annotated[str, Form()] = "",
    manifest_url: Annotated[str | None, Form()] = None,
    install_dir: Annotated[str | None, Form()] = None,
    default_model: Annotated[str, Form()] = "",
    device: Annotated[str, Form()] = "",
) -> Response:
    current = _user_settings(container)
    stored = current.separation
    lock = _env_lock(container.config)
    try:
        updated = replace(
            stored,
            auto_check=auto_check == "1",
            default_model=validate_model_id(default_model or stored.default_model),
            device=validate_device(device or stored.device),
        )
        # Fields an environment variable overrides are disabled in the form: keep stored values.
        if not lock.offline:
            updated = replace(updated, offline=offline == "1")
        if not lock.manifest_url and manifest_url is not None:
            updated = replace(updated, manifest_url=validate_manifest_url(manifest_url))
        if not lock.install_dir and install_dir is not None:
            updated = replace(updated, install_dir=validate_install_dir(install_dir))
        container.user_settings.save(LOCAL_USER, replace(current, separation=updated))
    except (ValueError, OSError) as exc:
        return _render(request, "_error.html", message=str(exc))
    return _render(request, "_separation_settings_result.html")


# ---------------------------------------------------------------------------
# Project CRUD
# ---------------------------------------------------------------------------


@router.post("/projects/new")
def create_project(
    request: Request, container: ContainerDep, name: Annotated[str, Form()]
) -> RedirectResponse:
    name = name.strip()
    if not is_valid_project_name(name):
        return _redirect(_route_path(request, "home") + "?error=invalid-name")
    _projects(container).create(name)
    return _redirect(_route_path(request, "project_overview", name=name))


@router.get("/projects/{name}", response_class=HTMLResponse, name="project_overview")
def project_overview(request: Request, container: ContainerDep, name: str) -> Response:
    return _render_page(request, container, name, "project_overview.html", "overview")


@router.get("/projects/{name}/files", response_class=HTMLResponse, name="project_files")
def project_files(
    request: Request,
    container: ContainerDep,
    name: str,
) -> Response:
    from infamous_audio.domain.audio_formats import INPUT_SUFFIXES

    store = _projects(container)
    project = store.get(name)
    if project is None:
        return _render(
            request, "index.html", projects=store.list_all(), error=f"Project '{name}' not found."
        )
    accepted = ",".join(sorted(INPUT_SUFFIXES))
    return _render(
        request,
        "project_files.html",
        project=project,
        beats=project.beats_info(),
        stems=project.stems(),
        steps=project.steps(),
        next_step=project.next_step(),
        active="files",
        accepted_suffixes=accepted,
    )


@router.get("/projects/{name}/tempo", response_class=HTMLResponse, name="project_tempo")
def project_tempo(request: Request, container: ContainerDep, name: str) -> Response:
    return _render_page(request, container, name, "project_tempo.html", "tempo")


@router.get("/projects/{name}/transcribe/drums", response_class=HTMLResponse, name="project_drums")
def project_drums(request: Request, container: ContainerDep, name: str) -> Response:
    return _render_page(request, container, name, "project_drums.html", "drums")


@router.get("/projects/{name}/transcribe/bass", response_class=HTMLResponse, name="project_bass")
def project_bass(request: Request, container: ContainerDep, name: str) -> Response:
    return _render_page(request, container, name, "project_bass.html", "bass")


@router.get("/projects/{name}/outputs", response_class=HTMLResponse, name="project_outputs")
def project_outputs(request: Request, container: ContainerDep, name: str) -> Response:
    return _render_page(request, container, name, "project_outputs.html", "outputs")


@router.get("/projects/{name}/export")
def export_redirect(request: Request, container: ContainerDep, name: str) -> RedirectResponse:
    return _redirect(_route_path(request, "project_outputs", name=name))


@router.post("/projects/{name}/upload")
async def upload_stems(
    request: Request,
    container: ContainerDep,
    name: str,
    files: Annotated[list[UploadFile], File()],
) -> RedirectResponse:
    project = _projects(container).get(name)
    if project is None:
        return _redirect(_route_path(request, "home"))
    project.stems_dir.mkdir(parents=True, exist_ok=True)

    # Save uploaded files to a temp location first
    import tempfile
    from urllib.parse import urlencode

    from infamous_audio.application.import_audio import ImportAudio

    tmp_files: list[Path] = []
    try:
        tmp_dir = Path(tempfile.mkdtemp(prefix="ia-upload-"))
        for upload in files:
            fname = Path((upload.filename or "upload").replace("\\", "/")).name
            tmp_path = _safe_child(tmp_dir, fname)
            if tmp_path is None:
                continue
            tmp_path.write_bytes(await upload.read())
            tmp_files.append(tmp_path)

        result = ImportAudio(container.importer).execute(tmp_files, project.stems_dir)

        if result.rejected:
            reasons = "; ".join(f"{r.source.name}: {r.reason}" for r in result.rejected)
            notice = urlencode({"notice": reasons})
            return _redirect(_route_path(request, "project_files", name=name) + f"?{notice}")
    finally:
        import shutil

        for p in tmp_files:
            p.unlink(missing_ok=True)
        try:
            tmp_dir.rmdir()
        except OSError:
            shutil.rmtree(tmp_dir, ignore_errors=True)

    return _redirect(_route_path(request, "project_files", name=name))


@router.post("/projects/{name}/stems/{filename}/delete")
def delete_stem(
    request: Request, container: ContainerDep, name: str, filename: str
) -> RedirectResponse:
    project = _projects(container).get(name)
    if project is not None:
        for stem in project.stems():
            if stem.name == filename and stem.is_file():
                stem.unlink()
                break
    return _redirect(_route_path(request, "project_files", name=name))


@router.post("/projects/{name}/delete")
def delete_project(request: Request, container: ContainerDep, name: str) -> RedirectResponse:
    _projects(container).delete(name)
    return _redirect(_route_path(request, "home"))


@router.get("/projects/{name}/waveforms", response_class=HTMLResponse, name="project_waveforms")
def project_waveforms(request: Request, container: ContainerDep, name: str) -> Response:
    return _render_page(request, container, name, "project_waveforms.html", "waveforms")


# ---------------------------------------------------------------------------
# Tempo — analyze
# ---------------------------------------------------------------------------


@router.post("/projects/{name}/tempo/analyze", response_class=HTMLResponse)
def tempo_analyze(
    request: Request,
    container: ContainerDep,
    name: str,
    files: Annotated[list[str] | None, Form()] = None,
    bpm_hint: Annotated[str, Form()] = "",
) -> Response:
    project = _projects(container).get(name)
    if project is None:
        return _render(request, "_error.html", message=f"Project '{name}' not found.")
    audio_files = _parse_path_list(files or [])
    hint = _parse_float(bpm_hint)
    try:
        result = ui_container.analyze_take().execute(audio_files, project.beats_path, hint)
    except Exception as exc:
        return _render(request, "_error.html", message=str(exc))
    return _partial(request, "_analyze_result.html", project, "tempo", result=result)


# ---------------------------------------------------------------------------
# Tempo — stretch (warp)
# ---------------------------------------------------------------------------


@router.post("/projects/{name}/tempo/stretch", response_class=HTMLResponse)
def tempo_stretch(
    request: Request,
    container: ContainerDep,
    name: str,
    files: Annotated[list[str] | None, Form()] = None,
    bpm: Annotated[str, Form()] = "",
    semitones: Annotated[str, Form()] = "",
    cents: Annotated[str, Form()] = "",
    keep_tempo: Annotated[str, Form()] = "",
) -> Response:
    project = _projects(container).get(name)
    if project is None:
        return _render(request, "_error.html", message=f"Project '{name}' not found.")
    audio_files = _parse_path_list(files or [])
    target_bpm = _parse_float(bpm)
    try:
        pitch = Pitch(_parse_whole(semitones, "semitones"), _parse_whole(cents, "cents"))
    except AudioWorkflowError as exc:
        return _render(request, "_error.html", message=str(exc))
    project.warped_dir.mkdir(parents=True, exist_ok=True)
    try:
        result = ui_container.warp_take().execute(
            beats_path=project.beats_path,
            files=audio_files,
            output_dir=project.warped_dir,
            target_bpm=target_bpm,
            stereo_pairs=[],
            beats_per_anchor=4,
            pitch=pitch,
            keep_tempo=keep_tempo.lower() in _TRUTHY,
        )
    except Exception as exc:
        return _render(request, "_error.html", message=str(exc))
    return _partial(request, "_stretch_result.html", project, "tempo", result=result)


# ---------------------------------------------------------------------------
# Drums — to MIDI
# ---------------------------------------------------------------------------


@router.post("/projects/{name}/transcribe/drums", response_class=HTMLResponse)
def transcribe_drums(
    request: Request,
    container: ContainerDep,
    name: str,
    files: Annotated[list[str] | None, Form()] = None,
    quantize: Annotated[str, Form()] = "",
    kit: Annotated[str, Form()] = "gm",
) -> Response:
    project = _projects(container).get(name)
    if project is None:
        return _render(request, "_error.html", message=f"Project '{name}' not found.")
    beats = project.beats_info()
    if beats is None:
        return _render(request, "_error.html", message="Run Tempo Analyze first.")
    audio_files = _parse_path_list(files or [])
    do_quantize = quantize.lower() in ("1", "true", "on", "yes")
    project.midi_dir.mkdir(parents=True, exist_ok=True)
    kit_id = kit if kit in _DRUM_KITS else "gm"
    out = project.midi_dir / f"drums_{kit_id}.mid"
    mapper = ui_container.drum_mapper(kit_id)
    try:
        result = ui_container.transcribe_drums().execute(
            files=audio_files,
            bpm=beats.bpm,
            first_beat=beats.first_beat,
            output=out,
            quantize=do_quantize,
            mapper=mapper,
        )
    except Exception as exc:
        return _render(request, "_error.html", message=str(exc))
    return _partial(request, "_drums_result.html", project, "drums", result=result, out=out)


# ---------------------------------------------------------------------------
# Bass — to MIDI
# ---------------------------------------------------------------------------


@router.post("/projects/{name}/transcribe/bass", response_class=HTMLResponse)
def transcribe_bass(
    request: Request,
    container: ContainerDep,
    name: str,
    file: Annotated[str, Form()],
    quantize: Annotated[str, Form()] = "",
    fmin: Annotated[str, Form()] = "40.0",
    fmax: Annotated[str, Form()] = "260.0",
    attack: Annotated[str, Form()] = "0.05",
) -> Response:
    project = _projects(container).get(name)
    if project is None:
        return _render(request, "_error.html", message=f"Project '{name}' not found.")
    beats = project.beats_info()
    if beats is None:
        return _render(request, "_error.html", message="Run Tempo Analyze first.")
    bass_file = Path(file.strip())
    do_quantize = quantize.lower() in ("1", "true", "on", "yes")
    fmin_val = _parse_float(fmin, default=40.0) or 40.0
    fmax_val = _parse_float(fmax, default=260.0) or 260.0
    attack_val = _parse_float(attack, default=0.05) or 0.05
    project.midi_dir.mkdir(parents=True, exist_ok=True)
    out = project.midi_dir / "bass.mid"
    try:
        result = ui_container.transcribe_bass().execute(
            file=bass_file,
            bpm=beats.bpm,
            output=out,
            first_beat=beats.first_beat,
            quantize=do_quantize,
            lowest_hz=fmin_val,
            highest_hz=fmax_val,
            attack_sensitivity=attack_val,
        )
    except Exception as exc:
        return _render(request, "_error.html", message=str(exc))
    return _partial(request, "_bass_result.html", project, "bass", result=result, out=out)


# ---------------------------------------------------------------------------
# Export
# ---------------------------------------------------------------------------


@router.post("/projects/{name}/outputs/export", response_class=HTMLResponse)
def do_export(
    request: Request,
    container: ContainerDep,
    name: str,
    destination: Annotated[str, Form()] = "",
    include_warped: Annotated[str, Form()] = "",
    include_midi: Annotated[str, Form()] = "",
    include_regions: Annotated[str, Form()] = "",
) -> Response:
    project = _projects(container).get(name)
    if project is None:
        return _render(request, "_error.html", message=f"Project '{name}' not found.")
    if not destination.strip():
        return _render(request, "_error.html", message="Destination path is required.")
    if "\x00" in destination:
        return _render(request, "_error.html", message="Destination must be an absolute path.")
    expanded = os.path.expanduser(destination.strip())
    real = os.path.realpath(expanded)
    if not os.path.isabs(expanded) or not os.path.isabs(real):
        return _render(request, "_error.html", message="Destination must be an absolute path.")
    allowed_roots = allowed_export_roots(
        _user_settings(container), _local_root(container), request.app.state.picked_export_roots
    )
    flags = (
        include_warped.lower() in _TRUTHY,
        include_midi.lower() in _TRUTHY,
        include_regions.lower() in _TRUTHY,
    )
    for root in allowed_roots:
        if real.startswith(root + os.sep):
            return _export_into(request, project, real, flags)
        if real == root:
            return _export_into(request, project, root, flags)
    return _render(
        request,
        "_error.html",
        message=(
            "Destination is outside the allowed export folders "
            f"({', '.join(allowed_roots)}). "
            "Pick it with the Choose button or add it in Settings."
        ),
    )


def _export_into(
    request: Request,
    project: Project,
    dest: str,
    flags: tuple[bool, bool, bool],
) -> Response:
    """Copy outputs into `dest`, which the caller has already checked against the allow-list."""
    include_warped, include_midi, include_regions = flags
    try:
        os.makedirs(dest, exist_ok=True)
        copied: list[str] = []
        if include_warped:
            for stem in project.warped_stems():
                shutil.copy2(stem, os.path.join(dest, stem.name))
                copied.append(stem.name)
        if include_midi:
            for midi in project.midi_files():
                shutil.copy2(midi, os.path.join(dest, midi.name))
                copied.append(midi.name)
        if include_regions:
            for artifact in project.artifacts("regions"):
                shutil.copy2(artifact.path, os.path.join(dest, artifact.name))
                copied.append(artifact.name)
                sidecar = artifact.path.with_suffix(".json")
                if sidecar.is_file():
                    shutil.copy2(sidecar, os.path.join(dest, sidecar.name))
                    copied.append(sidecar.name)
    except OSError as exc:
        return _render(request, "_error.html", message=str(exc))
    return _render(request, "_export_result.html", copied=copied, destination=dest)


@router.post("/projects/{name}/outputs/pick-destination", response_class=HTMLResponse)
def pick_export_destination(
    request: Request, container: ContainerDep, name: str, destination: Annotated[str, Form()] = ""
) -> Response:
    start = _local_root(container)
    candidate = os.path.normpath(os.path.expanduser(destination.strip()))
    if destination.strip() and "\x00" not in candidate and os.path.isabs(candidate):
        start = Path(candidate)
    error = ""
    try:
        chosen = pick_folder(start)
    except PickerUnavailable as exc:
        chosen = None
        error = f"Folder picker unavailable: {exc} Type the path instead."
    value = destination
    if chosen is not None:
        value = str(chosen)
        request.app.state.picked_export_roots.add(os.path.realpath(chosen))
    return _render(
        request,
        "_export_destination_field.html",
        project=_projects(container).get(name),
        value=value,
        error=error,
    )


# ---------------------------------------------------------------------------
# MIDI download
# ---------------------------------------------------------------------------


@router.get("/projects/{name}/midi/{filename}")
def download_midi(container: ContainerDep, name: str, filename: str) -> FileResponse:
    project = _projects(container).get(name)
    if project is None or not filename.endswith(".mid"):
        raise HTTPException(status_code=404)
    path = _safe_child(project.midi_dir, filename)
    if path is None or not path.is_file():
        raise HTTPException(status_code=404)
    return FileResponse(str(path), media_type="audio/midi", filename=path.name)


@router.get("/projects/{name}/warped/{filename}")
def download_warped(container: ContainerDep, name: str, filename: str) -> FileResponse:
    project = _projects(container).get(name)
    if project is None:
        raise HTTPException(status_code=404)
    for stem in project.warped_stems():
        if stem.name == filename and stem.is_file():
            return FileResponse(str(stem), filename=filename)
    raise HTTPException(status_code=404)


@router.post("/projects/{name}/artifacts/{group}/{filename}/delete")
def delete_artifact(
    request: Request,
    container: ContainerDep,
    name: str,
    group: str,
    filename: str,
    return_to: Annotated[str, Form()] = "outputs",
) -> RedirectResponse:
    project = _projects(container).get(name)
    if project is None:
        return _redirect(_route_path(request, "home"))
    for artifact in project.artifacts():
        if artifact.group == group and artifact.name == filename and artifact.path.is_file():
            artifact.path.unlink()
            if group == "regions":
                artifact.path.with_suffix(".json").unlink(missing_ok=True)
            if group == "tempo":
                artifact.path.with_name(artifact.path.name + ".json").unlink(missing_ok=True)
            break
    page = return_to if return_to in _PAGES else "outputs"
    return _redirect(_route_path(request, _PAGE_ROUTES[page], name=name))


# ---------------------------------------------------------------------------
# Open folder in Finder / file manager
# ---------------------------------------------------------------------------


@router.post("/projects/{name}/open-folder")
def open_folder(request: Request, container: ContainerDep, name: str) -> RedirectResponse:
    project = _projects(container).get(name)
    if project is not None:
        cmd = "open" if platform.system() == "Darwin" else "xdg-open"
        subprocess.Popen([cmd, str(project.path)])
    return _redirect(_route_path(request, "project_overview", name=name))


def create_app(container: UiContainer) -> FastAPI:
    """Build the web UI around one container; apps built from different containers share nothing."""
    _STATIC.mkdir(exist_ok=True)
    app = FastAPI(title="infamous-audio")
    app.add_middleware(WorkspaceScopeMiddleware)
    app.add_middleware(HostOriginGuard)
    app.state.container = container
    app.state.allowed_hosts = set(container.config.allowed_hosts)
    app.state.picked_export_roots = set()
    app.include_router(waveform_router)
    app.include_router(zip_router)
    app.include_router(separation_router)
    app.include_router(separation_install_router)
    app.include_router(router)
    app.mount("/static", StaticFiles(directory=_STATIC), name="static")
    mount_manual(app)
    return app


def create_default_app() -> FastAPI:
    return create_app(local_container(ServerConfig.from_env()))


app = create_default_app()
