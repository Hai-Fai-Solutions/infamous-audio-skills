"""Playwright e2e tests for the per-stem Normalize button and trim on Waveforms."""

from __future__ import annotations

import json
import shutil
from collections.abc import Iterator
from pathlib import Path

import numpy as np
import pytest
import soundfile as sf
from playwright.sync_api import Locator, Page, expect

from .test_mix import _box, _set_slider
from .test_playback import _gain, _open_pb, _play, errors
from .test_waveforms import (
    AUDIO_SECONDS,
    SR,
    _beat_times,
    _create,
    _open,
)

__all__ = ["errors"]

DRUMS = "drums.wav"
BASS = "bass.wav"
SPIKY = "spiky.wav"
SILENT = "silent.wav"
SHORT = "short.wav"
ALL_STEMS = (BASS, DRUMS, SHORT, SILENT, SPIKY)


@pytest.fixture(autouse=True)
def _cleanup_projects(e2e_server: tuple[str, Path]) -> Iterator[None]:
    yield
    for path in e2e_server[1].glob("norm-*"):
        shutil.rmtree(path, ignore_errors=True)


def _seed(root: Path, name: str, stems: tuple[str, ...] = ALL_STEMS) -> Path:
    proj = root / name
    (proj / "stems").mkdir(parents=True, exist_ok=True)
    beats = _beat_times()
    doc = {
        "files": list(stems),
        "sample_rate": SR,
        "duration": AUDIO_SECONDS,
        "median_bpm": 120.0,
        "beats": [float(b) for b in beats],
    }
    (proj / "beats.json").write_text(json.dumps(doc))
    n = int(AUDIO_SECONDS * SR)
    t = np.arange(n) / SR
    rng = np.random.default_rng(7)
    gate = (np.floor(t * 2) % 2 == 0).astype(np.float64)  # sustained noise bursts
    audio: dict[str, np.ndarray] = {
        DRUMS: np.clip(rng.normal(0, 0.03, n), -0.2, 0.2) * gate,  # about -30 dBFS rms
        BASS: 0.25 * np.sin(2 * np.pi * 220 * t),  # about -12 dBFS peak
        SPIKY: np.clip(rng.normal(0, 0.003, n), -0.01, 0.01),
        SILENT: np.zeros(n),
        SHORT: 0.1 * np.sin(2 * np.pi * 440 * t[: int(0.2 * SR)]),
    }
    audio[SPIKY][SR] = 0.5  # a single click: the peak ceiling limits the gain
    for stem in stems:
        sf.write(str(proj / "stems" / stem), audio[stem].astype(np.float32), SR)
    return proj


def _lanes(page: Page, base_url: str, name: str) -> dict[str, dict[str, object]]:
    res = page.request.get(f"{base_url}/projects/{name}/waveforms/data?source=original")
    assert res.ok
    return {str(lane["stem"]): lane for lane in res.json()["lanes"]}


def _trim(page: Page, stem: str) -> float:
    return float(
        page.evaluate(
            "(s) => (window.waveformApp.state.trim.find((t) => t.stem === s) || {db: 0}).db", stem
        )
    )


def _norm_btn(page: Page, stem: str) -> Locator:
    return page.locator(f".wf-normalize[data-stem='{stem}']")


def _readout(page: Page, stem: str) -> Locator:
    return page.locator(f".wf-trim[data-stem='{stem}']")


def _set_target(page: Page, base_url: str, target: str) -> None:
    page.goto(f"{base_url}/settings")
    page.locator("input[name=normalize_target_lufs]").fill(target)
    page.click("#settings-storage button[type=submit]")
    expect(page.locator("#settings-result .alert-success")).to_be_visible()


def test_normalize_each_stem_matches_api(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    _seed(root, "norm-each")
    api = _lanes(page, base_url, "norm-each")
    assert api[SILENT]["normalize_method"] == "none"
    assert api[SHORT]["normalize_method"] == "peak"
    assert api[SPIKY]["normalize_limited"] is True
    assert api[DRUMS]["normalize_method"] == "loudness"
    assert float(str(api[DRUMS]["normalize_gain_db"])) > 3
    assert float(str(api[BASS]["normalize_gain_db"])) != 0
    _open_pb(page, base_url, "norm-each")
    status = page.locator("#wf-status")
    for stem in (DRUMS, BASS, SHORT, SPIKY):
        gain = float(str(api[stem]["normalize_gain_db"]))
        expect(_readout(page, stem)).to_have_text("0 dB")
        _norm_btn(page, stem).click()
        assert _trim(page, stem) == pytest.approx(gain, abs=0.05)
        sign = "+" if round(gain, 1) > 0 else ""
        expect(_readout(page, stem)).to_have_text(f"{sign}{gain:.1f} dB")
        expect(status).to_contain_text(f"Normalized {stem}: ")
        expect(status).not_to_have_class("text-error")
    expect(status).to_contain_text("limited by peak")
    # titles reflect the method
    assert "Normalize to -23 LUFS" in (_norm_btn(page, DRUMS).get_attribute("title") or "")
    assert "measured" in (_norm_btn(page, DRUMS).get_attribute("title") or "")
    short_title = _norm_btn(page, SHORT).get_attribute("title") or ""
    assert short_title.startswith("Peak-normalize to -1 dBFS (too short/sparse")
    spiky_title = _norm_btn(page, SPIKY).get_attribute("title") or ""
    assert "limited by the -1 dBFS peak ceiling" in spiky_title
    assert _norm_btn(page, SILENT).get_attribute("title") == "Silent — nothing to normalize"
    # gains = volume x trim
    _play(page)
    for stem in (DRUMS, BASS, SHORT, SPIKY):
        expected = 10 ** (_trim(page, stem) / 20)
        assert _gain(page, stem) == pytest.approx(expected, rel=1e-6)
    assert _gain(page, SILENT) == pytest.approx(1.0)
    assert not errors


def test_silent_stem_is_left_alone(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed(root, "norm-silent")
    _open_pb(page, base_url, "norm-silent")
    _norm_btn(page, SILENT).click()
    assert _trim(page, SILENT) == 0
    expect(_readout(page, SILENT)).to_have_text("0 dB")
    expect(page.locator("#wf-status")).to_have_text(f"{SILENT} is silent — nothing to normalize")
    assert page.evaluate("window.waveformApp.normalize('silent.wav')") is None


def test_normalize_all_reset_all_and_per_stem_reset(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, root = e2e_server
    _seed(root, "norm-all")
    api = _lanes(page, base_url, "norm-all")
    _open_pb(page, base_url, "norm-all")
    btn = page.locator("#wf-normalize-all")
    expect(btn).to_have_attribute(
        "title", "Normalize every stem to the suggested level. Affects playback only, not exports."
    )
    btn.click()
    expect(page.locator("#wf-status")).to_have_text("Normalized 4 stems")
    for stem in (DRUMS, BASS, SHORT, SPIKY):
        assert _trim(page, stem) == pytest.approx(
            float(str(api[stem]["normalize_gain_db"])), abs=0.05
        )
    assert _trim(page, SILENT) == 0
    assert page.evaluate("window.waveformApp.getMix().trim.length") == 4
    # per-stem reset: click and double-click
    _readout(page, DRUMS).click()
    assert _trim(page, DRUMS) == 0
    expect(_readout(page, DRUMS)).to_have_text("0 dB")
    _readout(page, BASS).dblclick()
    assert _trim(page, BASS) == 0
    assert _trim(page, SHORT) != 0
    page.click("#wf-trim-reset-all")
    for stem in ALL_STEMS:
        assert _trim(page, stem) == 0
        expect(_readout(page, stem)).to_have_text("0 dB")
    assert page.evaluate("window.waveformApp.state.trim.length") == 0
    _play(page)
    for stem in ALL_STEMS:
        assert _gain(page, stem) == pytest.approx(1.0)
    link = page.locator("#wf-normalize-settings")
    expect(link).to_have_attribute("href", "/settings")


def test_trim_times_volume_mute_and_clamp(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed(root, "norm-vol", (DRUMS, BASS))
    _open_pb(page, base_url, "norm-vol")
    _play(page)
    page.evaluate("window.waveformApp.setTrim('drums.wav', 6)")
    expect(_readout(page, DRUMS)).to_have_text("+6.0 dB")
    full = 10 ** (6 / 20)
    assert _gain(page, DRUMS) == pytest.approx(full, rel=1e-6)
    _set_slider(page, DRUMS, 50)
    assert _gain(page, DRUMS) == pytest.approx(full / 2, rel=1e-6)
    mute = page.locator(f".wf-mute[data-stem='{DRUMS}']")
    mute.click()
    assert _gain(page, DRUMS) == pytest.approx(0, abs=1e-9)
    mute.click()
    assert _gain(page, DRUMS) == pytest.approx(full / 2, rel=1e-6)
    page.evaluate("window.waveformApp.setTrim('drums.wav', 99)")
    assert _trim(page, DRUMS) == 24
    page.evaluate("window.waveformApp.setTrim('drums.wav', -99)")
    assert _trim(page, DRUMS) == -60
    assert _gain(page, BASS) == pytest.approx(1.0)


def test_trim_persists_per_project_and_backward_compatible(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, root = e2e_server
    _seed(root, "norm-p1", (DRUMS, BASS))
    _seed(root, "norm-p2", (DRUMS, BASS))
    _open_pb(page, base_url, "norm-p1")
    page.evaluate("window.waveformApp.setTrim('drums.wav', -7.5)")
    stored = json.loads(page.evaluate("localStorage.getItem('ia-wf-mix:norm-p1')"))
    assert stored["trim"] == [{"stem": DRUMS, "db": -7.5}]
    _open_pb(page, base_url, "norm-p1")
    expect(_readout(page, DRUMS)).to_have_text("-7.5 dB")
    _play(page)
    assert _gain(page, DRUMS) == pytest.approx(10 ** (-7.5 / 20), rel=1e-6)
    _open_pb(page, base_url, "norm-p2")
    expect(_readout(page, DRUMS)).to_have_text("0 dB")
    # entry without a trim key
    page.evaluate(
        "localStorage.setItem('ia-wf-mix:norm-p2', JSON.stringify({muted: [], volume: []}))"
    )
    _open_pb(page, base_url, "norm-p2")
    expect(_readout(page, DRUMS)).to_have_text("0 dB")
    # corrupt trim
    page.evaluate("localStorage.setItem('ia-wf-mix:norm-p2', JSON.stringify({trim: 'x'}))")
    _open_pb(page, base_url, "norm-p2")
    expect(_readout(page, DRUMS)).to_have_text("0 dB")


def test_trim_survives_source_switch(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    proj = _seed(root, "norm-src", (DRUMS, BASS))
    (proj / "warped").mkdir()
    for stem in (DRUMS, BASS):
        data, rate = sf.read(str(proj / "stems" / stem))
        sf.write(str(proj / "warped" / f"{Path(stem).stem}_120bpm.wav"), data, rate)
    _open_pb(page, base_url, "norm-src")
    _norm_btn(page, DRUMS).click()
    db = _trim(page, DRUMS)
    assert db != 0
    page.select_option("#wf-source", "warped@120")
    page.wait_for_function("window.waveformApp.state.source === 'warped@120'")
    page.wait_for_function("window.waveformApp.state.lanes.length === 2")
    assert _trim(page, DRUMS) == pytest.approx(db)
    expect(_readout(page, DRUMS)).to_have_text(f"{'+' if db > 0 else ''}{db:.1f} dB")
    _play(page)
    assert _gain(page, DRUMS) == pytest.approx(10 ** (db / 20), rel=1e-6)


def test_settings_target_changes_suggestion(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed(root, "norm-target", (DRUMS, BASS))
    api0 = _lanes(page, base_url, "norm-target")
    try:
        _set_target(page, base_url, "-18")
        api1 = _lanes(page, base_url, "norm-target")
        for stem in (DRUMS, BASS):
            if api1[stem]["normalize_limited"]:
                continue
            delta = float(str(api1[stem]["normalize_gain_db"])) - float(
                str(api0[stem]["normalize_gain_db"])
            )
            assert delta == pytest.approx(5.0, abs=0.01)
        _open_pb(page, base_url, "norm-target")
        assert "Normalize to -18 LUFS" in (_norm_btn(page, DRUMS).get_attribute("title") or "")
        _norm_btn(page, DRUMS).click()
        assert _trim(page, DRUMS) == pytest.approx(
            float(str(api1[DRUMS]["normalize_gain_db"])), abs=0.05
        )
    finally:
        _set_target(page, base_url, "-23")


def test_normalize_does_not_change_exports(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    proj = _seed(root, "norm-export", (DRUMS, BASS))
    _open(page, base_url, "norm-export")
    _create(page, 4, 8)
    item = page.locator("li[data-region-id]")
    item.locator(".region-name").fill("Verse")
    with page.expect_response(lambda r: r.request.method == "PUT"):
        item.locator(".region-name").press("Tab")

    def export() -> dict[str, np.ndarray]:
        with page.expect_response(lambda r: r.url.endswith("/export")) as info:
            item.locator(".region-export").click()
        assert info.value.ok
        out: dict[str, np.ndarray] = {}
        for f in sorted((proj / "regions").glob("*.wav")):
            data, _ = sf.read(str(f))
            out[f.name] = np.asarray(data)
        return out

    before = export()
    assert len(before) == 2
    page.click("#wf-normalize-all")
    assert _trim(page, DRUMS) != 0
    after = export()
    assert before.keys() == after.keys()
    for name, data in before.items():
        assert np.array_equal(data, after[name])


def test_layout_aligned_at_both_widths(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed(root, "norm-layout", (DRUMS, BASS, SPIKY))
    for width in (1280, 375):
        page.set_viewport_size({"width": width, "height": 900})
        _open_pb(page, base_url, "norm-layout")
        lane0 = _box(page, f"canvas.wf-lane[data-stem='{DRUMS}']")
        for stem in (DRUMS, BASS, SPIKY):
            header = _box(page, f".wf-header[data-stem='{stem}']")
            lane = _box(page, f"canvas.wf-lane[data-stem='{stem}']")
            assert abs(header["y"] - lane["y"]) <= 1.5
            assert abs(header["height"] - lane["height"]) <= 2.5
            assert header["x"] + header["width"] <= lane["x"] + 0.5
            for sel in (".wf-normalize", ".wf-trim", ".wf-mute", ".wf-solo", ".wf-volume"):
                b = _box(page, f"{sel}[data-stem='{stem}']")
                assert b["x"] >= header["x"] - 0.5
                assert b["x"] + b["width"] <= header["x"] + header["width"] + 0.5
                assert b["y"] >= header["y"] - 0.5
                assert b["y"] + b["height"] <= header["y"] + header["height"] + 0.5
        assert lane0["x"] > 0
        regions = _box(page, ".wf-header-regions")
        assert regions["y"] >= _box(page, f".wf-header[data-stem='{SPIKY}']")["y"]
        assert page.evaluate(
            "document.documentElement.scrollWidth <= document.documentElement.clientWidth"
        )
