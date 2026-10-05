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
