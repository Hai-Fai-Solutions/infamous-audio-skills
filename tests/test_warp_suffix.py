"""Tests for warp output suffix selection."""

from pathlib import Path

from test_application import _Records, _Stretcher, _warp_take


def test_warp_output_suffix_is_wav_for_unwritable_source(tmp_path: Path) -> None:
    stretcher, records = _Stretcher(), _Records()
    result = _warp_take(stretcher, records).execute(
        Path("beats.json"), [Path("kick.wma")], tmp_path, 120.0, [], 4
    )
    assert result.outputs == [tmp_path / "kick_120bpm.wav"]


def test_warp_output_suffix_keeps_mp3(tmp_path: Path) -> None:
    stretcher, records = _Stretcher(), _Records()
    result = _warp_take(stretcher, records).execute(
        Path("beats.json"), [Path("kick.mp3")], tmp_path, 120.0, [], 4
    )
    assert result.outputs == [tmp_path / "kick_120bpm.mp3"]
