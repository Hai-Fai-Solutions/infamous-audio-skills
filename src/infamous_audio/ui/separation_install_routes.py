"""Consent, install, update banner and version management for the stem separator."""

from __future__ import annotations

import re
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path
from typing import Annotated

from fastapi import APIRouter, Form, HTTPException, Request
from fastapi.responses import HTMLResponse
from fastapi.templating import Jinja2Templates

from infamous_audio.adapters.separation.installer import InstallCancelled, InstallError
from infamous_audio.adapters.separation.layout import installed_model_ids
from infamous_audio.adapters.separation.manifest import is_safe_identifier
from infamous_audio.application.jobs import JobAlreadyRunning, JobWork, ProgressFn
from infamous_audio.application.ports import InstalledHelper, SeparationInstaller, UpdateStatus
from infamous_audio.domain.errors import AudioWorkflowError, JobCancelled
from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.projects import LOCAL_USER
from infamous_audio.domain.separation import SEPARATION_PROTOCOL
from infamous_audio.domain.separation_manifest import ModelEntry, version_sort_key
from infamous_audio.ui.config import (
    SeparationPaths,
    effective_separation,
    effective_separation_paths,
)
from infamous_audio.ui.container import ContainerDep, UiContainer
from infamous_audio.ui.separation_consent import InstallPlan, UpdateCache
from infamous_audio.ui.settings import SeparationSettings

router = APIRouter()
templates = Jinja2Templates(directory=str(Path(__file__).parent / "templates"))

SLOT = "#separation-consent-slot"
# The slot sits at the top of <main>; show:top scrolls it into view on a long page.
SLOT_SWAP = "innerHTML show:top"
INSTALL_JOB = "install"
_JOB_ID = re.compile(r"[0-9a-f]{32}")
OFFLINE_MESSAGE = (
    "Offline mode is on, so nothing was checked or downloaded. "
    "Turn offline mode off in Settings, Separation, to install or update the separator."
)


def _human(value: int) -> str:
    amount = float(value)
    for unit in ("KB", "MB", "GB"):
        amount /= 1024
        if amount < 1024 or unit == "GB":
            return f"{amount:.1f} {unit}"
    return f"{value:,} bytes"  # unreachable; keeps the type checker content


def _size(value: int) -> str:
    """The exact byte count, with a readable size next to it once it is large."""
    exact = f"{value:,} bytes"
    return exact if value < 1024 else f"{exact} ({_human(value)})"


templates.env.filters["size"] = _size


@dataclass(frozen=True)
class _Scope:
    """Everything one request resolves once: effective settings, folders and installer."""

    settings: SeparationSettings
    paths: SeparationPaths
    installer: SeparationInstaller


def _scope(container: UiContainer, paths: SeparationPaths | None = None) -> _Scope:
    stored = container.user_settings.load(LOCAL_USER).separation
    resolved = paths or effective_separation_paths(container.config, stored)
    return _Scope(
        effective_separation(container.config, stored),
        resolved,
        container.installer_factory(resolved),
    )


def _into_slot(response: HTMLResponse) -> HTMLResponse:
    """Always replace the one consent slot, so a refusal never adds a second element."""
    response.headers["HX-Retarget"] = SLOT
    response.headers["HX-Reswap"] = SLOT_SWAP
    return response


def slot_notice(
    request: Request, message: str, level: str = "warning", status_code: int = 200
) -> HTMLResponse:
    response = templates.TemplateResponse(
        request,
        "_separation_notice.html",
        {"message": message, "level": level},
        status_code=status_code,
    )
    return _into_slot(response)


def _busy(container: UiContainer, action: str) -> str | None:
    if container.jobs.any_active("sep:"):
        return f"A separation is running; wait for it to finish before {action}."
    if container.jobs.active_for(INSTALL_JOB) is not None:
        return f"An install is running; wait for it to finish before {action}."
    return None


# ---- what to install ------------------------------------------------------


@dataclass(frozen=True)
class _Decision:
    plan: InstallPlan
    reasons: tuple[str, ...]
    blocker: str | None


_NOTHING = InstallPlan(None, None, None)


def _mismatch(protocol: int) -> str:
    if protocol > SEPARATION_PROTOCOL:
        return (
            f"The app needs updating: the installed separator speaks protocol {protocol}, "
            f"but this app only understands protocol {SEPARATION_PROTOCOL}. "
            "Update the app itself; nothing can be downloaded here to fix this."
        )
    return (
        f"The separator needs updating: the installed separator speaks protocol {protocol}, "
        f"but this app needs protocol {SEPARATION_PROTOCOL}, and no compatible separator "
        "is published for this platform yet."
    )


def _decide(installer: SeparationInstaller, status: UpdateStatus, model_id: str) -> _Decision:
    active = installer.active()
    helper = status.helper
    activate: str | None = None
    reasons: list[str] = []
    if active is not None and active.protocol == SEPARATION_PROTOCOL:
        if helper is not None:
            reasons.append(f"Separator {helper.version} is available (you have {active.version}).")
    elif helper is not None:
        if active is None:
            reasons.append("The stem separator is not installed yet.")
        else:
            reasons.append(
                f"The separator needs updating: the installed {active.version} speaks protocol "
                f"{active.protocol}, this app needs {SEPARATION_PROTOCOL}."
            )
    else:
        ready = next((h for h in installer.installed() if h.protocol == SEPARATION_PROTOCOL), None)
        if ready is not None:
            activate = ready.version
            reasons.append(f"Separator {ready.version} is installed but not active.")
        elif active is not None:
            return _Decision(_NOTHING, (), _mismatch(active.protocol))
        else:
            blocker = (
                f"The stem separator is not installed, and none can be installed: {status.message}"
            )
            return _Decision(_NOTHING, (), blocker)
    model: ModelEntry | None = None
    if model_id not in {m.id for m in installer.installed_models()}:
        model = next((m for m in status.models if m.id == model_id), None)
        if model is not None:
            reasons.append(f"The model {model_id} is not installed yet.")
        else:
            reasons.append(f"The model {model_id} is not published, so it cannot be installed.")
    return _Decision(InstallPlan(helper, activate, model), tuple(reasons), None)


def consent_response(
    request: Request,
    container: UiContainer,
    model_id: str,
    paths: SeparationPaths | None = None,
) -> HTMLResponse:
    """The consent partial for what is missing; contacts the update server only when online."""
    scope = _scope(container, paths)
    if scope.settings.offline:
        return slot_notice(request, OFFLINE_MESSAGE)
    running = container.jobs.active_for(INSTALL_JOB)
    if running is not None:  # do not wipe the progress card of the install in flight
        return _into_slot(
            _install_card(request, container, running, "An install is already running.")
        )
    status = scope.installer.check(scope.settings.manifest_url)
    if not status.reachable:
        return slot_notice(request, f"Couldn't reach the update server. {status.message}")
    container.update_cache.put(scope.settings.manifest_url, scope.paths, status)
    decision = _decide(scope.installer, status, model_id)
    if decision.blocker is not None:
        return slot_notice(request, decision.blocker)
    if decision.plan.is_empty:
        message = " ".join(decision.reasons) or "Everything is already installed."
        return slot_notice(request, message, "info")
    token = container.consents.issue(decision.plan, scope.paths)
    return _into_slot(
        templates.TemplateResponse(
            request,
            "_separation_consent.html",
            {
                "plan": decision.plan,
                "reasons": decision.reasons,
                "token": token,
                "paths": scope.paths,
                "manifest_url": scope.settings.manifest_url,
            },
        )
    )


@router.post("/separation/consent", response_class=HTMLResponse, name="separation_consent")
def consent(request: Request, container: ContainerDep, model: str = "") -> HTMLResponse:
    stored = container.user_settings.load(LOCAL_USER).separation
    model_id = model or stored.default_model
    if not is_safe_identifier(model_id):
        raise HTTPException(status_code=422, detail="Unknown model")
    return consent_response(request, container, model_id)


# ---- install job ----------------------------------------------------------


def _install_card(
    request: Request, container: UiContainer, job_id: str, notice: str = ""
) -> HTMLResponse:
    status = container.jobs.status(job_id)
    return templates.TemplateResponse(
        request,
        "_separation_install_job.html",
        {"job_id": job_id, "status": status, "notice": notice},
    )


def _scaled(progress: ProgressFn, done: int, size: int, total: int) -> ProgressFn:
    def report(fraction: float) -> None:
        progress((done + fraction * size) / total)

    return report


@dataclass
class _Progress:
    """What an install job has really put on disk so far."""

    version: str | None = None
    helper_installed: bool = False
    activated: bool = False
    model_installed: bool = False


def _summary(plan: InstallPlan, done: _Progress) -> str:
    """A truthful description of the outcome, for a finished or cancelled install."""
    parts: list[str] = []
    if done.version is not None and (done.helper_installed or done.activated):
        state = "installed and activated" if done.activated else "installed but not activated"
        if not done.helper_installed:
            state = "activated"
        parts.append(f"Separator {done.version} was {state}")
    if plan.model is not None:
        model = f"{plan.model.id} {plan.model.revision}"
        parts.append(
            f"model {model} was installed"
            if done.model_installed
            else "the model was not downloaded"
        )
    return "; ".join(parts) if parts else "Nothing was installed"


def _install_work(
    installer: SeparationInstaller,
    plan: InstallPlan,
    cache: UpdateCache,
    running_separation: Callable[[], bool],
) -> JobWork:
    def run(progress: ProgressFn, cancel: CancelToken) -> str:
        total = plan.download_bytes or 1
        done = _Progress(version=plan.helper.version if plan.helper else plan.activate)
        deferred = False
        try:
            offset = 0
            if plan.helper is not None:
                size = plan.helper.size
                installer.install_helper(plan.helper, _scaled(progress, 0, size, total), cancel)
                done.helper_installed = True
                offset = size
            if done.version is not None:
                if cancel.cancelled:
                    raise InstallCancelled("install cancelled")
                if running_separation():
                    deferred = True  # updates never apply while a separation runs
                else:
                    installer.activate(done.version)
                    done.activated = True
            if plan.model is not None:
                if cancel.cancelled:
                    raise InstallCancelled("install cancelled")
                size = sum(f.size for f in plan.model.files)
                installer.install_model(plan.model, _scaled(progress, offset, size, total), cancel)
                done.model_installed = True
        except InstallCancelled:
            raise JobCancelled(f"Cancelled. {_summary(plan, done)}.") from None
        except InstallError as exc:
            raise AudioWorkflowError(f"{str(exc).rstrip('. ')}. {_summary(plan, done)}.") from exc
        finally:
            cache.clear()
        message = f"Done. {_summary(plan, done)}."
        if deferred:
            message += (
                " Installed; activate it in Settings → Separation "
                "once the running separation finishes."
            )
        return message

    return run


@router.post("/separation/install", response_class=HTMLResponse, name="separation_install")
def install(
    request: Request, container: ContainerDep, token: Annotated[str, Form()] = ""
) -> HTMLResponse:
    scope = _scope(container)
    if scope.settings.offline:
        return slot_notice(request, OFFLINE_MESSAGE)
    if container.jobs.any_active("sep:"):
        return slot_notice(request, _busy(container, "installing or updating") or "")
    grant = container.consents.consume(token)
    if grant is None:
        return slot_notice(
            request,
            "Installing needs your confirmation. Open the download details and click Download.",
            "error",
            status_code=400,
        )
    running = container.jobs.active_for(INSTALL_JOB)
    if running is not None:
        return _into_slot(
            _install_card(request, container, running, "An install is already running.")
        )
    if grant.paths != scope.paths:
        return slot_notice(
            request,
            "The install folder changed since you confirmed. Review the details again.",
            "error",
            status_code=400,
        )
    work = _install_work(
        scope.installer,
        grant.plan,
        container.update_cache,
        lambda: container.jobs.any_active("sep:"),
    )
    try:
        job_id = container.jobs.start(INSTALL_JOB, work)
    except JobAlreadyRunning:
        return slot_notice(request, "An install is already running.", "info")
    container.install_jobs.add(job_id)
    return _into_slot(_install_card(request, container, job_id))


def _known_install(container: UiContainer, job_id: str) -> bool:
    if _JOB_ID.fullmatch(job_id) is None:
        raise HTTPException(status_code=404, detail="Unknown job")
    return job_id in container.install_jobs and container.jobs.status(job_id) is not None


@router.get("/separation/install/{job_id}", response_class=HTMLResponse, name="install_status")
def install_status(request: Request, container: ContainerDep, job_id: str) -> HTMLResponse:
    if not _known_install(container, job_id):
        return slot_notice(request, "This install is no longer available.", "info")
    return _install_card(request, container, job_id)


@router.post(
    "/separation/install/{job_id}/cancel", response_class=HTMLResponse, name="install_cancel"
)
def install_cancel(request: Request, container: ContainerDep, job_id: str) -> HTMLResponse:
    if not _known_install(container, job_id):
        return slot_notice(request, "This install is no longer available.", "info")
    container.jobs.cancel(job_id)
    return _install_card(request, container, job_id)


# ---- update banner --------------------------------------------------------


def _banner(
    request: Request,
    state: str,
    message: str = "",
    status: UpdateStatus | None = None,
    have: str = "",
) -> HTMLResponse:
    return templates.TemplateResponse(
        request,
        "_separation_banner.html",
        {"state": state, "message": message, "status": status, "have": have},
    )


def _has_newer(status: UpdateStatus, active: InstalledHelper | None) -> bool:
    helper = status.helper
    if helper is None:
        return False
    return active is None or version_sort_key(helper.version) > version_sort_key(active.version)


@router.post("/separation/check", response_class=HTMLResponse, name="separation_check")
def check(request: Request, container: ContainerDep) -> HTMLResponse:
    scope = _scope(container)
    if scope.settings.offline:
        return _banner(request, "offline", OFFLINE_MESSAGE)
    status = scope.installer.check(scope.settings.manifest_url)
    if not status.reachable:
        return _banner(request, "unreachable", status.message)
    container.update_cache.put(scope.settings.manifest_url, scope.paths, status)
    active = scope.installer.active()
    if _has_newer(status, active):
        return _banner(request, "available", status=status, have=active.version if active else "")
    if active is not None and active.protocol != SEPARATION_PROTOCOL:
        return _banner(request, "problem", _mismatch(active.protocol))
    if not status.up_to_date:
        return _banner(request, "problem", status.message)
    return _banner(request, "current", status.message)


@router.get("/separation/banner", response_class=HTMLResponse, name="separation_banner")
def banner(request: Request, container: ContainerDep) -> HTMLResponse:
    """The launch-time check: silent unless an update exists; cached for an hour."""
    scope = _scope(container)
    if scope.settings.offline or not scope.settings.auto_check:
        return HTMLResponse("")
    status = container.update_cache.get(scope.settings.manifest_url, scope.paths)
    if status is None:
        status = scope.installer.check(scope.settings.manifest_url)
        container.update_cache.put(scope.settings.manifest_url, scope.paths, status)
    active = scope.installer.active()
    if status.reachable and _has_newer(status, active):
        return _banner(request, "available", status=status, have=active.version if active else "")
    return HTMLResponse("")


def launch_check_enabled(request: Request) -> bool:
    """Whether pages should load the banner: auto-check on and not offline."""
    container: UiContainer = request.app.state.container
    stored: SeparationSettings | None = getattr(
        container.user_settings.load(LOCAL_USER), "separation", None
    )
    if stored is None:  # a page rendered by a stripped-down container (tests)
        return False
    effective = effective_separation(container.config, stored)
    return effective.auto_check and not effective.offline


@dataclass(frozen=True)
class ModelOption:
    id: str
    label: str


@dataclass(frozen=True)
class ModelChoices:
    options: tuple[ModelOption, ...]
    default: str


def model_choices(request: Request) -> ModelChoices:
    """Installed models for the per-run choice, plus the configured default even when missing.

    Installed means a folder with a model.json, the same rule the separator uses to find weights
    (the installer's own listing also validates the file contents).
    """
    container: UiContainer = request.app.state.container
    stored = container.user_settings.load(LOCAL_USER).separation
    paths = effective_separation_paths(container.config, stored)
    ids = installed_model_ids(paths.models_dir)
    default = stored.default_model
    options = [ModelOption(i, i) for i in ids]
    if default not in ids:
        options.insert(0, ModelOption(default, f"{default} (not installed — will ask to download)"))
    return ModelChoices(tuple(options), default)


# ---- version management ---------------------------------------------------


@dataclass(frozen=True)
class _HelperRow:
    helper: InstalledHelper
    size: int
    compatible: bool


def _versions(
    request: Request, container: UiContainer, scope: _Scope, notice: str = "", level: str = "info"
) -> HTMLResponse:
    rows: list[_HelperRow] = []
    for helper in scope.installer.installed():
        try:
            size = helper.path.stat().st_size
        except OSError:
            size = 0
        rows.append(_HelperRow(helper, size, helper.protocol == SEPARATION_PROTOCOL))
    models = sorted(scope.installer.installed_models(), key=lambda m: (m.id, m.revision))
    return templates.TemplateResponse(
        request,
        "_separation_versions.html",
        {
            "rows": rows,
            "models": models,
            "old_count": len(scope.installer.prune_candidates()),
            "busy": _busy(container, "changing versions") is not None,
            "notice": notice,
            "level": level,
            "protocol": SEPARATION_PROTOCOL,
        },
    )


@router.get("/separation/versions", response_class=HTMLResponse, name="separation_versions")
def versions(request: Request, container: ContainerDep) -> HTMLResponse:
    return _versions(request, container, _scope(container))


@router.post("/separation/activate", response_class=HTMLResponse, name="separation_activate")
def activate(
    request: Request, container: ContainerDep, version: Annotated[str, Form()]
) -> HTMLResponse:
    if not is_safe_identifier(version):
        raise HTTPException(status_code=422, detail="Unknown version")
    scope = _scope(container)
    refusal = _busy(container, "switching versions")
    if refusal is not None:
        return _versions(request, container, scope, refusal, "warning")
    try:
        scope.installer.activate(version)
    except InstallError as exc:
        return _versions(request, container, scope, str(exc), "error")
    container.update_cache.clear()
    return _versions(request, container, scope, f"Separator {version} is now active.", "success")


@router.post("/separation/remove-old", response_class=HTMLResponse, name="separation_remove_old")
def remove_old(request: Request, container: ContainerDep) -> HTMLResponse:
    scope = _scope(container)
    refusal = _busy(container, "removing old versions")
    if refusal is not None:
        return _versions(request, container, scope, refusal, "warning")
    count = len(scope.installer.prune_candidates())
    try:
        freed = scope.installer.remove_old()
    except (InstallError, OSError) as exc:
        return _versions(
            request, container, scope, f"Could not remove old versions: {exc}", "error"
        )
    noun = "version" if count == 1 else "versions"
    message = f"Removed {count} old {noun}, freed {_size(freed)}."
    return _versions(request, container, scope, message, "success")
