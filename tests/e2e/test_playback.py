"""Playwright e2e tests for audio playback, the locator and playback quality.

Real synthetic stems are served by the real backend (waveform, preview rendering, locator and
settings routes are not mocked); headless Chromium decodes and plays them through WebAudio.
"""

from __future__ import annotations

import io
from collections.abc import Iterator
from pathlib import Path

import numpy as np
import pytest
import soundfile as sf
from playwright.sync_api import Page, expect

from .test_waveforms import (
    SR,
    _beat_times,
    _click_beat,
    _create,
    _lane,
    _open,
    _seed_audio_project,
    _warped_times,
)

TOL = 0.15


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


def _open_pb(page: Page, base_url: str, name: str) -> None:
    """Open the Waveforms page and wait for the data, the locator and the shortcuts."""
    with page.expect_response(lambda r: r.url.endswith(f"/projects/{name}/locator")):
        _open(page, base_url, name)
    page.wait_for_function("window.waveformApp.shortcuts.ready === true")
    page.evaluate("() => new Promise((r) => requestAnimationFrame(() => setTimeout(r, 30)))")


def _eval(page: Page, expr: str) -> object:
    return page.evaluate(f"() => {expr}")


def _set_locator(page: Page, beat: float) -> None:
    page.evaluate("(b) => window.waveformApp.setLocator(b)", beat)


def _play(page: Page) -> None:
    page.click("#wf-play")
    page.wait_for_function("window.waveformApp.state.playing === true", timeout=15_000)


def _stop_page(page: Page) -> None:
    page.evaluate("() => window.WaveformPlayer && WaveformPlayer.stopAll()")


def _debug(page: Page) -> dict[str, object]:
    data: dict[str, object] = page.evaluate("() => window.waveformApp.player._debug()")
    return data


def _gains(page: Page) -> list[tuple[str, float]]:
    lanes = _debug(page)["lanes"]
    assert isinstance(lanes, list)
    return [(str(lane["stem"]), float(lane["gain"])) for lane in lanes]


def _gain(page: Page, stem: str) -> float:
    return dict(_gains(page))[stem]


def _beat_seconds(page: Page, beat: float) -> float:
    return float(
        page.evaluate("(b) => window.waveformApp.beatToX(b) / window.waveformApp.state.zoom", beat)
    )


def _locator_json(page: Page, base_url: str, name: str) -> object:
    res = page.request.get(f"{base_url}/projects/{name}/locator")
    assert res.ok
    return res.json()["beat"]


def _click_at(page: Page, x_beat: float, *, alt: bool = False, offset: float = 0.0) -> None:
    lane = _lane(page)
    lane.scroll_into_view_if_needed()
    x = page.evaluate(
        "(b) => window.waveformApp.beatToX(b) - document.getElementById('wf-lanes').scrollLeft",
        x_beat,
    )
    lane.click(position={"x": float(x) + offset, "y": 42}, modifiers=["Alt"] if alt else [])


def _wait_locator(page: Page, beat: float) -> None:
    page.wait_for_function(
        "(b) => Math.abs(window.waveformApp.state.locator - b) < 1e-6", arg=beat, timeout=15_000
    )


@pytest.fixture()
def errors(page: Page) -> Iterator[list[str]]:
    found: list[str] = []
    page.on("pageerror", lambda exc: found.append(f"pageerror: {exc}"))
    page.on(
        "console",
        lambda msg: found.append(f"console: {msg.text}") if msg.type == "error" else None,
    )
    yield found


# ---------------------------------------------------------------------------
# 1-2. Transport and shortcuts
# ---------------------------------------------------------------------------


def test_transport_play_stop(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-transport")
    _open_pb(page, base_url, "pb-transport")
    page.evaluate(
        """() => {
          window.__status = [];
          const el = document.getElementById('wf-status');
          new MutationObserver(() => window.__status.push(el.textContent))
            .observe(el, {childList: true, characterData: true, subtree: true});
        }"""
    )
    _set_locator(page, 4)
    before = page.locator("#wf-time").inner_text()
    _play(page)
    status = page.evaluate("() => window.__status")
    assert any("Loading audio" in s for s in status)
    expect(page.locator("#wf-status")).to_have_text("")
    page.wait_for_function(
        "(t) => document.getElementById('wf-time').textContent !== t", arg=before, timeout=5_000
    )
    lanes = _debug(page)["lanes"]
    assert isinstance(lanes, list)
    assert {lane["stem"] for lane in lanes} == {"drums.wav", "bass.wav"}
    assert all(lane["playing"] for lane in lanes)
    t1 = page.locator("#wf-time").inner_text()
    page.wait_for_function(
        "(t) => document.getElementById('wf-time').textContent !== t", arg=t1, timeout=5_000
    )

    page.click("#wf-play")
    page.wait_for_function("window.waveformApp.state.playing === false")
    assert page.evaluate("() => WaveformPlayer.anyPlaying()") is False

    _play(page)
    page.click("#wf-stop")
    page.wait_for_function("window.waveformApp.state.playing === false")
    assert page.evaluate("() => WaveformPlayer.anyPlaying()") is False
    pos = float(page.evaluate("() => window.waveformApp.state.playheadSeconds"))
    assert abs(pos - float(_beat_times()[4])) < 0.01
    assert page.evaluate("() => window.waveformApp.player.state") == "ready"


def test_space_enter_home_shortcuts(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-keys")
    _open_pb(page, base_url, "pb-keys")
    _set_locator(page, 6)
    page.keyboard.press("Space")
    page.wait_for_function("window.waveformApp.state.playing === true", timeout=15_000)
    page.keyboard.press("Space")
    page.wait_for_function("window.waveformApp.state.playing === false")
    assert page.evaluate("() => WaveformPlayer.anyPlaying()") is False

    page.keyboard.press("Space")
    page.wait_for_function("window.waveformApp.state.playing === true")
    page.keyboard.press("Enter")
    page.wait_for_function("window.waveformApp.state.playing === false")
    pos = float(page.evaluate("() => window.waveformApp.state.playheadSeconds"))
    assert abs(pos - float(_beat_times()[6])) < 0.01

    page.keyboard.press("Home")
    _wait_locator(page, 0)


def test_space_ignored_while_typing(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-typing")
    _open_pb(page, base_url, "pb-typing")
    _create(page, 4, 8)
    name = page.locator(".region-name").first
    name.click()
    # not the End key: on macOS Playwright sends it as scrollToEndOfDocument, which leaves the caret
    name.evaluate("e => e.setSelectionRange(e.value.length, e.value.length)")
    page.keyboard.press("Space")
    page.wait_for_timeout(600)
    assert page.evaluate("() => window.waveformApp.state.playing") is False
    assert page.evaluate("() => WaveformPlayer && WaveformPlayer.anyPlaying()") is False
    assert name.input_value().endswith(" ")


# ---------------------------------------------------------------------------
# 3. Locator
# ---------------------------------------------------------------------------


def test_locator_click_alt_ruler_and_persistence(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-locator", warped=True)
    _open_pb(page, base_url, "pb-locator")

    _click_at(page, 5, offset=3)
    _wait_locator(page, 5)
    _click_at(page, 5, alt=True, offset=4)
    page.wait_for_function(
        "() => { const l = window.waveformApp.state.locator;"
        " return l > 5.1 && l < 5.9 && Math.abs(l - Math.round(l)) > 0.01; }"
    )
    frac = float(page.evaluate("() => window.waveformApp.state.locator"))

    ruler = page.locator("#wf-ruler")
    x = page.evaluate(
        "() => window.waveformApp.beatToX(8) - document.getElementById('wf-lanes').scrollLeft"
    )
    ruler.click(position={"x": float(x), "y": 10})
    _wait_locator(page, 8)

    with page.expect_response(lambda r: r.request.method == "PUT" and r.url.endswith("/locator")):
        _click_at(page, 12)
    _wait_locator(page, 12)
    assert _locator_json(page, base_url, "pb-locator") == 12
    page.reload()
    page.wait_for_function("window.waveformApp.state.loaded === true")
    _wait_locator(page, 12)

    with page.expect_response(lambda r: r.request.method == "PUT" and r.url.endswith("/locator")):
        _click_at(page, 5, alt=True, offset=4)
    persisted = _locator_json(page, base_url, "pb-locator")
    assert isinstance(persisted, float) and abs(persisted - frac) < 0.2

    # source switch keeps the beat position and moves the line to the warped timeline
    _set_locator(page, 12)
    page.select_option("#wf-source", "warped@120")
    page.wait_for_function("window.waveformApp.state.source === 'warped@120'")
    page.wait_for_function("window.waveformApp.state.lanes.length === 2")
    _wait_locator(page, 12)
    warped = float(_warped_times(_beat_times())[12])
    page.wait_for_function(
        "(t) => Math.abs(window.waveformApp.state.playheadSeconds - t) < 0.01", arg=warped
    )
    x = float(page.evaluate("() => window.waveformApp.locatorToX()"))
    assert abs(x - float(page.evaluate("() => window.waveformApp.beatToX(12)"))) < 1.0
    page.select_option("#wf-source", "original")
    page.wait_for_function("window.waveformApp.state.source === 'original'")
    _wait_locator(page, 12)


def test_locators_are_per_project(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-loc-a")
    _seed_audio_project(root, "pb-loc-b")
    _open_pb(page, base_url, "pb-loc-a")
    _set_locator(page, 3)
    _open_pb(page, base_url, "pb-loc-b")
    _wait_locator(page, 0)
    _set_locator(page, 7)
    assert _locator_json(page, base_url, "pb-loc-a") == 3
    assert _locator_json(page, base_url, "pb-loc-b") == 7
    _open_pb(page, base_url, "pb-loc-a")
    _wait_locator(page, 3)


# ---------------------------------------------------------------------------
# 4. Playing from the locator
# ---------------------------------------------------------------------------


def test_play_starts_at_locator_beat(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-from-beat", warped=True)
    _open_pb(page, base_url, "pb-from-beat")
    for source, times in (
        ("original", _beat_times()),
        ("warped@120", _warped_times(_beat_times())),
    ):
        if source != "original":
            page.select_option("#wf-source", source)
            page.wait_for_function(f"window.waveformApp.state.source === '{source}'")
            page.wait_for_function("window.waveformApp.state.lanes.length === 2")
        _set_locator(page, 10)
        _play(page)
        page.wait_for_timeout(400)
        pos, run = page.evaluate(
            """() => {
              const d = window.waveformApp.player._debug();
              return [window.waveformApp.state.playheadSeconds, d.ctxTime - d.t0];
            }"""
        )
        assert abs(pos - (float(times[10]) + max(0.0, run))) < TOL, (source, pos, run)
        assert run > 0.2
        page.click("#wf-stop")
        page.wait_for_function("window.waveformApp.state.playing === false")


# ---------------------------------------------------------------------------
# 5. Mute / solo
# ---------------------------------------------------------------------------


def test_mute_and_solo(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-mix", warped=True)
    _open_pb(page, base_url, "pb-mix")
    _play(page)
    mute = page.locator(".wf-mute[data-stem='drums.wav']")
    solo = page.locator(".wf-solo[data-stem='drums.wav']")
    assert dict(_gains(page)) == {"drums.wav": 1.0, "bass.wav": 1.0}
    mute.click()
    expect(mute).to_have_attribute("aria-pressed", "true")
    assert _gain(page, "drums.wav") == 0
    assert _gain(page, "bass.wav") == 1
    mute.click()
    expect(mute).to_have_attribute("aria-pressed", "false")
    assert _gain(page, "drums.wav") == 1
    solo.click()
    expect(solo).to_have_attribute("aria-pressed", "true")
    assert _gain(page, "bass.wav") == 0
    assert _gain(page, "drums.wav") == 1
    page.click("#wf-stop")

    # state survives a source switch (and is applied to the freshly loaded lanes)
    page.select_option("#wf-source", "warped@120")
    page.wait_for_function("window.waveformApp.state.source === 'warped@120'")
    page.wait_for_function("window.waveformApp.state.lanes.length === 2")
    expect(page.locator(".wf-solo[data-stem='drums.wav']")).to_have_attribute(
        "aria-pressed", "true"
    )
    _play(page)
    assert _gain(page, "bass.wav") == 0
    assert _gain(page, "drums.wav") == 1


# ---------------------------------------------------------------------------
# 6. Metronome
# ---------------------------------------------------------------------------


def test_metronome_clicks_on_beats(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-metro")
    _open_pb(page, base_url, "pb-metro")
    metro = page.locator("#wf-metronome")
    expect(metro).not_to_be_checked()
    _set_locator(page, 0)
    _play(page)
    assert _debug(page)["clicks"] == []
    metro.check()
    page.wait_for_function("window.waveformApp.player._debug().clicks.length >= 6", timeout=8_000)
    clicks = _debug(page)["clicks"]
    assert isinstance(clicks, list)
    beats = _beat_times()
    for click in clicks:
        i = int(click["index"])
        assert abs(float(click["beat"]) - float(beats[i])) < 1e-6
        assert click["accent"] == (i % 4 == 0)
    idx = [int(c["index"]) for c in clicks]
    assert idx == list(range(idx[0], idx[0] + len(idx)))
    times = [float(c["time"]) for c in clicks]
    for a, b, ia in zip(times, times[1:], idx, strict=False):
        expected = float(beats[ia + 1] - beats[ia])
        assert abs((b - a) - expected) < 0.05
    metro.uncheck()
    page.wait_for_function("window.waveformApp.player._debug().liveClicks === 0", timeout=3_000)


# ---------------------------------------------------------------------------
# 7. Region playback
# ---------------------------------------------------------------------------


def test_region_loop_playback(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-region")
    _open_pb(page, base_url, "pb-region")
    _create(page, 4, 8)
    start, end = float(_beat_times()[4]), float(_beat_times()[8])
    loop = page.locator(".region-loop").first
    loop.check()
    play = page.locator(".region-play").first

    page.evaluate(
        """() => {
          const s = {min: 1e9, max: -1, idle: 0, n: 0};
          window.__samples = s;
          window.__iv = setInterval(() => {
            const st = window.waveformApp.state;
            if (!st.playing) { s.idle++; return; }
            s.n++; s.min = Math.min(s.min, st.playheadSeconds);
            s.max = Math.max(s.max, st.playheadSeconds);
          }, 30);
        }"""
    )
    play.click()
    page.wait_for_function("window.waveformApp.state.regionPlay !== null", timeout=15_000)
    rp = page.evaluate("() => window.waveformApp.state.regionPlay")
    assert rp["loop"] is True and abs(rp["start"] - start) < 1e-6 and abs(rp["end"] - end) < 1e-6
    page.wait_for_function("window.__samples.n > 5")
    page.evaluate("() => { window.__samples.idle = 0; }")
    page.wait_for_timeout(2500)
    s = page.evaluate("() => window.__samples")
    assert s["idle"] == 0
    assert s["min"] >= start - 0.001 and s["max"] <= end + 0.001, s
    assert page.evaluate("() => window.waveformApp.state.playing") is True
    expect(play).to_have_attribute("aria-pressed", "true")

    loop.uncheck()
    page.wait_for_function("window.waveformApp.state.playing === false", timeout=20_000)
    pos = float(page.evaluate("() => window.waveformApp.state.playheadSeconds"))
    assert abs(pos - end) < 0.05
    page.evaluate("() => clearInterval(window.__iv)")

    loop.check()
    play.click()
    page.wait_for_function("window.waveformApp.state.playing === true")
    play.click()
    page.wait_for_function("window.waveformApp.state.playing === false")
    assert page.evaluate("() => WaveformPlayer.anyPlaying()") is False


# ---------------------------------------------------------------------------
# 8. Singleton playback
# ---------------------------------------------------------------------------


def test_only_one_player_sounds_across_tabs(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-single")
    _open_pb(page, base_url, "pb-single")
    _play(page)
    other = page.context.new_page()
    try:
        _open_pb(other, base_url, "pb-single")
        _play(other)
        page.wait_for_function("window.waveformApp.state.playing === false", timeout=5_000)
        assert page.evaluate("() => WaveformPlayer.anyPlaying()") is False
        assert other.evaluate("() => WaveformPlayer.anyPlaying()") is True
        other.click("#wf-stop")
    finally:
        other.close()


def test_space_stops_a_stray_second_player(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-stray")
    _open_pb(page, base_url, "pb-stray")
    _play(page)
    page.evaluate(
        """async () => {
          const lanes = window.waveformApp.state.lanes.map(
            (l) => ({stem: l.stem, url: l.audioUrl, quality: l.quality}));
          window.__p2 = new WaveformPlayer({});
          await window.__p2.load(lanes);
          window.__p2.play(0, null);
        }"""
    )
    page.wait_for_function("window.__p2.state === 'playing'")
    assert page.evaluate("() => WaveformPlayer.anyPlaying()") is True
    page.keyboard.press("Space")
    page.wait_for_function("window.__p2.state !== 'playing'")
    assert page.evaluate("() => WaveformPlayer.anyPlaying()") is False
    assert page.evaluate("() => window.waveformApp.state.playing") is False


# ---------------------------------------------------------------------------
# 9. Navigation
# ---------------------------------------------------------------------------


def test_navigation_disposes_player(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-nav")
    _open_pb(page, base_url, "pb-nav")
    _play(page)
    page.evaluate("() => { window.__keep = window.waveformApp.player; }")
    page.locator("#project-sidebar a[data-page=overview]").click()
    page.wait_for_url(f"{base_url}/projects/pb-nav")
    page.wait_for_function("window.__keep._disposed === true", timeout=5_000)
    assert (
        page.evaluate("() => window.WaveformPlayer ? WaveformPlayer.anyPlaying() : false") is False
    )
    assert page.evaluate("() => window.__keep.state") == "idle"


# ---------------------------------------------------------------------------
# 10. Playback quality
# ---------------------------------------------------------------------------


def _save_quality(page: Page, base_url: str, quality: str) -> None:
    page.goto(f"{base_url}/settings")
    page.locator(f"input[name=playback_quality][value={quality}]").check()
    page.click("#settings-storage button[type=submit]")
    expect(page.locator("#settings-result .alert-success")).to_be_visible()


def test_playback_quality_preview_and_full(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    proj = _seed_audio_project(root, "pb-quality")
    sf.write(
        str(proj / "stems" / "pad.aiff"),
        np.zeros(SR, dtype=np.float32) + 0.1,
        SR,
        format="AIFF",
    )
    data_url = f"{base_url}/projects/pb-quality/waveforms/data?source=original"
    _open_pb(page, base_url, "pb-quality")
    expect(page.locator("#wf-quality")).to_have_text("preview")
    lanes = {lane["stem"]: lane for lane in page.request.get(data_url).json()["lanes"]}
    assert set(lanes) == {"drums.wav", "bass.wav", "pad.aiff"}
    assert all(lane["audio_quality"] == "preview" for lane in lanes.values())
    res = page.request.get(base_url + lanes["drums.wav"]["audio_url"])
    assert res.ok and res.headers["x-audio-quality"] == "preview"
    info = sf.info(io.BytesIO(res.body()))
    assert info.channels == 1 and info.samplerate == 22_050

    wav_size = (proj / "stems" / "drums.wav").stat().st_size
    try:
        _save_quality(page, base_url, "full")
        _open_pb(page, base_url, "pb-quality")
        expect(page.locator("#wf-quality")).to_have_text("full")
        body = page.request.get(data_url).json()
        assert body["playback_quality"] == "full"
        lanes = {lane["stem"]: lane for lane in body["lanes"]}
        assert lanes["drums.wav"]["audio_quality"] == "full"
        assert lanes["pad.aiff"]["audio_quality"] == "preview"
        res = page.request.get(base_url + lanes["drums.wav"]["audio_url"])
        assert res.headers["x-audio-quality"] == "full"
        assert len(res.body()) == wav_size
        assert res.body() == (proj / "stems" / "drums.wav").read_bytes()
        res = page.request.get(base_url + lanes["pad.aiff"]["audio_url"])
        assert res.ok and res.headers["x-audio-quality"] == "preview"
        assert sf.info(io.BytesIO(res.body())).channels == 1
        _play(page)  # full-quality files decode and play in the browser
        assert all(lane["playing"] for lane in _debug(page)["lanes"])  # type: ignore[attr-defined]
    finally:
        page.request.post(
            f"{base_url}/settings",
            form={
                "projects_root": str(root),
                "playback_quality": "preview",
                "mono_pan_compensation": "1",
            },
        )
    page.goto(f"{base_url}/settings")
    expect(page.locator("input[name=playback_quality][value=preview]")).to_be_checked()


# ---------------------------------------------------------------------------
# 11. No errors during a whole session
# ---------------------------------------------------------------------------


def test_full_session_has_no_errors(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "pb-session")
    _open_pb(page, base_url, "pb-session")
    _click_beat(page, 3)
    _wait_locator(page, 3)
    _play(page)
    page.locator("#wf-metronome").check()
    page.wait_for_timeout(500)
    page.keyboard.press("Space")
    page.wait_for_function("window.waveformApp.state.playing === false")
    _create(page, 4, 8)
    page.locator(".region-loop").first.check()
    page.locator(".region-play").first.click()
    page.wait_for_function("window.waveformApp.state.playing === true")
    page.wait_for_timeout(2500)
    page.locator(".region-loop").first.uncheck()
    page.wait_for_function("window.waveformApp.state.playing === false", timeout=6_000)
    _play(page)
    page.click("#wf-stop")
    page.wait_for_function("window.waveformApp.state.playing === false")
    page.locator("#project-sidebar a[data-page=overview]").click()
    page.wait_for_url(f"{base_url}/projects/pb-session")
    page.wait_for_timeout(300)
    assert errors == []
