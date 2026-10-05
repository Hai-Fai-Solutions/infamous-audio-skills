"""create_app builds isolated apps and importing the module has no filesystem side effects."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

from fastapi.testclient import TestClient

from helpers import make_app


def test_two_apps_do_not_share_state(tmp_path: Path) -> None:
    first_app, first = make_app(tmp_path / "one")
    second_app, second = make_app(tmp_path / "two")
    first_client, second_client = TestClient(first_app), TestClient(second_app)

    first_client.post("/projects/new", data={"name": "only-here"})

    assert (first.config.default_projects_root / "only-here").is_dir()
    assert "only-here" in first_client.get("/").text
    assert "only-here" not in second_client.get("/").text
    assert not (second.config.default_projects_root / "only-here").exists()
    assert first_app.state.allowed_hosts is not second_app.state.allowed_hosts
    assert first_app.state.picked_export_roots is not second_app.state.picked_export_roots


def test_importing_app_module_creates_no_folders(tmp_path: Path) -> None:
    home = tmp_path / "home"
    home.mkdir()
    result = subprocess.run(
        [sys.executable, "-c", "import infamous_audio.ui.app"],
        env={"HOME": str(home), "USERPROFILE": str(home), "PATH": ""},
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stderr
    assert list(home.iterdir()) == []
