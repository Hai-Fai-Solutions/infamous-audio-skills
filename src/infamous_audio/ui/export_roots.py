"""Folders the export route may write to; everything else must be added explicitly."""

from __future__ import annotations

import os
import string
from collections.abc import Iterable
from pathlib import Path

from infamous_audio.ui.settings import UserSettings

_MOUNT_PARENTS = ("/Volumes", "/media", "/mnt", "/run/media")


def _real(path: str | Path) -> str:
    return os.path.realpath(path)


def windows_drive_roots() -> list[str]:
    system = os.environ.get("SYSTEMDRIVE", "C:").rstrip("\\/").upper()
    drives = (f"{letter}:" for letter in string.ascii_uppercase)
    return [d for d in drives if d != system and os.path.exists(d + os.sep)]


def allowed_export_roots(
    settings: UserSettings, store_root: Path, picked: Iterable[str]
) -> list[str]:
    """Real paths under which exports may be written."""
    candidates: list[str] = [_real(Path.home()), _real(store_root)]
    candidates += [_real(m) for m in _MOUNT_PARENTS if os.path.isdir(m)]
    if os.name == "nt":
        candidates += windows_drive_roots()
    candidates += [_real(p) for p in settings.export_roots]
    candidates += [_real(p) for p in picked]
    roots: list[str] = []
    for candidate in candidates:
        root = candidate.rstrip(os.sep)
        if root and root not in roots:
            roots.append(root)
    return roots
