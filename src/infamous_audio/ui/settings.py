"""Application-wide settings, persisted as JSON next to the default projects folder."""

from __future__ import annotations

import json
import os
from dataclasses import dataclass
from pathlib import Path
from typing import Literal

from infamous_audio.ui.shortcuts import ShortcutBinding, is_known_action, normalize_key

SETTINGS_PATH = Path.home() / ".infamous-audio" / "settings.json"
DEFAULT_PROJECTS_ROOT = Path.home() / ".infamous-audio" / "projects"

PlaybackQuality = Literal["preview", "full"]


@dataclass(frozen=True)
class AppSettings:
    projects_root: Path = DEFAULT_PROJECTS_ROOT
    playback_quality: PlaybackQuality = "preview"
    shortcuts: tuple[ShortcutBinding, ...] = ()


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


def validate_playback_quality(text: str) -> PlaybackQuality:
    """Return a valid playback quality or raise ValueError."""
    if text in ("preview", "full"):
        return text  # type: ignore
    raise ValueError(f"Invalid playback quality: {text}")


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
        return AppSettings(projects_root=root, playback_quality=quality, shortcuts=shortcuts)

    def save(self, settings: AppSettings) -> None:
        self._path.parent.mkdir(parents=True, exist_ok=True)
        data = {
            "projects_root": str(settings.projects_root),
            "playback_quality": settings.playback_quality,
            "shortcuts": [{"action": b.action, "key": b.key} for b in settings.shortcuts],
        }
        self._path.write_text(json.dumps(data, indent=2))
