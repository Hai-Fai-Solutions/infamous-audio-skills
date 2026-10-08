"""Playwright e2e tests for the track header column (mute, solo, volume) on Waveforms."""

from __future__ import annotations

import re
import shutil
from collections.abc import Iterator
from pathlib import Path

import numpy as np
import pytest
import soundfile as sf
from playwright.sync_api import Locator, Page, expect

from .test_playback import _debug, _gain, _gains, _open_pb, _play
from .test_waveforms import SR, _seed_audio_project

DRUMS = "drums.wav"
BASS = "bass.wav"


@pytest.fixture(autouse=True)
def _cleanup_projects(e2e_server: tuple[str, Path]) -> Iterator[None]:
    """Leave no projects behind: test_pages' empty-state test runs right after this module."""
    yield
    for path in e2e_server[1].glob("mix-*"):
        shutil.rmtree(path, ignore_errors=True)


def _slider(page: Page, stem: str = DRUMS) -> Locator:
    return page.locator(f".wf-volume[data-stem='{stem}']")


def _set_slider(page: Page, stem: str, value: int) -> None:
    page.evaluate(
        """([stem, v]) => {
            const el = document.querySelector(`.wf-volume[data-stem='${stem}']`);
            el.value = String(v);
            el.dispatchEvent(new Event('input', { bubbles: true }));
        }""",
        [stem, value],
    )


def _box(page: Page, selector: str) -> dict[str, float]:
    box = page.locator(selector).first.bounding_box()
    assert box is not None
    return box


def test_header_column_left_of_lanes(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-layout", warped=True)
    _open_pb(page, base_url, "mix-layout")
    ruler = _box(page, "#wf-ruler")
    for stem in (DRUMS, BASS):
        header = _box(page, f".wf-header[data-stem='{stem}']")
        lane = _box(page, f"canvas.wf-lane[data-stem='{stem}']")
        assert header["x"] + header["width"] <= lane["x"] + 0.5
        centre = header["y"] + header["height"] / 2
        assert lane["y"] <= centre <= lane["y"] + lane["height"]
        assert abs(header["y"] - lane["y"]) <= 1.5
        for cls in ("wf-mute", "wf-solo", "wf-volume", "wf-pan", "wf-normalize"):
            b = _box(page, f".{cls}[data-stem='{stem}']")
            assert b["x"] + b["width"] <= lane["x"] + 0.5
            assert b["x"] >= header["x"] - 0.5
            assert header["y"] - 0.5 <= b["y"]
            assert b["y"] + b["height"] <= header["y"] + header["height"] + 0.5
    assert abs(_box(page, "canvas.wf-lane[data-stem='drums.wav']")["x"] - ruler["x"]) <= 0.5
    assert page.locator("#wf-lanes .wf-mute, #wf-lanes .wf-solo, #wf-lanes .wf-volume").count() == 0
    spacer = _box(page, ".wf-header-spacer")
    assert (
        spacer["y"] + spacer["height"] <= _box(page, f".wf-header[data-stem='{DRUMS}']")["y"] + 2.5
    )


def test_beat_positions_agree_with_canvas_origin(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-coords", warped=True)
    _open_pb(page, base_url, "mix-coords")
    lane = _box(page, f"canvas.wf-lane[data-stem='{DRUMS}']")
    scroll_left = page.evaluate("document.getElementById('wf-lanes').scrollLeft")
    scroller = _box(page, "#wf-lanes")
    assert scroll_left == 0
    assert abs(lane["x"] - scroller["x"]) <= 1.5


def test_slider_default_and_gain(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-gain", warped=True)
    _open_pb(page, base_url, "mix-gain")
    slider = page.locator(f".wf-volume[data-stem='{DRUMS}']")
    label = page.locator(f".wf-volume-label[data-stem='{DRUMS}']")
    expect(slider).to_have_value("100")
    expect(slider).to_have_attribute("min", "0")
    expect(slider).to_have_attribute("max", "150")
    expect(slider).to_have_attribute("aria-label", f"Volume {DRUMS}")
    expect(label).to_have_text("100%")
    _play(page)
    _set_slider(page, DRUMS, 50)
    expect(label).to_have_text("50%")
    assert _gain(page, DRUMS) == pytest.approx(0.5, abs=1e-6)
    assert _gain(page, BASS) == pytest.approx(1, abs=1e-6)
    _set_slider(page, DRUMS, 150)
    assert _gain(page, DRUMS) == pytest.approx(1.5, abs=1e-6)
    assert _gain(page, BASS) == pytest.approx(1, abs=1e-6)
    slider.dblclick()
    expect(slider).to_have_value("100")
    expect(label).to_have_text("100%")
    assert dict(_gains(page)) == pytest.approx({DRUMS: 1.0, BASS: 1.0})
    _set_slider(page, BASS, 30)
    label_b = page.locator(f".wf-volume-label[data-stem='{BASS}']")
    label_b.dblclick()
    expect(page.locator(f".wf-volume[data-stem='{BASS}']")).to_have_value("100")
    assert _gain(page, BASS) == pytest.approx(1, abs=1e-6)
    page.evaluate("window.waveformApp.setVolume('bass.wav', 40)")
    assert _gain(page, BASS) == pytest.approx(0.4, abs=1e-6)
    assert page.evaluate("window.waveformApp.getMix().volume.length") >= 1


def test_mute_solo_volume_interplay(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-interplay", warped=True)
    _open_pb(page, base_url, "mix-interplay")
    _play(page)
    mute = page.locator(f".wf-mute[data-stem='{DRUMS}']")
    solo = page.locator(f".wf-solo[data-stem='{BASS}']")
    _set_slider(page, DRUMS, 80)
    assert _gain(page, DRUMS) == pytest.approx(0.8, abs=1e-6)
    mute.click()
    expect(mute).to_have_attribute("aria-pressed", "true")
    assert _gain(page, DRUMS) == pytest.approx(0, abs=1e-6)
    mute.click()
    assert _gain(page, DRUMS) == pytest.approx(0.8, abs=1e-6)
    solo.click()
    expect(solo).to_have_attribute("aria-pressed", "true")
    assert _gain(page, DRUMS) == pytest.approx(0, abs=1e-6)
    assert _gain(page, BASS) == pytest.approx(1, abs=1e-6)
    solo.click()
    assert _gain(page, DRUMS) == pytest.approx(0.8, abs=1e-6)


def test_mix_persists_across_reload(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-persist", warped=True)
    _open_pb(page, base_url, "mix-persist")
    _set_slider(page, DRUMS, 70)
    page.locator(f".wf-mute[data-stem='{BASS}']").click()
    stored = page.evaluate("localStorage.getItem('ia-wf-mix:mix-persist')")
    assert stored
    _open_pb(page, base_url, "mix-persist")
    expect(_slider(page)).to_have_value("70")
    expect(page.locator(f".wf-volume-label[data-stem='{DRUMS}']")).to_have_text("70%")
    expect(page.locator(f".wf-mute[data-stem='{BASS}']")).to_have_attribute("aria-pressed", "true")
    _play(page)
    assert _gain(page, DRUMS) == pytest.approx(0.7, abs=1e-6)
    assert _gain(page, BASS) == pytest.approx(0, abs=1e-6)
    assert len(_debug(page)["lanes"]) == 2


def test_mix_is_per_project(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-a", warped=True)
    _seed_audio_project(root, "mix-b", warped=True)
    _open_pb(page, base_url, "mix-a")
    _set_slider(page, DRUMS, 60)
    _open_pb(page, base_url, "mix-b")
    expect(_slider(page)).to_have_value("100")
    _set_slider(page, DRUMS, 90)
    _open_pb(page, base_url, "mix-a")
    expect(_slider(page)).to_have_value("60")
    _open_pb(page, base_url, "mix-b")
    expect(_slider(page)).to_have_value("90")


def test_mix_survives_source_switch(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-source", warped=True)
    _open_pb(page, base_url, "mix-source")
    _set_slider(page, DRUMS, 65)
    page.select_option("#wf-source", "warped@120")
    page.wait_for_function("window.waveformApp.state.source === 'warped@120'")
    page.wait_for_function("window.waveformApp.state.lanes.length === 2")
    expect(_slider(page)).to_have_value("65")
    expect(page.locator(f".wf-volume-label[data-stem='{DRUMS}']")).to_have_text("65%")
    _play(page)
    assert _gain(page, DRUMS) == pytest.approx(0.65, abs=1e-6)
    assert _gain(page, BASS) == pytest.approx(1, abs=1e-6)


def test_phone_width_header_column(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-phone", warped=True)
    page.set_viewport_size({"width": 375, "height": 800})
    _open_pb(page, base_url, "mix-phone")
    assert page.evaluate(
        "document.documentElement.scrollWidth <= document.documentElement.clientWidth"
    )
    header = _box(page, f".wf-header[data-stem='{DRUMS}']")
    lane = _box(page, f"canvas.wf-lane[data-stem='{DRUMS}']")
    assert header["x"] + header["width"] <= lane["x"] + 0.5
    assert header["width"] < 200
    assert _box(page, f".wf-volume[data-stem='{DRUMS}']")["width"] >= 30
    assert lane["x"] + lane["width"] <= 375 + 0.5


def _lane(page: Page, stem: str) -> dict[str, float]:
    lanes = _debug(page)["lanes"]
    assert isinstance(lanes, list)
    (lane,) = [lane for lane in lanes if lane["stem"] == stem]
    return dict(lane)


def test_player_set_pan_reaches_the_panner(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-pan", warped=True)
    _open_pb(page, base_url, "mix-pan")
    _play(page)
    assert _lane(page, DRUMS)["pan"] == 0
    page.evaluate("waveformApp.player.setPan('drums.wav', -0.5)")
    assert _lane(page, DRUMS)["pan"] == pytest.approx(-0.5)
    assert _lane(page, BASS)["pan"] == 0
    page.evaluate("waveformApp.player.setPan('drums.wav', 5)")
    assert _lane(page, DRUMS)["pan"] == 1
    page.evaluate("waveformApp.player.setPan('drums.wav', -9)")
    assert _lane(page, DRUMS)["pan"] == -1


def test_player_mono_compensation_node(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-comp", warped=True)
    _open_pb(page, base_url, "mix-comp")
    _play(page)
    assert _lane(page, DRUMS)["comp"] == pytest.approx(2**0.5)
    page.evaluate("waveformApp.player.setMonoCompensation(false)")
    assert _lane(page, DRUMS)["comp"] == 1
    page.evaluate("waveformApp.player.setMonoCompensation(true)")
    assert _lane(page, DRUMS)["comp"] == pytest.approx(2**0.5)


def _pan_slider(page: Page, stem: str = DRUMS) -> Locator:
    return page.locator(f".wf-pan[data-stem='{stem}']")


def _pan_label(page: Page, stem: str = DRUMS) -> Locator:
    return page.locator(f".wf-pan-label[data-stem='{stem}']")


def _set_pan(page: Page, stem: str, value: int) -> None:
    page.evaluate(
        """([stem, v]) => {
            const el = document.querySelector(`.wf-pan[data-stem='${stem}']`);
            el.value = String(v);
            el.dispatchEvent(new Event('input', { bubbles: true }));
        }""",
        [stem, value],
    )


def test_pan_slider_updates_label_and_player(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-panui", warped=True)
    _open_pb(page, base_url, "mix-panui")
    expect(_pan_slider(page)).to_have_value("0")
    expect(_pan_slider(page)).to_have_attribute("aria-label", f"Pan {DRUMS}")
    expect(_pan_label(page)).to_have_text("C")
    _play(page)
    _set_pan(page, DRUMS, -60)
    expect(_pan_label(page)).to_have_text("L60")
    assert _lane(page, DRUMS)["pan"] == pytest.approx(-0.6, abs=1e-6)
    assert _lane(page, BASS)["pan"] == 0
    _set_pan(page, DRUMS, 17)
    expect(_pan_label(page)).to_have_text("R17")


def test_pan_recenters_on_double_click(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-pancenter", warped=True)
    _open_pb(page, base_url, "mix-pancenter")
    _set_pan(page, DRUMS, -50)
    expect(_pan_label(page)).to_have_text("L50")
    _pan_slider(page).dblclick()
    expect(_pan_slider(page)).to_have_value("0")
    expect(_pan_label(page)).to_have_text("C")
    assert page.evaluate("waveformApp.getMix().pan.length") == 0
    _set_pan(page, BASS, 30)
    _pan_label(page, BASS).dblclick()
    expect(_pan_slider(page, BASS)).to_have_value("0")


def test_pan_persists_across_reload(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-panpersist", warped=True)
    _open_pb(page, base_url, "mix-panpersist")
    _set_pan(page, DRUMS, -50)
    _open_pb(page, base_url, "mix-panpersist")
    expect(_pan_slider(page)).to_have_value("-50")
    expect(_pan_label(page)).to_have_text("L50")
    _play(page)
    assert _lane(page, DRUMS)["pan"] == pytest.approx(-0.5, abs=1e-6)


def test_pan_restores_from_legacy_and_corrupt_storage(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-pancorrupt", warped=True)
    errors: list[str] = []
    page.on("pageerror", lambda exc: errors.append(str(exc)))
    _open_pb(page, base_url, "mix-pancorrupt")
    key = "ia-wf-mix:mix-pancorrupt"
    page.evaluate("k => localStorage.setItem(k, JSON.stringify({muted: [], solo: []}))", key)
    _open_pb(page, base_url, "mix-pancorrupt")
    expect(_pan_slider(page)).to_have_value("0")
    expect(_pan_slider(page, BASS)).to_have_value("0")
    corrupt = '{"pan": [{"stem": "drums.wav", "pan": 999}, {"stem": 9, "pan": 5}]}'
    page.evaluate("([k, v]) => localStorage.setItem(k, v)", [key, corrupt])
    _open_pb(page, base_url, "mix-pancorrupt")
    expect(_pan_slider(page)).to_have_value("100")
    expect(_pan_slider(page, BASS)).to_have_value("0")
    assert errors == []


def _chip(page: Page, stem: str) -> Locator:
    return page.locator(f".wf-header .wf-channels[data-stem='{stem}']")


def test_channel_badge_reads_mono_for_seed_lanes(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-badge", warped=True)
    _open_pb(page, base_url, "mix-badge")
    for stem in (DRUMS, BASS):
        expect(_chip(page, stem)).to_have_text("mono")
        expect(_chip(page, stem)).to_have_attribute("title", re.compile("equal-power"))


def test_channel_badge_follows_source_and_quality(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    proj = _seed_audio_project(root, "mix-badge-q", warped=True)
    wide = np.full((SR, 2), 0.1, dtype=np.float32)
    sf.write(str(proj / "stems" / "wide.wav"), wide, SR)
    settings = {"projects_root": str(root), "mono_pan_compensation": "1"}
    try:
        _open_pb(page, base_url, "mix-badge-q")
        expect(_chip(page, "wide.wav")).to_have_text("mono")
        expect(_chip(page, "wide.wav")).to_have_attribute("title", re.compile("preview"))
        page.request.post(f"{base_url}/settings", form={**settings, "playback_quality": "full"})
        _open_pb(page, base_url, "mix-badge-q")
        assert page.evaluate("waveformApp.state.playbackQuality") == "full"
        expect(_chip(page, "wide.wav")).to_have_text("stereo")
        expect(_chip(page, "wide.wav")).to_have_attribute("title", re.compile("balance control"))
        expect(_chip(page, DRUMS)).to_have_text("mono")
    finally:
        page.request.post(f"{base_url}/settings", form={**settings, "playback_quality": "preview"})


def test_bounce_request_carries_pan(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "mix-panbounce", warped=True)
    _open_pb(page, base_url, "mix-panbounce")
    _set_pan(page, DRUMS, -60)
    with page.expect_response(lambda r: "/waveforms/bounce" in r.url) as info:
        page.click("#wf-bounce")
    # Wait for the response so the bounce cannot recreate the project after cleanup.
    mix = info.value.request.post_data_json["mix"]
    assert all("gain" in m and "pan" in m for m in mix)
    by_stem = {m["stem"]: m for m in mix}
    assert by_stem[DRUMS]["pan"] == pytest.approx(-0.6)
    assert all(m["pan"] == 0 for m in mix if m["stem"] != DRUMS)
