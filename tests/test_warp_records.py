from datetime import datetime
from pathlib import Path

from infamous_audio.adapters.audio.warp_records_json import JsonWarpRecordStore
from infamous_audio.application.ports import WarpRecord
from infamous_audio.domain.pitch import Pitch

CREATED = datetime(2026, 10, 5, 12, 30, 0)


def test_save_then_load_round_trips(tmp_path: Path) -> None:
    store = JsonWarpRecordStore()
    audio = tmp_path / "kick_120bpm_+2st+15c.wav"
    record = WarpRecord("kick", 120.0, Pitch(2, 15), CREATED)
    store.save(record, audio)
    assert store.load(audio) == record


def test_pitch_only_record_has_no_bpm(tmp_path: Path) -> None:
    store = JsonWarpRecordStore()
    audio = tmp_path / "kick_-1st+0c.wav"
    record = WarpRecord("kick", None, Pitch(-1, 0), CREATED)
    store.save(record, audio)
    assert store.load(audio) == record


def test_load_missing_returns_none(tmp_path: Path) -> None:
    assert JsonWarpRecordStore().load(tmp_path / "nothing.wav") is None


def test_load_corrupt_json_returns_none(tmp_path: Path) -> None:
    audio = tmp_path / "kick_120bpm.wav"
    (tmp_path / "kick_120bpm.wav.json").write_text("{not json")
    assert JsonWarpRecordStore().load(audio) is None


def test_sidecar_sits_beside_the_audio(tmp_path: Path) -> None:
    audio = tmp_path / "kick_120bpm.wav"
    JsonWarpRecordStore().save(WarpRecord("kick", 120.0, Pitch.NONE, CREATED), audio)
    assert (tmp_path / "kick_120bpm.wav.json").is_file()
