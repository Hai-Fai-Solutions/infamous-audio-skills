"""Shared fixtures for Playwright e2e tests.

The live server runs the real FastAPI app backed by a temporary projects
directory.  Heavy audio-processing routes (analyze, stretch, drums, bass) are
patched so the browser tests never need real audio files and can run in CI.
"""

from __future__ import annotations

import json
import threading
import time
from pathlib import Path
from typing import Any
from unittest.mock import MagicMock, patch

import numpy as np
import pytest

_PORT = 18_765


@pytest.fixture(scope="session")
def browser_type_launch_args(browser_type_launch_args: Any) -> Any:
    """Start AudioContexts without a gesture, on a null sink so tests need no sound device."""
    flags = [
        *browser_type_launch_args.get("args", []),
        "--autoplay-policy=no-user-gesture-required",
        "--disable-audio-output",
    ]
    return {**browser_type_launch_args, "args": flags}


@pytest.fixture(scope="session")
def e2e_server(tmp_path_factory: pytest.TempPathFactory) -> tuple[str, Path]:
    """Start a uvicorn server and return (base_url, projects_root)."""
    import uvicorn

    from infamous_audio.ui import app as ui_app
    from infamous_audio.ui.projects import ProjectStore
    from infamous_audio.ui.settings import SettingsStore

    projects_root: Path = tmp_path_factory.mktemp("e2e_projects")
    test_store = ProjectStore(root=projects_root)

    # Patch the store so all routes hit the temp directory.
    original_store = ui_app._store
    original_settings = ui_app._settings
    ui_app._store = test_store
    ui_app._settings = SettingsStore(tmp_path_factory.mktemp("e2e_settings") / "settings.json")

    config = uvicorn.Config(ui_app.app, host="127.0.0.1", port=_PORT, log_level="error")
    server = uvicorn.Server(config)
    thread = threading.Thread(target=server.run, daemon=True)
    thread.start()

    for _ in range(100):
        if server.started:
            break
        time.sleep(0.05)
    else:
        raise RuntimeError("e2e server did not start in time")

    try:
        yield f"http://127.0.0.1:{_PORT}", projects_root
    finally:
        server.should_exit = True
        thread.join(timeout=5)
        ui_app._store = original_store
        ui_app._settings = original_settings


def _fake_analyze_result(beats_path: Path) -> MagicMock:
    """Return a MagicMock that looks like a TakeAnalysis and writes beats.json."""
    doc = {
        "files": ["/fake/drums.wav"],
        "sample_rate": 44100,
        "duration": 30.0,
        "median_bpm": 120.0,
        "beats": [round(i * 0.5, 3) for i in range(60)],
    }
    beats_path.parent.mkdir(parents=True, exist_ok=True)
    beats_path.write_text(json.dumps(doc))

    fake = MagicMock()
    fake.beats.times = np.linspace(0.0, 30.0, 60)
    fake.beats.median_bpm = 120.0
    fake.max_drift_ms = 5.0
    fake.suspects = []
    fake.tracks = []
    return fake


def _fake_warp_result() -> MagicMock:
    fake = MagicMock()
    fake.target_bpm = 120.0
    fake.outputs = [Path("/fake/drums_120bpm.wav")]
    fake.time_map.slowest_ratio = 0.98
    fake.time_map.fastest_ratio = 1.02
    return fake


def _fake_drum_result() -> MagicMock:
    fake = MagicMock()
    fake.transcription.strokes = [MagicMock()] * 120
    fake.quantize = None
    return fake


def _fake_bass_result() -> MagicMock:
    fake = MagicMock()
    fake.transcription.notes = [MagicMock()] * 80
    fake.transcription.voiced_share = 0.85
    fake.quantize = None
    return fake


def _write_midi(output: Path) -> None:
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_bytes(b"MThd\x00\x00\x00\x06\x00\x00\x00\x01\x01\xe0")


@pytest.fixture()
def mock_processing(e2e_server: tuple[str, Path]) -> None:
    """Patch all heavy processing routes to return fake results without touching audio."""
    _, projects_root = e2e_server

    from infamous_audio.ui import container as ui_container

    def patched_analyze_execute(files: object, beats_path: Path, hint: object) -> MagicMock:
        return _fake_analyze_result(beats_path)

    analyze_mock = MagicMock()
    analyze_mock.return_value.execute.side_effect = patched_analyze_execute

    warp_mock = MagicMock()
    warp_mock.return_value.execute.return_value = _fake_warp_result()

    def patched_drums_execute(**kwargs: Any) -> MagicMock:
        _write_midi(kwargs["output"])
        return _fake_drum_result()

    def patched_bass_execute(**kwargs: Any) -> MagicMock:
        _write_midi(kwargs["output"])
        return _fake_bass_result()

    drums_mock = MagicMock()
    drums_mock.return_value.execute.side_effect = patched_drums_execute

    bass_mock = MagicMock()
    bass_mock.return_value.execute.side_effect = patched_bass_execute

    with (
        patch.object(ui_container, "analyze_take", analyze_mock),
        patch.object(ui_container, "warp_take", warp_mock),
        patch.object(ui_container, "transcribe_drums", drums_mock),
        patch.object(ui_container, "transcribe_bass", bass_mock),
    ):
        yield
