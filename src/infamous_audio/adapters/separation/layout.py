"""Where the separation helper lives on disk. Shared by the installer and the runner."""

from __future__ import annotations

import sys
from pathlib import Path

HELPER_BASENAME = "infamous-audio-separate"
ACTIVE_FILE = "active"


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
