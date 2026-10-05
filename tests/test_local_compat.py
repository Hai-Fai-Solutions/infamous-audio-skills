"""A pre-seam home folder keeps working, and a fresh HOME needs no configuration."""

from __future__ import annotations

import json
import shutil
import subprocess
import sys
from pathlib import Path

from fastapi.testclient import TestClient

from infamous_audio.ui.app import create_app
from infamous_audio.ui.config import ServerConfig
from infamous_audio.ui.container import local_container

LEGACY_HOME = Path(__file__).parent / "fixtures" / "legacy_home"
PLACEHOLDER = "__PROJECTS_ROOT__"


def test_legacy_home_lists_and_opens_project(tmp_path: Path) -> None:
    data_dir = tmp_path / ".infamous-audio"
    shutil.copytree(LEGACY_HOME / ".infamous-audio", data_dir)
    settings_path = data_dir / "settings.json"
    settings_path.write_text(
        settings_path.read_text().replace(PLACEHOLDER, str(data_dir / "projects"))
    )
    assert list(json.loads(settings_path.read_text())) == ["projects_root"]

    config = ServerConfig(data_dir=data_dir, allowed_hosts=frozenset({"testserver"}))
    client = TestClient(create_app(local_container(config)))

    assert "Demo Session" in client.get("/").text
    overview = client.get("/projects/Demo Session")
    assert overview.status_code == 200
    assert "120.00 BPM" in overview.text


def test_zero_config_smoke(tmp_path: Path) -> None:
    home = tmp_path / "home"
    home.mkdir()
    script = (
        "from fastapi.testclient import TestClient\n"
        "from infamous_audio.ui.app import app\n"
        "client = TestClient(app, base_url='http://127.0.0.1')\n"
        "response = client.post('/projects/new', data={'name': 'Smoke'}, follow_redirects=False)\n"
        "assert response.status_code in (200, 303), response.status_code\n"
    )
    result = subprocess.run(
        [sys.executable, "-c", script],
        env={"HOME": str(home), "USERPROFILE": str(home), "PATH": ""},
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stderr
    assert (home / ".infamous-audio" / "projects" / "Smoke").is_dir()
