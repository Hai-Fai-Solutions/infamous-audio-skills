"""Domain types for the signed separator manifest (helpers and model weights)."""

from __future__ import annotations

import platform as _platform
import re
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
class ModelFile:
    name: str
    url: str
    sha256: str
    size: int


@dataclass(frozen=True)
class ModelEntry:
    id: str
    revision: str
    files: tuple[ModelFile, ...]
    license: str
    note: str


_VERSION = re.compile(r"([0-9]+(?:\.[0-9]+)*)(?:-([0-9A-Za-z.-]+))?")

_PreId = tuple[int, int, str]


def _version_key(version: str) -> tuple[tuple[int, ...], int, tuple[_PreId, ...]] | None:
    """Sort key where a pre-release ranks below its release; None if unparseable."""
    match = _VERSION.fullmatch(version)
    if match is None:
        return None
    numbers = tuple(int(part) for part in match.group(1).split("."))
    pre = match.group(2)
    if pre is None:
        return numbers, 1, ()
    ids: list[_PreId] = []
    for part in pre.split("."):
        ids.append((0, int(part), "") if re.fullmatch(r"[0-9]+", part) else (1, 0, part))
    return numbers, 0, tuple(ids)


def is_valid_version(version: str) -> bool:
    """Whether the app can order this version: ``X.Y.Z`` with an optional ``-pre.release`` part."""
    return _version_key(version) is not None


def version_sort_key(version: str) -> tuple[tuple[int, ...], int, tuple[_PreId, ...]]:
    """Ordering key where larger means newer; unparseable versions rank lowest."""
    return _version_key(version) or ((), -1, ())


@dataclass(frozen=True)
class Manifest:
    helpers: tuple[HelperBuild, ...]
    models: tuple[ModelEntry, ...]

    def best_helper_for_platform(self, platform: str, protocol: int) -> HelperBuild | None:
        """Highest-version helper for ``platform`` whose protocol equals ``protocol``."""
        candidates = [h for h in self.helpers if h.platform == platform and h.protocol == protocol]
        ranked = [(key, h) for h in candidates if (key := _version_key(h.version)) is not None]
        if not ranked:
            return None
        return max(ranked, key=lambda pair: pair[0])[1]


def current_platform() -> str:
    """Platform tag such as ``macos-arm64``, ``linux-x86_64``, ``windows-x86_64``."""
    system = {"darwin": "macos", "linux": "linux", "win32": "windows"}.get(
        sys.platform, sys.platform
    )
    machine = _platform.machine().lower()
    arch = {"amd64": "x86_64", "x64": "x86_64", "aarch64": "arm64"}.get(machine, machine)
    return f"{system}-{arch}"
