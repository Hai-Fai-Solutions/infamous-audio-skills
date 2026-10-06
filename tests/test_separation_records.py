from datetime import datetime
from pathlib import Path

from infamous_audio.adapters.separation.records_json import (
    JsonSeparationRecordStore,
    separation_sidecar_path,
)
from infamous_audio.application.separation import RECORD_SUFFIX
from infamous_audio.domain.separation import (
    HelperVersion,
    ModelRef,
    RemoveKind,
    SeparateAll,
    SeparationRecord,
    StemKind,
)


def _record(mode: SeparateAll | RemoveKind) -> SeparationRecord:
    return SeparationRecord(
        source="mix.wav",
        mode=mode,
        helper=HelperVersion("1.2.3", 1),
        model=ModelRef("htdemucs", "r1"),
        created=datetime(2026, 1, 2, 3, 4, 5),
    )


def test_sidecar_path_appends_separation_json(tmp_path: Path) -> None:
    assert separation_sidecar_path(tmp_path / "a.wav").name == "a.wav.separation.json"


def test_record_store_round_trip(tmp_path: Path) -> None:
    store = JsonSeparationRecordStore()
    audio = tmp_path / "a.wav"
    for mode in (SeparateAll(), RemoveKind(StemKind.BASS)):
        record = _record(mode)
        store.save(record, audio)
        assert store.load(audio) == record


def test_record_store_returns_none_for_missing_or_corrupt(tmp_path: Path) -> None:
    store = JsonSeparationRecordStore()
    audio = tmp_path / "a.wav"
    assert store.load(audio) is None
    separation_sidecar_path(audio).write_text("{not json")
    assert store.load(audio) is None
    separation_sidecar_path(audio).write_text('{"source": "x"}')
    assert store.load(audio) is None


def test_sidecar_name_uses_the_application_suffix(tmp_path: Path) -> None:
    p = tmp_path / "a.wav"
    assert separation_sidecar_path(p).name == p.name + RECORD_SUFFIX
