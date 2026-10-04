"""FastAPI web UI — same application layer as the CLI, different delivery mechanism."""

from __future__ import annotations

import platform
import subprocess
from pathlib import Path
from typing import Annotated

from fastapi import FastAPI, File, Form, HTTPException, Request, UploadFile
from fastapi.responses import FileResponse, HTMLResponse, RedirectResponse
from fastapi.templating import Jinja2Templates
from starlette.responses import Response

from infamous_audio.ui import container as ui_container
from infamous_audio.ui.projects import Project, ProjectStore

_TEMPLATES = Path(__file__).parent / "templates"

app = FastAPI(title="infamous-audio")
templates = Jinja2Templates(directory=str(_TEMPLATES))
_store = ProjectStore()

_DRUM_KITS = frozenset({"gm", "bfd3", "sd3", "ez"})
_PAGES = frozenset({"overview", "files", "tempo", "drums", "bass", "outputs"})
_VALID_NAME_CHARS = frozenset("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_ ")


def _render(request: Request, template: str, **ctx: object) -> HTMLResponse:
    return templates.TemplateResponse(request, template, ctx)


def _render_page(request: Request, name: str, template: str, active: str) -> Response:
    project = _store.get(name)
    if project is None:
        return _render(
            request, "index.html", projects=_store.list_all(), error=f"Project '{name}' not found."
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


@app.get("/", response_class=HTMLResponse)
def home(request: Request) -> Response:
    return _render(request, "index.html", projects=_store.list_all())


# ---------------------------------------------------------------------------
# Project CRUD
# ---------------------------------------------------------------------------


@app.post("/projects/new")
def create_project(name: Annotated[str, Form()]) -> RedirectResponse:
    name = name.strip()
    if not name or not all(c in _VALID_NAME_CHARS for c in name):
        return RedirectResponse("/?error=invalid-name", status_code=303)
    _store.create(name)
    return RedirectResponse(f"/projects/{name}", status_code=303)


@app.get("/projects/{name}", response_class=HTMLResponse)
def project_overview(request: Request, name: str) -> Response:
    return _render_page(request, name, "project_overview.html", "overview")


@app.get("/projects/{name}/files", response_class=HTMLResponse)
def project_files(request: Request, name: str) -> Response:
    return _render_page(request, name, "project_files.html", "files")


@app.get("/projects/{name}/tempo", response_class=HTMLResponse)
def project_tempo(request: Request, name: str) -> Response:
    return _render_page(request, name, "project_tempo.html", "tempo")


@app.get("/projects/{name}/transcribe/drums", response_class=HTMLResponse)
def project_drums(request: Request, name: str) -> Response:
    return _render_page(request, name, "project_drums.html", "drums")


@app.get("/projects/{name}/transcribe/bass", response_class=HTMLResponse)
def project_bass(request: Request, name: str) -> Response:
    return _render_page(request, name, "project_bass.html", "bass")


@app.get("/projects/{name}/outputs", response_class=HTMLResponse)
def project_outputs(request: Request, name: str) -> Response:
    return _render_page(request, name, "project_outputs.html", "outputs")


@app.get("/projects/{name}/export")
def export_redirect(name: str) -> RedirectResponse:
    return RedirectResponse(f"/projects/{name}/outputs", status_code=303)


@app.post("/projects/{name}/upload")
async def upload_stems(
    name: str,
    files: Annotated[list[UploadFile], File()],
) -> RedirectResponse:
    project = _store.get(name)
    if project is None:
        return RedirectResponse("/", status_code=303)
    project.stems_dir.mkdir(parents=True, exist_ok=True)
    for upload in files:
        fname = Path(upload.filename or "upload").name
        dest = project.stems_dir / fname
        dest.write_bytes(await upload.read())
    return RedirectResponse(f"/projects/{name}/files", status_code=303)


@app.post("/projects/{name}/stems/{filename}/delete")
def delete_stem(name: str, filename: str) -> RedirectResponse:
    project = _store.get(name)
    if project is not None:
        for stem in project.stems():
            if stem.name == filename and stem.is_file():
                stem.unlink()
                break
    return RedirectResponse(f"/projects/{name}/files", status_code=303)


@app.post("/projects/{name}/delete")
def delete_project(name: str) -> RedirectResponse:
    _store.delete(name)
    return RedirectResponse("/", status_code=303)


# ---------------------------------------------------------------------------
# Tempo — analyze
# ---------------------------------------------------------------------------


@app.post("/projects/{name}/tempo/analyze", response_class=HTMLResponse)
def tempo_analyze(
    request: Request,
    name: str,
    files: Annotated[list[str] | None, Form()] = None,
    bpm_hint: Annotated[str, Form()] = "",
) -> Response:
    project = _store.get(name)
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


@app.post("/projects/{name}/tempo/stretch", response_class=HTMLResponse)
def tempo_stretch(
    request: Request,
    name: str,
    files: Annotated[list[str] | None, Form()] = None,
    bpm: Annotated[str, Form()] = "",
) -> Response:
    project = _store.get(name)
    if project is None:
        return _render(request, "_error.html", message=f"Project '{name}' not found.")
    audio_files = _parse_path_list(files or [])
    target_bpm = _parse_float(bpm)
    project.warped_dir.mkdir(parents=True, exist_ok=True)
    try:
        result = ui_container.warp_take().execute(
            beats_path=project.beats_path,
            files=audio_files,
            output_dir=project.warped_dir,
            target_bpm=target_bpm,
            stereo_pairs=[],
            beats_per_anchor=4,
        )
    except Exception as exc:
        return _render(request, "_error.html", message=str(exc))
    return _partial(request, "_stretch_result.html", project, "tempo", result=result)


# ---------------------------------------------------------------------------
# Drums — to MIDI
# ---------------------------------------------------------------------------


@app.post("/projects/{name}/transcribe/drums", response_class=HTMLResponse)
def transcribe_drums(
    request: Request,
    name: str,
    files: Annotated[list[str] | None, Form()] = None,
    quantize: Annotated[str, Form()] = "",
    kit: Annotated[str, Form()] = "gm",
) -> Response:
    project = _store.get(name)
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


@app.post("/projects/{name}/transcribe/bass", response_class=HTMLResponse)
def transcribe_bass(
    request: Request,
    name: str,
    file: Annotated[str, Form()],
    quantize: Annotated[str, Form()] = "",
    fmin: Annotated[str, Form()] = "40.0",
    fmax: Annotated[str, Form()] = "260.0",
    attack: Annotated[str, Form()] = "0.05",
) -> Response:
    project = _store.get(name)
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


@app.post("/projects/{name}/outputs/export", response_class=HTMLResponse)
def do_export(
    request: Request,
    name: str,
    destination: Annotated[str, Form()] = "",
    include_warped: Annotated[str, Form()] = "",
    include_midi: Annotated[str, Form()] = "",
) -> Response:
    import shutil

    project = _store.get(name)
    if project is None:
        return _render(request, "_error.html", message=f"Project '{name}' not found.")
    if not destination.strip():
        return _render(request, "_error.html", message="Destination path is required.")
    dest = Path(destination.strip())
    try:
        dest.mkdir(parents=True, exist_ok=True)
        copied: list[str] = []
        if include_warped.lower() in ("1", "true", "on", "yes"):
            for stem in project.warped_stems():
                shutil.copy2(stem, dest / stem.name)
                copied.append(stem.name)
        if include_midi.lower() in ("1", "true", "on", "yes"):
            for midi in project.midi_files():
                shutil.copy2(midi, dest / midi.name)
                copied.append(midi.name)
    except OSError as exc:
        return _render(request, "_error.html", message=str(exc))
    return _render(request, "_export_result.html", copied=copied, destination=dest)


# ---------------------------------------------------------------------------
# MIDI download
# ---------------------------------------------------------------------------


@app.get("/projects/{name}/midi/{filename}")
def download_midi(name: str, filename: str) -> FileResponse:
    project = _store.get(name)
    if project is None or not filename.endswith(".mid"):
        raise HTTPException(status_code=404)
    path = project.midi_dir / filename
    if not path.exists():
        raise HTTPException(status_code=404)
    return FileResponse(str(path), media_type="audio/midi", filename=filename)


@app.get("/projects/{name}/warped/{filename}")
def download_warped(name: str, filename: str) -> FileResponse:
    project = _store.get(name)
    if project is None:
        raise HTTPException(status_code=404)
    for stem in project.warped_stems():
        if stem.name == filename and stem.is_file():
            return FileResponse(str(stem), filename=filename)
    raise HTTPException(status_code=404)


@app.post("/projects/{name}/artifacts/{group}/{filename}/delete")
def delete_artifact(
    name: str,
    group: str,
    filename: str,
    return_to: Annotated[str, Form()] = "outputs",
) -> RedirectResponse:
    project = _store.get(name)
    if project is None:
        return RedirectResponse("/", status_code=303)
    for artifact in project.artifacts():
        if artifact.group == group and artifact.name == filename and artifact.path.is_file():
            artifact.path.unlink()
            break
    page = return_to if return_to in _PAGES else "outputs"
    return RedirectResponse(project.page_url(page), status_code=303)


# ---------------------------------------------------------------------------
# Open folder in Finder / file manager
# ---------------------------------------------------------------------------


@app.post("/projects/{name}/open-folder")
def open_folder(name: str) -> RedirectResponse:
    project = _store.get(name)
    if project is not None:
        cmd = "open" if platform.system() == "Darwin" else "xdg-open"
        subprocess.Popen([cmd, str(project.path)])
    return RedirectResponse(f"/projects/{name}", status_code=303)
