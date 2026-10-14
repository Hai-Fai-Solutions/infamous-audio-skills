"""Tests for the plugin store."""

from __future__ import annotations

from pathlib import Path

from infamous_audio.domain.plugins import PluginStore


def test_empty_store_returns_none(tmp_path: Path) -> None:
    store = PluginStore(tmp_path / "plugins.json")
    assert store.get_compressor("kick.wav") is None


def test_set_and_get_compressor(tmp_path: Path) -> None:
    store = PluginStore(tmp_path / "plugins.json")
    params = {"model": "vca", "threshold_db": -18.0, "ratio": 4.0}
    store.set_compressor("kick.wav", params)
    assert store.get_compressor("kick.wav") == params


def test_remove_compressor(tmp_path: Path) -> None:
    store = PluginStore(tmp_path / "plugins.json")
    store.set_compressor("kick.wav", {"model": "vca"})
    store.remove_compressor("kick.wav")
    assert store.get_compressor("kick.wav") is None


def test_corrupt_file_reads_empty(tmp_path: Path) -> None:
    path = tmp_path / "plugins.json"
    path.write_text("not json")
    store = PluginStore(path)
    assert store.get_compressor("kick.wav") is None


def test_list_stems(tmp_path: Path) -> None:
    store = PluginStore(tmp_path / "plugins.json")
    store.set_compressor("kick.wav", {"model": "vca"})
    store.set_compressor("snare.wav", {"model": "vca"})
    assert set(store.list_stems()) == {"kick.wav", "snare.wav"}


def test_history_roundtrip(tmp_path: Path) -> None:
    store = PluginStore(tmp_path / "plugins.json")
    store.set_compressor("kick.wav", {"model": "vca"})
    history = [{"preset": "drums", "params": {"model": "vca"}}]
    store.set_history("kick.wav", history)
    assert store.get_history("kick.wav") == history
