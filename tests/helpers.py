"""Helpers for UI testing: factory functions for containers and stores."""

from __future__ import annotations

from pathlib import Path

from infamous_audio.ui.config import ServerConfig
from infamous_audio.ui.container import UiContainer, local_container


def local_container_for(tmp_path: Path) -> UiContainer:
    """Create a UiContainer for testing with temporary storage.

    Args:
        tmp_path: Temporary directory (typically from pytest's tmp_path fixture).

    Returns:
        A UiContainer with:
        - data_dir = tmp_path / "data"
        - allowed_hosts = {"testserver"}
        - local storage at tmp_path / "data" / "projects"
    """
    config = ServerConfig(
        data_dir=tmp_path / "data",
        allowed_hosts=frozenset({"testserver"}),
    )
    return local_container(config)
