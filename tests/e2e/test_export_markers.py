"""Playwright e2e tests for markers embedded in exported region wavs (real audio, real backend).

The RIFF chunks are parsed here independently of the writer under test.
"""

from __future__ import annotations

import io
import json
import shutil
import struct
import zipfile
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import numpy.typing as npt
import pytest
import soundfile as sf
from playwright.sync_api import Page, expect

from .region_download import cancel_dialog, download_region, embed_checkbox, open_dialog
from .test_multi_tempo import _grid, _seed_two_tempos
from .test_regions_v2 import _post_region
from .test_waveforms import SR, _beat_times, _export_name, _open

PREFIX = "mx-"


@pytest.fixture(autouse=True)
def _cleanup_projects(e2e_server: tuple[str, Path]) -> Iterator[None]:
    yield
    for path in e2e_server[1].glob(f"{PREFIX}*"):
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


@dataclass(frozen=True)
class Riff:
    chunks: dict[bytes, bytes]
    cues: list[tuple[int, int]]
    labels: dict[int, str]

    @property
    def time_reference(self) -> int:
        return int(struct.unpack("<Q", self.chunks[b"bext"][338:346])[0])

    @property
    def acid_tempo(self) -> float:
        return float(struct.unpack("<f", self.chunks[b"acid"][20:24])[0])


def _parse(path: Path) -> Riff:
    data = path.read_bytes()
    assert data[:4] == b"RIFF" and data[8:12] == b"WAVE"
    assert struct.unpack("<I", data[4:8])[0] == len(data) - 8
    chunks: dict[bytes, bytes] = {}
    labels: dict[int, str] = {}
    pos = 12
    while pos < len(data):
        cid, size = struct.unpack("<4sI", data[pos : pos + 8])
        body = data[pos + 8 : pos + 8 + size]
        chunks.setdefault(cid, body)
        if cid == b"LIST" and body[:4] == b"adtl":
            inner = 4
            while inner < len(body):
                sub, sub_size = struct.unpack("<4sI", body[inner : inner + 8])
                if sub == b"labl":
                    (num,) = struct.unpack("<I", body[inner + 8 : inner + 12])
                    text = body[inner + 12 : inner + 8 + sub_size].rstrip(b"\0")
                    labels[num] = text.decode("latin-1")
                inner += 8 + sub_size + (sub_size & 1)
        pos += 8 + size + (size & 1)
    cues: list[tuple[int, int]] = []
    if b"cue " in chunks:
        (count,) = struct.unpack("<I", chunks[b"cue "][:4])
        for i in range(count):
            num, _pos, _tag, _cs, _bs, offset = struct.unpack(
                "<IIIIII", chunks[b"cue "][4 + 24 * i : 28 + 24 * i]
            )
            cues.append((num, offset))
    return Riff(chunks=chunks, cues=cues, labels=labels)


def _sample(times: npt.NDArray[np.float64], position: float) -> int:
    idx = np.arange(len(times), dtype=np.float64)
    return int(round(float(np.interp(position, idx, times)) * SR))


def _export(
    page: Page, region_id: str, source: str, *, embed: bool | None = None
) -> dict[str, object]:
    item = page.locator(f"li[data-region-id='{region_id}']")
    response = download_region(page, item, source=source, embed=embed, loops=1)
    assert response.ok
    body: dict[str, object] = response.json()
    return body


def _setup(
    page: Page, base_url: str, root: Path, name: str, start: float, end: float, loop: bool
) -> tuple[Path, str]:
    proj = _seed_two_tempos(root, name)
    region_id = str(_post_region(page, base_url, name, start, end, name="Verse", loop=loop)["id"])
    _open(page, base_url, name)
    return proj, region_id


def _names(body: dict[str, object]) -> list[str]:
    files = body["files"]
    assert isinstance(files, list)
    return sorted(str(f["name"]) for f in files)


START, END = 2.5, 9.25
INSIDE = [3, 4, 5, 6, 7, 8, 9]


@pytest.mark.parametrize(
    ("source", "loop"),
    [("original", True), ("original", False), ("warped@120", True), ("warped@120", False)],
)
def test_default_export_embeds_markers(
    page: Page, e2e_server: tuple[str, Path], errors: list[str], source: str, loop: bool
) -> None:
    base_url, root = e2e_server
    name = f"{PREFIX}default-{source.replace('@', '')}-{int(loop)}"
    proj, region_id = _setup(page, base_url, root, name, START, END, loop)
    item = page.locator(f"li[data-region-id='{region_id}']")
    dialog = open_dialog(page, item)
    expect(embed_checkbox(dialog)).to_be_checked()
    cancel_dialog(page, dialog)
    body = _export(page, region_id, source)
    assert body["warnings"] == []
    times = _beat_times() if source == "original" else _grid(120)
    token = "original" if source == "original" else "warped-120bpm"
    names = _names(body)
    assert names == [
        _export_name("verse", s, token, START, END, times, SR) for s in ("bass", "drums")
    ]
    start = _sample(times, START)
    for wav_name in names:
        wav = proj / "regions" / wav_name
        riff = _parse(wav)
        assert len(riff.cues) == len(INSIDE) + 2
        labels = [riff.labels[num] for num, _ in riff.cues]
        offsets = [off for _, off in riff.cues]
        assert offsets == sorted(offsets) and offsets[0] == 0
        assert labels[0].startswith("start 1.3") and labels[-1].startswith("end 3.2")
        bars = {off: lab for (_, off), lab in zip(riff.cues, labels, strict=True) if "Bar" in lab}
        expected_bars = {_sample(times, 4.0) - start: "Bar 2", _sample(times, 8.0) - start: "Bar 3"}
        assert bars == expected_bars
        inner = {off for off in offsets[1:-1]}
        assert inner == {_sample(times, float(b)) - start for b in INSIDE}
        assert riff.time_reference == start
        assert (b"smpl" in riff.chunks) is loop
        assert (b"acid" in riff.chunks) is (source != "original")
        if source != "original":
            assert riff.acid_tempo == pytest.approx(120.0)
        info = sf.info(str(wav))
        manifest = json.loads(wav.with_suffix(".json").read_text())
        assert abs(info.frames - (manifest["end_sample"] - manifest["start_sample"])) <= 1
        data, rate = sf.read(str(wav))
        assert rate == SR and len(data) == info.frames
        assert manifest["markers_embedded"] is True
        assert manifest["time_reference_samples"] == start
        assert [m["offset"] for m in manifest["markers"]] == offsets
        assert [m["label"] for m in manifest["markers"]] == labels
        assert {m["kind"] for m in manifest["markers"]} == {"start", "end", "bar", "beat"}
    expect(item.locator(".region-warnings")).to_have_count(0)
    assert errors == []


def test_checkbox_off_exports_plain_wav(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    proj, region_id = _setup(page, base_url, root, f"{PREFIX}off", 4, 8, True)
    body = _export(page, region_id, "warped@120", embed=False)
    for wav_name in _names(body):
        wav = proj / "regions" / wav_name
        riff = _parse(wav)
        assert not {b"bext", b"cue ", b"smpl", b"acid", b"LIST"} & set(riff.chunks)
        manifest = json.loads(wav.with_suffix(".json").read_text())
        assert manifest["markers_embedded"] is False
        assert manifest["markers"] == []
        assert sf.info(str(wav)).frames > 0
    again = _export(page, region_id, "warped@120", embed=True)
    assert _names(again) == _names(body)
    assert b"cue " in _parse(proj / "regions" / _names(again)[0]).chunks
    assert errors == []


def test_checkbox_state_persists_across_reload(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = f"{PREFIX}persist"
    _, region_id = _setup(page, base_url, root, name, 4, 8, False)
    item = page.locator(f"li[data-region-id='{region_id}']")
    dialog = open_dialog(page, item)
    expect(embed_checkbox(dialog)).to_be_checked()
    cancel_dialog(page, dialog)
    # the choice is remembered when Download is pressed, not when the box is toggled
    _export(page, region_id, "original", embed=False)
    assert page.evaluate(f"() => localStorage.getItem('ia-wf-embed:{name}')") == "0"
    page.reload()
    page.wait_for_function("window.waveformApp.state.loaded === true")
    dialog = open_dialog(page, page.locator(f"li[data-region-id='{region_id}']"))
    expect(embed_checkbox(dialog)).not_to_be_checked()
    cancel_dialog(page, dialog)
    _export(page, region_id, "original", embed=True)
    page.reload()
    page.wait_for_function("window.waveformApp.state.loaded === true")
    dialog = open_dialog(page, page.locator(f"li[data-region-id='{region_id}']"))
    expect(embed_checkbox(dialog)).to_be_checked()
    cancel_dialog(page, dialog)
    assert errors == []


def test_second_tempo_and_stem_selection(
    page: Page, e2e_server: tuple[str, Path], errors: list[str]
) -> None:
    base_url, root = e2e_server
    proj, region_id = _setup(page, base_url, root, f"{PREFIX}tempo100", 4.5, 8, True)
    body = _export(page, region_id, "warped@100")
    names = _names(body)
    assert len(names) == 1 and "__warped-100bpm__100.00bpm__bars2.1p0.50-3.1__" in names[0]
    riff = _parse(proj / "regions" / names[0])
    grid = _grid(100)
    assert riff.time_reference == _sample(grid, 4.5)
    assert riff.acid_tempo == pytest.approx(100.0)
    assert b"smpl" in riff.chunks
    assert len(riff.cues) == 3 + 2
    original = _names(_export(page, region_id, "original"))
    assert all("__original__120.00bpm__" in n for n in original)
    assert b"acid" not in _parse(proj / "regions" / original[0]).chunks
    assert errors == []


def test_outputs_tree_zip_and_copy_keep_markers(
    page: Page, e2e_server: tuple[str, Path], tmp_path: Path, errors: list[str]
) -> None:
    base_url, root = e2e_server
    name = f"{PREFIX}outputs"
    proj, region_id = _setup(page, base_url, root, name, START, END, True)
    exported = _names(_export(page, region_id, "original")) + _names(
        _export(page, region_id, "warped@100")
    )
    page.goto(f"{base_url}/projects/{name}/outputs")
    rows = page.locator("#artifacts-regions li[data-artifact]")
    expect(rows).to_have_count(len(exported))
    assert sorted(rows.evaluate_all("(e) => e.map((x) => x.dataset.artifact)")) == sorted(exported)
    expect(page.locator("#artifacts-regions details.artifact-source")).to_have_count(2)

    href = page.locator("#download-zip").get_attribute("href")
    assert href is not None
    res = page.request.get(f"{base_url}{href}")
    assert res.status == 200
    with zipfile.ZipFile(io.BytesIO(res.body())) as zf:
        for wav_name in exported:
            assert f"regions/{wav_name}" in zf.namelist()
            assert f"regions/{wav_name[:-4]}.json" in zf.namelist()
            assert zf.read(f"regions/{wav_name}") == (proj / "regions" / wav_name).read_bytes()

    dest = tmp_path / "mx-dest"
    page.fill("input[name=destination]", str(dest))
    page.click("form[hx-post$='/outputs/export'] button[type=submit]")
    expect(page.locator("#export-result .alert-success")).to_be_visible(timeout=10_000)
    for wav_name in exported:
        copied = next(dest.rglob(wav_name))
        assert copied.read_bytes() == (proj / "regions" / wav_name).read_bytes()
        assert b"cue " in _parse(copied).chunks
        assert next(dest.rglob(wav_name[:-4] + ".json")).is_file()
    assert errors == []
