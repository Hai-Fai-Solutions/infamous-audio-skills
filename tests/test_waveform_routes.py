"""Tests for the waveform / regions JSON API."""

from __future__ import annotations

import json
import os
import struct
from collections.abc import Iterator, Sequence
from dataclasses import replace
from pathlib import Path
from types import SimpleNamespace
from typing import Any
from unittest.mock import patch

import numpy as np
import pytest
import soundfile as sf
from fastapi import HTTPException
from fastapi.testclient import TestClient

from helpers import UiEnv, local_store
from infamous_audio.domain.loudness import LoudnessStats, measure_loudness
from infamous_audio.domain.signal import true_peak
from infamous_audio.ui import container as ui_container
from infamous_audio.ui.projects import Project
from infamous_audio.ui.waveform_routes import (
    parse_source,
    parse_warped_name,
    tempo_groups,
    warped_file_for,
)

BEATS = [i * 0.5 for i in range(17)]
BIG_CHORUS = (
    "big-chorus__drums__original__120.00bpm__bars1.3-2.3__b2.000-6.000__"
    "0h00m01s000-0h00m03s000__s44100-132300__2.000s__44100hz.wav"
)
HIT = (
    "hit__drums__original__120.00bpm__bars1.3p0.25-2.3p0.50__b2.250-6.500__"
    "0h00m01s125-0h00m03s250__s9000-26000__2.125s__8000hz"
)
REGION1_WARPED = (
    "region-1__drums__warped-100bpm__100.00bpm__bars1.1-1.3__b0.000-2.000__"
    "0h00m00s000-0h00m01s200__s0-52920__1.200s__44100hz.wav"
)


class FakeCompute:
    def __init__(self) -> None:
        self.calls: list[Path] = []

    def execute(self, path: Path, peaks_per_second: int = 100) -> SimpleNamespace:
        self.calls.append(path)
        peaks = np.tile(np.array([[-0.5, 0.5]], dtype=np.float32), (10, 1))
        return SimpleNamespace(
            duration=8.0,
            sample_rate=44100,
            peaks_per_second=peaks_per_second,
            peaks=peaks,
            loudness=LoudnessStats(peak_db=-6.0, rms_db=-20.0, lufs=-30.0),
        )


class FakeOnsets:
    def execute(self, path: Path) -> np.ndarray:
        return np.array([0.1, 0.6])


class FakeExtract:
    def __init__(self) -> None:
        self.args: tuple[list[Path], float, float, list[Path]] | None = None

    def execute(
        self, sources: Sequence[Path], start: float, end: float, targets: Sequence[Path]
    ) -> list[Path]:
        self.args = (list(sources), start, end, list(targets))
        frames = round((end - start) * 44100)
        for target in targets:
            sf.write(target, np.zeros(frames, dtype=np.float32), 44100, subtype="PCM_16")
        return list(targets)


class FakePreview:
    def __init__(self) -> None:
        self.calls: list[tuple[Path, Path]] = []

    def execute(self, source: Path, target: Path, sample_rate: int = 22050) -> Path:
        self.calls.append((source, target))
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(b"RIFFpreview")
        return target


class _Quality:
    def __init__(self, value: str) -> None:
        self.value = value
        self.target = -23.0
        self.ceiling = -1.0
        self.mono_pan_comp = True
        self.mix_render_mode = "loudness"

    def load(self, user: object = None) -> SimpleNamespace:
        return SimpleNamespace(
            playback_quality=self.value,
            normalize_target_lufs=self.target,
            normalize_peak_ceiling_db=self.ceiling,
            export_roots=(),
            mono_pan_compensation=self.mono_pan_comp,
            mix_render_mode=self.mix_render_mode,
        )


@pytest.fixture
def quality(ui_env: UiEnv) -> _Quality:
    setting = _Quality("preview")
    ui_env.app.state.container = replace(ui_env.container, user_settings=setting)
    return setting


@pytest.fixture
def preview() -> Iterator[FakePreview]:
    fake = FakePreview()
    with patch.object(ui_container, "render_preview", create=True, return_value=fake):
        yield fake


@pytest.fixture(autouse=True)
def fake_compute() -> Iterator[FakeCompute]:
    fake = FakeCompute()
    with patch.object(ui_container, "compute_waveform", return_value=fake):
        yield fake


@pytest.fixture
def project(ui_env: UiEnv, quality: _Quality) -> Project:
    store = local_store(ui_env.projects_root)
    proj = store.create("song")
    proj.stems_dir.mkdir()
    (proj.stems_dir / "drums.wav").write_bytes(b"x")
    (proj.stems_dir / "bass.wav").write_bytes(b"x")
    return proj


@pytest.fixture
def analyzed(project: Project) -> Project:
    project.beats_path.write_text(json.dumps({"beats": BEATS, "median_bpm": 120.0}))
    return project


@pytest.fixture
def client(ui_env: UiEnv, project: Project) -> TestClient:
    return TestClient(ui_env.app)


def _add_warped(project: Project, name: str) -> Path:
    project.warped_dir.mkdir(exist_ok=True)
    path = project.warped_dir / name
    path.write_bytes(b"y")
    return path


def test_parse_warped_name() -> None:
    assert parse_warped_name(Path("drums_120bpm.wav")) == ("drums", 120.0)
    assert parse_warped_name(Path("lead_gtr_97.5bpm.wav")) == ("lead_gtr", 97.5)
    assert parse_warped_name(Path("drums.wav")) is None


def test_warped_file_for_picks_newest(tmp_path: Path) -> None:
    old = tmp_path / "drums_100bpm.wav"
    new = tmp_path / "drums_110bpm.wav"
    other = tmp_path / "drums2_90bpm.wav"
    for p in (old, new, other):
        p.write_bytes(b"x")
    os.utime(old, (1, 1))
    os.utime(new, (2, 2))
    assert warped_file_for(tmp_path / "drums.wav", [old, new, other]) == (new, 110.0)
    assert warped_file_for(tmp_path / "vox.wav", [old, new]) is None


def test_data_unknown_project(client: TestClient) -> None:
    assert client.get("/projects/nope/waveforms/data").status_code == 404


def test_data_requires_analysis(client: TestClient) -> None:
    resp = client.get("/projects/song/waveforms/data")
    assert resp.status_code == 409
    assert resp.json() == {"detail": "Run Tempo Analyze first."}


def test_data_original(analyzed: Project, client: TestClient) -> None:
    fake = FakeCompute()
    with patch.object(ui_container, "compute_waveform", return_value=fake):
        resp = client.get("/projects/song/waveforms/data?source=original")
    assert resp.status_code == 200
    body = resp.json()
    assert body["source"] == "original"
    assert body["available_sources"] == ["original"]
    assert body["bpm"] is None
    assert body["beats"] == BEATS
    assert body["beats_per_bar"] == 4
    assert body["suspects"] == []
    assert body["duration"] == 8.0
    assert [lane["stem"] for lane in body["lanes"]] == ["bass.wav", "drums.wav"]
    assert body["lanes"][0]["peaks"][:4] == [-0.5, 0.5, -0.5, 0.5]
    assert len(body["lanes"][0]["peaks"]) == 20


def test_peaks_are_cached_and_invalidated(analyzed: Project, client: TestClient) -> None:
    fake = FakeCompute()
    with patch.object(ui_container, "compute_waveform", return_value=fake):
        client.get("/projects/song/waveforms/data")
        client.get("/projects/song/waveforms/data")
        assert len(fake.calls) == 2
        assert (analyzed.path / "cache" / "waveforms" / "original__drums.wav.json").exists()
        (analyzed.stems_dir / "drums.wav").write_bytes(b"changed!")
        client.get("/projects/song/waveforms/data")
        assert len(fake.calls) == 3


def test_warped_unavailable(analyzed: Project, client: TestClient) -> None:
    resp = client.get("/projects/song/waveforms/data?source=warped")
    assert resp.status_code == 400
    assert "detail" in resp.json()


def test_warped_data(analyzed: Project, client: TestClient) -> None:
    _add_warped(analyzed, "drums_120bpm.wav")
    _add_warped(analyzed, "unrelated_120bpm.wav")
    fake = FakeCompute()
    with patch.object(ui_container, "compute_waveform", return_value=fake):
        resp = client.get("/projects/song/waveforms/data?source=warped")
    body = resp.json()
    assert resp.status_code == 200
    assert body["available_sources"] == ["original", "warped@120"]
    assert body["source"] == "warped@120"
    assert body["bpm"] == 120.0
    assert [(lane["stem"], lane["file"]) for lane in body["lanes"]] == [
        ("drums.wav", "drums_120bpm.wav")
    ]
    assert len(body["beats"]) == len(BEATS)
    assert body["beats"][1] - body["beats"][0] == pytest.approx(0.5)


def test_onsets(analyzed: Project, client: TestClient) -> None:
    with patch.object(ui_container, "detect_onsets", return_value=FakeOnsets()):
        resp = client.get("/projects/song/waveforms/onsets?stem=drums.wav")
        assert resp.status_code == 200
        assert resp.json() == {"stem": "drums.wav", "onsets": [0.1, 0.6]}
        assert (analyzed.path / "cache" / "onsets" / "original__drums.wav.json").exists()
        assert client.get("/projects/song/waveforms/onsets?stem=zzz.wav").status_code == 404
        assert (
            client.get("/projects/song/waveforms/onsets?stem=drums.wav&source=warped").status_code
            == 400
        )


def test_region_crud(analyzed: Project, client: TestClient) -> None:
    assert client.get("/projects/song/regions").json() == []
    created = client.post("/projects/song/regions", json={"start_beat": 0, "end_beat": 4})
    assert created.status_code == 200
    region = created.json()
    assert region["name"] == "Region 1"
    assert region["stems"] == []
    rid = region["id"]
    put = client.put(
        f"/projects/song/regions/{rid}",
        json={
            "name": "Verse",
            "start_beat": 4,
            "end_beat": 8,
            "loop": True,
            "stems": ["drums.wav"],
        },
    )
    assert put.status_code == 200
    assert put.json()["name"] == "Verse"
    assert [r["id"] for r in client.get("/projects/song/regions").json()] == [rid]
    assert (
        client.put("/projects/song/regions/zzzz", json={"start_beat": 0, "end_beat": 1}).status_code
        == 404
    )
    assert client.delete(f"/projects/song/regions/{rid}").json() == {"ok": True}
    assert client.delete(f"/projects/song/regions/{rid}").status_code == 404


@pytest.mark.parametrize(
    "body",
    [
        {"start_beat": -1, "end_beat": 4},
        {"start_beat": 4, "end_beat": 4},
        {"start_beat": 5, "end_beat": 2},
        {"start_beat": 0, "end_beat": 17},
        {"start_beat": 0, "end_beat": 4, "stems": ["nope.wav"]},
    ],
)
def test_region_validation(analyzed: Project, client: TestClient, body: object) -> None:
    resp = client.post("/projects/song/regions", json=body)
    assert resp.status_code == 422
    assert "detail" in resp.json()


def test_region_requires_analysis(project: Project, client: TestClient) -> None:
    resp = client.post("/projects/song/regions", json={"start_beat": 0, "end_beat": 4})
    assert resp.status_code == 409


def test_export_original(analyzed: Project, client: TestClient) -> None:
    region = client.post(
        "/projects/song/regions", json={"name": "Big Chorus", "start_beat": 2, "end_beat": 6}
    ).json()
    fake = FakeExtract()
    with patch.object(ui_container, "extract_region", return_value=fake):
        resp = client.post(
            f"/projects/song/regions/{region['id']}/export",
            json={"source": "original", "stems": ["drums.wav"]},
        )
    assert resp.status_code == 200
    body = resp.json()
    assert body["files"] == [
        {
            "name": BIG_CHORUS,
            "url": f"/projects/song/regions-files/{BIG_CHORUS}",
        }
    ]
    assert body["directory"] == str(analyzed.regions_dir)
    assert fake.args is not None
    sources, start, end, targets = fake.args
    assert sources == [analyzed.stems_dir / "drums.wav"]
    assert (start, end) == (1.0, 3.0)
    assert targets == [analyzed.regions_dir / BIG_CHORUS]

    download = client.get(f"/projects/song/regions-files/{BIG_CHORUS}")
    assert download.status_code == 200
    assert download.headers["content-type"] == "audio/wav"
    assert [a.label for a in analyzed.artifacts("regions")] == ["big-chorus"]
    assert client.get("/projects/song/regions-files/other.wav").status_code == 404


def test_export_defaults_to_all_stems_and_warped(analyzed: Project, client: TestClient) -> None:
    _add_warped(analyzed, "drums_100bpm.wav")
    region = client.post("/projects/song/regions", json={"start_beat": 0, "end_beat": 2}).json()
    fake = FakeExtract()
    with patch.object(ui_container, "extract_region", return_value=fake):
        resp = client.post(
            f"/projects/song/regions/{region['id']}/export", json={"source": "warped"}
        )
    assert resp.status_code == 200
    assert fake.args is not None
    _, start, end, targets = fake.args
    assert start == pytest.approx(0.0, abs=0.05)
    assert end - start == pytest.approx(2 * 0.6)
    assert [t.name for t in targets] == [REGION1_WARPED]


def test_export_errors(analyzed: Project, client: TestClient) -> None:
    region = client.post("/projects/song/regions", json={"start_beat": 0, "end_beat": 2}).json()
    url = f"/projects/song/regions/{region['id']}/export"
    assert client.post(url, json={"source": "warped"}).status_code == 400
    assert client.post("/projects/song/regions/zzzz/export", json={}).status_code == 404

    class Boom:
        def execute(self, *args: object) -> list[Path]:
            raise RuntimeError("disk full")

    with patch.object(ui_container, "extract_region", return_value=Boom()):
        resp = client.post(url, json={"source": "original"})
    assert resp.status_code == 400
    assert resp.json() == {"detail": "disk full"}


def test_waveforms_page_not_found_renders(client: TestClient) -> None:
    resp = client.get("/projects/missing/waveforms")
    assert resp.status_code == 200
    assert "not found" in resp.text


def _lanes(client: TestClient, source: str = "original") -> list[dict[str, object]]:
    with patch.object(ui_container, "compute_waveform", return_value=FakeCompute()):
        resp = client.get(f"/projects/song/waveforms/data?source={source}")
    assert resp.status_code == 200
    body = resp.json()
    lanes: list[dict[str, object]] = body["lanes"]
    return lanes


@pytest.mark.parametrize("setting", ["preview", "full"])
def test_data_lane_audio_fields(
    analyzed: Project, client: TestClient, quality: _Quality, setting: str
) -> None:
    quality.value = setting
    with patch.object(ui_container, "compute_waveform", return_value=FakeCompute()):
        body = client.get("/projects/song/waveforms/data").json()
    assert body["playback_quality"] == setting
    lane = body["lanes"][1]
    assert lane["audio_quality"] == setting
    assert lane["audio_url"] == "/projects/song/waveforms/audio?source=original&stem=drums.wav"


def test_data_exposes_mono_pan_compensation(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    with patch.object(ui_container, "compute_waveform", return_value=FakeCompute()):
        body = client.get("/projects/song/waveforms/data").json()
    assert body["mono_pan_compensation"] is True
    quality.mono_pan_comp = False
    with patch.object(ui_container, "compute_waveform", return_value=FakeCompute()):
        body = client.get("/projects/song/waveforms/data").json()
    assert body["mono_pan_compensation"] is False


def test_data_lanes_expose_source_channels(analyzed: Project, client: TestClient) -> None:
    sf.write(
        str(analyzed.stems_dir / "drums.wav"),
        np.full((64, 2), 0.1, dtype=np.float32),
        44100,
    )
    with patch.object(ui_container, "compute_waveform", return_value=FakeCompute()):
        body = client.get("/projects/song/waveforms/data").json()
    channels = {lane["stem"]: lane["channels"] for lane in body["lanes"]}
    assert channels["drums.wav"] == 2
    assert channels["bass.wav"] == 1


def test_data_aif_falls_back_to_preview(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    quality.value = "full"
    (analyzed.stems_dir / "bass.wav").unlink()
    (analyzed.stems_dir / "bass.aif").write_bytes(b"x")
    lanes = _lanes(client)
    assert {str(lane["stem"]): lane["audio_quality"] for lane in lanes} == {
        "bass.aif": "preview",
        "drums.wav": "full",
    }


def test_audio_full(analyzed: Project, client: TestClient, quality: _Quality) -> None:
    quality.value = "full"
    (analyzed.stems_dir / "drums.wav").write_bytes(b"RIFFdrums")
    resp = client.get("/projects/song/waveforms/audio?stem=drums.wav")
    assert resp.status_code == 200
    assert resp.content == b"RIFFdrums"
    assert resp.headers["content-type"] == "audio/wav"
    assert resp.headers["x-audio-quality"] == "full"
    assert resp.headers["cache-control"] == "no-cache"


def test_audio_full_media_types(analyzed: Project, client: TestClient, quality: _Quality) -> None:
    quality.value = "full"
    for ext, media in ((".mp3", "audio/mpeg"), (".flac", "audio/flac"), (".m4a", "audio/mp4")):
        (analyzed.stems_dir / f"x{ext}").write_bytes(b"x")
        resp = client.get(f"/projects/song/waveforms/audio?stem=x{ext}")
        assert resp.headers["content-type"] == media


def test_audio_preview_cached_and_rerendered(
    analyzed: Project, client: TestClient, preview: FakePreview
) -> None:
    url = "/projects/song/waveforms/audio?stem=drums.wav"
    resp = client.get(url)
    assert resp.status_code == 200
    assert resp.content == b"RIFFpreview"
    assert resp.headers["content-type"] == "audio/wav"
    assert resp.headers["x-audio-quality"] == "preview"
    assert resp.headers["cache-control"] == "no-cache"
    target = analyzed.path / "cache" / "preview" / "original__drums.wav.wav"
    assert preview.calls == [(analyzed.stems_dir / "drums.wav", target)]
    client.get(url)
    assert len(preview.calls) == 1
    source = analyzed.stems_dir / "drums.wav"
    future = target.stat().st_mtime + 100
    os.utime(source, (future, future))
    client.get(url)
    assert len(preview.calls) == 2


def test_audio_aif_uses_preview_even_when_full(
    analyzed: Project, client: TestClient, quality: _Quality, preview: FakePreview
) -> None:
    quality.value = "full"
    (analyzed.stems_dir / "tom.aiff").write_bytes(b"x")
    resp = client.get("/projects/song/waveforms/audio?stem=tom.aiff")
    assert resp.headers["x-audio-quality"] == "preview"
    assert len(preview.calls) == 1


def test_audio_warped(analyzed: Project, client: TestClient, preview: FakePreview) -> None:
    _add_warped(analyzed, "drums_120bpm.wav")
    resp = client.get("/projects/song/waveforms/audio?stem=drums.wav&source=warped")
    assert resp.status_code == 200
    assert preview.calls[0][1].name == "warped-120bpm__drums_120bpm.wav.wav"


def test_audio_errors(analyzed: Project, client: TestClient, preview: FakePreview) -> None:
    assert client.get("/projects/nope/waveforms/audio?stem=drums.wav").status_code == 404
    assert client.get("/projects/song/waveforms/audio?stem=zzz.wav").status_code == 404
    assert (
        client.get("/projects/song/waveforms/audio?stem=drums.wav&source=warped").status_code == 400
    )
    assert preview.calls == []


def test_locator_roundtrip(analyzed: Project, client: TestClient) -> None:
    assert client.get("/projects/song/locator").json() == {"beat": None}
    resp = client.put("/projects/song/locator", json={"beat": 4.5})
    assert resp.status_code == 200
    assert resp.json() == {"beat": 4.5}
    assert client.get("/projects/song/locator").json() == {"beat": 4.5}
    assert json.loads(analyzed.locator_path.read_text()) == {"beat": 4.5}
    assert client.put("/projects/song/locator", json={"beat": None}).json() == {"beat": None}
    assert client.get("/projects/song/locator").json() == {"beat": None}


def test_locator_clamps_to_last_beat(analyzed: Project, client: TestClient) -> None:
    resp = client.put("/projects/song/locator", json={"beat": 99})
    assert resp.json() == {"beat": float(len(BEATS) - 1)}


def test_locator_without_analysis_is_unclamped(project: Project, client: TestClient) -> None:
    assert client.put("/projects/song/locator", json={"beat": 99}).json() == {"beat": 99.0}


@pytest.mark.parametrize("body", [{"beat": -1}, {"beat": "x"}, {"beat": [1]}])
def test_locator_validation(analyzed: Project, client: TestClient, body: object) -> None:
    assert client.put("/projects/song/locator", json=body).status_code == 422


def test_locator_non_finite(analyzed: Project, client: TestClient) -> None:
    resp = client.put(
        "/projects/song/locator",
        content=b'{"beat": Infinity}',
        headers={"content-type": "application/json"},
    )
    assert resp.status_code == 422


def test_locator_unknown_project(client: TestClient) -> None:
    assert client.get("/projects/nope/locator").status_code == 404
    assert client.put("/projects/nope/locator", json={"beat": 1}).status_code == 404


def _shifted_beats() -> list[float]:
    beats = list(BEATS)
    beats[8] += 0.1
    return beats


def _write_beats(project: Project, beats: list[float]) -> None:
    project.beats_path.write_text(json.dumps({"beats": beats, "median_bpm": 120.0}))


def test_region_float_positions_anchor_and_fingerprint(
    analyzed: Project, client: TestClient
) -> None:
    body = client.post("/projects/song/regions", json={"start_beat": 2.5, "end_beat": 6.25}).json()
    assert (body["start_beat"], body["end_beat"]) == (2.5, 6.25)
    assert body["anchor_start_seconds"] == pytest.approx(1.25)
    assert body["anchor_end_seconds"] == pytest.approx(3.125)
    assert len(body["beats_fingerprint"]) == 16
    assert body["analysis_changed"] is False
    stored = json.loads(analyzed.regions_path.read_text())[0]
    assert "analysis_changed" not in stored
    assert "timeline" not in stored
    assert stored["beats_fingerprint"] == body["beats_fingerprint"]
    put = client.put(
        f"/projects/song/regions/{body['id']}", json={"start_beat": 1.5, "end_beat": 3}
    ).json()
    assert put["anchor_start_seconds"] == pytest.approx(0.75)
    assert put["anchor_end_seconds"] == pytest.approx(1.5)


def test_region_legacy_file_loads_and_is_not_flagged(analyzed: Project, client: TestClient) -> None:
    legacy = [
        {
            "id": "abc12345",
            "name": "Old",
            "color": "#fff",
            "start_beat": 2,
            "end_beat": 6,
            "loop": False,
            "stems": [],
        }
    ]
    analyzed.regions_path.write_text(json.dumps(legacy))
    got = client.get("/projects/song/regions").json()[0]
    assert (got["start_beat"], got["end_beat"]) == (2.0, 6.0)
    assert got["anchor_start_seconds"] is None
    assert got["beats_fingerprint"] == ""
    assert got["analysis_changed"] is False
    keep = client.post("/projects/song/regions/abc12345/resolve", json={"mode": "resnap"}).json()
    assert keep["start_beat"] == 2.0
    assert keep["anchor_start_seconds"] == pytest.approx(1.0)
    assert len(keep["beats_fingerprint"]) == 16


def test_region_timeline_original_and_warped(analyzed: Project, client: TestClient) -> None:
    _add_warped(analyzed, "drums_120bpm.wav")
    region = client.post("/projects/song/regions", json={"start_beat": 4, "end_beat": 6.5}).json()
    entries = {t["source"]: t for t in region["timeline"]}
    assert set(entries) == {"original", "warped@120"}
    original = entries["original"]
    assert original["bpm"] is None
    assert original["start_seconds"] == pytest.approx(2.0)
    assert original["end_seconds"] == pytest.approx(3.25)
    assert original["duration_seconds"] == pytest.approx(1.25)
    assert original["sample_rate"] == 44100
    assert (original["start_sample"], original["end_sample"]) == (88200, 143325)
    assert original["start_timecode"] == "0:00:02.000"
    assert original["end_timecode"] == "0:00:03.250"
    assert (original["start_bar_beat"], original["end_bar_beat"]) == ("2.1", "2.3+0.50")
    warped = entries["warped@120"]
    assert warped["bpm"] == 120.0
    assert warped["duration_seconds"] == pytest.approx(2.5 * 0.5)
    listed = client.get("/projects/song/regions").json()[0]
    assert listed["timeline"] == region["timeline"]


def test_analysis_changed_and_resolve_resnap(analyzed: Project, client: TestClient) -> None:
    region = client.post("/projects/song/regions", json={"start_beat": 4, "end_beat": 8}).json()
    assert region["anchor_end_seconds"] == pytest.approx(4.0)
    _write_beats(analyzed, _shifted_beats())
    flagged = client.get("/projects/song/regions").json()[0]
    assert flagged["analysis_changed"] is True
    fixed = client.post(
        f"/projects/song/regions/{region['id']}/resolve", json={"mode": "resnap"}
    ).json()
    assert fixed["start_beat"] == pytest.approx(4.0)
    assert fixed["end_beat"] == pytest.approx(7 + (4.0 - 3.5) / (4.1 - 3.5))
    assert fixed["anchor_end_seconds"] == pytest.approx(4.0)
    assert fixed["analysis_changed"] is False
    assert client.get("/projects/song/regions").json()[0]["analysis_changed"] is False


def test_resolve_keep_refreshes_anchor(analyzed: Project, client: TestClient) -> None:
    region = client.post("/projects/song/regions", json={"start_beat": 4, "end_beat": 8}).json()
    _write_beats(analyzed, _shifted_beats())
    kept = client.post(
        f"/projects/song/regions/{region['id']}/resolve", json={"mode": "keep"}
    ).json()
    assert (kept["start_beat"], kept["end_beat"]) == (4.0, 8.0)
    assert kept["anchor_end_seconds"] == pytest.approx(4.1)
    assert kept["analysis_changed"] is False


def test_resolve_errors(analyzed: Project, project: Project, client: TestClient) -> None:
    url = "/projects/song/regions/zzzz/resolve"
    assert client.post(url, json={"mode": "keep"}).status_code == 404
    region = client.post("/projects/song/regions", json={"start_beat": 4, "end_beat": 8}).json()
    ok = f"/projects/song/regions/{region['id']}/resolve"
    assert client.post(ok, json={"mode": "bogus"}).status_code == 422
    _write_beats(analyzed, BEATS[:3])
    assert client.post(ok, json={"mode": "keep"}).status_code == 422
    assert client.post(ok, json={"mode": "resnap"}).status_code == 422
    analyzed.beats_path.unlink()
    assert client.post(ok, json={"mode": "keep"}).status_code == 409


def test_export_manifest_and_frames(analyzed: Project, client: TestClient) -> None:
    rate = 8000
    for stem in ("drums.wav", "bass.wav"):
        sf.write(analyzed.stems_dir / stem, np.zeros(8 * rate, dtype=np.float32), rate)
    region = client.post(
        "/projects/song/regions",
        json={"name": "Hit", "start_beat": 2.25, "end_beat": 6.5, "color": "#123456"},
    ).json()
    fake = SimpleNamespace(
        execute=lambda *a, **k: SimpleNamespace(
            duration=8.0,
            sample_rate=rate,
            peaks_per_second=100,
            peaks=np.zeros((10, 2)),
            loudness=None,
        )
    )
    with patch.object(ui_container, "compute_waveform", return_value=fake):
        resp = client.post(
            f"/projects/song/regions/{region['id']}/export", json={"stems": ["drums.wav"]}
        )
    assert resp.status_code == 200
    body = resp.json()
    assert body["manifests"] == [
        {
            "name": f"{HIT}.json",
            "url": f"/projects/song/regions-files/{HIT}.json",
        }
    ]
    manifest = json.loads((analyzed.regions_dir / f"{HIT}.json").read_text())
    assert manifest["region_id"] == region["id"]
    assert manifest["region_name"] == "Hit"
    assert manifest["color"] == "#123456"
    assert manifest["source"] == "original"
    assert manifest["stem"] == "drums.wav"
    assert manifest["file"] == f"{HIT}.wav"
    assert manifest["bpm"] == 120.0
    assert manifest["sample_rate"] == rate
    assert (manifest["start_beat"], manifest["end_beat"]) == (2.25, 6.5)
    assert (manifest["start_bar_beat"], manifest["end_bar_beat"]) == ("1.3+0.25", "2.3+0.50")
    assert manifest["start_seconds"] == pytest.approx(1.125)
    assert manifest["end_seconds"] == pytest.approx(3.25)
    assert manifest["duration_seconds"] == pytest.approx(2.125)
    assert manifest["start_timecode"] == "0:00:01.125"
    assert manifest["beats_fingerprint"] == region["beats_fingerprint"]
    assert manifest["exported_at"].endswith("+00:00")
    frames = sf.info(analyzed.regions_dir / f"{HIT}.wav").frames
    assert abs(frames - (manifest["end_sample"] - manifest["start_sample"])) <= 1
    assert [a.name for a in analyzed.artifacts("regions")] == [f"{HIT}.wav"]
    sidecar = client.get(f"/projects/song/regions-files/{HIT}.json")
    assert sidecar.status_code == 200
    assert sidecar.headers["content-type"] == "application/json"
    assert sidecar.json()["region_id"] == region["id"]
    assert client.get("/projects/song/regions-files/other.json").status_code == 404
    (analyzed.regions_dir / "orphan.json").write_text("{}")
    assert client.get("/projects/song/regions-files/orphan.json").status_code == 404


def _seed_region_files(project: Project) -> None:
    project.regions_dir.mkdir(exist_ok=True)
    (project.regions_dir / "a__drums__original.wav").write_bytes(b"RIFF")
    (project.regions_dir / "a__drums__original.json").write_text("{}")
    (project.regions_dir / "b__drums__original.wav").write_bytes(b"RIFF")
    (project.regions_dir / "b__drums__original.json").write_text("{}")


def test_delete_region_artifact_removes_sidecar(analyzed: Project, client: TestClient) -> None:
    _seed_region_files(analyzed)
    resp = client.post(
        "/projects/song/artifacts/regions/a__drums__original.wav/delete", follow_redirects=False
    )
    assert resp.status_code == 303
    assert not (analyzed.regions_dir / "a__drums__original.wav").exists()
    assert not (analyzed.regions_dir / "a__drums__original.json").exists()
    assert (analyzed.regions_dir / "b__drums__original.json").exists()


def test_outputs_export_copies_sidecars(
    analyzed: Project, client: TestClient, tmp_path: Path
) -> None:
    _seed_region_files(analyzed)
    dest = tmp_path / "out"
    resp = client.post(
        "/projects/song/outputs/export", data={"destination": str(dest), "include_regions": "on"}
    )
    assert resp.status_code == 200
    assert sorted(p.name for p in dest.iterdir()) == [
        "a__drums__original.json",
        "a__drums__original.wav",
        "b__drums__original.json",
        "b__drums__original.wav",
    ]


def _two_tempos(project: Project) -> None:
    for name in ("drums_100bpm.wav", "bass_100bpm.wav", "drums_120bpm.wav", "ghost_100bpm.wav"):
        _add_warped(project, name)


def test_parse_source_valid() -> None:
    original = parse_source("original")
    assert (original.id, original.token, original.bpm, original.legacy) == (
        "original",
        "original",
        None,
        False,
    )
    warped = parse_source("warped@97.5")
    assert (warped.kind, warped.bpm, warped.id, warped.token) == (
        "warped",
        97.5,
        "warped@97.5",
        "warped-97.5bpm",
    )
    assert parse_source("warped@120.0").id == "warped@120"
    legacy = parse_source("warped")
    assert (legacy.legacy, legacy.bpm, legacy.id) == (True, None, "warped")


@pytest.mark.parametrize("text", ["", "Original", "warped@", "warped@abc", "warped@-1", "x"])
def test_parse_source_invalid(text: str) -> None:
    with pytest.raises(HTTPException) as info:
        parse_source(text)
    assert info.value.status_code == 422


def test_tempo_groups(analyzed: Project) -> None:
    _two_tempos(analyzed)
    groups = tempo_groups(analyzed)
    assert [g.bpm for g in groups] == [100.0, 120.0]
    assert [f.file.name for f in groups[0].files] == ["bass_100bpm.wav", "drums_100bpm.wav"]
    assert [f.stem.name for f in groups[0].files] == ["bass.wav", "drums.wav"]
    assert [f.file.name for f in groups[1].files] == ["drums_120bpm.wav"]
    assert all(f.bpm == g.bpm for g in groups for f in g.files)


def test_source_options_and_data_per_tempo(analyzed: Project, client: TestClient) -> None:
    _two_tempos(analyzed)
    body = client.get("/projects/song/waveforms/data").json()
    assert body["available_sources"] == ["original", "warped@100", "warped@120"]
    assert body["source_options"] == [
        {"id": "original", "label": "Original", "kind": "original", "bpm": None},
        {"id": "warped@100", "label": "Warped \u00b7 100 BPM", "kind": "warped", "bpm": 100.0},
        {"id": "warped@120", "label": "Warped \u00b7 120 BPM", "kind": "warped", "bpm": 120.0},
    ]
    low = client.get("/projects/song/waveforms/data?source=warped@100").json()
    assert low["source"] == "warped@100" and low["bpm"] == 100.0
    assert [lane["file"] for lane in low["lanes"]] == ["bass_100bpm.wav", "drums_100bpm.wav"]
    assert low["lanes"][0]["audio_url"].endswith("source=warped%40100&stem=bass.wav")
    assert low["beats"][1] - low["beats"][0] == pytest.approx(0.6)
    high = client.get("/projects/song/waveforms/data?source=warped@120").json()
    assert [lane["file"] for lane in high["lanes"]] == ["drums_120bpm.wav"]
    assert high["beats"][1] - high["beats"][0] == pytest.approx(0.5)


def test_legacy_warped_resolves_newest_tempo(analyzed: Project, client: TestClient) -> None:
    _two_tempos(analyzed)
    os.utime(analyzed.warped_dir / "drums_120bpm.wav", (10**9, 10**9))
    for name in ("drums_100bpm.wav", "bass_100bpm.wav", "ghost_100bpm.wav"):
        os.utime(analyzed.warped_dir / name, (1, 1))
    body = client.get("/projects/song/waveforms/data?source=warped").json()
    assert body["source"] == "warped@120"
    assert body["bpm"] == 120.0


def test_caches_separated_per_tempo(analyzed: Project, client: TestClient) -> None:
    _two_tempos(analyzed)
    client.get("/projects/song/waveforms/data?source=warped@100")
    client.get("/projects/song/waveforms/data?source=warped@120")
    cache = analyzed.path / "cache" / "waveforms"
    assert (cache / "warped-100bpm__drums_100bpm.wav.json").exists()
    assert (cache / "warped-120bpm__drums_120bpm.wav.json").exists()
    with patch.object(ui_container, "detect_onsets", return_value=FakeOnsets()):
        url = "/projects/song/waveforms/onsets?stem=drums.wav&source=warped@100"
        assert client.get(url).status_code == 200
        assert client.get(url.replace("@100", "@120")).status_code == 200
        assert (
            client.get(
                "/projects/song/waveforms/onsets?stem=bass.wav&source=warped@120"
            ).status_code
            == 404
        )
    onsets = analyzed.path / "cache" / "onsets"
    assert (onsets / "warped-100bpm__drums_100bpm.wav.json").exists()
    assert (onsets / "warped-120bpm__drums_120bpm.wav.json").exists()


def test_audio_per_tempo_uses_token_preview(
    analyzed: Project, client: TestClient, preview: FakePreview
) -> None:
    _two_tempos(analyzed)
    assert (
        client.get("/projects/song/waveforms/audio?stem=drums.wav&source=warped@100").status_code
        == 200
    )
    assert (
        client.get("/projects/song/waveforms/audio?stem=drums.wav&source=warped@120").status_code
        == 200
    )
    assert [t.name for _, t in preview.calls] == [
        "warped-100bpm__drums_100bpm.wav.wav",
        "warped-120bpm__drums_120bpm.wav.wav",
    ]


def test_unknown_or_invalid_source_errors(analyzed: Project, client: TestClient) -> None:
    _two_tempos(analyzed)
    for route in ("data", "onsets?stem=drums.wav", "audio?stem=drums.wav"):
        sep = "&" if "?" in route else "?"
        base = f"/projects/song/waveforms/{route}{sep}source="
        assert client.get(base + "warped@90").status_code == 400
        assert client.get(base + "bogus").status_code == 422


def test_region_timeline_per_tempo(analyzed: Project, client: TestClient) -> None:
    _two_tempos(analyzed)
    client.post("/projects/song/regions", json={"start_beat": 4, "end_beat": 8})
    timeline = client.get("/projects/song/regions").json()[0]["timeline"]
    assert [(t["source"], t["bpm"]) for t in timeline] == [
        ("original", None),
        ("warped@100", 100.0),
        ("warped@120", 120.0),
    ]
    assert timeline[1]["duration_seconds"] == pytest.approx(4 * 0.6)
    assert timeline[2]["duration_seconds"] == pytest.approx(4 * 0.5)


def _export(client: TestClient, source: str, stems: list[str]) -> list[str]:
    region = client.post(
        "/projects/song/regions", json={"name": "Intro", "start_beat": 4, "end_beat": 8}
    ).json()
    with patch.object(ui_container, "extract_region", return_value=FakeExtract()):
        resp = client.post(
            f"/projects/song/regions/{region['id']}/export",
            json={"source": source, "stems": stems},
        )
    assert resp.status_code == 200, resp.text
    return [f["name"] for f in resp.json()["files"]]


def test_export_names_per_source(analyzed: Project, client: TestClient) -> None:
    _two_tempos(analyzed)
    assert _export(client, "original", ["drums.wav"]) == [
        "intro__drums__original__120.00bpm__bars2.1-3.1__b4.000-8.000__"
        "0h00m02s000-0h00m04s000__s88200-176400__2.000s__44100hz.wav"
    ]
    assert _export(client, "warped@100", ["drums.wav", "bass.wav"]) == [
        "intro__bass__warped-100bpm__100.00bpm__bars2.1-3.1__b4.000-8.000__"
        "0h00m02s400-0h00m04s800__s105840-211680__2.400s__44100hz.wav",
        "intro__drums__warped-100bpm__100.00bpm__bars2.1-3.1__b4.000-8.000__"
        "0h00m02s400-0h00m04s800__s105840-211680__2.400s__44100hz.wav",
    ]
    assert _export(client, "warped@120", ["drums.wav"]) == [
        "intro__drums__warped-120bpm__120.00bpm__bars2.1-3.1__b4.000-8.000__"
        "0h00m02s000-0h00m04s000__s88200-176400__2.000s__44100hz.wav"
    ]


def test_export_sidecar_and_manifest_fields(analyzed: Project, client: TestClient) -> None:
    _two_tempos(analyzed)
    name = _export(client, "warped@100", ["drums.wav"])[0]
    sidecar = analyzed.regions_dir / (name[:-4] + ".json")
    manifest = json.loads(sidecar.read_text())
    assert manifest["source"] == "warped@100"
    assert manifest["source_token"] == "warped-100bpm"
    assert manifest["filename"] == name == manifest["file"]
    assert manifest["bpm"] == 100.0
    assert client.get(f"/projects/song/regions-files/{sidecar.name}").status_code == 200
    assert client.get(f"/projects/song/regions-files/{name}").status_code == 200


def test_export_legacy_warped_reports_canonical(analyzed: Project, client: TestClient) -> None:
    _two_tempos(analyzed)
    names = _export(client, "warped", ["drums.wav"])
    assert "__warped-" in names[0]
    manifest = json.loads((analyzed.regions_dir / (names[0][:-4] + ".json")).read_text())
    assert manifest["source"].startswith("warped@")


def test_reexport_after_change_creates_new_files(analyzed: Project, client: TestClient) -> None:
    region = client.post(
        "/projects/song/regions", json={"name": "A", "start_beat": 0, "end_beat": 2}
    ).json()
    url = f"/projects/song/regions/{region['id']}/export"
    with patch.object(ui_container, "extract_region", return_value=FakeExtract()):
        first = client.post(url, json={"stems": ["drums.wav"]}).json()["files"][0]["name"]
        again = client.post(url, json={"stems": ["drums.wav"]}).json()["files"][0]["name"]
        client.put(
            f"/projects/song/regions/{region['id']}",
            json={"name": "A", "start_beat": 0, "end_beat": 3},
        )
        moved = client.post(url, json={"stems": ["drums.wav"]}).json()["files"][0]["name"]
    assert first == again != moved
    assert len(list(analyzed.regions_dir.glob("*.wav"))) == 2


def test_export_double_underscores_collapse(analyzed: Project, client: TestClient) -> None:
    (analyzed.stems_dir / "lead__gtr.wav").write_bytes(b"x")
    region = client.post(
        "/projects/song/regions", json={"name": "a_ _b", "start_beat": 0, "end_beat": 2}
    ).json()
    fake = FakeExtract()
    with patch.object(ui_container, "extract_region", return_value=fake):
        resp = client.post(
            f"/projects/song/regions/{region['id']}/export", json={"stems": ["lead__gtr.wav"]}
        )
    name = resp.json()["files"][0]["name"]
    assert name.split("__")[1] == "lead_gtr"
    assert len(name.split("__")) == 10


def test_export_unknown_tempo(analyzed: Project, client: TestClient) -> None:
    _two_tempos(analyzed)
    region = client.post("/projects/song/regions", json={"start_beat": 0, "end_beat": 2}).json()
    url = f"/projects/song/regions/{region['id']}/export"
    assert client.post(url, json={"source": "warped@90"}).status_code == 400
    assert client.post(url, json={"source": "nope"}).status_code == 422


def test_data_lane_normalize_fields_follow_settings(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    lane = _lanes(client)[0]
    assert lane["peak_db"] == -6.0
    assert lane["lufs"] == -30.0
    assert lane["normalize_method"] == "loudness"
    assert lane["normalize_gain_db"] == pytest.approx(5.0)  # limited: -6 + 5 = -1 ceiling
    assert lane["normalize_limited"] is True
    quality.target, quality.ceiling = -33.0, 0.0
    lane = _lanes(client)[0]
    assert lane["normalize_gain_db"] == pytest.approx(-3.0)
    assert lane["normalize_limited"] is False
    quality.target = -28.0
    assert _lanes(client)[0]["normalize_gain_db"] == pytest.approx(2.0)


def test_data_lane_without_loudness_has_no_normalization(
    analyzed: Project, client: TestClient
) -> None:
    class _NoLoudness(FakeCompute):
        def execute(self, path: Path, peaks_per_second: int = 100) -> SimpleNamespace:
            result = super().execute(path, peaks_per_second)
            result.loudness = None
            return result

    with patch.object(ui_container, "compute_waveform", return_value=_NoLoudness()):
        lane = client.get("/projects/song/waveforms/data").json()["lanes"][0]
    assert lane["peak_db"] is None and lane["lufs"] is None
    assert (lane["normalize_gain_db"], lane["normalize_method"]) == (0.0, "none")


def test_old_cache_without_loudness_is_recomputed(
    analyzed: Project, client: TestClient, fake_compute: FakeCompute
) -> None:
    client.get("/projects/song/waveforms/data")
    assert len(fake_compute.calls) == 2
    cache = analyzed.path / "cache" / "waveforms" / "original__drums.wav.json"
    doc = json.loads(cache.read_text())
    for key in ("loudness_version", "peak_db", "rms_db", "lufs"):
        doc.pop(key)
    cache.write_text(json.dumps(doc))
    lanes = client.get("/projects/song/waveforms/data").json()["lanes"]
    assert len(fake_compute.calls) == 3
    assert fake_compute.calls[-1].name == "drums.wav"
    assert lanes[1]["lufs"] == -30.0
    assert json.loads(cache.read_text())["loudness_version"] == 1
    client.get("/projects/song/waveforms/data")
    assert len(fake_compute.calls) == 3


def _riff(path: Path) -> dict[bytes, bytes]:
    data = path.read_bytes()
    chunks: dict[bytes, bytes] = {}
    pos = 12
    while pos < len(data):
        cid, size = struct.unpack("<4sI", data[pos : pos + 8])
        chunks.setdefault(cid, data[pos + 8 : pos + 8 + size])
        pos += 8 + size + (size & 1)
    return chunks


def _export_json(client: TestClient, body: dict[str, object], **region: object) -> dict[str, Any]:
    created = client.post(
        "/projects/song/regions", json={"name": "Intro", "start_beat": 4, "end_beat": 8} | region
    ).json()
    with patch.object(ui_container, "extract_region", return_value=FakeExtract()):
        resp = client.post(f"/projects/song/regions/{created['id']}/export", json=body)
    assert resp.status_code == 200, resp.text
    result: dict[str, Any] = resp.json()
    return result


def _cue_count(chunks: dict[bytes, bytes]) -> int:
    return int(struct.unpack("<I", chunks[b"cue "][:4])[0])


def test_export_embeds_markers_original(analyzed: Project, client: TestClient) -> None:
    body = _export_json(client, {"stems": ["drums.wav"]}, start_beat=2.5, end_beat=6.25)
    assert body["warnings"] == []
    path = analyzed.regions_dir / body["files"][0]["name"]
    chunks = _riff(path)
    assert _cue_count(chunks) == 6
    assert b"smpl" not in chunks and b"acid" not in chunks
    assert struct.unpack("<Q", chunks[b"bext"][338:346])[0] == 55125
    manifest = json.loads(path.with_suffix(".json").read_text())
    assert manifest["markers_embedded"] is True
    assert manifest["time_reference_samples"] == manifest["start_sample"] == 55125
    labels = [m["label"] for m in manifest["markers"]]
    assert labels[0].startswith("start ") and labels[-1].startswith("end ")
    assert "Bar 2" in labels
    assert len(manifest["markers"]) == 6
    assert set(manifest["markers"][0]) == {"offset", "label", "kind"}
    frames = sf.info(path).frames
    assert abs(frames - (manifest["end_sample"] - manifest["start_sample"])) <= 1


def test_export_embeds_loop_and_tempo_for_warped(analyzed: Project, client: TestClient) -> None:
    _two_tempos(analyzed)
    body = _export_json(client, {"source": "warped@100", "stems": ["drums.wav"]}, loop=True)
    chunks = _riff(analyzed.regions_dir / body["files"][0]["name"])
    assert b"smpl" in chunks and b"acid" in chunks
    assert struct.unpack("<f", chunks[b"acid"][20:24])[0] == pytest.approx(100.0)
    assert struct.unpack("<Q", chunks[b"bext"][338:346])[0] == 105840


def test_export_without_markers(analyzed: Project, client: TestClient) -> None:
    body = _export_json(client, {"stems": ["drums.wav"], "embed_markers": False}, loop=True)
    path = analyzed.regions_dir / body["files"][0]["name"]
    chunks = _riff(path)
    assert not {b"bext", b"cue ", b"smpl", b"acid"} & set(chunks)
    manifest = json.loads(path.with_suffix(".json").read_text())
    assert manifest["markers_embedded"] is False and manifest["markers"] == []
    assert body["warnings"] == []


def test_export_writer_failure_keeps_wav(analyzed: Project, client: TestClient) -> None:
    class Broken:
        def embed(self, path: Path, metadata: object) -> None:
            raise OSError("disk full")

    with patch.object(ui_container, "wav_metadata_writer", return_value=Broken()):
        body = _export_json(client, {"stems": ["drums.wav"]})
    path = analyzed.regions_dir / body["files"][0]["name"]
    assert sf.info(path).frames == 88200
    assert len(body["warnings"]) == 1 and "disk full" in body["warnings"][0]
    manifest = json.loads(path.with_suffix(".json").read_text())
    assert manifest["markers_embedded"] is False


def test_export_name_caps_and_byte_guard(analyzed: Project, client: TestClient) -> None:
    (analyzed.stems_dir / ("s" * 100 + ".wav")).write_bytes(b"x")
    long = "x" * 80
    short = _export_json(client, {"stems": ["drums.wav"]}, name=long)["files"][0]["name"]
    assert short.split("__")[0] == "x" * 40
    trimmed = _export_json(client, {"stems": ["drums.wav"]}, name="ab" * 19 + "a- -b")
    assert trimmed["files"][0]["name"].split("__")[0] == "ab" * 19 + "a"
    body = _export_json(client, {"stems": ["s" * 100 + ".wav"]}, name=long)
    name = body["files"][0]["name"]
    parts = name.split("__")
    assert len(name.removesuffix(".wav").encode() + b".json") <= 200
    assert parts[0] == "x" * 40 and len(parts[1]) == 40
    assert len(name.encode()) <= 200


def test_export_tempo_unknown_and_original_median(analyzed: Project, client: TestClient) -> None:
    analyzed.beats_path.write_text(json.dumps({"beats": BEATS, "median_bpm": 97.456}))
    name = _export_json(client, {"stems": ["drums.wav"]})["files"][0]["name"]
    assert name.split("__")[3] == "97.46bpm"
    analyzed.beats_path.write_text(json.dumps({"beats": BEATS}))
    name = _export_json(client, {"stems": ["drums.wav"]})["files"][0]["name"]
    assert name.split("__")[3] == "nobpm"


class _VanishingCompute:
    """An audio read that loses the file mid-request, as a concurrent delete does."""

    def __init__(self, delete: bool) -> None:
        self.delete = delete

    def execute(self, path: Path, peaks_per_second: int = 100) -> SimpleNamespace:
        if self.delete:
            path.unlink()
        raise sf.LibsndfileError(2, prefix=f"Error opening {str(path)!r}: ")


def test_output_peaks_is_404_when_the_file_vanishes_mid_request(
    project: Project, ui_env: UiEnv
) -> None:
    _add_warped(project, "drums_120bpm.wav")
    client = TestClient(ui_env.app, raise_server_exceptions=False)
    with patch.object(ui_container, "compute_waveform", return_value=_VanishingCompute(True)):
        response = client.get("/projects/song/artifacts/tempo/drums_120bpm.wav/peaks")
    assert response.status_code == 404


def test_output_peaks_still_fails_loudly_for_an_unreadable_file(
    project: Project, ui_env: UiEnv
) -> None:
    path = _add_warped(project, "drums_120bpm.wav")
    client = TestClient(ui_env.app, raise_server_exceptions=False)
    with patch.object(ui_container, "compute_waveform", return_value=_VanishingCompute(False)):
        response = client.get("/projects/song/artifacts/tempo/drums_120bpm.wav/peaks")
    assert path.is_file()
    assert response.status_code == 500


def test_parse_warped_name_ignores_pitched_outputs() -> None:
    assert parse_warped_name(Path("kick_120bpm_+2st+15c.wav")) is None
    assert parse_warped_name(Path("kick_-1st+0c.wav")) is None
    assert warped_file_for(Path("kick.wav"), [Path("kick_120bpm_+2st+15c.wav")]) is None


def _bounce_stems(analyzed: Project) -> None:
    drums = analyzed.stems_dir / "drums.wav"
    bass = analyzed.stems_dir / "bass.wav"
    stereo = np.column_stack([np.full(441, 0.3), np.full(441, 0.1)]).astype(np.float32)
    sf.write(drums, np.full(441, 0.4, dtype=np.float32), 44100)
    sf.write(bass, stereo, 44100)


def _bounce(client: TestClient, analyzed: Project, mix: list[dict[str, object]]) -> Path:
    resp = client.post("/projects/song/waveforms/bounce", json={"mix": mix})
    assert resp.status_code == 200, resp.text
    return sorted(analyzed.mixdowns_dir.glob("*.wav"))[-1]


def test_bounce_pan_zero_matches_no_pan_output(analyzed: Project, client: TestClient) -> None:
    _bounce_stems(analyzed)
    without = _bounce(client, analyzed, [{"stem": "drums.wav", "gain": 1.0}])
    first = without.read_bytes()
    panned = _bounce(client, analyzed, [{"stem": "drums.wav", "gain": 1.0, "pan": 0.0}])
    assert panned.read_bytes() == first
    assert sf.info(panned).channels == 1  # compensated mono stays mono at pan 0


def test_bounce_hard_left_mono_pans_left(analyzed: Project, client: TestClient) -> None:
    _bounce_stems(analyzed)
    data = sf.read(
        _bounce(client, analyzed, [{"stem": "drums.wav", "gain": 1.0, "pan": -1.0}]),
        dtype="float32",
        always_2d=True,
    )[0]
    assert data.shape[1] == 2
    assert (data[:, 1] == 0).all()
    assert data[:, 0] == pytest.approx(np.sqrt(2) * 0.4, abs=1e-4)


def test_bounce_mono_center_follows_compensation_setting(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    _bounce_stems(analyzed)
    mix: list[dict[str, object]] = [{"stem": "drums.wav", "gain": 1.0}]
    data = sf.read(_bounce(client, analyzed, mix), dtype="float32", always_2d=True)[0]
    assert data == pytest.approx(0.4, abs=1e-4)
    quality.mono_pan_comp = False
    data = sf.read(_bounce(client, analyzed, mix), dtype="float32", always_2d=True)[0]
    assert data == pytest.approx(0.4 * np.sqrt(0.5), abs=1e-4)


def test_bounce_stereo_hard_right_keeps_right_sum(analyzed: Project, client: TestClient) -> None:
    _bounce_stems(analyzed)
    bass = sf.read(analyzed.stems_dir / "bass.wav", dtype="float32")[0]
    data = sf.read(
        _bounce(client, analyzed, [{"stem": "bass.wav", "gain": 1.0, "pan": 1.0}]),
        dtype="float32",
        always_2d=True,
    )[0]
    assert np.abs(data[:, 0]).max() < 1e-6
    assert data[:, 1] == pytest.approx(bass[:, 0] + bass[:, 1], abs=1e-5)


def test_bounce_rejects_pan_out_of_range(analyzed: Project, client: TestClient) -> None:
    _bounce_stems(analyzed)
    for pan in (1.5, -1.5):
        resp = client.post(
            "/projects/song/waveforms/bounce",
            json={"mix": [{"stem": "drums.wav", "gain": 1.0, "pan": pan}]},
        )
        assert resp.status_code == 422
    silent = client.post(
        "/projects/song/waveforms/bounce",
        json={"mix": [{"stem": "drums.wav", "gain": 0.0, "pan": -1.0}]},
    )
    assert silent.status_code == 400  # gain 0 still excludes the stem even with pan set


def test_bounce_mixes_mono_and_stereo_with_pan(analyzed: Project, client: TestClient) -> None:
    _bounce_stems(analyzed)
    bass = sf.read(analyzed.stems_dir / "bass.wav", dtype="float32")[0]
    data = sf.read(
        _bounce(
            client,
            analyzed,
            [
                {"stem": "drums.wav", "gain": 1.0, "pan": -1.0},
                {"stem": "bass.wav", "gain": 1.0, "pan": 0.0},
            ],
        ),
        dtype="float32",
        always_2d=True,
    )[0]
    assert data.shape[1] == 2
    assert data[:, 1] == pytest.approx(bass[:, 1], abs=1e-4)


def _mixdown(client: TestClient, analyzed: Project, mix: list[dict[str, object]]) -> Path:
    region = client.post("/projects/song/regions", json={"start_beat": 0, "end_beat": 4})
    resp = client.post(
        f"/projects/song/regions/{region.json()['id']}/mixdown",
        json={"mix": mix, "embed_markers": False},  # markers carry ids and timestamps
    )
    assert resp.status_code == 200, resp.text
    return analyzed.regions_dir / resp.json()["files"][0]["name"]


def test_mixdown_pan_zero_matches_no_pan_output(analyzed: Project, client: TestClient) -> None:
    _bounce_stems(analyzed)
    without = _mixdown(client, analyzed, [{"stem": "drums.wav", "gain": 1.0}])
    first = without.read_bytes()
    panned = _mixdown(client, analyzed, [{"stem": "drums.wav", "gain": 1.0, "pan": 0.0}])
    assert panned.read_bytes() == first
    assert sf.info(panned).channels == 1


def test_mixdown_hard_left_mono_pans_left(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    _bounce_stems(analyzed)
    # peak mode: the padded DC bus stays under the ceiling, so pan geometry is exact
    quality.mix_render_mode = "peak"
    path = _mixdown(client, analyzed, [{"stem": "drums.wav", "gain": 1.0, "pan": -1.0}])
    data = sf.read(path, dtype="float32", always_2d=True)[0][:441]
    assert data.shape[1] == 2
    assert (data[:, 1] == 0).all()
    assert data[:, 0] == pytest.approx(np.sqrt(2) * 0.4, abs=1e-4)


def test_mixdown_mono_center_follows_compensation_setting(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    _bounce_stems(analyzed)
    quality.mix_render_mode = "peak"  # keep the render policy out of the pan-geometry check
    mix: list[dict[str, object]] = [{"stem": "drums.wav", "gain": 1.0}]
    data = sf.read(_mixdown(client, analyzed, mix), dtype="float32", always_2d=True)[0][:441]
    assert data == pytest.approx(0.4, abs=1e-4)
    quality.mono_pan_comp = False
    data = sf.read(_mixdown(client, analyzed, mix), dtype="float32", always_2d=True)[0][:441]
    assert data == pytest.approx(0.4 * np.sqrt(0.5), abs=1e-4)


def test_mixdown_rejects_pan_out_of_range(analyzed: Project, client: TestClient) -> None:
    _bounce_stems(analyzed)
    region_id = client.post("/projects/song/regions", json={"start_beat": 0, "end_beat": 4}).json()[
        "id"
    ]
    resp = client.post(
        f"/projects/song/regions/{region_id}/mixdown",
        json={"mix": [{"stem": "drums.wav", "gain": 1.0, "pan": 1.5}]},
    )
    assert resp.status_code == 422


# -- Task 9: Browser playback media types -----------------------------------


def test_media_type_for_mpeg_family() -> None:
    from infamous_audio.ui.waveform_routes import _media_type

    assert _media_type(Path("a.mpeg")) == "audio/mpeg"
    assert _media_type(Path("a.mpg")) == "audio/mpeg"
    assert _media_type(Path("a.mpga")) == "audio/mpeg"
    assert _media_type(Path("a.mp2")) == "audio/mpeg"
    assert _media_type(Path("a.wave")) == "audio/wav"


def test_undecodable_suffixes_for_preview() -> None:
    from infamous_audio.ui.waveform_routes import _UNDECODABLE

    assert ".mp2" in _UNDECODABLE
    assert ".caf" in _UNDECODABLE
    assert ".aifc" in _UNDECODABLE


def _sine_stems(analyzed: Project) -> None:
    t = np.arange(96000) / 48000.0
    sf.write(
        analyzed.stems_dir / "drums.wav",
        (0.5 * np.sin(2 * np.pi * 440 * t)).astype(np.float32),
        48000,
    )
    sf.write(
        analyzed.stems_dir / "bass.wav",
        (0.4 * np.sin(2 * np.pi * 220 * t)).astype(np.float32),
        48000,
    )


def test_bounce_loudness_mode_normalizes_to_target(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    _sine_stems(analyzed)
    out = _bounce(
        client, analyzed, [{"stem": "drums.wav", "gain": 1.0}, {"stem": "bass.wav", "gain": 1.0}]
    )
    y, sr = sf.read(out, dtype="float64", always_2d=True)
    stats = measure_loudness(y, sr)
    assert stats.lufs == pytest.approx(quality.target, abs=0.3)
    assert true_peak(y) <= 10 ** (quality.ceiling / 20) * 1.001  # read-back honors the ceiling


def test_bounce_peak_mode_scales_to_ceiling(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    _sine_stems(analyzed)
    quality.mix_render_mode = "peak"
    out = _bounce(client, analyzed, [{"stem": "drums.wav", "gain": 4.0}])  # hot: 2.0 peak
    y, sr = sf.read(out, dtype="float64", always_2d=True)
    assert true_peak(y) == pytest.approx(10 ** (quality.ceiling / 20), rel=1e-3)


def test_bounce_peak_mode_ceiling_zero(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    _sine_stems(analyzed)
    quality.mix_render_mode, quality.ceiling = "peak", 0.0
    out = _bounce(client, analyzed, [{"stem": "drums.wav", "gain": 4.0}])
    y, _ = sf.read(out, dtype="float64", always_2d=True)
    assert float(np.abs(y).max()) <= 1.0


def test_mixdown_loudness_mode_normalizes_to_target(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    _sine_stems(analyzed)
    out = _mixdown(
        client, analyzed, [{"stem": "drums.wav", "gain": 1.0}, {"stem": "bass.wav", "gain": 1.0}]
    )
    y, sr = sf.read(out, dtype="float64", always_2d=True)
    stats = measure_loudness(y, sr)
    assert stats.lufs == pytest.approx(quality.target, abs=0.3)


def test_mixdown_loudness_mode_with_loop_count(
    analyzed: Project, client: TestClient, quality: _Quality
) -> None:
    _sine_stems(analyzed)
    region = client.post("/projects/song/regions", json={"start_beat": 0, "end_beat": 4}).json()
    resp = client.post(
        f"/projects/song/regions/{region['id']}/mixdown",
        json={
            "mix": [{"stem": "drums.wav", "gain": 1.0}],
            "embed_markers": False,
            "loop_count": 2,
        },
    )
    assert resp.status_code == 200, resp.text
    out = analyzed.regions_dir / resp.json()["files"][0]["name"]
    y, sr = sf.read(out, dtype="float64", always_2d=True)
    assert y.shape[0] == 4 * sr  # 2 s region span tiled twice (4 s), any sample rate
    assert true_peak(y) <= 10 ** (quality.ceiling / 20) * 1.001
