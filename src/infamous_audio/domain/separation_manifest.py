"""Domain types for the signed separator manifest (helpers and model weights)."""

from __future__ import annotations

import platform as _platform
import sys
from dataclasses import dataclass


@dataclass(frozen=True)
class HelperBuild:
    version: str
    protocol: int
    platform: str
    url: str
    sha256: str
    size: int


@dataclass(frozen=True)
class ModelEntry:
    id: str
    revision: str
    url: str
    sha256: str
    size: int
    license: str
    note: str


def _version_key(version: str) -> tuple[tuple[int, str], ...]:
    """Sort key: numeric parts compare numerically, others lexically."""
    parts: list[tuple[int, str]] = []
    for part in version.replace("-", ".").split("."):
        parts.append((int(part), "") if part.isdigit() else (-1, part))
    return tuple(parts)


@dataclass(frozen=True)
class Manifest:
    helpers: tuple[HelperBuild, ...]
    models: tuple[ModelEntry, ...]

    def best_helper_for_platform(self, platform: str, protocol: int) -> HelperBuild | None:
        """Highest-version helper for ``platform`` whose protocol equals ``protocol``."""
        candidates = [h for h in self.helpers if h.platform == platform and h.protocol == protocol]
        if not candidates:
            return None
        return max(candidates, key=lambda h: _version_key(h.version))


def current_platform() -> str:
    """Platform tag such as ``macos-arm64``, ``linux-x86_64``, ``windows-x86_64``."""
    system = {"darwin": "macos", "linux": "linux", "win32": "windows"}.get(
        sys.platform, sys.platform
    )
    machine = _platform.machine().lower()
    arch = {"amd64": "x86_64", "x64": "x86_64", "aarch64": "arm64"}.get(machine, machine)
    return f"{system}-{arch}"
