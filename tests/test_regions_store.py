"""Tests for the regions store and slugify."""

from __future__ import annotations

import json
from pathlib import Path

from infamous_audio.ui.regions import PALETTE, Anchor, RegionInput, RegionStore, slugify


def test_slugify() -> None:
    assert slugify("Verse 1!") == "verse-1"
    assert slugify("  A__B  ") == "a-b"
    assert slugify("???") == "region"
    assert slugify("") == "region"


def test_empty_store(tmp_path: Path) -> None:
    assert RegionStore(tmp_path / "regions.json").list() == []


def test_create_defaults_and_persist(tmp_path: Path) -> None:
    path = tmp_path / "regions.json"
    store = RegionStore(path)
    first = store.create(RegionInput(start_beat=0, end_beat=4))
    second = store.create(RegionInput(start_beat=4, end_beat=8))
    assert first.name == "Region 1"
    assert second.name == "Region 2"
    assert first.color == PALETTE[0]
    assert second.color == PALETTE[1]
    assert len(first.id) == 8
    assert [r.id for r in RegionStore(path).list()] == [first.id, second.id]


def test_color_cycles(tmp_path: Path) -> None:
    store = RegionStore(tmp_path / "regions.json")
    regions = [store.create(RegionInput(start_beat=0, end_beat=1)) for _ in range(9)]
    assert regions[8].color == PALETTE[0]


def test_update_and_delete(tmp_path: Path) -> None:
    store = RegionStore(tmp_path / "regions.json")
    region = store.create(RegionInput(name="Intro", start_beat=0, end_beat=4))
    updated = store.update(
        region.id,
        RegionInput(
            name="Verse", color="#000000", start_beat=4, end_beat=8, loop=True, stems=["a.wav"]
        ),
    )
    assert updated is not None
    assert (updated.name, updated.color, updated.loop, updated.stems) == (
        "Verse",
        "#000000",
        True,
        ["a.wav"],
    )
    assert store.get(region.id) == updated
    assert store.update("nope", RegionInput(start_beat=0, end_beat=1)) is None
    assert store.delete(region.id) is True
    assert store.delete(region.id) is False
    assert store.list() == []


def test_corrupt_file_reads_empty(tmp_path: Path) -> None:
    path = tmp_path / "regions.json"
    path.write_text("not json")
    assert RegionStore(path).list() == []


def test_float_positions_anchor_roundtrip(tmp_path: Path) -> None:
    path = tmp_path / "regions.json"
    store = RegionStore(path)
    anchor = Anchor(start_seconds=1.0, end_seconds=2.0, fingerprint="abc")
    region = store.create(RegionInput(start_beat=0.25, end_beat=1.5), anchor)
    assert (region.start_beat, region.end_beat) == (0.25, 1.5)
    assert RegionStore(path).get(region.id) == region
    moved = store.reanchor(region.id, 1.0, 2.0, Anchor(3.0, 4.0, "def"))
    assert moved is not None
    assert (moved.anchor_start_seconds, moved.beats_fingerprint) == (3.0, "def")
    assert store.reanchor("nope", 0, 1, anchor) is None
    updated = store.update(region.id, RegionInput(start_beat=0, end_beat=1))
    assert updated is not None
    assert updated.beats_fingerprint == "def"


def test_legacy_integer_file_loads(tmp_path: Path) -> None:
    path = tmp_path / "regions.json"
    path.write_text(
        json.dumps(
            [
                {
                    "id": "a",
                    "name": "n",
                    "color": "#fff",
                    "start_beat": 1,
                    "end_beat": 3,
                    "loop": False,
                    "stems": [],
                }
            ]
        )
    )
    region = RegionStore(path).list()[0]
    assert (region.start_beat, region.end_beat) == (1.0, 3.0)
    assert region.anchor_start_seconds is None
    assert region.beats_fingerprint == ""
