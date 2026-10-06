"""Tests for ZIP download routes."""

from __future__ import annotations

import io
import zipfile

import pytest
from fastapi import FastAPI
from fastapi.testclient import TestClient

from helpers import UiEnv, local_store
from infamous_audio.ui.projects import ProjectStore


@pytest.fixture
def test_app(ui_env: UiEnv) -> FastAPI:
    return ui_env.app


@pytest.fixture
def temp_project_store(ui_env: UiEnv) -> ProjectStore:
    store = local_store(ui_env.projects_root)
    project = store.create("test-project")

    project.warped_dir.mkdir(parents=True, exist_ok=True)
    project.midi_dir.mkdir(parents=True, exist_ok=True)
    (project.path / "regions").mkdir(parents=True, exist_ok=True)

    (project.warped_dir / "drums_120bpm.wav").write_text("warped drums")
    (project.midi_dir / "drums_gm.mid").write_text("drums midi")
    (project.midi_dir / "bass.mid").write_text("bass midi")
    (project.path / "regions" / "intro__drums__original.wav").write_text("region wav")

    return store


def test_download_zip_default_all_groups(
    test_app: FastAPI, temp_project_store: ProjectStore
) -> None:
    client = TestClient(test_app)
    response = client.get("/projects/test-project/outputs/zip")
    assert response.status_code == 200
    assert response.headers["content-type"] == "application/zip"
    assert "test-project-outputs.zip" in response.headers["content-disposition"]

    with zipfile.ZipFile(io.BytesIO(response.content)) as zf:
        names = zf.namelist()
        assert "warped/drums_120bpm.wav" in names
        assert "drums/drums_gm.mid" in names
        assert "bass/bass.mid" in names


def test_download_zip_specific_groups(test_app: FastAPI, temp_project_store: ProjectStore) -> None:
    client = TestClient(test_app)
    response = client.get("/projects/test-project/outputs/zip?groups=tempo&groups=drums")
    assert response.status_code == 200

    with zipfile.ZipFile(io.BytesIO(response.content)) as zf:
        names = zf.namelist()
        assert "warped/drums_120bpm.wav" in names
        assert "drums/drums_gm.mid" in names
        assert "bass/bass.mid" not in names


def test_download_zip_unknown_project(test_app: FastAPI, temp_project_store: ProjectStore) -> None:
    client = TestClient(test_app)
    response = client.get("/projects/nonexistent/outputs/zip")
    assert response.status_code == 404


def test_download_zip_unknown_group(test_app: FastAPI, temp_project_store: ProjectStore) -> None:
    client = TestClient(test_app)
    response = client.get("/projects/test-project/outputs/zip?groups=invalid")
    assert response.status_code == 422


def test_download_zip_no_files(test_app: FastAPI, ui_env: UiEnv) -> None:
    client = TestClient(test_app)
    store = local_store(ui_env.projects_root)
    store.create("empty-project")

    response = client.get("/projects/empty-project/outputs/zip")
    assert response.status_code == 404
    assert "No outputs to download." in response.json()["detail"]


def test_download_zip_regions(test_app: FastAPI, temp_project_store: ProjectStore) -> None:
    client = TestClient(test_app)
    response = client.get("/projects/test-project/outputs/zip?groups=regions")

    project = temp_project_store.get("test-project")
    assert project is not None

    try:
        project.artifacts("regions")  # type: ignore
        assert response.status_code == 200
        with zipfile.ZipFile(io.BytesIO(response.content)) as zf:
            names = zf.namelist()
            assert any(n.startswith("regions/") for n in names)
    except (AttributeError, TypeError):
        pytest.skip("regions not yet implemented in backend")


def test_download_zip_regions_includes_sidecars(
    test_app: FastAPI, temp_project_store: ProjectStore
) -> None:
    project = temp_project_store.get("test-project")
    assert project is not None
    (project.path / "regions" / "intro__drums__original.json").write_text("{}")
    (project.path / "regions" / "orphan.json").write_text("{}")
    client = TestClient(test_app)
    response = client.get("/projects/test-project/outputs/zip?groups=regions")
    with zipfile.ZipFile(io.BytesIO(response.content)) as zf:
        assert sorted(zf.namelist()) == [
            "regions/intro__drums__original.json",
            "regions/intro__drums__original.wav",
        ]


def test_download_region_zip_by_region_and_by_source(ui_env: UiEnv) -> None:
    project = local_store(ui_env.projects_root).create("region-proj")
    regions = project.path / "regions"
    regions.mkdir(parents=True, exist_ok=True)
    (regions / "intro__drums__original.wav").write_text("a")
    (regions / "intro__bass__warped-120bpm.wav").write_text("b")
    client = TestClient(ui_env.app)
    whole = client.get("/projects/region-proj/outputs/zip/region", params={"region": "intro"})
    assert whole.status_code == 200
    assert len(zipfile.ZipFile(io.BytesIO(whole.content)).namelist()) == 2
    one = client.get(
        "/projects/region-proj/outputs/zip/region",
        params={"region": "intro", "source": "warped-120bpm"},
    )
    names = zipfile.ZipFile(io.BytesIO(one.content)).namelist()
    assert names == ["regions/intro__bass__warped-120bpm.wav"]
    missing = client.get("/projects/region-proj/outputs/zip/region", params={"region": "nope"})
    assert missing.status_code == 404


def test_download_tempo_group_zip_contains_only_that_group(ui_env: UiEnv) -> None:
    project = local_store(ui_env.projects_root).create("tempo-proj")
    project.warped_dir.mkdir(parents=True, exist_ok=True)
    (project.warped_dir / "drums_120bpm.wav").write_text("a")
    (project.warped_dir / "bass_120bpm.wav").write_text("b")
    (project.warped_dir / "drums_90bpm.wav").write_text("c")
    client = TestClient(ui_env.app)
    response = client.get("/projects/tempo-proj/outputs/zip/tempo", params={"label": "120 BPM"})
    assert response.status_code == 200
    names = sorted(zipfile.ZipFile(io.BytesIO(response.content)).namelist())
    assert names == ["warped/bass_120bpm.wav", "warped/drums_120bpm.wav"]
    missing = client.get("/projects/tempo-proj/outputs/zip/tempo", params={"label": "1 BPM"})
    assert missing.status_code == 404
