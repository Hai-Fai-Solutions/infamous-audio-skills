"""Application-wide settings, persisted as JSON next to the default projects folder."""

from __future__ import annotations

import json
import math
import os
import tempfile
from collections.abc import Callable
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Literal, Protocol, TypedDict, TypeVar

from infamous_audio.adapters.separation.manifest import is_acceptable_url, is_safe_identifier
from infamous_audio.domain.loudness import DEFAULT_MIX_RENDER_MODE, MIX_RENDER_MODES, MixRenderMode
from infamous_audio.domain.projects import UserId
from infamous_audio.ui.shortcuts import ShortcutBinding, is_known_action, normalize_key

_T = TypeVar("_T")
SETTINGS_PATH = Path.home() / ".infamous-audio" / "settings.json"
DEFAULT_PROJECTS_ROOT = Path.home() / ".infamous-audio" / "projects"

PlaybackQuality = Literal["preview", "full"]
DEFAULT_NORMALIZE_TARGET_LUFS = -23.0
DEFAULT_NORMALIZE_PEAK_CEILING_DB = -1.0
NORMALIZE_TARGET_RANGE = (-40.0, -6.0)
PEAK_CEILING_RANGE = (-12.0, 0.0)

DEFAULT_MANIFEST_URL = (
    "https://github.com/Hai-Fai-Solutions/infamous-audio-skills/releases/download/"
    "separator-latest/separation-manifest.json"
)
DEFAULT_SEPARATION_MODEL = "htdemucs"
SeparationDevice = Literal["auto", "cpu", "mps"]
SEPARATION_DEVICES: tuple[SeparationDevice, ...] = ("auto", "cpu", "mps")


@dataclass(frozen=True)
class SeparationSettings:
    """Stem separation preferences. Updates are never applied automatically."""

    auto_check: bool = False
    manifest_url: str = DEFAULT_MANIFEST_URL
    install_dir: Path | None = None
    default_model: str = DEFAULT_SEPARATION_MODEL
    device: SeparationDevice = "auto"
    offline: bool = False


@dataclass(frozen=True)
class AppSettings:
    projects_root: Path = DEFAULT_PROJECTS_ROOT
    playback_quality: PlaybackQuality = "preview"
    mono_pan_compensation: bool = True
    shortcuts: tuple[ShortcutBinding, ...] = ()
    normalize_target_lufs: float = DEFAULT_NORMALIZE_TARGET_LUFS
    normalize_peak_ceiling_db: float = DEFAULT_NORMALIZE_PEAK_CEILING_DB
    mix_render_mode: MixRenderMode = DEFAULT_MIX_RENDER_MODE
    export_roots: tuple[Path, ...] = ()
    separation: SeparationSettings = SeparationSettings()


def _expand_home(text: str) -> Path:
    """``Path(text).expanduser()``, turning an unknown ``~user`` into a ValueError."""
    try:
        return Path(text).expanduser()
    except RuntimeError:
        raise ValueError(f"Cannot resolve the home directory in {text!r}: unknown user.") from None


def validate_projects_root(text: str) -> Path:
    """Return a usable absolute projects folder (created if missing) or raise ValueError."""
    stripped = text.strip()
    if not stripped:
        raise ValueError("Projects folder is required.")
    path = _expand_home(stripped)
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
        path = _expand_home(entry)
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


def validate_mix_render_mode(text: str) -> MixRenderMode:
    """Return a valid mix render mode or raise ValueError."""
    if text in MIX_RENDER_MODES:
        return text
    raise ValueError(f"Unknown mix render mode: {text!r}")


def validate_manifest_url(text: str) -> str:
    """Return a manifest URL the installer will accept (https, or http to localhost)."""
    url = text.strip()
    if not is_acceptable_url(url):
        raise ValueError("Manifest URL must be https, or http to localhost.")
    return url


def validate_install_dir(text: str) -> Path | None:
    """Return an absolute install folder, or None (the default) for blank text."""
    stripped = text.strip()
    if not stripped:
        return None
    if "\x00" in stripped:
        raise ValueError("Install folder must not contain NUL characters.")
    path = _expand_home(stripped)
    if not path.is_absolute():
        raise ValueError("Install folder must be an absolute path.")
    return path


def validate_model_id(text: str) -> str:
    """Return a model id usable as a single folder name or raise ValueError."""
    model = text.strip()
    if not is_safe_identifier(model):
        raise ValueError(
            "Model id may only contain letters, digits, '.', '_' and '-' (no path separators)."
        )
    return model


def validate_device(text: str) -> SeparationDevice:
    """Return a known compute device or raise ValueError."""
    for device in SEPARATION_DEVICES:
        if text.strip() == device:
            return device
    raise ValueError(f"Device must be one of: {', '.join(SEPARATION_DEVICES)}.")


def _stored_bool(doc: object, key: str, default: bool) -> bool:
    raw = doc.get(key) if isinstance(doc, dict) else None
    return raw if isinstance(raw, bool) else default


def _valid_or(validate: Callable[[str], _T], text: str, default: _T) -> _T:
    try:
        return validate(text)
    except ValueError:
        return default


def _parse_separation(raw: object) -> SeparationSettings:
    """Lenient parse of the persisted block: each bad field falls back to its default."""
    defaults = SeparationSettings()
    if not isinstance(raw, dict):
        return defaults

    def text(key: str) -> str:
        value = raw.get(key)
        return value if isinstance(value, str) else ""

    return SeparationSettings(
        auto_check=_stored_bool(raw, "auto_check", defaults.auto_check),
        manifest_url=_valid_or(validate_manifest_url, text("manifest_url"), defaults.manifest_url),
        install_dir=_valid_or(validate_install_dir, text("install_dir"), defaults.install_dir),
        default_model=_valid_or(validate_model_id, text("default_model"), defaults.default_model),
        device=_valid_or(validate_device, text("device"), defaults.device),
        offline=_stored_bool(raw, "offline", defaults.offline),
    )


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


class _SeparationDoc(TypedDict):
    auto_check: bool
    manifest_url: str
    install_dir: str | None
    default_model: str
    device: str
    offline: bool


def _separation_doc(settings: SeparationSettings) -> _SeparationDoc:
    return _SeparationDoc(
        auto_check=settings.auto_check,
        manifest_url=settings.manifest_url,
        install_dir=None if settings.install_dir is None else str(settings.install_dir),
        default_model=settings.default_model,
        device=settings.device,
        offline=settings.offline,
    )


class SettingsStore:
    def __init__(self, path: Path = SETTINGS_PATH) -> None:
        self._path = path

    def load(self) -> AppSettings:
        try:
            doc = json.loads(self._path.read_text())
            root = _expand_home(str(doc["projects_root"]))
            quality_str = str(doc.get("playback_quality", "preview"))
            quality: PlaybackQuality = "preview"
            if quality_str == "full":
                quality = "full"
            mix_mode_str = str(doc.get("mix_render_mode", DEFAULT_MIX_RENDER_MODE))
            mix_mode: MixRenderMode = DEFAULT_MIX_RENDER_MODE
            if mix_mode_str in MIX_RENDER_MODES:
                mix_mode = mix_mode_str
            shortcuts = _parse_shortcuts(doc.get("shortcuts"))
        except (OSError, ValueError, KeyError, TypeError):
            return AppSettings()
        if not root.is_absolute():
            return AppSettings()
        return AppSettings(
            projects_root=root,
            playback_quality=quality,
            mono_pan_compensation=_stored_bool(doc, "mono_pan_compensation", True),
            shortcuts=shortcuts,
            mix_render_mode=mix_mode,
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
            separation=_parse_separation(doc.get("separation")),
        )

    def save(self, settings: AppSettings) -> None:
        self._path.parent.mkdir(parents=True, exist_ok=True)
        data = {
            "projects_root": str(settings.projects_root),
            "playback_quality": settings.playback_quality,
            "mono_pan_compensation": settings.mono_pan_compensation,
            "shortcuts": [{"action": b.action, "key": b.key} for b in settings.shortcuts],
            "normalize_target_lufs": settings.normalize_target_lufs,
            "normalize_peak_ceiling_db": settings.normalize_peak_ceiling_db,
            "mix_render_mode": settings.mix_render_mode,
            "export_roots": [str(p) for p in settings.export_roots],
            "separation": _separation_doc(settings.separation),
        }
        fd, temp_name = tempfile.mkstemp(dir=self._path.parent, prefix=".settings-", suffix=".tmp")
        try:
            with os.fdopen(fd, "w") as handle:
                handle.write(json.dumps(data, indent=2))
            os.replace(temp_name, self._path)
        except BaseException:
            Path(temp_name).unlink(missing_ok=True)
            raise


@dataclass(frozen=True)
class UserSettings:
    """Per-user preferences: everything in AppSettings except the storage location."""

    playback_quality: PlaybackQuality = "preview"
    mono_pan_compensation: bool = True
    shortcuts: tuple[ShortcutBinding, ...] = ()
    normalize_target_lufs: float = DEFAULT_NORMALIZE_TARGET_LUFS
    normalize_peak_ceiling_db: float = DEFAULT_NORMALIZE_PEAK_CEILING_DB
    mix_render_mode: MixRenderMode = DEFAULT_MIX_RENDER_MODE
    export_roots: tuple[Path, ...] = ()
    separation: SeparationSettings = SeparationSettings()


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
            mono_pan_compensation=app.mono_pan_compensation,
            shortcuts=app.shortcuts,
            normalize_target_lufs=app.normalize_target_lufs,
            normalize_peak_ceiling_db=app.normalize_peak_ceiling_db,
            mix_render_mode=app.mix_render_mode,
            export_roots=app.export_roots,
            separation=app.separation,
        )

    def save(self, user: UserId, settings: UserSettings) -> None:
        self._store.save(
            replace(
                self._store.load(),
                playback_quality=settings.playback_quality,
                mono_pan_compensation=settings.mono_pan_compensation,
                shortcuts=settings.shortcuts,
                normalize_target_lufs=settings.normalize_target_lufs,
                normalize_peak_ceiling_db=settings.normalize_peak_ceiling_db,
                mix_render_mode=settings.mix_render_mode,
                export_roots=settings.export_roots,
                separation=settings.separation,
            )
        )
