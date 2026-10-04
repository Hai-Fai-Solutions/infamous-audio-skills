"""Basic tests for the web UI routes and project store."""

from __future__ import annotations

import json
from pathlib import Path
from unittest.mock import patch

import pytest
from fastapi.testclient import TestClient

from infamous_audio.ui.app import app
from infamous_audio.ui.projects import Project, ProjectStore

# ---------------------------------------------------------------------------
# ProjectStore unit tests
# ---------------------------------------------------------------------------


def test_project_store_empty(tmp_path: Path) -> None:
    store = ProjectStore(root=tmp_path / "projects")
    assert store.list_all() == []


def test_project_store_create_and_get(tmp_path: Path) -> None:
    store = ProjectStore(root=tmp_path / "projects")
    project = store.create("my-session")
    assert project.name == "my-session"
    assert project.path.is_dir()
    found = store.get("my-session")
    assert found is not None
    assert found.name == "my-session"


def test_project_store_list(tmp_path: Path) -> None:
    store = ProjectStore(root=tmp_path / "projects")
    store.create("alpha")
    store.create("beta")
    names = [p.name for p in store.list_all()]
    assert names == ["alpha", "beta"]


def test_project_store_delete(tmp_path: Path) -> None:
    store = ProjectStore(root=tmp_path / "projects")
    store.create("gone")
    store.delete("gone")
    assert store.get("gone") is None


def test_project_store_get_missing(tmp_path: Path) -> None:
    store = ProjectStore(root=tmp_path / "projects")
    assert store.get("nope") is None


# ---------------------------------------------------------------------------
# Project dataclass status flags
# ---------------------------------------------------------------------------


def test_project_analyze_done(tmp_path: Path) -> None:
    project = Project(name="x", path=tmp_path)
    assert not project.analyze_done
    (tmp_path / "beats.json").write_text("{}")
    assert project.analyze_done


def test_project_beats_info_missing(tmp_path: Path) -> None:
    project = Project(name="x", path=tmp_path)
    assert project.beats_info() is None


def test_project_beats_info_valid(tmp_path: Path) -> None:
    project = Project(name="x", path=tmp_path)
    (tmp_path / "beats.json").write_text(
        json.dumps({"median_bpm": 120.5, "beats": [0.25, 0.75, 1.25]})
    )
    info = project.beats_info()
    assert info is not None
    assert abs(info.bpm - 120.5) < 0.001
    assert abs(info.first_beat - 0.25) < 0.001


def test_project_beats_info_corrupt(tmp_path: Path) -> None:
    project = Project(name="x", path=tmp_path)
    (tmp_path / "beats.json").write_text("not json at all")
    assert project.beats_info() is None


def test_project_stretch_done(tmp_path: Path) -> None:
    project = Project(name="x", path=tmp_path)
    assert not project.stretch_done
    warped = tmp_path / "warped"
    warped.mkdir()
    assert not project.stretch_done  # empty dir
    (warped / "drums_120bpm.wav").write_bytes(b"\x00")
    assert project.stretch_done


def test_project_drums_done(tmp_path: Path) -> None:
    project = Project(name="x", path=tmp_path)
    assert not project.drums_done
    midi = tmp_path / "midi"
    midi.mkdir()
    (midi / "drums.mid").write_bytes(b"\x00")
    assert project.drums_done


def test_project_bass_done(tmp_path: Path) -> None:
    project = Project(name="x", path=tmp_path)
    assert not project.bass_done
    midi = tmp_path / "midi"
    midi.mkdir()
    (midi / "bass.mid").write_bytes(b"\x00")
    assert project.bass_done


def test_project_warped_stems(tmp_path: Path) -> None:
    project = Project(name="x", path=tmp_path)
    assert project.warped_stems() == []
    warped = tmp_path / "warped"
    warped.mkdir()
    (warped / "b.wav").write_bytes(b"\x00")
    (warped / "a.wav").write_bytes(b"\x00")
    assert [p.name for p in project.warped_stems()] == ["a.wav", "b.wav"]


def test_project_midi_files(tmp_path: Path) -> None:
    project = Project(name="x", path=tmp_path)
    assert project.midi_files() == []
    midi = tmp_path / "midi"
    midi.mkdir()
    (midi / "drums.mid").write_bytes(b"\x00")
    (midi / "bass.mid").write_bytes(b"\x00")
    names = [p.name for p in project.midi_files()]
    assert "drums.mid" in names
    assert "bass.mid" in names


# ---------------------------------------------------------------------------
# Web routes (TestClient, patching the store)
# ---------------------------------------------------------------------------


@pytest.fixture()
def store_root(tmp_path: Path) -> Path:
    return tmp_path / "projects"


@pytest.fixture()
def client(store_root: Path) -> TestClient:
    from infamous_audio.ui import app as ui_module

    with patch.object(ui_module, "_store", ProjectStore(root=store_root)):
        yield TestClient(app, raise_server_exceptions=False)


def test_home_empty(client: TestClient) -> None:
    resp = client.get("/")
    assert resp.status_code == 200
    assert "infamous-audio" in resp.text


def test_create_project(client: TestClient, store_root: Path) -> None:
    resp = client.post("/projects/new", data={"name": "test-session"}, follow_redirects=True)
    assert resp.status_code == 200
    assert (store_root / "test-session").is_dir()


def test_create_project_invalid_name(client: TestClient, store_root: Path) -> None:
    resp = client.post("/projects/new", data={"name": "../evil"}, follow_redirects=True)
    assert resp.status_code == 200
    assert not (store_root / "../evil").exists()


def test_project_detail(client: TestClient, store_root: Path) -> None:
    store_root.mkdir(parents=True, exist_ok=True)
    (store_root / "my-project").mkdir()
    resp = client.get("/projects/my-project")
    assert resp.status_code == 200
    assert "my-project" in resp.text


def test_project_detail_missing(client: TestClient) -> None:
    resp = client.get("/projects/nonexistent")
    assert resp.status_code == 200
    assert "not found" in resp.text.lower()


def test_delete_project(client: TestClient, store_root: Path) -> None:
    store_root.mkdir(parents=True, exist_ok=True)
    (store_root / "doomed").mkdir()
    resp = client.post("/projects/doomed/delete", follow_redirects=True)
    assert resp.status_code == 200
    assert not (store_root / "doomed").exists()


def test_export_redirect(client: TestClient, store_root: Path) -> None:
    store_root.mkdir(parents=True, exist_ok=True)
    (store_root / "proj").mkdir()
    resp = client.get("/projects/proj/export", follow_redirects=False)
    assert resp.status_code == 303
    assert resp.headers["location"] == "/projects/proj/outputs"
    resp_follow = client.get("/projects/proj/export", follow_redirects=True)
    assert resp_follow.status_code == 200


def test_export_redirect_missing_project(client: TestClient) -> None:
    resp = client.get("/projects/ghost/export", follow_redirects=True)
    assert resp.status_code == 200


def test_do_export(client: TestClient, store_root: Path, tmp_path: Path) -> None:
    proj = store_root / "exp"
    midi_dir = proj / "midi"
    midi_dir.mkdir(parents=True)
    (midi_dir / "drums.mid").write_bytes(b"\x4d\x54\x68\x64")
    dest = tmp_path / "daw-session"
    resp = client.post(
        "/projects/exp/outputs/export",
        data={"destination": str(dest), "include_midi": "on"},
    )
    assert resp.status_code == 200
    assert (dest / "drums.mid").exists()


def test_do_export_no_destination(client: TestClient, store_root: Path) -> None:
    (store_root / "ep").mkdir(parents=True)
    resp = client.post("/projects/ep/outputs/export", data={"destination": ""})
    assert resp.status_code == 200
    assert "required" in resp.text.lower()


def test_download_midi_not_found(client: TestClient, store_root: Path) -> None:
    (store_root / "p").mkdir(parents=True)
    resp = client.get("/projects/p/midi/drums.mid")
    assert resp.status_code == 404


def test_download_midi_wrong_extension(client: TestClient, store_root: Path) -> None:
    (store_root / "p2").mkdir(parents=True)
    resp = client.get("/projects/p2/midi/evil.sh")
    assert resp.status_code == 404


def test_download_midi_exists(client: TestClient, store_root: Path) -> None:
    proj = store_root / "dl"
    midi_dir = proj / "midi"
    midi_dir.mkdir(parents=True)
    (midi_dir / "bass.mid").write_bytes(b"\x4d\x54\x68\x64")
    resp = client.get("/projects/dl/midi/bass.mid")
    assert resp.status_code == 200


def test_tempo_analyze_bad_path(client: TestClient, store_root: Path) -> None:
    (store_root / "ap").mkdir(parents=True)
    resp = client.post(
        "/projects/ap/tempo/analyze",
        data={"files": "/no/such/file.wav", "bpm_hint": ""},
    )
    assert resp.status_code == 200
    # Should render an error partial, not 500
    assert "error" in resp.text.lower() or "wav" in resp.text.lower()


def test_tempo_analyze_missing_project(client: TestClient) -> None:
    resp = client.post(
        "/projects/ghost/tempo/analyze",
        data={"files": "/path/drums.wav", "bpm_hint": ""},
    )
    assert resp.status_code == 200


def test_drums_missing_bpm(client: TestClient, store_root: Path) -> None:
    (store_root / "dp").mkdir(parents=True)
    resp = client.post(
        "/projects/dp/transcribe/drums",
        data={"files": "/path/drums.wav"},
    )
    assert resp.status_code == 200
    assert "Run Tempo Analyze first" in resp.text


def test_bass_missing_bpm(client: TestClient, store_root: Path) -> None:
    (store_root / "bp").mkdir(parents=True)
    resp = client.post(
        "/projects/bp/transcribe/bass",
        data={"file": "/path/bass.wav"},
    )
    assert resp.status_code == 200
    assert "Run Tempo Analyze first" in resp.text


# ---------------------------------------------------------------------------
# Page route tests (new sidebar structure)
# ---------------------------------------------------------------------------


@pytest.mark.parametrize(
    "url",
    [
        "/projects/p",
        "/projects/p/files",
        "/projects/p/tempo",
        "/projects/p/transcribe/drums",
        "/projects/p/transcribe/bass",
        "/projects/p/outputs",
    ],
)
def test_project_pages_return_200_with_name(client: TestClient, store_root: Path, url: str) -> None:
    store_root.mkdir(parents=True, exist_ok=True)
    (store_root / "p").mkdir()
    resp = client.get(url)
    assert resp.status_code == 200
    assert "p" in resp.text


@pytest.mark.parametrize(
    "url",
    [
        "/projects/p",
        "/projects/p/files",
        "/projects/p/tempo",
        "/projects/p/transcribe/drums",
        "/projects/p/transcribe/bass",
        "/projects/p/outputs",
    ],
)
def test_project_pages_contain_sidebar(client: TestClient, store_root: Path, url: str) -> None:
    store_root.mkdir(parents=True, exist_ok=True)
    (store_root / "p").mkdir()
    resp = client.get(url)
    assert resp.status_code == 200
    assert 'id="project-sidebar"' in resp.text


def test_drums_page_without_beats_json(client: TestClient, store_root: Path) -> None:
    store_root.mkdir(parents=True, exist_ok=True)
    (store_root / "p").mkdir()
    resp = client.get("/projects/p/transcribe/drums")
    assert resp.status_code == 200
    assert "Run Tempo Analyze first" in resp.text


def test_bass_page_without_beats_json(client: TestClient, store_root: Path) -> None:
    store_root.mkdir(parents=True, exist_ok=True)
    (store_root / "p").mkdir()
    resp = client.get("/projects/p/transcribe/bass")
    assert resp.status_code == 200
    assert "Run Tempo Analyze first" in resp.text


def test_overview_with_one_stem_shows_next_step(client: TestClient, store_root: Path) -> None:
    proj_dir = store_root / "p"
    proj_dir.mkdir(parents=True, exist_ok=True)
    stems_dir = proj_dir / "stems"
    stems_dir.mkdir()
    (stems_dir / "a.wav").write_bytes(b"\x00")
    resp = client.get("/projects/p")
    assert resp.status_code == 200
    assert 'id="next-step"' in resp.text


def test_upload_files(client: TestClient, store_root: Path) -> None:
    proj_dir = store_root / "p"
    proj_dir.mkdir(parents=True, exist_ok=True)
    resp = client.post(
        "/projects/p/upload",
        files=[("files", ("a.wav", b"\x00" * 44, "audio/wav"))],
        follow_redirects=False,
    )
    assert resp.status_code == 303
    assert resp.headers["location"] == "/projects/p/files"
    assert (proj_dir / "stems" / "a.wav").exists()


def test_delete_stem(client: TestClient, store_root: Path) -> None:
    proj_dir = store_root / "p"
    proj_dir.mkdir(parents=True, exist_ok=True)
    stems_dir = proj_dir / "stems"
    stems_dir.mkdir()
    stem_file = stems_dir / "a.wav"
    stem_file.write_bytes(b"\x00")
    resp = client.post(
        "/projects/p/stems/a.wav/delete",
        follow_redirects=False,
    )
    assert resp.status_code == 303
    assert resp.headers["location"] == "/projects/p/files"
    assert not stem_file.exists()


def test_download_warped_stem_exists(client: TestClient, store_root: Path) -> None:
    proj_dir = store_root / "p"
    warped_dir = proj_dir / "warped"
    warped_dir.mkdir(parents=True, exist_ok=True)
    (warped_dir / "x.wav").write_bytes(b"\x00" * 44)
    resp = client.get("/projects/p/warped/x.wav")
    assert resp.status_code == 200


def test_download_warped_stem_missing(client: TestClient, store_root: Path) -> None:
    (store_root / "p").mkdir(parents=True, exist_ok=True)
    resp = client.get("/projects/p/warped/x.wav")
    assert resp.status_code == 404


def test_delete_artifact_with_return_to(client: TestClient, store_root: Path) -> None:
    proj_dir = store_root / "p"
    midi_dir = proj_dir / "midi"
    midi_dir.mkdir(parents=True, exist_ok=True)
    midi_file = midi_dir / "drums_gm.mid"
    midi_file.write_bytes(b"\x4d\x54\x68\x64")
    resp = client.post(
        "/projects/p/artifacts/drums/drums_gm.mid/delete",
        data={"return_to": "drums"},
        follow_redirects=False,
    )
    assert resp.status_code == 303
    assert resp.headers["location"] == "/projects/p/transcribe/drums"
    assert not midi_file.exists()


def test_delete_artifact_default_return_to(client: TestClient, store_root: Path) -> None:
    proj_dir = store_root / "p"
    midi_dir = proj_dir / "midi"
    midi_dir.mkdir(parents=True, exist_ok=True)
    midi_file = midi_dir / "drums_gm.mid"
    midi_file.write_bytes(b"\x4d\x54\x68\x64")
    resp = client.post(
        "/projects/p/artifacts/drums/drums_gm.mid/delete",
        follow_redirects=False,
    )
    assert resp.status_code == 303
    assert resp.headers["location"] == "/projects/p/outputs"
    assert not midi_file.exists()


def test_delete_artifact_nonexistent_file(client: TestClient, store_root: Path) -> None:
    proj_dir = store_root / "p"
    proj_dir.mkdir(parents=True, exist_ok=True)
    resp = client.post(
        "/projects/p/artifacts/drums/nope.mid/delete",
        follow_redirects=False,
    )
    assert resp.status_code == 303
    assert resp.headers["location"] == "/projects/p/outputs"


def test_delete_artifact_unknown_group(client: TestClient, store_root: Path) -> None:
    proj_dir = store_root / "p"
    proj_dir.mkdir(parents=True, exist_ok=True)
    resp = client.post(
        "/projects/p/artifacts/evil/nope.mid/delete",
        follow_redirects=False,
    )
    assert resp.status_code == 303
    assert resp.headers["location"] == "/projects/p/outputs"


def test_outputs_page_lists_artifacts(client: TestClient, store_root: Path) -> None:
    proj_dir = store_root / "p"
    midi_dir = proj_dir / "midi"
    midi_dir.mkdir(parents=True, exist_ok=True)
    (midi_dir / "drums_gm.mid").write_bytes(b"\x4d\x54\x68\x64")
    (midi_dir / "bass.mid").write_bytes(b"\x4d\x54\x68\x64")
    resp = client.get("/projects/p/outputs")
    assert resp.status_code == 200
    assert "drums_gm.mid" in resp.text
    assert "bass.mid" in resp.text


def test_tempo_page_shows_saved_analysis(client: TestClient, store_root: Path) -> None:
    proj = store_root / "saved"
    proj.mkdir(parents=True)
    (proj / "beats.json").write_text(json.dumps({"median_bpm": 98.5, "beats": [0.4, 1.0]}))
    resp = client.get("/projects/saved/tempo")
    assert resp.status_code == 200
    assert 'id="analyze-saved"' in resp.text
    assert "98.50 BPM" in resp.text
    assert "0.400s" in resp.text
