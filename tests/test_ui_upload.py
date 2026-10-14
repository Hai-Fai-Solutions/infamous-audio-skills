"""Tests for the UI upload route with ImportAudio."""

import numpy as np
import soundfile as sf

from helpers import UiEnv


def test_upload_decodable_file_succeeds(ui_env: UiEnv) -> None:
    client, root = ui_env.client, ui_env.projects_root
    (root / "p" / "stems").mkdir(parents=True)
    wav_path = root / "kick.wav"
    sf.write(str(wav_path), np.zeros((4410, 2), dtype="float32"), 44100)
    resp = client.post(
        "/projects/p/upload",
        files={"files": ("kick.wav", wav_path.read_bytes(), "audio/wav")},
        follow_redirects=False,
    )
    assert resp.status_code == 303
    assert resp.headers["location"].startswith("/projects/p/files")
    assert (root / "p" / "stems" / "kick.wav").exists()


def test_upload_rejects_unknown_suffix_with_notice(ui_env: UiEnv) -> None:
    client, root = ui_env.client, ui_env.projects_root
    (root / "p" / "stems").mkdir(parents=True)
    resp = client.post(
        "/projects/p/upload",
        files={"files": ("notes.txt", b"hello", "text/plain")},
        follow_redirects=False,
    )
    assert resp.status_code == 303
    assert "notice=" in resp.headers["location"]


def test_files_page_picker_accepts_mpeg(ui_env: UiEnv) -> None:
    client, root = ui_env.client, ui_env.projects_root
    (root / "p").mkdir(parents=True)
    resp = client.get("/projects/p/files")
    assert resp.status_code == 200
    assert ".mpeg," in resp.text
    assert ".wma" in resp.text
