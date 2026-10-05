"""Shared test setup: an isolated UI app per test, allowing exports under pytest's temp dirs."""

from __future__ import annotations

import os
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from helpers import UiEnv, make_app


@pytest.fixture()
def ui_env(tmp_path: Path, tmp_path_factory: pytest.TempPathFactory) -> UiEnv:
    app, container = make_app(tmp_path)
    app.state.picked_export_roots = {os.path.realpath(tmp_path_factory.getbasetemp())}
    return UiEnv(
        app=app,
        client=TestClient(app),
        container=container,
        projects_root=container.config.default_projects_root,
        settings_path=container.config.settings_path,
    )
