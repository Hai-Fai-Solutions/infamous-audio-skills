"""Playwright e2e tests for the Regions track below the lanes and the region card grid.

Real synthetic stems and the real backend are used; nothing is mocked.
"""

from __future__ import annotations

import shutil
from collections.abc import Iterator
from pathlib import Path
from typing import TypedDict

import pytest
from playwright.sync_api import Page, expect

from .test_playback import _open_pb, _stop_page
from .test_regions_v2 import _post_region, _region
from .test_waveforms import _regions, _seed_audio_project


class Box(TypedDict):
    x: float
    y: float
    width: float
    height: float


class Rect(TypedDict):
    x: float
    y: float
    w: float
    h: float


TRACK = "#wf-regions-track"
LANES = "#wf-lanes"
BASS = "canvas.wf-lane[data-stem='bass.wav']"


@pytest.fixture(autouse=True)
def _cleanup_projects(e2e_server: tuple[str, Path]) -> Iterator[None]:
    """Leave no projects behind: test_pages' empty-state test runs after this module."""
    yield
    for path in e2e_server[1].glob("rtrk-*"):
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


def _setup(
    page: Page,
    e2e_server: tuple[str, Path],
    name: str,
    spans: list[tuple[float, float]],
) -> list[str]:
    base_url, root = e2e_server
    _seed_audio_project(root, name)
    ids = [str(_post_region(page, base_url, name, a, b)["id"]) for a, b in spans]
    _open_pb(page, base_url, name)
    return ids


OVERLAP = [(4, 8), (6, 10), (12, 14)]


def _box(page: Page, selector: str) -> Box:
    box = page.locator(selector).first.bounding_box()
    assert box is not None
    return Box(x=box["x"], y=box["y"], width=box["width"], height=box["height"])


def _settle_layout(page: Page) -> None:
    """Wait until the lane, the track and its header stop moving (two equal measurements)."""
    previous: list[Box] = []
    for _ in range(100):
        page.wait_for_timeout(50)
        current = [_box(page, sel) for sel in (BASS, TRACK, ".wf-header-regions")]
        if current == previous:
            return
        previous = current
    raise AssertionError("layout did not settle")


def _rect(page: Page, region_id: str) -> Rect:
    rect: Rect = page.evaluate("(id) => window.waveformApp.regionTrackRect(id)", region_id)
    assert rect is not None
    return rect


def _vx(page: Page, pos: float) -> float:
    """Viewport x of a beat position on the track canvas."""
    box = _box(page, TRACK)
    x = page.evaluate(
        "(p) => window.waveformApp.beatToX(p) - document.getElementById('wf-lanes').scrollLeft", pos
    )
    return box["x"] + float(x)


def _track_drag(
    page: Page,
    region_id: str,
    from_pos: float,
    to_pos: float,
    *,
    alt: bool = False,
    finish: bool = True,
) -> None:
    page.locator(TRACK).scroll_into_view_if_needed()
    rect = _rect(page, region_id)
    y = rect["y"] + rect["h"] / 2
    x0 = _vx(page, from_pos)
    x1 = _vx(page, to_pos)
    if alt:
        page.keyboard.down("Alt")
    page.mouse.move(x0, y)
    page.mouse.down()
    page.mouse.move((x0 + x1) / 2, y, steps=4)
    page.mouse.move(x1, y, steps=4)
    if finish:
        page.mouse.up()
        if alt:
            page.keyboard.up("Alt")


def _put(page: Page):  # noqa: ANN202
    return page.expect_response(lambda r: r.request.method == "PUT" and "/regions/" in r.url)


def _rows(page: Page) -> dict[str, int]:
    rows: list[dict[str, object]] = page.evaluate("() => window.waveformApp.state.regionRows")
    return {str(r["id"]): int(str(r["row"])) for r in rows}


def test_track_below_last_lane_with_aligned_header(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    _setup(page, e2e_server, "rtrk-layout", OVERLAP)
    _settle_layout(page)
    lane = _box(page, BASS)
    track = _box(page, TRACK)
    header = _box(page, ".wf-header-regions")
    headers_col = _box(page, "#wf-headers")
    assert track["y"] >= lane["y"] + lane["height"] - 0.5
    assert abs(track["x"] - lane["x"]) <= 1
    assert abs(header["y"] - track["y"]) <= 1.5
    assert abs(header["height"] - track["height"]) <= 1.5
    assert header["x"] >= headers_col["x"] - 0.5
    assert header["x"] + header["width"] <= track["x"] + 0.5
    expect(page.locator(".wf-header-regions")).to_have_text("Regions")
    assert page.locator("#wf-headers .wf-header-regions").count() == 1
    assert errors == []


def test_bars_are_drawn_inside_track_rect(page: Page, e2e_server: tuple[str, Path]) -> None:
    ids = _setup(page, e2e_server, "rtrk-pixels", OVERLAP)
    page.locator(TRACK).scroll_into_view_if_needed()
    page.evaluate("() => window.waveformApp.draw()")
    for rid in ids:
        rect = _rect(page, rid)
        box = _box(page, TRACK)
        differs = page.evaluate(
            """([r, left, top]) => {
              const c = document.getElementById('wf-regions-track');
              const dpr = c.width / c.getBoundingClientRect().width;
              const px = (x, y) => c.getContext('2d')
                .getImageData(Math.round(x * dpr), Math.round(y * dpr), 1, 1).data;
              const bar = px(r.x - left + 4, r.y - top + 3);
              const bg = px(1, 0);
              return [bar[0] - bg[0], bar[1] - bg[1], bar[2] - bg[2]].some((d) => Math.abs(d) > 8);
            }""",
            [rect, box["x"], box["y"]],
        )
        assert differs
        assert rect["h"] == 22
        assert rect["w"] > 20


def test_overlapping_regions_get_different_rows(page: Page, e2e_server: tuple[str, Path]) -> None:
    a, b, c = _setup(page, e2e_server, "rtrk-rows", OVERLAP)
    rows = _rows(page)
    assert rows[a] != rows[b]
    assert rows[c] == 0 and rows[a] == 0
    track = _box(page, TRACK)
    assert abs(track["height"] - (2 * 24 + 6)) <= 0.5
    ra, rb = _rect(page, a), _rect(page, b)
    assert rb["y"] >= ra["y"] + ra["h"] + 2 - 0.5
    assert _rect(page, c)["y"] == ra["y"]


def test_non_overlapping_regions_share_row_zero(page: Page, e2e_server: tuple[str, Path]) -> None:
    a, b = _setup(page, e2e_server, "rtrk-norows", [(2, 4), (8, 12)])
    assert _rows(page) == {a: 0, b: 0}
    assert abs(_box(page, TRACK)["height"] - 30) <= 0.5


def test_empty_track_has_minimum_height(page: Page, e2e_server: tuple[str, Path]) -> None:
    _setup(page, e2e_server, "rtrk-empty", [])
    assert abs(_box(page, TRACK)["height"] - 30) <= 0.5
    assert _rows(page) == {}


def test_track_edge_drag_snaps_and_alt_is_free(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, _ = e2e_server
    a, _b, c = _setup(page, e2e_server, "rtrk-edge", OVERLAP)
    with _put(page) as info:
        _track_drag(page, c, 14, 15.3)
    assert info.value.ok
    page.wait_for_function(
        "(id) => window.waveformApp.state.regions.find((r) => r.id === id).end_beat === 15",
        arg=c,
    )
    region = _region(page, base_url, "rtrk-edge", c)
    assert region["start_beat"] == 12 and region["end_beat"] == 15

    with _put(page):
        _track_drag(page, a, 4, 2.4, alt=True)
    page.wait_for_function(
        "(id) => window.waveformApp.state.regions.find((r) => r.id === id).start_beat !== 4",
        arg=a,
    )
    region = _region(page, base_url, "rtrk-edge", a)
    assert 2.3 < float(str(region["start_beat"])) < 2.5
    assert region["end_beat"] == 8
    assert errors == []


def test_track_body_drag_moves_keeping_length(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, _ = e2e_server
    a, _b, _c = _setup(page, e2e_server, "rtrk-body", OVERLAP)
    with _put(page) as info:
        _track_drag(page, a, 5, 6.3)  # grab 1 beat in, release at 6.3 -> start 5.3 -> snaps to 5
    assert info.value.ok
    page.wait_for_function(
        "(id) => window.waveformApp.state.regions.find((r) => r.id === id).start_beat === 5",
        arg=a,
    )
    region = _region(page, base_url, "rtrk-body", a)
    assert region["start_beat"] == 5 and region["end_beat"] == 9

    with _put(page):
        _track_drag(page, a, 6, 4.35, alt=True)  # free: start = 5 + (4.35 - 6) = 3.35
    page.wait_for_function(
        "(id) => window.waveformApp.state.regions.find((r) => r.id === id).start_beat < 4",
        arg=a,
    )
    region = _region(page, base_url, "rtrk-body", a)
    start, end = float(str(region["start_beat"])), float(str(region["end_beat"]))
    assert 3.2 < start < 3.5 and abs(start - round(start)) > 0.05
    assert abs((end - start) - 4) < 1e-6
    assert errors == []


def test_track_body_drag_clamps_at_start(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    (a,) = _setup(page, e2e_server, "rtrk-clamp", [(2, 6)])
    with _put(page):
        _track_drag(page, a, 4, 0)
    page.wait_for_function(
        "(id) => window.waveformApp.state.regions.find((r) => r.id === id).start_beat === 0",
        arg=a,
    )
    region = _region(page, base_url, "rtrk-clamp", a)
    assert region["start_beat"] == 0 and region["end_beat"] == 4


def test_escape_cancels_track_drag_without_put(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    a, _b, _c = _setup(page, e2e_server, "rtrk-esc", OVERLAP)
    puts: list[str] = []
    page.on(
        "request",
        lambda r: puts.append(r.url) if r.method == "PUT" and "/regions/" in r.url else None,
    )
    _track_drag(page, a, 5, 7.4, finish=False)
    assert page.evaluate("() => window.waveformApp.state.edgeDrag !== null")
    page.keyboard.press("Escape")
    page.mouse.up()
    page.wait_for_timeout(300)
    assert puts == []
    assert page.evaluate("() => window.waveformApp.state.edgeDrag") is None
    region = _region(page, base_url, "rtrk-esc", a)
    assert region["start_beat"] == 4 and region["end_beat"] == 8


def test_failed_track_put_reverts(page: Page, e2e_server: tuple[str, Path]) -> None:
    a, _b, _c = _setup(page, e2e_server, "rtrk-revert", OVERLAP)
    page.route(
        "**/regions/*",
        lambda route: (
            route.fulfill(status=500, json={"detail": "boom"})
            if route.request.method == "PUT"
            else route.continue_()
        ),
    )
    with _put(page):
        _track_drag(page, a, 5, 6)
    expect(page.locator("#wf-status")).to_contain_text("boom")
    reg = page.evaluate("(id) => window.waveformApp.state.regions.find((r) => r.id === id)", a)
    assert reg["start_beat"] == 4 and reg["end_beat"] == 8
    assert page.evaluate("() => window.waveformApp.state.edgeDrag") is None


def test_click_bar_selects_and_highlights_card(page: Page, e2e_server: tuple[str, Path]) -> None:
    _a, b, c = _setup(page, e2e_server, "rtrk-select", OVERLAP)
    page.locator(TRACK).scroll_into_view_if_needed()
    rect = _rect(page, c)
    page.mouse.click(rect["x"] + rect["w"] / 2, rect["y"] + rect["h"] / 2)
    assert page.evaluate("() => window.waveformApp.state.selectedId") == c
    card = page.locator(f"li[data-region-id='{c}']")
    expect(card).to_have_attribute("data-selected", "true")
    expect(card).to_be_in_viewport()
    assert page.locator("#region-list li[data-selected='true']").count() == 1
    # A plain click on a bar does not move the locator.
    assert page.evaluate("() => window.waveformApp.state.locator") == 0
    rect = _rect(page, b)
    page.mouse.click(rect["x"] + rect["w"] / 2, rect["y"] + rect["h"] / 2)
    assert page.evaluate("() => window.waveformApp.state.selectedId") == b


def test_click_empty_track_sets_locator(page: Page, e2e_server: tuple[str, Path]) -> None:
    _setup(page, e2e_server, "rtrk-locator", OVERLAP)
    page.locator(TRACK).scroll_into_view_if_needed()
    box = _box(page, TRACK)
    page.mouse.click(_vx(page, 20), box["y"] + 10)
    page.wait_for_function("window.waveformApp.state.locator === 20")


def test_double_click_bar_plays_region(page: Page, e2e_server: tuple[str, Path]) -> None:
    _a, _b, c = _setup(page, e2e_server, "rtrk-play", OVERLAP)
    page.locator(TRACK).scroll_into_view_if_needed()
    rect = _rect(page, c)
    page.mouse.dblclick(rect["x"] + rect["w"] / 2, rect["y"] + rect["h"] / 2)
    page.wait_for_function("window.waveformApp.state.regionPlay !== null", timeout=15_000)
    assert page.evaluate("() => window.waveformApp.state.regionPlay.id") == c
    _stop_page(page)


def test_cursor_feedback_on_bars(page: Page, e2e_server: tuple[str, Path]) -> None:
    a, _b, _c = _setup(page, e2e_server, "rtrk-cursor", OVERLAP)
    page.locator(TRACK).scroll_into_view_if_needed()
    rect = _rect(page, a)
    y = rect["y"] + rect["h"] / 2
    cursor = "() => document.getElementById('wf-regions-track').style.cursor"
    page.mouse.move(rect["x"] + 1, y)
    assert page.evaluate(cursor) == "ew-resize"
    page.mouse.move(rect["x"] + rect["w"] / 2, y)
    assert page.evaluate(cursor) == "grab"
    page.mouse.move(_vx(page, 30), y)
    assert page.evaluate(cursor) == "pointer"


@pytest.mark.parametrize(("width", "columns"), [(375, 1), (800, 2), (1280, 3), (1920, 3)])
def test_region_list_below_lanes_as_grid(
    page: Page, e2e_server: tuple[str, Path], width: int, columns: int
) -> None:
    page.set_viewport_size({"width": width, "height": 900})
    _setup(page, e2e_server, f"rtrk-grid-{width}", [*OVERLAP, (16, 18)])
    wrap = _box(page, ".wf-lanes-wrap")
    lst = _box(page, "#region-list")
    assert lst["y"] >= wrap["y"] + wrap["height"] - 0.5
    cols = page.evaluate(
        "() => getComputedStyle(document.getElementById('region-list'))"
        ".gridTemplateColumns.split(' ').length"
    )
    assert cols == columns
    first = _box(page, "#region-list li")
    assert first["x"] >= 0 and first["x"] + first["width"] <= width + 0.5
    scroll_w = page.evaluate("() => document.documentElement.scrollWidth")
    assert scroll_w <= width
    panel = _box(page, "#region-panel")
    assert panel["width"] >= wrap["width"] - 1


def test_tint_checkbox_toggles_and_persists(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, _ = e2e_server
    _setup(page, e2e_server, "rtrk-tint", OVERLAP)
    box = page.locator("#wf-region-tint")
    expect(box).to_be_checked()
    assert page.evaluate("() => window.waveformApp.state.tint") is True
    box.uncheck()
    assert page.evaluate("() => window.waveformApp.state.tint") is False
    assert page.evaluate("() => localStorage.getItem('ia-wf-tint:rtrk-tint')") == "0"
    page.reload()
    page.wait_for_function("window.waveformApp.state.loaded === true")
    expect(page.locator("#wf-region-tint")).not_to_be_checked()
    page.locator("#wf-region-tint").check()
    assert page.evaluate("() => localStorage.getItem('ia-wf-tint:rtrk-tint')") == "1"
    assert base_url


def test_tint_changes_lane_pixels(page: Page, e2e_server: tuple[str, Path]) -> None:
    _setup(page, e2e_server, "rtrk-tintpx", [(4, 8)])
    sample = """() => {
      const c = document.querySelector("canvas.wf-lane[data-stem='bass.wav']");
      const k = c.width / c.getBoundingClientRect().width;
      const x = Math.round(window.waveformApp.beatToX(6) * k);
      const d = c.getContext('2d').getImageData(x + 3, 4, 1, 1).data;
      return [d[0], d[1], d[2]];
    }"""
    page.evaluate("() => window.waveformApp.draw()")
    on = page.evaluate(sample)
    page.locator("#wf-region-tint").uncheck()
    page.evaluate("() => window.waveformApp.draw()")
    off = page.evaluate(sample)
    assert on != off


def test_regions_session_has_no_errors(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, _ = e2e_server
    a, _b, _c = _setup(page, e2e_server, "rtrk-noerr", OVERLAP)
    _track_drag(page, a, 5, 6)
    page.wait_for_function(
        "(id) => window.waveformApp.state.regions.find((r) => r.id === id).start_beat === 5",
        arg=a,
    )
    page.locator("#wf-region-tint").uncheck()
    page.set_viewport_size({"width": 375, "height": 800})
    page.wait_for_timeout(200)
    assert len(_regions(page, base_url, "rtrk-noerr")) == 3
    assert errors == []
