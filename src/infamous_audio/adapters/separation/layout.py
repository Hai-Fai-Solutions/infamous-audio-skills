"""Where the separation helper lives on disk. Shared by the installer and the runner."""

from __future__ import annotations

import sys
from pathlib import Path

from infamous_audio.adapters.separation.manifest import is_safe_identifier
from infamous_audio.domain.separation import ModelRef

HELPER_BASENAME = "infamous-audio-separate"
ACTIVE_FILE = "active"
MODEL_FILE = "model.json"


def helper_executable_name() -> str:
    return f"{HELPER_BASENAME}.exe" if sys.platform == "win32" else HELPER_BASENAME


def helper_path(separation_dir: Path, version: str) -> Path:
    return separation_dir / version / helper_executable_name()


def resolve_active_helper(separation_dir: Path) -> Path | None:
    """The active helper executable, or None if none is activated or it is gone."""
    try:
        version = (separation_dir / ACTIVE_FILE).read_text(encoding="utf-8").strip()
    except (OSError, ValueError):
        return None
    if not version or "/" in version or "\\" in version or version in {".", ".."}:
        return None
    path = helper_path(separation_dir, version)
    return path if path.is_file() else None


def default_model_ref(models_dir: Path, model_id: str) -> ModelRef | None:
    """The newest installed revision of `model_id` (a folder holding model.json), if any."""
    if not is_safe_identifier(model_id):
        return None
    newest: tuple[float, str] | None = None
    try:
        for revision in (models_dir / model_id).iterdir():
            if not is_safe_identifier(revision.name) or not (revision / MODEL_FILE).is_file():
                continue
            candidate = (revision.stat().st_mtime, revision.name)
            if newest is None or candidate > newest:
                newest = candidate
    except OSError:
        return None
    return None if newest is None else ModelRef(model_id, newest[1])


def installed_model_ids(models_dir: Path) -> tuple[str, ...]:
    """Ids of the models that have at least one installed revision, sorted."""
    try:
        names = sorted(child.name for child in models_dir.iterdir() if child.is_dir())
    except OSError:
        return ()
    return tuple(name for name in names if default_model_ref(models_dir, name) is not None)
