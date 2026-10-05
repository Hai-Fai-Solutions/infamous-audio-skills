"""Helpers for UI testing: factory functions for containers and stores."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

from fastapi import FastAPI
from fastapi.testclient import TestClient

from infamous_audio.adapters.storage.local import LocalProjectStorage
from infamous_audio.ui.app import create_app
from infamous_audio.ui.config import ServerConfig
from infamous_audio.ui.container import UiContainer, local_container
from infamous_audio.ui.projects import ProjectStore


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


def local_store(root: Path) -> ProjectStore:
    """A ProjectStore over a local folder."""
    return ProjectStore(LocalProjectStorage(root))


def make_app(tmp_path: Path) -> tuple[FastAPI, UiContainer]:
    """A fresh app and its container, isolated under tmp_path."""
    container = local_container_for(tmp_path)
    return create_app(container), container


@dataclass(frozen=True)
class UiEnv:
    """An isolated app with its client, container and on-disk locations."""

    app: FastAPI
    client: TestClient
    container: UiContainer
    projects_root: Path
    settings_path: Path
