"""Shared fixtures for Playwright e2e tests.

The live server runs the real FastAPI app backed by a temporary projects
directory.  Heavy audio-processing routes (analyze, stretch, drums, bass) are
patched so the browser tests never need real audio files and can run in CI.
"""

from __future__ import annotations

import json
import os
import threading
import time
from collections.abc import Iterator
from pathlib import Path
from typing import Any
from unittest.mock import MagicMock, patch

import numpy as np
import pytest
from fastapi import FastAPI

# Separation e2e fixtures live in their own module (own app, port and local update server).
from .separation_fixtures import sep, separation_server  # noqa: F401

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
def e2e_app(tmp_path_factory: pytest.TempPathFactory) -> FastAPI:
    """The real app, wired to a temporary data directory."""
    from infamous_audio.ui.app import create_app
    from infamous_audio.ui.config import ServerConfig
    from infamous_audio.ui.container import local_container

    data_dir = tmp_path_factory.mktemp("e2e_data")
    return create_app(local_container(ServerConfig(data_dir=data_dir)))


@pytest.fixture(autouse=True)
def _allow_exports_under_temp_dirs(
    e2e_app: FastAPI, tmp_path_factory: pytest.TempPathFactory
) -> Iterator[None]:
    previous = e2e_app.state.picked_export_roots
    e2e_app.state.picked_export_roots = {os.path.realpath(tmp_path_factory.getbasetemp())}
    yield
    e2e_app.state.picked_export_roots = previous


@pytest.fixture(scope="session")
def e2e_server(e2e_app: FastAPI) -> Iterator[tuple[str, Path]]:
    """Start a uvicorn server and return (base_url, projects_root)."""
    import uvicorn

    projects_root: Path = e2e_app.state.container.config.default_projects_root

    config = uvicorn.Config(e2e_app, host="127.0.0.1", port=_PORT, log_level="error")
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
    fake.pitch.label = ""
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
