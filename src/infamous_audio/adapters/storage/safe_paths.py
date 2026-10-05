"""Path helpers that refuse names which could escape a base directory."""

from __future__ import annotations

import os
from pathlib import Path


def direct_child(base: Path, name: str) -> Path | None:
    if "\x00" in name:
        return None
    base_s = os.path.abspath(os.path.normpath(str(base)))
    candidate = os.path.normpath(os.path.join(base_s, name))
    # Must stay strictly inside base and be exactly one level below it.
    if not candidate.startswith(base_s.rstrip(os.sep) + os.sep):
        return None
    if os.path.dirname(candidate) != base_s:
        return None
    return Path(candidate)


def safe_child(base: Path, filename: str) -> Path | None:
    """Resolve a plain file name directly inside base, or None if it could escape."""
    if not filename or "\x00" in filename or "/" in filename or "\\" in filename:
        return None
    if filename in (".", ".."):
        return None
    return direct_child(base, filename)
