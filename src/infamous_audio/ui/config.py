"""Server configuration, parsed from environment and dataclass defaults."""

from __future__ import annotations

import os
from dataclasses import dataclass, replace
from pathlib import Path

from infamous_audio.ui.settings import (
    SeparationSettings,
    validate_install_dir,
    validate_manifest_url,
)

_TRUE = frozenset({"1", "true", "yes", "on"})
_FALSE = frozenset({"0", "false", "no", "off"})


@dataclass(frozen=True)
class ServerConfig:
    """Configuration for the web server and storage.

    Frozen so it can be safely passed around without modification.
    """

    data_dir: Path = Path.home() / ".infamous-audio"
    allowed_hosts: frozenset[str] = frozenset()
    separation_offline: bool | None = None
    separation_manifest_url: str | None = None
    separation_dir_override: Path | None = None

    @property
    def settings_path(self) -> Path:
        """Path to the settings.json file."""
        return self.data_dir / "settings.json"

    @property
    def default_projects_root(self) -> Path:
        """Default projects root directory."""
        return self.data_dir / "projects"

    @property
    def default_separation_dir(self) -> Path:
        """Default helper folder; see effective_separation_paths for the effective one."""
        return self.data_dir / "separation"

    @property
    def default_models_dir(self) -> Path:
        """Default model folder; see effective_separation_paths for the effective one."""
        return self.data_dir / "models"

    @classmethod
    def from_env(cls) -> ServerConfig:
        """Parse ServerConfig from environment variables.

        Reads INFAMOUS_AUDIO_ALLOWED_HOSTS (comma-separated hosts).
        Whitespace is stripped, lowercased, and empty entries are dropped.
        """
        hosts_str = os.environ.get("INFAMOUS_AUDIO_ALLOWED_HOSTS", "")
        hosts: set[str] = set()

        if hosts_str:
            for host in hosts_str.split(","):
                cleaned = host.strip().lower()
                if cleaned:  # Drop empty strings
                    hosts.add(cleaned)

        return cls(
            allowed_hosts=frozenset(hosts),
            separation_offline=_env_bool("INFAMOUS_AUDIO_SEPARATION_OFFLINE"),
            separation_manifest_url=_env_url("INFAMOUS_AUDIO_SEPARATION_MANIFEST_URL"),
            separation_dir_override=_env_dir("INFAMOUS_AUDIO_SEPARATION_DIR"),
        )


def _env_bool(name: str) -> bool | None:
    value = os.environ.get(name, "").strip().lower()
    if value in _TRUE:
        return True
    return False if value in _FALSE else None


def _env_url(name: str) -> str | None:
    try:
        return validate_manifest_url(os.environ.get(name, ""))
    except ValueError:
        return None


def _env_dir(name: str) -> Path | None:
    try:
        return validate_install_dir(os.environ.get(name, ""))
    except ValueError:
        return None


@dataclass(frozen=True)
class SeparationPaths:
    separation_dir: Path
    models_dir: Path


def effective_separation(config: ServerConfig, settings: SeparationSettings) -> SeparationSettings:
    """Stored settings with environment overrides applied (the environment wins)."""
    return replace(
        settings,
        offline=settings.offline
        if config.separation_offline is None
        else config.separation_offline,
        manifest_url=config.separation_manifest_url or settings.manifest_url,
        install_dir=config.separation_dir_override or settings.install_dir,
    )


def effective_separation_paths(
    config: ServerConfig, settings: SeparationSettings
) -> SeparationPaths:
    """Where helpers and models live: ``<install_dir>/separation`` and ``<install_dir>/models``."""
    base = effective_separation(config, settings).install_dir or config.data_dir
    return SeparationPaths(separation_dir=base / "separation", models_dir=base / "models")
