"""Tests for LocatorStore."""

from __future__ import annotations

from pathlib import Path

import pytest

from infamous_audio.ui.locator import LocatorStore


def test_missing_file_is_none(tmp_path: Path) -> None:
    assert LocatorStore(tmp_path / "locator.json").get() is None


def test_roundtrip(tmp_path: Path) -> None:
    store = LocatorStore(tmp_path / "sub" / "locator.json")
    store.set(4.5)
    assert store.get() == 4.5
    store.set(None)
    assert store.get() is None


@pytest.mark.parametrize(
    "text", ["not json", "[]", '{"beat": "x"}', '{"beat": -3}', '{"beat": Infinity}', ""]
)
def test_corrupt_file_is_none(tmp_path: Path, text: str) -> None:
    path = tmp_path / "locator.json"
    path.write_text(text)
    assert LocatorStore(path).get() is None
