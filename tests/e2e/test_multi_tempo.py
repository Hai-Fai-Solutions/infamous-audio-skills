"""Playwright e2e tests for several warped tempos in one project.

Real synthetic audio and the real backend: warped files for two tempos are seeded (drums at 100
and 120 BPM, bass at 120 BPM only, plus one stray file whose stem is unknown).  Nothing in the
waveform / onset / export pipeline is mocked; only the Stretch test patches the warp use case.
"""

from __future__ import annotations

import io
import json
import os
import re
import shutil
import time
import zipfile
from collections.abc import Iterator
from pathlib import Path
from unittest.mock import MagicMock, patch

import numpy as np
import numpy.typing as npt
import pytest
import soundfile as sf
from playwright.sync_api import Page, expect

from infamous_audio.domain.beats import smooth_beats
from infamous_audio.domain.regions import timecode_token

from .conftest import _fake_warp_result
from .region_download import download_region
from .test_regions_v2 import _expected_readout, _post_region, _region
from .test_waveforms import (
    N_BEATS,
    SR,
    _beat_times,
    _export_name,
    _open,
    _regions,
    _seed_audio_project,
    _state,
)

DURATION = {100: 25.0, 120: 21.0}
START, END = 4, 8
LABELS = ["Original", "Warped · 100 BPM", "Warped · 120 BPM"]
IDS = ["original", "warped@100", "warped@120"]


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


@pytest.fixture(autouse=True)
def _cleanup_projects(e2e_server: tuple[str, Path]) -> Iterator[None]:
    """Leave no projects behind: test_pages' empty-state test runs right after this module."""
    yield
    for path in e2e_server[1].glob("mt-*"):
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


def _smooth0() -> float:
    return float(smooth_beats(_beat_times())[0])


def _grid(bpm: int) -> npt.NDArray[np.float64]:
    grid: npt.NDArray[np.float64] = _smooth0() + np.arange(N_BEATS, dtype=np.float64) * 60 / bpm
    return grid


def _clicks(times: npt.NDArray[np.float64], freq: float, length: float, seconds: float) -> object:
    total = int(seconds * SR)
    samples = np.zeros(total, dtype=np.float64)
    burst_t = np.arange(int(length * SR)) / SR
    burst = 0.9 * np.sin(2 * np.pi * freq * burst_t) * np.exp(-burst_t / (length / 4))
    for t in times:
        start = int(round(float(t) * SR))
        end = min(total, start + len(burst))
        if start < end:
            samples[start:end] += burst[: end - start]
    return samples.astype(np.float32)


def _seed_two_tempos(root: Path, name: str) -> Path:
    proj = _seed_audio_project(root, name)
    warped = proj / "warped"
    warped.mkdir(exist_ok=True)
    for stem, bpm, freq, length in (
        ("drums", 120, 3000.0, 0.04),
        ("bass", 120, 80.0, 0.12),
        ("drums", 100, 3000.0, 0.04),
        ("other", 120, 1000.0, 0.05),
    ):
        data = _clicks(_grid(bpm), freq, length, DURATION[bpm])
        sf.write(str(warped / f"{stem}_{bpm}bpm.wav"), data, SR)
    return proj


def _data(page: Page, base_url: str, name: str, source: str) -> dict[str, object]:
    res = page.request.get(f"{base_url}/projects/{name}/waveforms/data?source={source}")
    assert res.ok, res.text()
    data: dict[str, object] = res.json()
    return data


def _switch(page: Page, source: str) -> None:
    page.select_option("#wf-source", source)
    page.wait_for_function(
        "(s) => window.waveformApp.state.source === s && window.waveformApp.state.lanes.length > 0",
        arg=source,
    )
    expect(page.locator("#wf-status")).to_have_text("")


def _lane_stems(page: Page) -> list[str]:
    stems = page.evaluate("() => window.waveformApp.state.lanes.map((l) => l.stem)")
    assert isinstance(stems, list)
    return sorted(str(s) for s in stems)


def _export(page: Page, item_id: str, source: str) -> list[str]:
    item = page.locator(f"li[data-region-id='{item_id}']")
    response = download_region(page, item, source=source)
    assert response.ok
    body = response.json()
    return sorted(str(f["name"]) for f in body["files"])


def _manifest(path: Path) -> dict[str, object]:
    data: dict[str, object] = json.loads(path.read_text())
    return data


# ---------------------------------------------------------------------------
# 1. Sources, lanes, grids
# ---------------------------------------------------------------------------


def test_source_select_lanes_and_grids(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "mt-sources"
    _seed_two_tempos(root, name)
    _open(page, base_url, name)

    options = page.locator("#wf-source option")
    assert options.evaluate_all("(els) => els.map((e) => e.value)") == IDS
    assert [t.strip() for t in options.all_text_contents()] == LABELS
    expect(page.locator("span#wf-source-label")).to_have_text("Original")
    assert _state(page, "sourceOptions.length") == 3

    for source, label in zip(IDS[1:], LABELS[1:], strict=True):
        _switch(page, source)
        expect(page.locator("span#wf-source-label")).to_have_text(label)
    # last switched: warped@120 has drums + bass, the stray file is ignored
    assert _lane_stems(page) == ["bass.wav", "drums.wav"]
    _switch(page, "warped@100")
    assert _lane_stems(page) == ["drums.wav"]
    assert page.locator("canvas.wf-lane").count() == 1

    original = _data(page, base_url, name, "original")
    assert original["source"] == "original"
    assert original["available_sources"] == IDS
    expected_options = [
        {"id": "original", "label": "Original", "kind": "original", "bpm": None},
        {"id": "warped@100", "label": "Warped · 100 BPM", "kind": "warped", "bpm": 100},
        {"id": "warped@120", "label": "Warped · 120 BPM", "kind": "warped", "bpm": 120},
    ]
    assert original["source_options"] == expected_options

    for bpm, stems in ((100, ["drums.wav"]), (120, ["bass.wav", "drums.wav"])):
        data = _data(page, base_url, name, f"warped@{bpm}")
        assert data["source"] == f"warped@{bpm}" and data["bpm"] == bpm
        assert data["available_sources"] == IDS
        lanes = data["lanes"]
        assert isinstance(lanes, list)
        assert sorted(str(lane["stem"]) for lane in lanes) == stems
        assert all("other" not in str(lane["file"]) for lane in lanes)
        assert abs(float(str(data["duration"])) - DURATION[bpm]) < 0.05
        beats = data["beats"]
        assert isinstance(beats, list) and len(beats) == N_BEATS
        grid = _grid(bpm)
        assert max(abs(float(b) - g) for b, g in zip(beats, grid, strict=True)) < 1e-6
    assert errors == []


# ---------------------------------------------------------------------------
# 2. Switching keeps regions / locator, readouts follow the tempo, caches separate
# ---------------------------------------------------------------------------


def test_switch_keeps_state_and_readouts_follow_tempo(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "mt-switch"
    proj = _seed_two_tempos(root, name)
    region_id = str(_post_region(page, base_url, name, START, END, name="Verse")["id"])
    _open(page, base_url, name)
    item = page.locator(f"li[data-region-id='{region_id}']")

    api = _region(page, base_url, name, region_id)
    timeline = api["timeline"]
    assert isinstance(timeline, list)
    assert {str(t["source"]) for t in timeline} == set(IDS)

    page.evaluate("() => window.waveformApp.setLocator(5)")
    page.click("#wf-play")
    page.wait_for_function("window.waveformApp.state.playing === true", timeout=15_000)

    for bpm in (120, 100, 120):
        _switch(page, f"warped@{bpm}")
        assert _state(page, "playing") is False
        assert page.evaluate("() => WaveformPlayer.anyPlaying()") is False
        assert _state(page, "locator") == 5
        assert [r["id"] for r in _regions(page, base_url, name)] == [region_id]
        assert _state(page, "regions.length") == 1
        tc, smp, _ = _expected_readout(_grid(bpm), START, END, SR)
        expect(item.locator(".region-timecode")).to_have_text(tc)
        expect(item.locator(".region-samples")).to_have_text(smp)
        t0 = _smooth0() + START * 60 / bpm
        entry = next(t for t in timeline if t["source"] == f"warped@{bpm}")
        assert abs(float(str(entry["start_seconds"])) - t0) < 1e-6
        assert abs(float(str(entry["end_seconds"])) - (_smooth0() + END * 60 / bpm)) < 1e-6
        assert entry["bpm"] == bpm
        if bpm == 120:
            page.click("#wf-play")
            page.wait_for_function("window.waveformApp.state.playing === true", timeout=15_000)
    page.evaluate("() => WaveformPlayer.stopAll()")

    # audio urls name the tempo and serve that tempo's file
    for bpm in (100, 120):
        data = _data(page, base_url, name, f"warped@{bpm}")
        lanes = data["lanes"]
        assert isinstance(lanes, list)
        drums = next(lane for lane in lanes if lane["stem"] == "drums.wav")
        assert f"source=warped%40{bpm}" in str(drums["audio_url"])
        assert str(drums["file"]) == f"drums_{bpm}bpm.wav"
        res = page.request.get(f"{base_url}{drums['audio_url']}")
        assert res.status == 200
        info = sf.info(io.BytesIO(res.body()))
        assert abs(info.frames / info.samplerate - DURATION[bpm]) < 0.1

    # onsets come from the selected tempo's file
    onsets = {}
    for bpm in (100, 120):
        res = page.request.get(
            f"{base_url}/projects/{name}/waveforms/onsets?source=warped@{bpm}&stem=drums.wav"
        )
        assert res.ok, res.text()
        onsets[bpm] = [float(o) for o in res.json()["onsets"]]
    for bpm, times in onsets.items():
        grid = _grid(bpm)
        inside = grid[grid < DURATION[bpm] - 0.2]
        assert len(times) >= len(inside) - 2
        assert max(float(np.min(np.abs(grid - t))) for t in times) < 0.05
    # the 100 BPM onsets are NOT on the 120 BPM grid (they would be if the wrong file were used)
    late = [t for t in onsets[100] if t > 5.0]
    assert max(float(np.min(np.abs(_grid(120) - t))) for t in late) > 0.1

    # caches are separate per tempo
    cache_names = sorted(p.name for p in (proj / "cache").rglob("*") if p.is_file())
    for token, file in (
        ("warped-100bpm", "drums_100bpm.wav"),
        ("warped-120bpm", "drums_120bpm.wav"),
        ("warped-120bpm", "bass_120bpm.wav"),
    ):
        assert f"{token}__{file}.json" in cache_names, cache_names
    assert not any(n.startswith("warped-100bpm__") and "120" in n for n in cache_names)
    assert not any(n.startswith("warped-120bpm__") and "100bpm" in n for n in cache_names)
    assert errors == []


# ---------------------------------------------------------------------------
# 3. localStorage restore
# ---------------------------------------------------------------------------


def test_remembered_source_restored_and_falls_back(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "mt-remember"
    proj = _seed_two_tempos(root, name)
    _open(page, base_url, name)
    _switch(page, "warped@100")
    assert page.evaluate(f"() => localStorage.getItem('ia-wf-source:{name}')") == "warped@100"

    page.reload()
    page.wait_for_function("window.waveformApp.state.loaded === true")
    assert _state(page, "source") == "warped@100"
    assert page.locator("#wf-source").input_value() == "warped@100"
    expect(page.locator("span#wf-source-label")).to_have_text("Warped · 100 BPM")
    assert _lane_stems(page) == ["drums.wav"]

    (proj / "warped" / "drums_100bpm.wav").unlink()
    page.reload()
    page.wait_for_function("window.waveformApp.state.loaded === true")
    assert _state(page, "source") == "original"
    assert page.locator("#wf-source").input_value() == "original"
    assert [
        o for o in page.locator("#wf-source option").evaluate_all("(e) => e.map((x) => x.value)")
    ] == ["original", "warped@120"]
    expect(page.locator("#wf-status")).to_have_text("")
    assert _lane_stems(page) == ["bass.wav", "drums.wav"]
    # the only tolerated noise: the browser logging the one rejected data request
    assert [e for e in errors if "Failed to load resource" not in e] == []
    assert len(errors) <= 1


# ---------------------------------------------------------------------------
# 4. Legacy "warped" id and invalid ids
# ---------------------------------------------------------------------------


def test_legacy_warped_id_and_errors(page: Page, e2e_server: tuple[str, Path]) -> None:
    base_url, root = e2e_server
    name = "mt-legacy"
    proj = _seed_two_tempos(root, name)
    now = time.time()

    def touch(bpm: int, when: float) -> None:
        for f in (proj / "warped").glob(f"*_{bpm}bpm.wav"):
            os.utime(f, (when, when))

    touch(120, now - 100)
    touch(100, now)
    assert _data(page, base_url, name, "warped")["source"] == "warped@100"
    touch(100, now - 200)
    touch(120, now)
    legacy = _data(page, base_url, name, "warped")
    assert legacy["source"] == "warped@120" and legacy["bpm"] == 120

    base = f"{base_url}/projects/{name}/waveforms/data"
    assert page.request.get(f"{base}?source=nonsense").status == 422
    assert page.request.get(f"{base}?source=warped@abc").status == 422
    assert page.request.get(f"{base}?source=warped@999").status == 400
    assert page.request.get(f"{base}?source=original").status == 200


# ---------------------------------------------------------------------------
# 5. Export at each source
# ---------------------------------------------------------------------------

NAME_RE = re.compile(
    r"^(?P<slug>[^_]+)__(?P<stem>[a-z]+)__(?P<token>original|warped-\d+bpm)"
    r"__(?P<tempo>\d+\.\d{2})bpm__bars(?P<a>\d+\.\d(?:p0\.\d{2})?)-(?P<z>\d+\.\d(?:p0\.\d{2})?)"
    r"__b(?P<b0>\d+\.\d{3})-(?P<b1>\d+\.\d{3})"
    r"__(?P<t0>\dh\d{2}m\d{2}s\d{3})-(?P<t1>\dh\d{2}m\d{2}s\d{3})"
    r"__s(?P<s0>\d+)-(?P<s1>\d+)__(?P<dur>\d+\.\d{3})s__(?P<hz>\d+)hz\.wav$"
)


def test_export_names_and_manifests_per_source(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "mt-export"
    proj = _seed_two_tempos(root, name)
    region_id = str(_post_region(page, base_url, name, START, END, name="Verse")["id"])
    _open(page, base_url, name)
    regions_dir = proj / "regions"

    plan = (
        ("original", "original", None, ["bass", "drums"], _beat_times()),
        ("warped@100", "warped-100bpm", 100, ["drums"], _grid(100)),
        ("warped@120", "warped-120bpm", 120, ["bass", "drums"], _grid(120)),
    )
    produced: dict[str, list[str]] = {}
    for source, token, bpm, stems, times in plan:
        names = _export(page, region_id, source)
        expected = [_export_name("verse", s, token, START, END, times) for s in stems]
        assert names == expected
        produced[source] = names
        t0 = float(np.interp(START, np.arange(N_BEATS), times))
        t1 = float(np.interp(END, np.arange(N_BEATS), times))
        for stem, wav_name in zip(stems, names, strict=True):
            match = NAME_RE.match(wav_name)
            assert match is not None, wav_name
            assert match["stem"] == stem and match["token"] == token
            assert float(match["b0"]) == START and float(match["b1"]) == END
            assert match["t0"] == timecode_token(t0) and match["t1"] == timecode_token(t1)
            assert match["hz"] == str(SR) == "22050"
            assert float(match["tempo"]) == (120.0 if bpm is None else float(bpm))
            assert match["a"] == "2.1" and match["z"] == "3.1"
            assert abs(int(match["s0"]) - round(t0 * SR)) <= 1
            assert abs(int(match["s1"]) - round(t1 * SR)) <= 1
            dur = (int(match["s1"]) - int(match["s0"])) / SR
            assert float(match["dur"]) == float(f"{dur:.3f}")
            wav = regions_dir / wav_name
            sidecar = wav.with_suffix(".json")
            assert wav.is_file() and sidecar.is_file()
            assert sidecar.name == wav_name[: -len(".wav")] + ".json"
            m = _manifest(sidecar)
            assert m["source"] == source and m["source_token"] == token
            assert m["filename"] == wav_name and m["file"] == wav_name
            assert m["stem"] == f"{stem}.wav" and m["sample_rate"] == SR
            if bpm is None:
                assert m["bpm"] == 120
            else:
                assert m["bpm"] == bpm
            assert abs(float(str(m["start_seconds"])) - t0) < 1e-6
            assert abs(float(str(m["end_seconds"])) - t1) < 1e-6
            first, last = int(str(m["start_sample"])), int(str(m["end_sample"]))
            assert abs(first - round(t0 * SR)) <= 1 and abs(last - round(t1 * SR)) <= 1
            assert abs(int(sf.info(str(wav)).frames) - (last - first)) <= 1
            assert sf.info(str(wav)).samplerate == SR

    # the three exports name three different timelines
    assert len({n.split("__")[3] + n.split("__")[6] for v in produced.values() for n in v}) >= 3
    assert len(list(regions_dir.glob("*.wav"))) == 5
    assert len(list(regions_dir.glob("*.json"))) == 5

    # re-export of the unchanged region overwrites: same names, still one pair
    before = {p.name: p.stat().st_mtime_ns for p in regions_dir.iterdir()}
    again = _export(page, region_id, "warped@120")
    assert again == produced["warped@120"]
    after = {p.name: p.stat().st_mtime_ns for p in regions_dir.iterdir()}
    assert set(after) == set(before)
    assert sorted(p.name for p in regions_dir.glob("*__warped-120bpm__*.wav")) == again

    # moving the region creates a NEW pair; the old files stay
    with page.expect_response(lambda r: r.request.method == "PUT"):
        page.evaluate(
            "(id) => window.waveformApp.updateRegion(id, {start_beat: 4.5, end_beat: 8})",
            region_id,
        )
    moved = _export(page, region_id, "warped@120")
    assert moved == [
        _export_name("verse", s, "warped-120bpm", 4.5, 8, _grid(120)) for s in ("bass", "drums")
    ]
    assert not set(moved) & set(again)
    for old in again:
        assert (regions_dir / old).is_file()
        assert (regions_dir / old).with_suffix(".json").is_file()
    for new in moved:
        assert (regions_dir / new).is_file() and (regions_dir / new).with_suffix(".json").is_file()
    assert len(list(regions_dir.glob("*.wav"))) == 7
    assert len(list(regions_dir.glob("*.json"))) == 7
    assert errors == []


# ---------------------------------------------------------------------------
# 6. Tempo page tree
# ---------------------------------------------------------------------------


def test_tempo_tree_delete_and_stretch_refresh(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "mt-tree"
    proj = _seed_two_tempos(root, name)
    page.goto(f"{base_url}/projects/{name}/tempo")

    groups = page.locator("#artifacts-tempo details.artifact-tempo")
    expect(groups).to_have_count(2)
    assert [g.strip() for g in groups.locator(".artifact-group-label").all_text_contents()] == [
        "100 BPM",
        "120 BPM",
    ]
    # the stray file is grouped by its bpm suffix, so it lives in "120 BPM"
    expect(groups.nth(0).locator("li[data-artifact]")).to_have_count(1)
    expect(groups.nth(1).locator("li[data-artifact]")).to_have_count(3)
    expect(groups.nth(0).locator("summary")).to_contain_text("1 file")
    expect(groups.nth(1).locator("summary")).to_contain_text("3 files")
    on_disk = sorted(p.name for p in (proj / "warped").glob("*.wav"))
    assert len(on_disk) == 4
    for wav in on_disk:
        row = page.locator(f"#artifacts-tempo li[data-artifact='{wav}']")
        expect(row).to_have_count(1)
        expect(row.locator("form[action$='/delete'] button[type=submit]")).to_have_count(1)
        expect(row.locator("a", has_text="Download")).to_have_count(1)
    expect(page.locator("#artifacts-tempo li[data-artifact]")).to_have_count(4)
    expect(groups.nth(1).locator("li[data-artifact='other_120bpm.wav']")).to_have_count(1)

    # a row's viewer fetches its peaks lazily, once the row scrolls into view; do that first so the
    # fetch settles instead of landing after the delete
    page.locator("li[data-artifact='bass_120bpm.wav']").scroll_into_view_if_needed()
    page.wait_for_load_state("networkidle")
    page.on("dialog", lambda d: d.accept())
    page.locator("li[data-artifact='bass_120bpm.wav'] form button[type=submit]").click()
    page.wait_for_url(f"{base_url}/projects/{name}/tempo")
    expect(page.locator("li[data-artifact='bass_120bpm.wav']")).to_have_count(0)
    assert not (proj / "warped" / "bass_120bpm.wav").exists()
    expect(
        page.locator("#artifacts-tempo details.artifact-tempo").nth(1).locator("summary")
    ).to_contain_text("2 files")
    expect(page.locator("#artifacts-tempo li[data-artifact]")).to_have_count(3)

    # a real Stretch through the UI (warp use case patched) refreshes the tree out of band
    def fake_warp(**kwargs: object) -> MagicMock:
        out = Path(str(kwargs["output_dir"])) / "drums_90bpm.wav"
        sf.write(str(out), np.zeros(SR, dtype=np.float32), SR)
        result = _fake_warp_result()
        result.target_bpm = 90.0
        result.outputs = [out]
        return result

    from infamous_audio.ui import container as ui_container

    warp_mock = MagicMock()
    warp_mock.return_value.execute.side_effect = fake_warp
    page.evaluate("() => { window.__no_reload = true; }")
    with patch.object(ui_container, "warp_take", warp_mock):
        page.fill("form[hx-post$='/tempo/stretch'] input[name=bpm]", "90")
        page.click("form[hx-post$='/tempo/stretch'] button[type=submit]")
        expect(page.locator("#stretch-result")).to_contain_text("1 file(s) written", timeout=10_000)
    assert page.evaluate("() => window.__no_reload === true") is True
    groups = page.locator("#artifacts-tempo details.artifact-tempo")
    expect(groups).to_have_count(3)
    assert [g.strip() for g in groups.locator(".artifact-group-label").all_text_contents()] == [
        "90 BPM",
        "100 BPM",
        "120 BPM",
    ]
    expect(groups.nth(0).locator("li[data-artifact='drums_90bpm.wav']")).to_have_count(1)
    assert errors == []


# ---------------------------------------------------------------------------
# 7. Outputs page tree, zip, copy
# ---------------------------------------------------------------------------


def test_outputs_tree_zip_and_copy(
    page: Page, e2e_server: tuple[str, Path], tmp_path: Path, errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "mt-outputs"
    proj = _seed_two_tempos(root, name)
    region_id = str(_post_region(page, base_url, name, START, END, name="Verse")["id"])
    exported: dict[str, list[str]] = {}
    for source in IDS:
        res = page.request.post(
            f"{base_url}/projects/{name}/regions/{region_id}/export", data={"source": source}
        )
        assert res.ok, res.text()
        exported[source] = sorted(str(f["name"]) for f in res.json()["files"])
    assert [len(exported[s]) for s in IDS] == [2, 1, 2]
    all_regions = sorted(n for names in exported.values() for n in names)

    page.goto(f"{base_url}/projects/{name}/outputs")
    expect(page.locator("text=Warped stems (4 file(s))")).to_be_visible()
    expect(page.locator("text=Region exports (5 file(s))")).to_be_visible()

    tempo = page.locator("#artifacts-tempo details.artifact-tempo")
    expect(tempo).to_have_count(2)
    expect(tempo.nth(0).locator("summary")).to_contain_text("100 BPM")
    expect(tempo.nth(0).locator("summary")).to_contain_text("1 file")
    expect(tempo.nth(1).locator("summary")).to_contain_text("120 BPM")
    expect(tempo.nth(1).locator("summary")).to_contain_text("3 files")

    region = page.locator("#artifacts-regions details.artifact-region")
    expect(region).to_have_count(1)
    expect(region.locator("> summary")).to_contain_text("verse")
    expect(region.locator("> summary")).to_contain_text("5 files")
    sources = region.locator("details.artifact-source")
    expect(sources).to_have_count(3)
    assert [s.get_attribute("data-source") for s in sources.all()] == [
        "original",
        "warped-100bpm",
        "warped-120bpm",
    ]
    assert [s.strip() for s in sources.locator(".artifact-group-label").all_text_contents()] == (
        LABELS
    )
    for source_id, group in zip(IDS, sources.all(), strict=True):
        rows = group.locator("li[data-artifact]")
        expect(rows).to_have_count(len(exported[source_id]))
        assert (
            sorted(rows.evaluate_all("(e) => e.map((x) => x.dataset.artifact)"))
            == exported[source_id]
        )
    expect(page.locator("#artifacts-regions li[data-artifact]")).to_have_count(5)
    expect(page.locator("#artifacts-regions li[data-artifact$='.json']")).to_have_count(0)

    href = page.locator("#download-zip").get_attribute("href")
    assert href is not None
    res = page.request.get(f"{base_url}{href}")
    assert res.status == 200
    warped_files = sorted(p.name for p in (proj / "warped").glob("*.wav"))
    with zipfile.ZipFile(io.BytesIO(res.body())) as zf:
        names = zf.namelist()
        assert sorted(n for n in names if n.startswith("warped/")) == sorted(
            f"warped/{n}" for n in warped_files
        )
        sidecars = [Path(n).with_suffix(".json").name for n in all_regions]
        assert sorted(n for n in names if n.startswith("regions/")) == sorted(
            f"regions/{n}" for n in [*all_regions, *sidecars]
        )

    dest = tmp_path / "mt-dest"
    page.fill("input[name=destination]", str(dest))
    page.click("form[hx-post$='/outputs/export'] button[type=submit]")
    expect(page.locator("#export-result .alert-success")).to_be_visible(timeout=10_000)
    copied = sorted(p.name for p in dest.rglob("*") if p.is_file())
    assert copied == sorted([*warped_files, *all_regions, *sidecars])
    assert errors == []


def test_outputs_download_all_buttons_live_on_collapsed_headers(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = "mt-header-buttons"
    _seed_two_tempos(root, name)
    region_id = str(_post_region(page, base_url, name, START, END, name="Verse")["id"])
    for source in IDS:
        res = page.request.post(
            f"{base_url}/projects/{name}/regions/{region_id}/export", data={"source": source}
        )
        assert res.ok, res.text()

    page.goto(f"{base_url}/projects/{name}/outputs")
    groups = page.locator("details.artifact-group")
    expect(groups).not_to_have_count(0)
    # Collapse innermost groups first so the outer summaries stay put.
    for group in reversed(groups.all()):
        group.locator("> summary .artifact-group-label").click()
    for group in groups.all():
        assert group.evaluate("(e) => e.open") is False

    # Tempo groups and the region header keep their buttons reachable while collapsed.
    top = page.locator("details.artifact-tempo > summary [data-testid=download-group-zip]")
    top = top.or_(
        page.locator("details.artifact-region > summary [data-testid=download-group-zip]")
    )
    expect(top).to_have_count(3)
    for button in top.all():
        expect(button).to_be_visible()
        expect(button).to_be_enabled()

    # Source sub-groups: open the (collapsed) region, source groups stay collapsed.
    page.locator("details.artifact-region > summary .artifact-group-label").click()
    sources = page.locator("details.artifact-source > summary [data-testid=download-group-zip]")
    expect(sources).to_have_count(3)
    for button in sources.all():
        expect(button).to_be_visible()
    for group in page.locator("details.artifact-source").all():
        assert group.evaluate("(e) => e.open") is False

    tempo_group = page.locator("details.artifact-tempo").first
    button = tempo_group.locator("> summary [data-testid=download-group-zip]")
    with page.expect_download() as info:
        button.click()
    assert info.value.suggested_filename.endswith(".zip")
    assert tempo_group.evaluate("(e) => e.open") is False
    assert errors == []
