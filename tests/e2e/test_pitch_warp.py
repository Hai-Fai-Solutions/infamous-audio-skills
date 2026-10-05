"""Playwright e2e: pitch-shifted and pitch-only warps through the Tempo Stretch form.

The warp use case is patched with a fake that writes the files the real one would (an audio file
plus its `.json` sidecar), so the page's grouping, labels and sidecar handling are real.
"""

from __future__ import annotations

import shutil
from collections.abc import Iterator
from pathlib import Path
from unittest.mock import MagicMock, patch

import numpy as np
import pytest
import soundfile as sf
from playwright.sync_api import Page, expect

from infamous_audio.domain.pitch import Pitch, WarpedName
from infamous_audio.ui import container as ui_container

from .conftest import _fake_warp_result
from .test_waveforms import SR, _seed_audio_project

FORM = "form[hx-post$='/tempo/stretch']"


@pytest.fixture(autouse=True)
def _cleanup_projects(e2e_server: tuple[str, Path]) -> Iterator[None]:
    yield
    for path in e2e_server[1].glob("pw-*"):
        shutil.rmtree(path, ignore_errors=True)


@pytest.fixture()
def errors(page: Page) -> Iterator[list[str]]:
    found: list[str] = []
    page.on("pageerror", lambda exc: found.append(f"pageerror: {exc}"))
    page.on(
        "console",
        lambda msg: found.append(f"console: {msg.text}") if msg.type == "error" else None,
    )
    yield found


def _fake_warp(calls: list[dict[str, object]]) -> MagicMock:
    def execute(**kwargs: object) -> MagicMock:
        calls.append(kwargs)
        pitch = kwargs["pitch"]
        assert isinstance(pitch, Pitch)
        bpm = None if kwargs["keep_tempo"] else kwargs["target_bpm"]
        assert bpm is None or isinstance(bpm, float)
        out = Path(str(kwargs["output_dir"])) / (WarpedName("drums", bpm, pitch).format() + ".wav")
        sf.write(str(out), np.zeros(SR, dtype=np.float32), SR)
        Path(str(out) + ".json").write_text("{}")
        result = _fake_warp_result()
        result.target_bpm = bpm
        result.pitch = pitch
        result.outputs = [out]
        return result

    mock = MagicMock()
    mock.return_value.execute.side_effect = execute
    return mock


def _labels(page: Page) -> list[str]:
    groups = page.locator("#artifacts-tempo details.artifact-tempo")
    return [t.strip() for t in groups.locator(".artifact-group-label").all_text_contents()]


def test_warp_with_pitch_shows_labelled_group(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "pw-pitch"
    _seed_audio_project(root, name)
    calls: list[dict[str, object]] = []
    page.goto(f"{base_url}/projects/{name}/tempo")
    with patch.object(ui_container, "warp_take", _fake_warp(calls)):
        page.fill(f"{FORM} input[name=bpm]", "120")
        page.fill(f"{FORM} input[name=semitones]", "2")
        page.fill(f"{FORM} input[name=cents]", "15")
        page.click(f"{FORM} button[type=submit]")
        expect(page.locator("#stretch-result")).to_contain_text("1 file(s) written", timeout=10_000)
    assert calls[0]["pitch"] == Pitch(2, 15)
    assert _labels(page) == ["120 BPM · +2st+15c"]
    expect(page.locator("li[data-artifact='drums_120bpm_+2st+15c.wav']")).to_have_count(1)
    expect(page.locator("#artifacts-tempo li[data-artifact]")).to_have_count(1)
    assert errors == []


def test_pitch_only_warp_shows_original_tempo_group(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "pw-only"
    _seed_audio_project(root, name)
    calls: list[dict[str, object]] = []
    page.goto(f"{base_url}/projects/{name}/tempo")
    with patch.object(ui_container, "warp_take", _fake_warp(calls)):
        page.check(f"{FORM} input[name=keep_tempo]")
        page.fill(f"{FORM} input[name=semitones]", "-1")
        page.click(f"{FORM} button[type=submit]")
        expect(page.locator("#stretch-result")).to_contain_text("Tempo unchanged", timeout=10_000)
    assert calls[0]["keep_tempo"] is True
    assert calls[0]["pitch"] == Pitch(-1, 0)
    assert _labels(page) == ["Original tempo · -1st+0c"]
    expect(page.locator("li[data-artifact='drums_-1st+0c.wav']")).to_have_count(1)
    expect(page.locator("#artifacts-tempo li[data-artifact]")).to_have_count(1)  # no .json row
    assert errors == []
