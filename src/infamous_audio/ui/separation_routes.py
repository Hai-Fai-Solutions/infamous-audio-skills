"""Separate a mix into stems, or remove one instrument, as background jobs."""

from __future__ import annotations

from datetime import UTC, datetime
from pathlib import Path
from typing import Annotated

from fastapi import APIRouter, Form, HTTPException, Request
from fastapi.responses import HTMLResponse
from fastapi.templating import Jinja2Templates

from infamous_audio.adapters.separation.layout import default_model_ref
from infamous_audio.adapters.separation.manifest import is_safe_identifier
from infamous_audio.adapters.separation.records_json import JsonSeparationRecordStore
from infamous_audio.application.jobs import JobAlreadyRunning, JobWork, ProgressFn
from infamous_audio.application.ports import StemSeparator
from infamous_audio.application.separation import SeparateMix
from infamous_audio.domain.jobs import CancelToken, JobStatus
from infamous_audio.domain.separation import (
    ModelRef,
    RemoveKind,
    SeparateAll,
    SeparationMode,
    StemKind,
)
from infamous_audio.ui.container import (
    ContainerDep,
    HelperUnusable,
    UiContainer,
    separation_paths,
)
from infamous_audio.ui.job_ledger import JobOrigin
from infamous_audio.ui.projects import Project, ProjectStore, _safe_child
from infamous_audio.ui.separation_install_routes import consent_response, slot_notice

router = APIRouter()
templates = Jinja2Templates(directory=str(Path(__file__).parent / "templates"))

_MODES = ("all", "remove")


def _project(container: UiContainer, name: str) -> Project:
    project = ProjectStore(container.storage).get(name)
    if project is None:
        raise HTTPException(status_code=404, detail="Project not found")
    return project


def _notice(request: Request, message: str, level: str = "warning") -> HTMLResponse:
    return templates.TemplateResponse(
        request, "_separation_notice.html", {"message": message, "level": level}
    )


def _job_partial(
    request: Request, container: UiContainer, project: Project, origin: JobOrigin
) -> HTMLResponse:
    status = container.jobs.status(origin.job_id)
    return templates.TemplateResponse(
        request,
        "_separation_job.html",
        {
            "project": project,
            "origin": origin,
            "status": status,
            "outputs": status.message.splitlines() if status and status.state == "done" else [],
        },
    )


def running_jobs(request: Request, project: Project) -> list[tuple[JobOrigin, JobStatus]]:
    """This project's running separation (if any), so the Files page can show its card."""
    container: UiContainer = request.app.state.container
    job_id = container.jobs.active_for(f"sep:{project.name}")
    origin = container.job_ledger.find(project.name, job_id) if job_id else None
    status = container.jobs.status(job_id) if job_id else None
    return [(origin, status)] if origin is not None and status is not None else []


def _mode(mode: str, kind: str) -> SeparationMode:
    if mode not in _MODES:
        raise HTTPException(status_code=422, detail="Unknown mode")
    if mode == "all":
        return SeparateAll()
    try:
        return RemoveKind(StemKind(kind))
    except ValueError:
        raise HTTPException(status_code=422, detail="Unknown instrument") from None


def _label(mode: SeparationMode) -> str:
    if isinstance(mode, RemoveKind):
        return f"Remove {mode.kind.value}"
    return "Separate into stems"


@router.post("/projects/{name}/separate", response_class=HTMLResponse, name="separate_start")
def start_separation(
    request: Request,
    container: ContainerDep,
    name: str,
    stem: Annotated[str, Form()],
    mode: Annotated[str, Form()] = "all",
    kind: Annotated[str, Form()] = "",
    model: Annotated[str, Form()] = "htdemucs",
) -> HTMLResponse:
    project = _project(container, name)
    if stem not in {path.name for path in project.stems()}:
        raise HTTPException(status_code=404, detail="Stem not found")
    source = _safe_child(project.stems_dir, stem)
    if source is None or not source.is_file():
        raise HTTPException(status_code=404, detail="Stem not found")
    separation = _mode(mode, kind)
    if not is_safe_identifier(model):
        raise HTTPException(status_code=422, detail="Unknown model")

    if container.jobs.active_for("install") is not None:
        return slot_notice(
            request,
            "The separator is being installed or updated right now. "
            "Try again when the install has finished.",
            "info",
        )
    # One separation per project: SeparateMix shares one work dir per project.
    key = f"sep:{name}"
    running = container.jobs.active_for(key)
    if running is not None:
        origin = container.job_ledger.find(name, running)
        if origin is not None:
            return _already_running(request, container, project, origin)
    # Resolve the folders once so the helper and the models come from the same install folder.
    paths = separation_paths(container.config, container.user_settings)
    try:
        separator = container.separator_factory(paths)
    except HelperUnusable as exc:
        return slot_notice(request, str(exc), "error")
    model_ref = default_model_ref(paths.models_dir, model)
    if separator is None or model_ref is None:
        return consent_response(request, container, model, paths)

    # The job thread outlives this request's workspace scope, so it gets plain paths.
    # That is only valid for local storage, which is all the UI supports today.
    project_dir = project.path
    work = _work(separator, source, project_dir, model_ref, separation)
    try:
        job_id = container.jobs.start(key, work)
    except JobAlreadyRunning:
        return slot_notice(request, "A separation is already running for this project.", "info")
    origin = JobOrigin(job_id, name, stem, _label(separation))
    container.job_ledger.add(origin)
    return _job_partial(request, container, project, origin)


def _already_running(
    request: Request, container: UiContainer, project: Project, origin: JobOrigin
) -> HTMLResponse:
    response = templates.TemplateResponse(
        request,
        "_separation_job.html",
        {
            "project": project,
            "origin": origin,
            "status": container.jobs.status(origin.job_id),
            "outputs": [],
            "notice": f"A separation is already running for this project ({origin.source}).",
        },
    )
    # Replace the card already on the page; appending would duplicate its id.
    response.headers["HX-Retarget"] = f"#separation-job-{origin.job_id}"
    response.headers["HX-Reswap"] = "outerHTML"
    return response


def _work(
    separator: StemSeparator,
    source: Path,
    project_dir: Path,
    model: ModelRef,
    mode: SeparationMode,
) -> JobWork:
    def run(progress: ProgressFn, cancel: CancelToken) -> str:
        use_case = SeparateMix(separator, JsonSeparationRecordStore(), lambda: datetime.now(UTC))
        produced = use_case.run(source, project_dir, model, mode, progress, cancel)
        return "\n".join(path.name for path in produced)

    return run


def _origin(container: UiContainer, name: str, job_id: str) -> tuple[Project, JobOrigin | None]:
    """The project (404 if unknown) and the job's origin (None if unknown, e.g. after a restart)."""
    project = _project(container, name)
    origin = container.job_ledger.find(name, job_id)
    if origin is None or container.jobs.status(job_id) is None:
        return project, None
    return project, origin


def _gone(request: Request) -> HTMLResponse:
    """A card without a polling trigger, so a stale poller stops."""
    return _notice(request, "This job is no longer available.", "info")


@router.get("/projects/{name}/jobs/{job_id}", response_class=HTMLResponse, name="separate_job")
def job_status(request: Request, container: ContainerDep, name: str, job_id: str) -> HTMLResponse:
    project, origin = _origin(container, name, job_id)
    if origin is None:
        return _gone(request)
    return _job_partial(request, container, project, origin)


@router.post(
    "/projects/{name}/jobs/{job_id}/cancel", response_class=HTMLResponse, name="separate_cancel"
)
def cancel_job(request: Request, container: ContainerDep, name: str, job_id: str) -> HTMLResponse:
    project, origin = _origin(container, name, job_id)
    if origin is None:
        return _gone(request)
    container.jobs.cancel(job_id)
    return _job_partial(request, container, project, origin)
