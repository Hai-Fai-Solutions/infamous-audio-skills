"""ZIP download route for project artifacts."""

from __future__ import annotations

import io
import zipfile
from pathlib import Path
from typing import Annotated

from fastapi import APIRouter, HTTPException, Query
from starlette.responses import Response

from infamous_audio.ui.container import ContainerDep
from infamous_audio.ui.projects import ProjectStore

router = APIRouter()

VALID_GROUPS = ("tempo", "drums", "bass", "regions")


@router.get("/projects/{name}/outputs/zip")
def download_zip(
    container: ContainerDep,
    name: str,
    groups: Annotated[list[str] | None, Query()] = None,
) -> Response:
    project = ProjectStore(container.storage).get(name)
    if project is None:
        raise HTTPException(status_code=404)

    requested_groups = groups or list(VALID_GROUPS)

    for group in requested_groups:
        if group not in VALID_GROUPS:
            raise HTTPException(status_code=422)

    artifacts_to_zip: list[tuple[str, Path]] = []
    folder_map = {
        "tempo": "warped",
        "drums": "drums",
        "bass": "bass",
        "regions": "regions",
    }

    for group in requested_groups:
        if group == "regions":
            try:
                artifacts = project.artifacts(group)  # type: ignore
                for artifact in artifacts:
                    arcname = f"regions/{artifact.name}"
                    artifacts_to_zip.append((arcname, artifact.path))
                    sidecar = artifact.path.with_suffix(".json")
                    if sidecar.is_file():
                        artifacts_to_zip.append((f"regions/{sidecar.name}", sidecar))
            except (AttributeError, TypeError):
                continue
        else:
            artifacts = project.artifacts(group)  # type: ignore
            for artifact in artifacts:
                folder = folder_map[group]
                arcname = f"{folder}/{artifact.name}"
                artifacts_to_zip.append((arcname, artifact.path))

    if not artifacts_to_zip:
        raise HTTPException(status_code=404, detail="No outputs to download.")

    zip_buffer = io.BytesIO()
    with zipfile.ZipFile(zip_buffer, "w", zipfile.ZIP_DEFLATED) as zf:
        for arcname, path in artifacts_to_zip:
            if path.exists():
                zf.write(path, arcname=arcname)

    zip_buffer.seek(0)
    return Response(
        content=zip_buffer.getvalue(),
        media_type="application/zip",
        headers={"Content-Disposition": f'attachment; filename="{name}-outputs.zip"'},
    )


def _zip_response(filename: str, members: list[tuple[str, Path]]) -> Response:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as zf:
        for arcname, path in members:
            if path.is_file():
                zf.write(path, arcname=arcname)
    return Response(
        content=buffer.getvalue(),
        media_type="application/zip",
        headers={"Content-Disposition": f'attachment; filename="{filename}"'},
    )


_MAX_SLUG = 100


def _slug(label: str) -> str:
    """ASCII-only, header-safe fragment of a label (Content-Disposition is latin-1)."""
    kept = "".join(c if c.isascii() and (c.isalnum() or c in "-_.") else "_" for c in label)
    return kept.strip("_.")[:_MAX_SLUG].strip("_.") or "group"


def _zip_filename(project: str, label: str) -> str:
    return f"{_slug(project)}-{_slug(label)}.zip"


@router.get("/projects/{name}/outputs/zip/tempo")
def download_tempo_group_zip(container: ContainerDep, name: str, label: str) -> Response:
    """All warped stems under one tempo heading."""
    project = ProjectStore(container.storage).get(name)
    if project is None:
        raise HTTPException(status_code=404)
    group = next((g for g in project.warped_tree() if g.label == label), None)
    if group is None or not group.files:
        raise HTTPException(status_code=404, detail="No such tempo group.")
    members = [(f"warped/{a.name}", a.path) for a in group.files]
    return _zip_response(_zip_filename(name, label), members)


@router.get("/projects/{name}/outputs/zip/region")
def download_region_zip(
    container: ContainerDep, name: str, region: str, source: str | None = None
) -> Response:
    """All exports of one region, or of one tempo (source) within it."""
    project = ProjectStore(container.storage).get(name)
    if project is None:
        raise HTTPException(status_code=404)
    group = next((g for g in project.region_tree() if g.region == region), None)
    sources = [s for s in (group.sources if group else ()) if source in (None, s.source_token)]
    members: list[tuple[str, Path]] = []
    for item in sources:
        for artifact in item.files:
            members.append((f"regions/{artifact.name}", artifact.path))
            sidecar = artifact.path.with_suffix(".json")
            if sidecar.is_file():
                members.append((f"regions/{sidecar.name}", sidecar))
    if not members:
        raise HTTPException(status_code=404, detail="No such region group.")
    label = region if source is None else f"{region}-{source}"
    return _zip_response(_zip_filename(name, label), members)
