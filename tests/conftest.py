"""Shared test setup: accept the TestClient host and allow exports under pytest's temp dirs."""

from __future__ import annotations

import os
from collections.abc import Iterator

import pytest

from infamous_audio.ui import app as ui_app


@pytest.fixture(autouse=True)
def _ui_app_test_state(tmp_path_factory: pytest.TempPathFactory) -> Iterator[None]:
    ui_app.app.state.allowed_hosts.add("testserver")
    previous = ui_app.app.state.picked_export_roots
    ui_app.app.state.picked_export_roots = {os.path.realpath(tmp_path_factory.getbasetemp())}
    yield
    ui_app.app.state.picked_export_roots = previous
