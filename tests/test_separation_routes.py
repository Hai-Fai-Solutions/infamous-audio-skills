"""Separate / Remove from the Files page: routes, jobs and the partials."""

from __future__ import annotations

import os
import re
import sys
from pathlib import Path

import pytest
from httpx2 import Response

from helpers import UiEnv, install_fake_helper, install_model
from infamous_audio.adapters.separation.layout import default_model_ref
from infamous_audio.domain.separation import ModelRef
from infamous_audio.ui.projects import ProjectStore

pytestmark = pytest.mark.skipif(
    sys.platform == "win32", reason="the fake helper is a shebang script (macOS/Linux only)"
)

POLL = 'hx-trigger="every 1s"'
JOB_ID = re.compile(r"/jobs/([0-9a-f]{32})")


@pytest.fixture
def env(ui_env: UiEnv) -> UiEnv:
    install_fake_helper(ui_env.container)
    install_model(ui_env.container)
    project = ProjectStore(ui_env.container.storage).create("band")
    project.stems_dir.mkdir(parents=True, exist_ok=True)
    (project.stems_dir / "mix.wav").write_bytes(b"RIFF")
    return ui_env


def _start(env: UiEnv, **form: str) -> Response:
    data = {"stem": "mix.wav", "mode": "all", "model": "htdemucs", **form}
    return env.client.post("/projects/band/separate", data=data)


def _job_id(html: str) -> str:
    match = JOB_ID.search(html)
    assert match, html
    return match.group(1)


def _finish(env: UiEnv, job_id: str) -> None:
    assert env.container.jobs.wait(job_id, 20)


def test_separate_all_creates_stems_and_files_page_lists_them(env: UiEnv) -> None:
    response = _start(env)
    assert response.status_code == 200
    _finish(env, _job_id(response.text))
    page = env.client.get("/projects/band/files").text
    for kind in ("drums", "bass", "vocals", "other"):
        assert f"mix__htdemucs__{kind}.wav" in page


def test_remove_creates_mixdown_listed_in_outputs(env: UiEnv) -> None:
    response = _start(env, mode="remove", kind="bass")
    assert response.status_code == 200
    _finish(env, _job_id(response.text))
    assert "mix__htdemucs__no_bass.wav" in env.client.get("/projects/band/outputs").text


def test_job_partial_polls_while_running_and_stops_when_done(
    env: UiEnv, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    gate = tmp_path / "gate"
    monkeypatch.setenv("FAKE_HELPER_GATE", str(gate))
    first = _start(env)
    job_id = _job_id(first.text)
    assert POLL in first.text
    running = env.client.get(f"/projects/band/jobs/{job_id}")
    assert POLL in running.text
    gate.write_text("go")
    _finish(env, job_id)
    done = env.client.get(f"/projects/band/jobs/{job_id}")
    assert POLL not in done.text
    assert "mix__htdemucs__drums.wav" in done.text
    assert "/projects/band/files" in done.text


def test_second_start_for_same_source_returns_already_running_message(
    env: UiEnv, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    gate = tmp_path / "gate"
    monkeypatch.setenv("FAKE_HELPER_GATE", str(gate))
    job_id = _job_id(_start(env).text)
    second = _start(env, mode="remove", kind="drums")
    assert second.status_code == 200
    assert "already running" in second.text
    gate.write_text("go")
    _finish(env, job_id)
    assert not (env.projects_root / "band" / "mixdowns").exists()


@pytest.mark.parametrize("stem", ["nope.wav", "../mix.wav", "..%2Fmix.wav", "/etc/passwd"])
def test_unknown_or_traversing_stem_is_404(env: UiEnv, stem: str) -> None:
    assert _start(env, stem=stem).status_code == 404


def test_unknown_project_is_404(env: UiEnv) -> None:
    assert env.client.post("/projects/ghost/separate", data={"stem": "mix.wav"}).status_code == 404
    assert env.client.get("/projects/ghost/jobs/" + "0" * 32).status_code == 404


@pytest.mark.parametrize(
    "form",
    [
        {"mode": "bogus"},
        {"mode": "remove"},
        {"mode": "remove", "kind": "piano"},
        {"model": "../evil"},
    ],
)
def test_invalid_form_is_rejected(env: UiEnv, form: dict[str, str]) -> None:
    assert _start(env, **form).status_code == 422


def test_job_ids_are_scoped_to_their_project(env: UiEnv) -> None:
    ProjectStore(env.container.storage).create("other")
    job_id = _job_id(_start(env).text)
    _finish(env, job_id)
    assert env.client.get(f"/projects/other/jobs/{job_id}").status_code == 404
    assert env.client.post(f"/projects/other/jobs/{job_id}/cancel").status_code == 404
    assert env.client.get("/projects/band/jobs/" + "f" * 32).status_code == 404


def test_no_helper_installed_shows_install_message_not_500(ui_env: UiEnv) -> None:
    project = ProjectStore(ui_env.container.storage).create("band")
    project.stems_dir.mkdir(parents=True, exist_ok=True)
    (project.stems_dir / "mix.wav").write_bytes(b"RIFF")
    response = ui_env.client.post(
        "/projects/band/separate", data={"stem": "mix.wav", "mode": "all", "model": "htdemucs"}
    )
    assert response.status_code == 200
    assert "alert" in response.text
    assert "separator" in response.text.lower()


def test_incompatible_helper_counts_as_not_installed(
    env: UiEnv, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "old_protocol")
    response = _start(env)
    assert response.status_code == 200
    assert "/jobs/" not in response.text
    assert "separator" in response.text.lower()


def test_missing_model_shows_install_message(env: UiEnv) -> None:
    response = _start(env, model="htdemucs_ft")
    assert response.status_code == 200
    assert "/jobs/" not in response.text
    assert "separator" in response.text.lower()


def test_cancel_shows_cancelling_then_cancelled_and_leaves_no_files(
    env: UiEnv, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_GATE", str(tmp_path / "never"))
    job_id = _job_id(_start(env).text)
    cancelled = env.client.post(f"/projects/band/jobs/{job_id}/cancel")
    assert "Cancelling" in cancelled.text
    _finish(env, job_id)
    final = env.client.get(f"/projects/band/jobs/{job_id}")
    assert POLL not in final.text
    assert "ancelled" in final.text
    project = env.projects_root / "band"
    assert sorted(p.name for p in (project / "stems").iterdir()) == ["mix.wav"]
    assert not (project / "mixdowns").exists()
    assert not (project / ".separation-work").exists()


def test_files_page_offers_separate_menu(env: UiEnv) -> None:
    page = env.client.get("/projects/band/files").text
    assert "Separate" in page
    assert 'id="separation-jobs"' in page
    assert "/projects/band/separate" in page


def test_default_model_ref_picks_newest_revision_with_model_json(tmp_path: Path) -> None:
    models = tmp_path / "models"
    assert default_model_ref(models, "htdemucs") is None
    for revision, mtime in (("old", 100), ("new", 200), ("empty", 300)):
        folder = models / "htdemucs" / revision
        folder.mkdir(parents=True)
        if revision != "empty":
            (folder / "model.json").write_text("{}")
        os.utime(folder, (mtime, mtime))
    assert default_model_ref(models, "htdemucs") == ModelRef("htdemucs", "new")
    assert default_model_ref(models, "../x") is None
