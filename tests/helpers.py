"""Helpers for UI testing: factory functions for containers and stores."""

from __future__ import annotations

import stat
import sys
from dataclasses import dataclass
from pathlib import Path

from fastapi import FastAPI
from fastapi.testclient import TestClient

from infamous_audio.adapters.separation.layout import ACTIVE_FILE, helper_path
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


def install_fake_helper(container: UiContainer, version: str = "1.0.0") -> Path:
    """Install tests/fake_helper.py as the active separation helper (POSIX only)."""
    separation_dir = container.config.default_separation_dir
    path = helper_path(separation_dir, version)
    path.parent.mkdir(parents=True, exist_ok=True)
    source = Path(__file__).with_name("fake_helper.py").read_text()
    path.write_text(f"#!{sys.executable}\n{source}")
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    (separation_dir / ACTIVE_FILE).write_text(version, encoding="utf-8")
    return path


def install_model(
    container: UiContainer, model_id: str = "htdemucs", revision: str = "rev1"
) -> Path:
    """Create a model directory with a model.json under models_dir."""
    folder = container.config.default_models_dir / model_id / revision
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "model.json").write_text("{}", encoding="utf-8")
    return folder
