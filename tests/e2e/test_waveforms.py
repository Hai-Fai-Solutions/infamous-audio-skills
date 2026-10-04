"""Playwright e2e tests for the Waveforms + Regions feature using real synthetic audio.

Nothing in the waveform / onset / extract pipeline is mocked: the stems are real wav files
written with soundfile, and the server runs the librosa / soundfile adapters.
"""

from __future__ import annotations

import io
import json
import re
import zipfile
from pathlib import Path

import numpy as np
import numpy.typing as npt
import soundfile as sf
from playwright.sync_api import Locator, Page, expect

from infamous_audio.domain.beats import smooth_beats
from infamous_audio.domain.regions import timecode_token

SR = 22_050
AUDIO_SECONDS = 21.0
N_BEATS = 41
BEAT_SHIFT_INDEX = 8
BEAT_SHIFT = 0.1  # original beat 8 is late, so original and warped spans differ

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


def _beat_times() -> npt.NDArray[np.float64]:
    beats: npt.NDArray[np.float64] = 0.25 + 0.5 * np.arange(N_BEATS, dtype=np.float64)
    beats[BEAT_SHIFT_INDEX] += BEAT_SHIFT
    return beats


def _warped_times(beats: npt.NDArray[np.float64]) -> npt.NDArray[np.float64]:
    grid: npt.NDArray[np.float64] = smooth_beats(beats)[0] + 0.5 * np.arange(len(beats))
    return grid


def _click_track(times: npt.NDArray[np.float64], freq: float, length: float) -> np.ndarray:
    samples = np.zeros(int(AUDIO_SECONDS * SR), dtype=np.float64)
    burst_t = np.arange(int(length * SR)) / SR
    burst = 0.9 * np.sin(2 * np.pi * freq * burst_t) * np.exp(-burst_t / (length / 4))
    for t in times:
        start = int(round(float(t) * SR))
        end = min(len(samples), start + len(burst))
        samples[start:end] += burst[: end - start]
    return samples.astype(np.float32)


def _seed_audio_project(
    projects_root: Path, name: str, *, analyzed: bool = True, warped: bool = False
) -> Path:
    proj = projects_root / name
    (proj / "stems").mkdir(parents=True, exist_ok=True)
    beats = _beat_times()
    if analyzed:
        doc = {
            "files": ["drums.wav", "bass.wav"],
            "sample_rate": SR,
            "duration": AUDIO_SECONDS,
            "median_bpm": 120.0,
            "beats": [float(b) for b in beats],
        }
        (proj / "beats.json").write_text(json.dumps(doc))
    sf.write(str(proj / "stems" / "drums.wav"), _click_track(beats, 3000.0, 0.04), SR)
    sf.write(str(proj / "stems" / "bass.wav"), _click_track(beats, 80.0, 0.12), SR)
    if warped:
        _seed_warped(proj)
    return proj


def _seed_warped(proj: Path) -> None:
    (proj / "warped").mkdir(exist_ok=True)
    grid = _warped_times(_beat_times())
    sf.write(str(proj / "warped" / "drums_120bpm.wav"), _click_track(grid, 3000.0, 0.04), SR)
    sf.write(str(proj / "warped" / "bass_120bpm.wav"), _click_track(grid, 80.0, 0.12), SR)


def _open(page: Page, base_url: str, name: str) -> None:
    page.goto(f"{base_url}/projects/{name}/waveforms")
    expect(page.locator("canvas.wf-lane").first).to_be_attached(timeout=15_000)
    expect(page.locator("#wf-status")).to_have_text("")
    page.wait_for_function("window.waveformApp.state.loaded === true")


def _state(page: Page, expr: str) -> object:
    return page.evaluate(f"window.waveformApp.state.{expr}")


def _lane(page: Page, stem: str = "drums.wav") -> Locator:
    return page.locator(f"canvas.wf-lane[data-stem='{stem}']")


def _click_beat(page: Page, beat: int, *, offset: float = 0.0, stem: str = "drums.wav") -> None:
    lane = _lane(page, stem)
    lane.scroll_into_view_if_needed()
    x = page.evaluate(
        "(i) => window.waveformApp.beatToX(i) - document.getElementById('wf-lanes').scrollLeft",
        beat,
    )
    lane.click(position={"x": float(x) + offset, "y": 42})


def _ruler_drag(page: Page, start_beat: int, end_beat: int) -> None:
    ruler = page.locator("#wf-ruler")
    ruler.scroll_into_view_if_needed()
    box = ruler.bounding_box()
    assert box is not None
    xs = page.evaluate(
        "(b) => b.map((i) => window.waveformApp.beatToX(i)"
        " - document.getElementById('wf-lanes').scrollLeft)",
        [start_beat, end_beat],
    )
    page.mouse.move(box["x"] + xs[0], box["y"] + 10)
    page.mouse.down()
    page.mouse.move(box["x"] + (xs[0] + xs[1]) / 2, box["y"] + 10, steps=4)
    page.mouse.move(box["x"] + xs[1], box["y"] + 10, steps=4)
    page.mouse.up()


def _regions(page: Page, base_url: str, name: str) -> list[dict[str, object]]:
    res = page.request.get(f"{base_url}/projects/{name}/regions")
    assert res.ok
    data: list[dict[str, object]] = res.json()
    return data


def _region_tool_on(page: Page) -> None:
    if page.locator("#wf-region-tool").get_attribute("aria-pressed") != "true":
        page.click("#wf-region-tool")


def _create(page: Page, start: int, end: int) -> None:
    _region_tool_on(page)
    with page.expect_response(
        lambda r: r.request.method == "POST" and r.url.endswith("/regions")
    ) as info:
        _click_beat(page, start)
        _click_beat(page, end)
    assert info.value.ok


def _pixels_drawn(page: Page, stem: str = "drums.wav") -> tuple[int, list[int]]:
    result = page.evaluate(
        """(stem) => {
          const c = document.querySelector(`canvas.wf-lane[data-stem='${stem}']`);
          const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data;
          const bg = [d[0], d[1], d[2]];
          let n = 0;
          for (let i = 0; i < d.length; i += 4) {
            if (d[i] !== bg[0] || d[i + 1] !== bg[1] || d[i + 2] !== bg[2]) n++;
          }
          return [n, bg];
        }""",
        stem,
    )
    return int(result[0]), [int(v) for v in result[1]]


def _bar_label(position: float) -> str:
    whole = int(np.floor(position + 1e-9))
    bar, beat = whole // 4 + 1, whole % 4 + 1
    frac = position - whole
    return f"{bar}.{beat}" if frac < 1e-9 else f"{bar}.{beat}p{frac:.2f}"


def _export_name(
    slug: str,
    stem: str,
    token: str,
    start_beat: float,
    end_beat: float,
    times: npt.NDArray[np.float64],
    rate: int = SR,
    median_bpm: float = 120.0,
) -> str:
    """Expected exported wav name; `times` is the selected source's beat timeline."""
    idx = np.arange(len(times), dtype=np.float64)
    t0 = float(np.interp(start_beat, idx, times))
    t1 = float(np.interp(end_beat, idx, times))
    warped = re.match(r"warped-([\d.]+)bpm$", token)
    bpm = float(warped.group(1)) if warped else median_bpm
    s0, s1 = int(round(t0 * rate)), int(round(t1 * rate))
    parts = (
        slug,
        stem,
        token,
        f"{bpm:.2f}bpm",
        f"bars{_bar_label(start_beat)}-{_bar_label(end_beat)}",
        f"b{start_beat:.3f}-{end_beat:.3f}",
        f"{timecode_token(t0)}-{timecode_token(t1)}",
        f"s{s0}-{s1}",
        f"{(s1 - s0) / rate:.3f}s",
        f"{rate}hz",
    )
    return "__".join(parts) + ".wav"


def _wav_frames(path: Path) -> int:
    return int(sf.info(str(path)).frames)


# ---------------------------------------------------------------------------
# 1. Sidebar
# ---------------------------------------------------------------------------


def test_sidebar_waveforms_locked_then_ready(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-side-locked", analyzed=False)
    page.goto(f"{base_url}/projects/wf-side-locked")
    marker = "#project-sidebar a[data-page=waveforms] [data-state]"
    expect(page.locator(marker)).to_have_attribute("data-state", "locked")
    page.locator("#project-sidebar a[data-page=waveforms]").click()
    page.wait_for_url(f"{base_url}/projects/wf-side-locked/waveforms")
    expect(page.locator("#locked-notice")).to_contain_text("Run Tempo Analyze first.")
    expect(page.locator("#waveform-app")).to_have_count(0)
    expect(page.locator("#project-sidebar a[data-page=waveforms]")).to_have_class(
        re.compile("menu-active")
    )

    _seed_audio_project(root, "wf-side-ready")
    page.goto(f"{base_url}/projects/wf-side-ready")
    expect(page.locator(marker)).to_have_attribute("data-state", "ready")
    page.locator("#project-sidebar a[data-page=waveforms]").click()
    page.wait_for_url(f"{base_url}/projects/wf-side-ready/waveforms")
    expect(page.locator("#waveform-app")).to_be_attached()
    expect(page.locator("#locked-notice")).to_have_count(0)


# ---------------------------------------------------------------------------
# 2. Page load
# ---------------------------------------------------------------------------


def test_page_load_lanes_beats_and_sources(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    proj = _seed_audio_project(root, "wf-load")
    _open(page, base_url, "wf-load")
    expect(page.locator("canvas.wf-lane")).to_have_count(2)
    expect(_lane(page, "drums.wav")).to_be_attached()
    expect(_lane(page, "bass.wav")).to_be_attached()
    assert _state(page, "beats.length") == N_BEATS
    options = page.locator("#wf-source option")
    expect(options).to_have_count(1)
    expect(options.first).to_have_text("Original")

    _seed_warped(proj)
    _open(page, base_url, "wf-load")
    expect(page.locator("#wf-source option")).to_have_text(["Original", "Warped · 120 BPM"])


# ---------------------------------------------------------------------------
# 3. Waveform drawn
# ---------------------------------------------------------------------------


def test_waveform_pixels_drawn_and_survive_theme_change(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-pixels")
    _open(page, base_url, "wf-pixels")
    page.wait_for_function("window.waveformApp.draw() === undefined")
    drawn, bg_dark = _pixels_drawn(page)
    assert drawn > 500, f"only {drawn} non-background pixels"

    page.select_option("#theme-switcher", "light")
    page.wait_for_function(
        """(bg) => {
          const c = document.querySelector('canvas.wf-lane');
          const d = c.getContext('2d').getImageData(0, 0, 1, 1).data;
          return d[0] !== bg[0] || d[1] !== bg[1] || d[2] !== bg[2];
        }""",
        arg=bg_dark,
    )
    drawn_light, bg_light = _pixels_drawn(page)
    assert bg_light != bg_dark
    assert drawn_light > 500


# ---------------------------------------------------------------------------
# 4. Zoom
# ---------------------------------------------------------------------------


def test_zoom_buttons_and_fit(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-zoom")
    _open(page, base_url, "wf-zoom")
    fit_zoom = float(str(_state(page, "zoom")))
    page.click("#wf-zoom-in")
    zoomed = float(str(_state(page, "zoom")))
    assert zoomed > fit_zoom
    page.click("#wf-zoom-in")
    assert float(str(_state(page, "zoom"))) > zoomed
    scroll_width = page.evaluate("document.getElementById('wf-lanes').scrollWidth")
    client_width = page.evaluate("document.getElementById('wf-lanes').clientWidth")
    assert scroll_width > client_width
    page.click("#wf-zoom-out")
    page.click("#wf-zoom-out")
    assert abs(float(str(_state(page, "zoom"))) - fit_zoom) < 0.01 * fit_zoom + 0.01
    page.click("#wf-zoom-in")
    page.click("#wf-fit")
    assert abs(float(str(_state(page, "zoom"))) - fit_zoom) < 0.01 * fit_zoom + 0.01
    assert page.evaluate("document.getElementById('wf-lanes').scrollLeft") == 0


def test_no_page_level_horizontal_scroll_on_phone(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-phone")
    page.set_viewport_size({"width": 375, "height": 800})
    _open(page, base_url, "wf-phone")
    for _ in range(3):
        page.click("#wf-zoom-in")
    doc = "document.documentElement"
    assert page.evaluate(f"{doc}.scrollWidth <= {doc}.clientWidth")
    assert page.evaluate("document.body.scrollWidth <= document.documentElement.clientWidth")
    scroller = page.locator("#wf-lanes")
    box = scroller.bounding_box()
    assert box is not None and box["x"] + box["width"] <= 375 + 1


# ---------------------------------------------------------------------------
# 5. Onsets
# ---------------------------------------------------------------------------


def test_onsets_toggle_requests_and_matches_clicks(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-onsets")
    _open(page, base_url, "wf-onsets")
    with page.expect_response(lambda r: "/waveforms/onsets" in r.url) as info:
        page.check("#wf-onsets-toggle")
    assert info.value.ok
    expect(page.locator("#wf-status")).to_have_text("")

    res = page.request.get(
        f"{base_url}/projects/wf-onsets/waveforms/onsets?source=original&stem=drums.wav"
    )
    assert res.ok
    onsets = np.asarray(res.json()["onsets"], dtype=np.float64)
    assert len(onsets) >= 30
    seeded = _beat_times()
    for beat in (0, 4, 10, 20, 30, 40):
        assert np.min(np.abs(onsets - seeded[beat])) < 0.05, f"no onset near beat {beat}"
    page.wait_for_function("Array.isArray(window.waveformApp.state.onsets['original|drums.wav'])")


# ---------------------------------------------------------------------------
# 6. Region creation
# ---------------------------------------------------------------------------


def test_region_created_by_two_lane_clicks(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-create")
    _open(page, base_url, "wf-create")
    _region_tool_on(page)
    _click_beat(page, 4)
    expect(page.locator("#waveform-app")).to_have_attribute("data-pending", "4")
    expect(page.locator("li[data-region-id]")).to_have_count(0)
    _click_beat(page, 8)
    expect(page.locator("li[data-region-id]")).to_have_count(1)
    expect(page.locator("#waveform-app")).not_to_have_attribute("data-pending", re.compile("."))
    regions = _regions(page, base_url, "wf-create")
    assert [(r["start_beat"], r["end_beat"]) for r in regions] == [(4, 8)]
    expect(page.locator(".region-range")).to_have_text("2.1 – 3.1")


def test_escape_cancels_pending_start(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-escape")
    _open(page, base_url, "wf-escape")
    _region_tool_on(page)
    _click_beat(page, 4)
    expect(page.locator("#waveform-app")).to_have_attribute("data-pending", "4")
    page.keyboard.press("Escape")
    expect(page.locator("#waveform-app")).not_to_have_attribute("data-pending", re.compile("."))
    assert _state(page, "pendingStart") is None
    assert _regions(page, base_url, "wf-escape") == []
    expect(page.locator("li[data-region-id]")).to_have_count(0)
    # a following click starts a fresh pending region rather than closing the old one
    _click_beat(page, 8)
    expect(page.locator("#waveform-app")).to_have_attribute("data-pending", "8")
    assert _regions(page, base_url, "wf-escape") == []


def test_ruler_drag_creates_region(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-drag")
    _open(page, base_url, "wf-drag")
    with page.expect_response(
        lambda r: r.request.method == "POST" and r.url.endswith("/regions")
    ) as info:
        _ruler_drag(page, 12, 16)
    assert info.value.ok
    expect(page.locator("li[data-region-id]")).to_have_count(1)
    regions = _regions(page, base_url, "wf-drag")
    assert [(r["start_beat"], r["end_beat"]) for r in regions] == [(12, 16)]


# ---------------------------------------------------------------------------
# 7. Snapping
# ---------------------------------------------------------------------------


def test_click_off_beat_snaps_to_nearest_beat(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-snap")
    _open(page, base_url, "wf-snap")
    _region_tool_on(page)
    _click_beat(page, 4, offset=3.0)
    expect(page.locator("#waveform-app")).to_have_attribute("data-pending", "4")
    _click_beat(page, 8, offset=-3.0)
    expect(page.locator("li[data-region-id]")).to_have_count(1)
    regions = _regions(page, base_url, "wf-snap")
    assert [(r["start_beat"], r["end_beat"]) for r in regions] == [(4, 8)]


# ---------------------------------------------------------------------------
# 8. Region editing
# ---------------------------------------------------------------------------


def test_region_edit_persists_and_delete(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-edit")
    _open(page, base_url, "wf-edit")
    _create(page, 4, 8)
    item = page.locator("li[data-region-id]")
    expect(item).to_have_count(1)

    with page.expect_response(lambda r: r.request.method == "PUT"):
        item.locator(".region-name").fill("Verse Groove")
        item.locator(".region-name").press("Tab")
    with page.expect_response(lambda r: r.request.method == "PUT"):
        item.locator(".region-loop").check()
    with page.expect_response(lambda r: r.request.method == "PUT"):
        item.locator(".region-stem[value='bass.wav']").check()

    (saved,) = _regions(page, base_url, "wf-edit")
    assert saved["name"] == "Verse Groove"
    assert saved["loop"] is True
    assert saved["stems"] == ["bass.wav"]
    assert (saved["start_beat"], saved["end_beat"]) == (4, 8)

    page.reload()
    expect(page.locator("li[data-region-id]")).to_have_count(1)
    item = page.locator("li[data-region-id]")
    expect(item.locator(".region-name")).to_have_value("Verse Groove")
    expect(item.locator(".region-loop")).to_be_checked()
    expect(item.locator(".region-stem[value='bass.wav']")).to_be_checked()
    expect(item.locator(".region-stem[value='drums.wav']")).not_to_be_checked()

    with page.expect_response(lambda r: r.request.method == "DELETE"):
        item.locator(".region-delete").click()
    expect(page.locator("li[data-region-id]")).to_have_count(0)
    assert _regions(page, base_url, "wf-edit") == []


# ---------------------------------------------------------------------------
# 9. + 10. Export
# ---------------------------------------------------------------------------


def test_export_original(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    proj = _seed_audio_project(root, "wf-export")
    _open(page, base_url, "wf-export")
    _create(page, 4, 8)
    item = page.locator("li[data-region-id]")
    item.locator(".region-name").fill("Verse")
    with page.expect_response(lambda r: r.request.method == "PUT"):
        item.locator(".region-name").press("Tab")
    item.locator(".region-export-source").select_option("original")
    with page.expect_response(lambda r: r.url.endswith("/export")) as info:
        item.locator(".region-export").click()
    assert info.value.ok
    links = item.locator(".region-files a.link-primary")
    expect(links).to_have_count(2)
    names = sorted(links.all_text_contents())
    times = _beat_times()
    assert names == [
        _export_name("verse", stem, "original", 4, 8, times) for stem in ("bass", "drums")
    ]
    assert names[1] == (
        "verse__drums__original__120.00bpm__bars2.1-3.1__b4.000-8.000__"
        "0h00m02s250-0h00m04s350__s49612-95917__2.100s__22050hz.wav"
    )
    expected = int(round((_beat_times()[8] - _beat_times()[4]) * SR))
    for n in names:
        path = proj / "regions" / n
        assert path.is_file()
        assert abs(_wav_frames(path) - expected) <= 1
        assert sf.info(str(path)).samplerate == SR
    href = links.first.get_attribute("href")
    assert href is not None
    res = page.request.get(f"{base_url}{href}")
    assert res.status == 200
    assert res.headers["content-type"] == "audio/wav"
    expect(
        item.locator(".region-files").get_by_role("link", name="View in Outputs")
    ).to_be_visible()


def test_export_warped_follows_warped_timeline(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    proj = _seed_audio_project(root, "wf-export-warped", warped=True)
    _open(page, base_url, "wf-export-warped")
    _create(page, 4, 8)
    item = page.locator("li[data-region-id]")
    item.locator(".region-name").fill("Verse")
    with page.expect_response(lambda r: r.request.method == "PUT"):
        item.locator(".region-name").press("Tab")
    item.locator(".region-export-source").select_option("warped@120")
    with page.expect_response(lambda r: r.url.endswith("/export")) as info:
        item.locator(".region-export").click()
    assert info.value.ok
    links = item.locator(".region-files a.link-primary")
    expect(links).to_have_count(2)
    names = sorted(links.all_text_contents())
    grid = _warped_times(_beat_times())
    assert names == [
        _export_name("verse", stem, "warped-120bpm", 4, 8, grid) for stem in ("bass", "drums")
    ]
    assert names[1] == (
        "verse__drums__warped-120bpm__120.00bpm__bars2.1-3.1__b4.000-8.000__"
        "0h00m02s248-0h00m04s248__s49574-93674__2.000s__22050hz.wav"
    )
    warped_frames = int(round((grid[8] - grid[4]) * SR))
    original_frames = int(round((_beat_times()[8] - _beat_times()[4]) * SR))
    assert abs(warped_frames - original_frames) > 100  # the test data really distinguishes them
    for n in names:
        assert abs(_wav_frames(proj / "regions" / n) - warped_frames) <= 1
    # the clicks must sit at the very start of the extracted warped audio (beat 4 -> t = 0)
    data, _ = sf.read(str(proj / "regions" / names[1]))
    assert np.argmax(np.abs(data[: SR // 4])) < int(0.02 * SR)


# ---------------------------------------------------------------------------
# 11. Outputs page
# ---------------------------------------------------------------------------


def test_outputs_lists_zips_deletes_and_exports_regions(
    page: Page, e2e_server: tuple[str, Path], tmp_path: Path
) -> None:
    base_url, root = e2e_server
    proj = _seed_audio_project(root, "wf-outputs")
    _open(page, base_url, "wf-outputs")
    _create(page, 4, 8)
    item = page.locator("li[data-region-id]")
    with page.expect_response(lambda r: r.url.endswith("/export")):
        item.locator(".region-export").click()
    expect(item.locator(".region-files a.link-primary")).to_have_count(2)
    expect(item.locator(".region-files a.region-manifest")).to_have_count(2)
    produced = sorted(p.name for p in (proj / "regions").glob("*.wav"))
    assert len(produced) == 2
    sidecars = [Path(n).with_suffix(".json").name for n in produced]
    assert sorted(p.name for p in (proj / "regions").glob("*.json")) == sorted(sidecars)

    item.get_by_role("link", name="View in Outputs").click()
    page.wait_for_url(f"{base_url}/projects/wf-outputs/outputs")
    rows = page.locator("#artifacts-regions li[data-artifact]")
    expect(rows).to_have_count(2)
    for name in produced:
        expect(page.locator(f"#artifacts-regions li[data-artifact='{name}']")).to_be_visible()
    expect(page.locator("#artifacts-regions .badge-warning")).to_have_count(0)
    expect(page.locator("text=Region exports (2 file(s))")).to_be_visible()

    href = page.locator("#download-zip").get_attribute("href")
    assert href is not None
    res = page.request.get(f"{base_url}{href}")
    assert res.status == 200
    assert "zip" in res.headers["content-type"]
    with zipfile.ZipFile(io.BytesIO(res.body())) as zf:
        assert sorted(zf.namelist()) == sorted(f"regions/{n}" for n in [*produced, *sidecars])

    dest = tmp_path / "region-dest"
    page.fill("input[name=destination]", str(dest))
    page.click("form[hx-post$='/outputs/export'] button[type=submit]")
    expect(page.locator("#export-result .alert-success")).to_be_visible(timeout=10_000)
    assert sorted(p.name for p in dest.glob("*.wav")) == produced
    assert sorted(p.name for p in dest.glob("*.json")) == sorted(sidecars)

    page.on("dialog", lambda d: d.accept())
    victim = produced[0]
    page.locator(f"li[data-artifact='{victim}'] form button[type=submit]").click()
    page.wait_for_url(f"{base_url}/projects/wf-outputs/outputs")
    expect(page.locator(f"li[data-artifact='{victim}']")).to_have_count(0)
    assert not (proj / "regions" / victim).exists()
    assert not (proj / "regions" / Path(victim).with_suffix(".json").name).exists()
    assert (proj / "regions" / produced[1]).exists()
    assert (proj / "regions" / Path(produced[1]).with_suffix(".json").name).exists()


# ---------------------------------------------------------------------------
# 12. Regions survive a re-render
# ---------------------------------------------------------------------------


def test_regions_survive_source_switch(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-switch", warped=True)
    _open(page, base_url, "wf-switch")
    _create(page, 4, 8)
    _ruler_drag(page, 12, 16)
    expect(page.locator("li[data-region-id]")).to_have_count(2)
    before = json.dumps(_state(page, "regions"), sort_keys=True)
    original_beats = _state(page, "beats")

    page.select_option("#wf-source", "warped@120")
    page.wait_for_function("window.waveformApp.state.source === 'warped@120'")
    expect(page.locator("#wf-status")).to_have_text("")
    assert _state(page, "beats") != original_beats
    assert json.dumps(_state(page, "regions"), sort_keys=True) == before
    expect(page.locator("li[data-region-id]")).to_have_count(2)
    # bands are positioned by beat index on the warped timeline
    x_warped = page.evaluate("window.waveformApp.beatToX(4)")
    assert (
        abs(x_warped - float(str(_state(page, "beats[4]"))) * float(str(_state(page, "zoom")))) < 1
    )

    page.select_option("#wf-source", "original")
    page.wait_for_function("window.waveformApp.state.source === 'original'")
    expect(page.locator("#wf-status")).to_have_text("")
    assert json.dumps(_state(page, "regions"), sort_keys=True) == before
    assert _state(page, "beats") == original_beats
    expect(page.locator("li[data-region-id]")).to_have_count(2)


# ---------------------------------------------------------------------------
# 13. Error paths
# ---------------------------------------------------------------------------


def test_api_error_status_codes(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    _seed_audio_project(root, "wf-err-unanalyzed", analyzed=False)
    _seed_audio_project(root, "wf-err-ok")
    unan = f"{base_url}/projects/wf-err-unanalyzed"
    res = page.request.get(f"{unan}/waveforms/data")
    assert res.status == 409
    assert res.json()["detail"] == "Run Tempo Analyze first."
    res = page.request.post(f"{unan}/regions", data={"start_beat": 1, "end_beat": 2})
    assert res.status == 409

    ok = f"{base_url}/projects/wf-err-ok"
    assert page.request.get(f"{ok}/waveforms/data?source=warped").status == 400
    assert page.request.get(f"{ok}/waveforms/onsets?source=warped&stem=drums.wav").status == 400
    assert page.request.get(f"{ok}/waveforms/onsets?stem=nope.wav").status == 404
    assert page.request.get(f"{base_url}/projects/nope-project/waveforms/data").status == 404
    for bad in ({"start_beat": 8, "end_beat": 4}, {"start_beat": 4, "end_beat": 4}):
        assert page.request.post(f"{ok}/regions", data=bad).status == 422
    assert page.request.post(f"{ok}/regions", data={"start_beat": 0, "end_beat": 41}).status == 422
    assert page.request.post(f"{ok}/regions", data={"start_beat": -1, "end_beat": 3}).status == 422
    res = page.request.post(
        f"{ok}/regions", data={"start_beat": 1, "end_beat": 3, "stems": ["ghost.wav"]}
    )
    assert res.status == 422
    assert page.request.get(f"{ok}/regions-files/missing.wav").status == 404

    created = page.request.post(f"{ok}/regions", data={"start_beat": 0, "end_beat": 40})
    assert created.status == 200
    rid = created.json()["id"]
    res = page.request.post(f"{ok}/regions/{rid}/export", data={"source": "warped", "stems": []})
    assert res.status == 400
    assert page.request.delete(f"{ok}/regions/{rid}").status == 200
    assert page.request.delete(f"{ok}/regions/{rid}").status == 404


def test_page_shows_error_when_warped_files_vanish(
    page: Page, e2e_server: tuple[str, Path]
) -> None:
    base_url, root = e2e_server
    proj = _seed_audio_project(root, "wf-vanish", warped=True)
    _open(page, base_url, "wf-vanish")
    for f in (proj / "warped").glob("*.wav"):
        f.unlink()
    page.evaluate("window.waveformApp.state.source = 'warped'")
    page.evaluate("window.waveformApp.reload()")
    expect(page.locator("#wf-status")).to_contain_text("No warped audio available")
    expect(page.locator("#wf-status")).to_have_class(re.compile("text-error"))
