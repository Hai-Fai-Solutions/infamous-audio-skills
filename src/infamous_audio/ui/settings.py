"""Application-wide settings, persisted as JSON next to the default projects folder."""

from __future__ import annotations

import json
import math
import os
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Literal, Protocol

from infamous_audio.domain.projects import UserId
from infamous_audio.ui.shortcuts import ShortcutBinding, is_known_action, normalize_key

SETTINGS_PATH = Path.home() / ".infamous-audio" / "settings.json"
DEFAULT_PROJECTS_ROOT = Path.home() / ".infamous-audio" / "projects"

PlaybackQuality = Literal["preview", "full"]
DEFAULT_NORMALIZE_TARGET_LUFS = -23.0
DEFAULT_NORMALIZE_PEAK_CEILING_DB = -1.0
NORMALIZE_TARGET_RANGE = (-40.0, -6.0)
PEAK_CEILING_RANGE = (-12.0, 0.0)


@dataclass(frozen=True)
class AppSettings:
    projects_root: Path = DEFAULT_PROJECTS_ROOT
    playback_quality: PlaybackQuality = "preview"
    shortcuts: tuple[ShortcutBinding, ...] = ()
    normalize_target_lufs: float = DEFAULT_NORMALIZE_TARGET_LUFS
    normalize_peak_ceiling_db: float = DEFAULT_NORMALIZE_PEAK_CEILING_DB
    export_roots: tuple[Path, ...] = ()


def validate_projects_root(text: str) -> Path:
    """Return a usable absolute projects folder (created if missing) or raise ValueError."""
    stripped = text.strip()
    if not stripped:
        raise ValueError("Projects folder is required.")
    path = Path(stripped).expanduser()
    if not path.is_absolute():
        raise ValueError("Projects folder must be an absolute path.")
    if path.exists() and not path.is_dir():
        raise ValueError(f"{path} exists but is not a folder.")
    try:
        path.mkdir(parents=True, exist_ok=True)
    except OSError as exc:
        raise ValueError(f"Cannot create {path}: {exc.strerror or exc}") from exc
    if not os.access(path, os.W_OK):
        raise ValueError(f"{path} is not writable.")
    return path


MAX_EXPORT_ROOTS = 50


def validate_export_roots(text: str) -> tuple[Path, ...]:
    """Parse one absolute folder per line (blank lines ignored) or raise ValueError."""
    roots: list[Path] = []
    for line in text.splitlines():
        entry = line.strip()
        if not entry:
            continue
        if "\x00" in entry:
            raise ValueError("Export folders must not contain NUL characters.")
        path = Path(entry).expanduser()
        if not path.is_absolute():
            raise ValueError(f"Export folder must be an absolute path: {entry}")
        if path not in roots:
            roots.append(path)
    if len(roots) > MAX_EXPORT_ROOTS:
        raise ValueError(f"At most {MAX_EXPORT_ROOTS} extra export folders are allowed.")
    return tuple(roots)


def _parse_export_roots(raw: object) -> tuple[Path, ...]:
    """Lenient parse of persisted roots: non-string, relative and NUL entries are dropped."""
    if not isinstance(raw, list):
        return ()
    roots: list[Path] = []
    for item in raw[:MAX_EXPORT_ROOTS]:
        if not isinstance(item, str) or "\x00" in item:
            continue
        path = Path(item)
        if path.is_absolute() and path not in roots:
            roots.append(path)
    return tuple(roots)


def validate_playback_quality(text: str) -> PlaybackQuality:
    """Return a valid playback quality or raise ValueError."""
    if text in ("preview", "full"):
        return text  # type: ignore
    raise ValueError(f"Invalid playback quality: {text}")


def _validate_number(text: str, label: str, low: float, high: float, unit: str) -> float:
    try:
        value = float(text.strip())
    except ValueError:
        raise ValueError(f"{label} must be a number between {low:g} and {high:g} {unit}.") from None
    if not math.isfinite(value) or not low <= value <= high:
        raise ValueError(f"{label} must be between {low:g} and {high:g} {unit}.")
    return value


def validate_normalize_target(text: str) -> float:
    """Return a target loudness in LUFS (-40..-6) or raise ValueError."""
    low, high = NORMALIZE_TARGET_RANGE
    return _validate_number(text, "Normalize target", low, high, "LUFS")


def validate_peak_ceiling(text: str) -> float:
    """Return a peak ceiling in dBFS (-12..0) or raise ValueError."""
    low, high = PEAK_CEILING_RANGE
    return _validate_number(text, "Peak ceiling", low, high, "dBFS")


def _stored_number(doc: object, key: str, low: float, high: float, default: float) -> float:
    raw = doc.get(key) if isinstance(doc, dict) else None
    if isinstance(raw, bool) or not isinstance(raw, int | float):
        return default
    value = float(raw)
    return value if math.isfinite(value) and low <= value <= high else default


def _parse_shortcuts(raw: object) -> tuple[ShortcutBinding, ...]:
    """Lenient parse of persisted overrides: invalid entries and unknown actions are dropped."""
    if not isinstance(raw, list):
        return ()
    result: list[ShortcutBinding] = []
    for item in raw:
        if not isinstance(item, dict):
            continue
        action, key = item.get("action"), item.get("key")
        if not isinstance(action, str) or not isinstance(key, str) or not is_known_action(action):
            continue
        try:
            result.append(ShortcutBinding(action, normalize_key(key)))
        except ValueError:
            continue
    return tuple(result)


class SettingsStore:
    def __init__(self, path: Path = SETTINGS_PATH) -> None:
        self._path = path

    def load(self) -> AppSettings:
        try:
            doc = json.loads(self._path.read_text())
            root = Path(str(doc["projects_root"])).expanduser()
            quality_str = str(doc.get("playback_quality", "preview"))
            quality: PlaybackQuality = "preview"
            if quality_str == "full":
                quality = "full"
            shortcuts = _parse_shortcuts(doc.get("shortcuts"))
        except (OSError, ValueError, KeyError, TypeError):
            return AppSettings()
        if not root.is_absolute():
            return AppSettings()
        return AppSettings(
            projects_root=root,
            playback_quality=quality,
            shortcuts=shortcuts,
            normalize_target_lufs=_stored_number(
                doc, "normalize_target_lufs", *NORMALIZE_TARGET_RANGE, DEFAULT_NORMALIZE_TARGET_LUFS
            ),
            normalize_peak_ceiling_db=_stored_number(
                doc,
                "normalize_peak_ceiling_db",
                *PEAK_CEILING_RANGE,
                DEFAULT_NORMALIZE_PEAK_CEILING_DB,
            ),
            export_roots=_parse_export_roots(doc.get("export_roots")),
        )

    def save(self, settings: AppSettings) -> None:
        self._path.parent.mkdir(parents=True, exist_ok=True)
        data = {
            "projects_root": str(settings.projects_root),
            "playback_quality": settings.playback_quality,
            "shortcuts": [{"action": b.action, "key": b.key} for b in settings.shortcuts],
            "normalize_target_lufs": settings.normalize_target_lufs,
            "normalize_peak_ceiling_db": settings.normalize_peak_ceiling_db,
            "export_roots": [str(p) for p in settings.export_roots],
        }
        self._path.write_text(json.dumps(data, indent=2))


@dataclass(frozen=True)
class UserSettings:
    """Per-user preferences: everything in AppSettings except the storage location."""

    playback_quality: PlaybackQuality = "preview"
    shortcuts: tuple[ShortcutBinding, ...] = ()
    normalize_target_lufs: float = DEFAULT_NORMALIZE_TARGET_LUFS
    normalize_peak_ceiling_db: float = DEFAULT_NORMALIZE_PEAK_CEILING_DB
    export_roots: tuple[Path, ...] = ()


class UserSettingsRepository(Protocol):
    def load(self, user: UserId) -> UserSettings: ...

    def save(self, user: UserId, settings: UserSettings) -> None: ...


class LocalUserSettings:
    """Single-user adapter over SettingsStore; the user id is ignored."""

    def __init__(self, store: SettingsStore) -> None:
        self._store = store

    def load(self, user: UserId) -> UserSettings:
        app = self._store.load()
        return UserSettings(
            playback_quality=app.playback_quality,
            shortcuts=app.shortcuts,
            normalize_target_lufs=app.normalize_target_lufs,
            normalize_peak_ceiling_db=app.normalize_peak_ceiling_db,
            export_roots=app.export_roots,
        )

    def save(self, user: UserId, settings: UserSettings) -> None:
        self._store.save(
            replace(
                self._store.load(),
                playback_quality=settings.playback_quality,
                shortcuts=settings.shortcuts,
                normalize_target_lufs=settings.normalize_target_lufs,
                normalize_peak_ceiling_db=settings.normalize_peak_ceiling_db,
                export_roots=settings.export_roots,
            )
        )
