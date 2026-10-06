"""Server configuration, parsed from environment and dataclass defaults."""

from __future__ import annotations

import os
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class ServerConfig:
    """Configuration for the web server and storage.

    Frozen so it can be safely passed around without modification.
    """

    data_dir: Path = Path.home() / ".infamous-audio"
    allowed_hosts: frozenset[str] = frozenset()

    @property
    def settings_path(self) -> Path:
        """Path to the settings.json file."""
        return self.data_dir / "settings.json"

    @property
    def default_projects_root(self) -> Path:
        """Default projects root directory."""
        return self.data_dir / "projects"

    @property
    def separation_dir(self) -> Path:
        """Where installed separator helpers live."""
        return self.data_dir / "separation"

    @property
    def models_dir(self) -> Path:
        """Where separation model weights live."""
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

        return cls(allowed_hosts=frozenset(hosts))
