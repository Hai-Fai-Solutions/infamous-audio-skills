"""Playwright e2e tests for Regions v2: fractional edges, readouts, manifests, analysis changes.

Real synthetic stems and the real backend (waveform, regions, extract, zip, export routes) are
used throughout; nothing is mocked.
"""

from __future__ import annotations

import io
import json
import zipfile
from collections.abc import Iterator
from datetime import datetime
from pathlib import Path

import numpy as np
import numpy.typing as npt
import pytest
import soundfile as sf
from playwright.sync_api import Page, expect

from infamous_audio.domain.regions import beats_fingerprint

from .test_waveforms import (
    BEAT_SHIFT_INDEX,
    N_BEATS,
    SR,
    _beat_times,
    _create,
    _export_name,
    _lane,
    _open,
    _regions,
    _seed_audio_project,
    _state,
    _warped_times,
)

DASH = "–"
MIN_PIXEL_GAP = 3


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


@pytest.fixture()
def errors(page: Page) -> Iterator[list[str]]:
    found: list[str] = []
    page.on("pageerror", lambda exc: found.append(f"pageerror: {exc}"))
    page.on(
        "console",
        lambda msg: found.append(f"console: {msg.text}") if msg.type == "error" else None,
    )
    yield found


@pytest.fixture()
def puts(page: Page) -> list[str]:
    seen: list[str] = []
    page.on(
        "request",
        lambda r: seen.append(r.url) if r.method == "PUT" and "/regions/" in r.url else None,
    )
    return seen


def _interp(times: npt.NDArray[np.float64], pos: float) -> float:
    return float(np.interp(pos, np.arange(len(times)), times))


def _timecode(seconds: float) -> str:
    ms = int(round(seconds * 1000))
    return f"{ms // 3_600_000}:{ms // 60_000 % 60:02d}:{ms // 1000 % 60:02d}.{ms % 1000:03d}"


def _bar_beat(pos: float) -> str:
    whole = int(pos // 4)
    beat = int(pos % 4)
    frac = pos - int(pos)
    label = f"{whole + 1}.{beat + 1}"
    return f"{label}+{frac:.2f}" if frac >= 0.005 else label


def _post_region(
    page: Page, base_url: str, project: str, start: float, end: float, **extra: object
) -> dict[str, object]:
    res = page.request.post(
        f"{base_url}/projects/{project}/regions",
        data={"start_beat": start, "end_beat": end, **extra},
    )
    assert res.ok, res.text()
    data: dict[str, object] = res.json()
    return data


def _region(page: Page, base_url: str, name: str, region_id: str) -> dict[str, object]:
    match = [r for r in _regions(page, base_url, name) if r["id"] == region_id]
    assert len(match) == 1
    return match[0]


def _frac(value: object) -> float:
    number = float(str(value))
    return abs(number - round(number))


def _mouse_geometry(page: Page, canvas: str, pos: float) -> tuple[float, float, float]:
    """Return (viewport x of a beat position, canvas top, canvas left)."""
    el = page.locator(canvas)
    el.scroll_into_view_if_needed()
    box = el.bounding_box()
    assert box is not None
    x = page.evaluate(
        "(p) => window.waveformApp.beatToX(p) - document.getElementById('wf-lanes').scrollLeft",
        pos,
    )
    return box["x"] + float(x), box["y"], box["x"]


def _drag(
    page: Page,
    canvas: str,
    y_offset: float,
    start_pos: float,
    end_pos: float,
    *,
    alt: bool = False,
    finish: bool = True,
) -> None:
    x0, top, _ = _mouse_geometry(page, canvas, start_pos)
    x1, _, _ = _mouse_geometry(page, canvas, end_pos)
    if alt:
        page.keyboard.down("Alt")
    page.mouse.move(x0, top + y_offset)
    page.mouse.down()
    mid = (x0 + x1) / 2
    page.mouse.move(mid, top + y_offset, steps=4)
    page.mouse.move(x1, top + y_offset, steps=4)
    if finish:
        page.mouse.up()
        if alt:
            page.keyboard.up("Alt")


LANE = "canvas.wf-lane[data-stem='drums.wav']"
LANE_Y = 42.0
STRIP_Y = 36.0  # inside the region label strip of the ruler (28..44)
RULER_Y = 10.0


def _wait_regions(page: Page, count: int) -> None:
    page.wait_for_function(
        "(n) => window.waveformApp.state.regions.length === n", arg=count, timeout=10_000
    )


def _state_region(page: Page, region_id: str) -> dict[str, object]:
    data: dict[str, object] = page.evaluate(
        "(id) => window.waveformApp.state.regions.find((r) => r.id === id)", region_id
    )
    return data


def _rewrite_beats(proj: Path, shift_index: int, shift: float) -> npt.NDArray[np.float64]:
    doc = json.loads((proj / "beats.json").read_text())
    beats = np.array(doc["beats"], dtype=np.float64)
    beats[shift_index] += shift
    doc["beats"] = [float(b) for b in beats]
    (proj / "beats.json").write_text(json.dumps(doc))
    return beats


# ---------------------------------------------------------------------------
# 1. Free creation
# ---------------------------------------------------------------------------


def test_alt_drag_on_ruler_creates_fractional_region(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "rg2-alt-ruler")
    _open(page, base_url, "rg2-alt-ruler")

    with page.expect_response(lambda r: r.request.method == "POST" and r.url.endswith("/regions")):
        _drag(page, "#wf-ruler", RULER_Y, 3.3, 6.4, alt=True)
    _wait_regions(page, 1)
    (region,) = _regions(page, base_url, "rg2-alt-ruler")
    start, end = float(str(region["start_beat"])), float(str(region["end_beat"]))
    assert 3.15 < start < 3.45 and 6.25 < end < 6.55
    assert _frac(start) > 0.05 and _frac(end) > 0.05
    assert not isinstance(region["start_beat"], int)
    item = page.locator("li[data-region-id]")
    expect(item.locator(".region-range")).to_contain_text("+")

    # a normal drag stays whole-beat snapped, even when released between beats
    with page.expect_response(lambda r: r.request.method == "POST" and r.url.endswith("/regions")):
        _drag(page, "#wf-ruler", RULER_Y, 10.3, 13.7)
    _wait_regions(page, 2)
    snapped = _regions(page, base_url, "rg2-alt-ruler")[1]
    assert snapped["start_beat"] == 10 and snapped["end_beat"] == 14
    assert errors == []


def test_alt_clicks_with_region_tool_create_fractional_region(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "rg2-alt-click")
    _open(page, base_url, "rg2-alt-click")
    page.click("#wf-region-tool")
    lane = _lane(page)
    lane.scroll_into_view_if_needed()
    xs = page.evaluate(
        "(b) => b.map((p) => window.waveformApp.beatToX(p)"
        " - document.getElementById('wf-lanes').scrollLeft)",
        [3.3, 5.6],
    )
    with page.expect_response(lambda r: r.request.method == "POST" and r.url.endswith("/regions")):
        lane.click(position={"x": float(xs[0]), "y": LANE_Y}, modifiers=["Alt"])
        lane.click(position={"x": float(xs[1]), "y": LANE_Y}, modifiers=["Alt"])
    _wait_regions(page, 1)
    (region,) = _regions(page, base_url, "rg2-alt-click")
    assert abs(float(str(region["start_beat"])) - 3.3) < 0.15
    assert abs(float(str(region["end_beat"])) - 5.6) < 0.15
    assert _frac(region["start_beat"]) > 0.05 and _frac(region["end_beat"]) > 0.05
    assert errors == []


# ---------------------------------------------------------------------------
# 2. Edge dragging
# ---------------------------------------------------------------------------


@pytest.mark.parametrize(("canvas", "y"), [(LANE, LANE_Y), ("#wf-ruler", STRIP_Y)])
def test_drag_right_edge_snaps_to_whole_beat(
    page: Page,
    e2e_server: tuple[str, Path],
    errors: list[str],
    puts: list[str],
    canvas: str,
    y: float,
) -> None:
    base_url, root = e2e_server
    name = "rg2-edge-right-" + ("lane" if canvas == LANE else "ruler")
    _seed_audio_project(root, name)
    _open(page, base_url, name)
    _create(page, 4, 8)
    region_id = str(_regions(page, base_url, name)[0]["id"])
    page.keyboard.press("Escape")
    puts.clear()

    with page.expect_response(lambda r: r.request.method == "PUT" and "/regions/" in r.url):
        _drag(page, canvas, y, 8, 9.3)
    page.wait_for_function(
        "(id) => window.waveformApp.state.regions.find((r) => r.id === id).end_beat === 9",
        arg=region_id,
    )
    assert len(puts) == 1
    region = _region(page, base_url, name, region_id)
    assert region["start_beat"] == 4 and region["end_beat"] == 9
    assert _state_region(page, region_id)["end_beat"] == 9
    tl = region["timeline"]
    assert isinstance(tl, list)
    assert abs(float(tl[0]["end_seconds"]) - _interp(_beat_times(), 9)) < 1e-6
    expect(page.locator("#wf-status")).to_have_text("")
    assert errors == []


def test_alt_drag_edge_gives_fractional_edge(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "rg2-edge-alt")
    _open(page, base_url, "rg2-edge-alt")
    _create(page, 4, 8)
    region_id = str(_regions(page, base_url, "rg2-edge-alt")[0]["id"])
    page.keyboard.press("Escape")

    with page.expect_response(lambda r: r.request.method == "PUT" and "/regions/" in r.url):
        _drag(page, LANE, LANE_Y, 8, 8.6, alt=True)
    region = _region(page, base_url, "rg2-edge-alt", region_id)
    end = float(str(region["end_beat"]))
    assert 8.45 < end < 8.75 and _frac(end) > 0.05
    assert region["start_beat"] == 4
    assert abs(float(str(_state_region(page, region_id)["end_beat"])) - end) < 1e-9
    assert errors == []


def test_dragging_left_edge_past_right_cannot_invert(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "rg2-edge-invert")
    _open(page, base_url, "rg2-edge-invert")
    _create(page, 4, 8)
    region_id = str(_regions(page, base_url, "rg2-edge-invert")[0]["id"])
    page.keyboard.press("Escape")

    with page.expect_response(lambda r: r.request.method == "PUT" and "/regions/" in r.url):
        _drag(page, LANE, LANE_Y, 4, 12)
    region = _region(page, base_url, "rg2-edge-invert", region_id)
    assert float(str(region["start_beat"])) < float(str(region["end_beat"]))
    assert region["end_beat"] == 8
    state = _state_region(page, region_id)
    assert float(str(state["start_beat"])) < float(str(state["end_beat"]))
    expect(page.locator("#wf-status")).not_to_contain_text("Beats must")
    assert errors == []


def test_escape_cancels_edge_drag_without_put(
    page: Page, e2e_server: tuple[str, Path], errors: list[str], puts: list[str]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "rg2-edge-esc")
    _open(page, base_url, "rg2-edge-esc")
    _create(page, 4, 8)
    region_id = str(_regions(page, base_url, "rg2-edge-esc")[0]["id"])
    page.keyboard.press("Escape")
    puts.clear()

    _drag(page, LANE, LANE_Y, 8, 11, finish=False)
    assert page.evaluate("() => window.waveformApp.state.edgeDrag !== null") is True
    page.keyboard.press("Escape")
    assert page.evaluate("() => window.waveformApp.state.edgeDrag") is None
    page.mouse.up()
    page.wait_for_timeout(400)
    assert puts == []
    region = _region(page, base_url, "rg2-edge-esc", region_id)
    assert region["start_beat"] == 4 and region["end_beat"] == 8
    assert _state_region(page, region_id)["end_beat"] == 8
    assert errors == []


def test_update_region_hook_and_failed_put_reverts(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "rg2-hook")
    _open(page, base_url, "rg2-hook")
    _create(page, 4, 8)
    region_id = str(_regions(page, base_url, "rg2-hook")[0]["id"])

    result = page.evaluate(
        "(id) => window.waveformApp.updateRegion(id, {start_beat: 4.5, end_beat: 9.25})",
        region_id,
    )
    assert result is not None
    region = _region(page, base_url, "rg2-hook", region_id)
    assert region["start_beat"] == 4.5 and region["end_beat"] == 9.25
    state = _state_region(page, region_id)
    assert state["start_beat"] == 4.5 and state["end_beat"] == 9.25
    expect(page.locator("li[data-region-id] .region-range")).to_have_text(
        f"{_bar_beat(4.5)} {DASH} {_bar_beat(9.25)}"
    )

    failed = page.evaluate(
        "(id) => window.waveformApp.updateRegion(id, {start_beat: 9, end_beat: 6})", region_id
    )
    assert failed is None
    expect(page.locator("#wf-status")).to_contain_text("Beats must satisfy")
    region = _region(page, base_url, "rg2-hook", region_id)
    assert region["start_beat"] == 4.5 and region["end_beat"] == 9.25
    state = _state_region(page, region_id)
    assert state["start_beat"] == 4.5 and state["end_beat"] == 9.25
    assert page.evaluate("() => window.waveformApp.updateRegion('nope', {end_beat: 3})") is None


# ---------------------------------------------------------------------------
# 3. Readouts
# ---------------------------------------------------------------------------


def _expected_readout(
    times: npt.NDArray[np.float64], start: float, end: float, rate: int
) -> tuple[str, str, str]:
    s, e = _interp(times, start), _interp(times, end)
    timecode = f"{_timecode(s)} {DASH} {_timecode(e)} · {e - s:.3f} s"
    samples = f"{round(s * rate)} {DASH} {round(e * rate)} @ {rate} Hz"
    return timecode, samples, f"{_bar_beat(start)} {DASH} {_bar_beat(end)}"


def test_region_readouts_match_timeline_per_source(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "rg2-readout", warped=True)
    created = _post_region(page, base_url, "rg2-readout", 5.25, 8.5)
    region_id = str(created["id"])
    _open(page, base_url, "rg2-readout")

    api = _region(page, base_url, "rg2-readout", region_id)
    timeline = api["timeline"]
    assert isinstance(timeline, list)
    entries = {str(t["source"]): t for t in timeline}
    assert set(entries) == {"original", "warped@120"}
    assert entries["original"]["bpm"] is None
    assert entries["warped@120"]["bpm"] == 120

    item = page.locator(f"li[data-region-id='{region_id}']")
    for source, times in (
        ("original", _beat_times()),
        ("warped@120", _warped_times(_beat_times())),
    ):
        if source == "warped@120":
            page.select_option("#wf-source", "warped@120")
            page.wait_for_function("window.waveformApp.state.source === 'warped@120'")
            page.wait_for_function("window.waveformApp.state.lanes.length === 2")
        tc, smp, rng = _expected_readout(times, 5.25, 8.5, SR)
        expect(item.locator(".region-timecode")).to_have_text(tc)
        expect(item.locator(".region-samples")).to_have_text(smp)
        expect(item.locator(".region-range")).to_have_text(rng)
        entry = entries[source]
        assert abs(float(entry["start_seconds"]) - _interp(times, 5.25)) < 1e-6
        assert abs(float(entry["end_seconds"]) - _interp(times, 8.5)) < 1e-6
        assert abs(int(entry["start_sample"]) - round(_interp(times, 5.25) * SR)) <= 1
        assert entry["sample_rate"] == SR
        assert entry["start_timecode"] == _timecode(_interp(times, 5.25))
        assert entry["end_timecode"] == _timecode(_interp(times, 8.5))
        assert entry["start_bar_beat"] == "2.2+0.25" and entry["end_bar_beat"] == "3.1+0.50"
    assert "2.2+0.25" in item.locator(".region-range").inner_text()
    # the two timelines really differ (beat 8 is shifted on the original grid)
    assert entries["original"]["end_seconds"] != entries["warped@120"]["end_seconds"]
    assert errors == []


# ---------------------------------------------------------------------------
# 4. Playback at fractional edges
# ---------------------------------------------------------------------------


def test_loop_playback_stays_inside_fractional_span(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "rg2-playback")
    region_id = str(_post_region(page, base_url, "rg2-playback", 4.25, 6.75)["id"])
    with page.expect_response(lambda r: r.url.endswith("/locator")):
        _open(page, base_url, "rg2-playback")
    page.wait_for_function("window.waveformApp.shortcuts.ready === true")
    start = _interp(_beat_times(), 4.25)
    end = _interp(_beat_times(), 6.75)
    loop = page.locator(f"li[data-region-id='{region_id}'] .region-loop")
    loop.check()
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
    page.locator(f"li[data-region-id='{region_id}'] .region-play").click()
    page.wait_for_function("window.waveformApp.state.regionPlay !== null", timeout=15_000)
    rp = page.evaluate("() => window.waveformApp.state.regionPlay")
    assert abs(rp["start"] - start) < 1e-6 and abs(rp["end"] - end) < 1e-6
    page.wait_for_function("window.__samples.n > 5")
    page.evaluate("() => { window.__samples.idle = 0; }")
    page.wait_for_timeout(2600)  # span is 1.25 s, so at least one loop wrap
    s = page.evaluate("() => window.__samples")
    assert s["idle"] == 0
    assert s["min"] >= start - 0.001 and s["max"] <= end + 0.001, s
    assert s["max"] - s["min"] > 0.8
    page.evaluate("() => { clearInterval(window.__iv); WaveformPlayer.stopAll(); }")
    assert errors == []


# ---------------------------------------------------------------------------
# 5. Export at fractional positions
# ---------------------------------------------------------------------------


def _check_manifest(
    path: Path,
    wav: Path,
    *,
    region: dict[str, object],
    source: str,
    token: str,
    stem: str,
    times: npt.NDArray[np.float64],
    bpm: float,
    start: float,
    end: float,
) -> dict[str, object]:
    manifest: dict[str, object] = json.loads(path.read_text())
    assert set(manifest) == {
        "region_id",
        "region_name",
        "color",
        "source",
        "source_token",
        "filename",
        "stem",
        "file",
        "bpm",
        "sample_rate",
        "start_beat",
        "end_beat",
        "start_bar_beat",
        "end_bar_beat",
        "start_seconds",
        "end_seconds",
        "duration_seconds",
        "start_sample",
        "end_sample",
        "start_timecode",
        "end_timecode",
        "beats_fingerprint",
        "exported_at",
        "markers_embedded",
        "markers",
        "time_reference_samples",
    }
    assert manifest["region_id"] == region["id"]
    assert manifest["region_name"] == region["name"]
    assert manifest["color"] == region["color"]
    assert manifest["source"] == source and manifest["stem"] == stem
    assert manifest["file"] == wav.name and manifest["filename"] == wav.name
    assert manifest["source_token"] == token
    assert abs(float(str(manifest["bpm"])) - bpm) < 1e-6
    assert manifest["sample_rate"] == SR
    assert manifest["start_beat"] == start and manifest["end_beat"] == end
    assert manifest["start_bar_beat"] == _bar_beat(start)
    assert manifest["end_bar_beat"] == _bar_beat(end)
    s, e = _interp(times, start), _interp(times, end)
    assert abs(float(str(manifest["start_seconds"])) - s) < 1e-6
    assert abs(float(str(manifest["end_seconds"])) - e) < 1e-6
    assert abs(float(str(manifest["duration_seconds"])) - (e - s)) < 1e-6
    assert abs(int(str(manifest["start_sample"])) - round(s * SR)) <= 1
    assert abs(int(str(manifest["end_sample"])) - round(e * SR)) <= 1
    assert manifest["start_timecode"] == _timecode(s)
    assert manifest["end_timecode"] == _timecode(e)
    assert manifest["beats_fingerprint"] == region["beats_fingerprint"]
    datetime.fromisoformat(str(manifest["exported_at"]))
    frames = int(sf.info(str(wav)).frames)
    assert (
        abs(frames - (int(str(manifest["end_sample"])) - int(str(manifest["start_sample"])))) <= 1
    )
    return manifest


def test_export_fractional_region_manifests_and_outputs(
    page: Page, e2e_server: tuple[str, Path], tmp_path: Path, errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "rg2-export"
    proj = _seed_audio_project(root, name, warped=True)
    region_id = str(_post_region(page, base_url, name, 4.25, 6.75, name="Fraction")["id"])
    region = _region(page, base_url, name, region_id)
    _open(page, base_url, name)

    item = page.locator(f"li[data-region-id='{region_id}']")
    with page.expect_response(lambda r: r.url.endswith("/export")):
        item.locator(".region-export").click()
    expect(item.locator(".region-files a.link-primary")).to_have_count(2)
    links = item.locator(".region-files a.region-manifest")
    expect(links).to_have_count(2)
    for i in range(2):
        href = links.nth(i).get_attribute("href")
        assert href is not None
        res = page.request.get(f"{base_url}{href}")
        assert res.status == 200
        assert "application/json" in res.headers["content-type"]
        assert json.loads(res.body())["region_id"] == region_id

    regions_dir = proj / "regions"
    for stem in ("drums", "bass"):
        wav = regions_dir / _export_name("fraction", stem, "original", 4.25, 6.75, _beat_times())
        _check_manifest(
            wav.with_suffix(".json"),
            wav,
            region=region,
            source="original",
            token="original",
            stem=f"{stem}.wav",
            times=_beat_times(),
            bpm=120.0,
            start=4.25,
            end=6.75,
        )

    # warped export: bpm 120 and the warped grid
    page.select_option(f"li[data-region-id='{region_id}'] .region-export-source", "warped@120")
    with page.expect_response(lambda r: r.url.endswith("/export")):
        item.locator(".region-export").click()
    warped = _warped_times(_beat_times())
    for stem in ("drums", "bass"):
        wav = regions_dir / _export_name("fraction", stem, "warped-120bpm", 4.25, 6.75, warped)
        manifest = _check_manifest(
            wav.with_suffix(".json"),
            wav,
            region=region,
            source="warped@120",
            token="warped-120bpm",
            stem=f"{stem}.wav",
            times=warped,
            bpm=120.0,
            start=4.25,
            end=6.75,
        )
        assert manifest["bpm"] == 120

    # Outputs page lists only wavs, zip carries both, copy-to-folder copies both
    item.get_by_role("link", name="View in Outputs").first.click()
    page.wait_for_url(f"{base_url}/projects/{name}/outputs")
    wavs = sorted(p.name for p in regions_dir.glob("*.wav"))
    jsons = sorted(p.name for p in regions_dir.glob("*.json"))
    assert len(wavs) == 4 and len(jsons) == 4
    expect(page.locator("#artifacts-regions li[data-artifact]")).to_have_count(4)
    expect(page.locator("#artifacts-regions li[data-artifact$='.json']")).to_have_count(0)

    href = page.locator("#download-zip").get_attribute("href")
    assert href is not None
    res = page.request.get(f"{base_url}{href}")
    with zipfile.ZipFile(io.BytesIO(res.body())) as zf:
        in_regions = [n for n in zf.namelist() if n.startswith("regions/")]
        assert sorted(in_regions) == sorted(f"regions/{n}" for n in [*wavs, *jsons])
        for j in jsons:
            assert zf.read(f"regions/{j}") == (regions_dir / j).read_bytes()

    dest = tmp_path / "v2-dest"
    page.fill("input[name=destination]", str(dest))
    page.click("form[hx-post$='/outputs/export'] button[type=submit]")
    expect(page.locator("#export-result .alert-success")).to_be_visible(timeout=10_000)
    assert sorted(p.name for p in dest.rglob("*__*.wav")) == wavs
    assert sorted(p.name for p in dest.rglob("*.json")) == jsons

    page.on("dialog", lambda d: d.accept())
    victim = wavs[0]
    page.locator(f"li[data-artifact='{victim}'] form button[type=submit]").click()
    page.wait_for_url(f"{base_url}/projects/{name}/outputs")
    assert not (regions_dir / victim).exists()
    assert not (regions_dir / Path(victim).with_suffix(".json").name).exists()
    assert len(list(regions_dir.glob("*.json"))) == 3
    assert errors == []


# ---------------------------------------------------------------------------
# 6. Analysis changed
# ---------------------------------------------------------------------------


def test_analysis_changed_resnap_and_keep(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "rg2-changed"
    proj = _seed_audio_project(root, name)
    _open(page, base_url, name)
    _create(page, 4, 8)
    page.keyboard.press("Escape")
    resnap_id = str(_regions(page, base_url, name)[0]["id"])
    keep_id = str(_post_region(page, base_url, name, 4, 8, name="Keeper")["id"])
    before = _region(page, base_url, name, resnap_id)
    assert before["analysis_changed"] is False
    old_end_seconds = _interp(_beat_times(), 8)
    assert abs(float(str(before["anchor_end_seconds"])) - old_end_seconds) < 1e-6

    new_beats = _rewrite_beats(proj, BEAT_SHIFT_INDEX, 0.1)
    assert len(new_beats) == N_BEATS
    page.reload()
    page.wait_for_function("window.waveformApp.state.loaded === true")
    expect(page.locator("li[data-region-id] .region-changed")).to_have_count(2)
    for rid in (resnap_id, keep_id):
        assert _region(page, base_url, name, rid)["analysis_changed"] is True
        assert _state_region(page, rid)["analysis_changed"] is True

    item = page.locator(f"li[data-region-id='{resnap_id}']")
    expect(item.locator(".region-resnap")).to_be_visible()
    expect(item.locator(".region-keep")).to_be_visible()
    with page.expect_response(lambda r: r.url.endswith(f"/regions/{resnap_id}/resolve")) as info:
        item.locator(".region-resnap").click()
    assert info.value.request.post_data_json == {"mode": "resnap"}
    expect(item.locator(".region-changed")).to_have_count(0)
    after = _region(page, base_url, name, resnap_id)
    expected_end = float(np.interp(old_end_seconds, new_beats, np.arange(N_BEATS)))
    assert abs(float(str(after["end_beat"])) - expected_end) < 1e-3
    assert 7.5 < expected_end < 8 and abs(float(str(after["start_beat"])) - 4) < 1e-3
    assert after["analysis_changed"] is False
    assert abs(float(str(after["anchor_end_seconds"])) - old_end_seconds) < 1e-3
    assert after["beats_fingerprint"] == beats_fingerprint(new_beats)
    assert after["beats_fingerprint"] != before["beats_fingerprint"]
    state = _state_region(page, resnap_id)
    assert state["analysis_changed"] is False
    assert abs(float(str(state["end_beat"])) - expected_end) < 1e-3

    keeper = page.locator(f"li[data-region-id='{keep_id}']")
    with page.expect_response(lambda r: r.url.endswith(f"/regions/{keep_id}/resolve")) as info:
        keeper.locator(".region-keep").click()
    assert info.value.request.post_data_json == {"mode": "keep"}
    expect(keeper.locator(".region-changed")).to_have_count(0)
    kept = _region(page, base_url, name, keep_id)
    assert kept["start_beat"] == 4 and kept["end_beat"] == 8
    assert kept["analysis_changed"] is False
    assert kept["beats_fingerprint"] == beats_fingerprint(new_beats)
    assert abs(float(str(kept["anchor_end_seconds"])) - float(new_beats[8])) < 1e-6

    page.reload()
    page.wait_for_function("window.waveformApp.state.loaded === true")
    expect(page.locator("li[data-region-id]")).to_have_count(2)
    expect(page.locator("li[data-region-id] .region-changed")).to_have_count(0)
    assert all(r["analysis_changed"] is False for r in _regions(page, base_url, name))
    assert errors == []


def test_legacy_regions_json_loads_and_is_editable(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "rg2-legacy"
    proj = _seed_audio_project(root, name)
    legacy = [
        {
            "id": "legacy01",
            "name": "Old one",
            "color": "#e57373",
            "start_beat": 4,
            "end_beat": 8,
            "loop": False,
            "stems": [],
        }
    ]
    (proj / "regions.json").write_text(json.dumps(legacy))
    # a different grid than whatever the region was made on must not raise a flag
    _open(page, base_url, name)
    expect(page.locator("li[data-region-id='legacy01']")).to_have_count(1)
    expect(page.locator("li[data-region-id] .region-changed")).to_have_count(0)
    api = _region(page, base_url, name, "legacy01")
    assert api["analysis_changed"] is False and api["beats_fingerprint"] == ""
    assert api["start_beat"] == 4 and api["end_beat"] == 8
    expect(page.locator("li[data-region-id='legacy01'] .region-range")).to_have_text(
        f"{_bar_beat(4)} {DASH} {_bar_beat(8)}"
    )

    # editing works and upgrades the region with an anchor and fingerprint
    page.evaluate("() => window.waveformApp.updateRegion('legacy01', {end_beat: 9.5})")
    edited = _region(page, base_url, name, "legacy01")
    assert edited["end_beat"] == 9.5 and edited["beats_fingerprint"] != ""
    assert abs(float(str(edited["anchor_end_seconds"])) - _interp(_beat_times(), 9.5)) < 1e-6
    saved = json.loads((proj / "regions.json").read_text())
    assert saved[0]["end_beat"] == 9.5
    expect(page.locator("li[data-region-id] .region-changed")).to_have_count(0)

    name_input = page.locator("li[data-region-id='legacy01'] .region-name")
    name_input.fill("Renamed")
    name_input.blur()
    page.wait_for_function(
        "() => window.waveformApp.state.regions[0].name === 'Renamed'", timeout=5_000
    )
    page.wait_for_timeout(400)
    assert _region(page, base_url, name, "legacy01")["name"] == "Renamed"
    assert errors == []


# ---------------------------------------------------------------------------
# 7. Validation through the API
# ---------------------------------------------------------------------------


def test_region_validation_and_resolve_errors(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    name = "rg2-validate"
    _seed_audio_project(root, name)
    url = f"{base_url}/projects/{name}"
    for bad in (
        {"start_beat": 6.5, "end_beat": 6.5},
        {"start_beat": 7.25, "end_beat": 3.5},
        {"start_beat": 2, "end_beat": N_BEATS - 1 + 0.01},
        {"start_beat": 0, "end_beat": N_BEATS},
        {"start_beat": -0.01, "end_beat": 3},
    ):
        assert page.request.post(f"{url}/regions", data=bad).status == 422, bad
    ok = _post_region(page, base_url, name, 0, N_BEATS - 1)
    assert ok["end_beat"] == N_BEATS - 1
    put = page.request.put(f"{url}/regions/{ok['id']}", data={"start_beat": 5, "end_beat": 5})
    assert put.status == 422
    assert (
        page.request.put(f"{url}/regions/zzz", data={"start_beat": 1, "end_beat": 2}).status == 404
    )
    res = page.request.post(f"{url}/regions/unknown/resolve", data={"mode": "keep"})
    assert res.status == 404
    assert page.request.post(f"{url}/regions/{ok['id']}/resolve", data={"mode": "x"}).status == 422
    assert _regions(page, base_url, name)[0]["end_beat"] == N_BEATS - 1


# ---------------------------------------------------------------------------
# 8. Whole flow without errors
# ---------------------------------------------------------------------------


def test_full_v2_session_has_no_errors(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "rg2-session", warped=True)
    _open(page, base_url, "rg2-session")
    _drag(page, "#wf-ruler", RULER_Y, 2, 5)
    _wait_regions(page, 1)
    _drag(page, LANE, LANE_Y, 5, 7.2)
    page.wait_for_function("window.waveformApp.state.regions[0].end_beat === 7")
    page.select_option("#wf-source", "warped@120")
    page.wait_for_function("window.waveformApp.state.source === 'warped@120'")
    page.wait_for_function("window.waveformApp.state.lanes.length === 2")
    expect(page.locator(".region-timecode")).not_to_have_text("—")
    page.select_option("#wf-source", "original")
    page.wait_for_function("window.waveformApp.state.source === 'original'")
    expect(page.locator("#wf-status")).to_have_text("")
    assert _state(page, "regions.length") == 1
    assert errors == []
