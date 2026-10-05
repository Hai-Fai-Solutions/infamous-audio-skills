"""The built docs are served at /manual, with a clear message when they were not built."""

from __future__ import annotations

from pathlib import Path

from fastapi import FastAPI
from fastapi.testclient import TestClient

from infamous_audio.ui.manual import mount_manual


def _client(directory: Path) -> TestClient:
    app = FastAPI()
    mount_manual(app, directory)
    return TestClient(app)


def test_serves_built_site_with_directory_index(tmp_path: Path) -> None:
    (tmp_path / "index.html").write_text("<h1>home</h1>")
    (tmp_path / "deployment").mkdir()
    (tmp_path / "deployment" / "index.html").write_text("<h1>deploy</h1>")
    client = _client(tmp_path)
    assert "home" in client.get("/manual/").text
    assert "deploy" in client.get("/manual/deployment/").text


def test_missing_build_explains_how_to_build(tmp_path: Path) -> None:
    client = _client(tmp_path / "absent")
    for path in ("/manual", "/manual/", "/manual/deployment/"):
        response = client.get(path)
        assert response.status_code == 404
        assert "mise run docs-build" in response.text


def test_base_template_links_to_manual() -> None:
    from infamous_audio.ui.app import app

    response = TestClient(app).get("/")
    assert 'id="manual-link"' in response.text
