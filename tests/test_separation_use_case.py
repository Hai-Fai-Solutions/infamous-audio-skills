from collections.abc import Callable
from datetime import datetime
from pathlib import Path

import pytest

from infamous_audio.application.ports import SeparationOutput, SeparationResult
from infamous_audio.application.separation import RECORD_SUFFIX, SeparateMix
from infamous_audio.domain.errors import AudioWorkflowError, JobCancelled
from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.separation import (
    HelperVersion,
    ModelRef,
    RemoveKind,
    SeparateAll,
    SeparationMode,
    SeparationRecord,
    StemKind,
)

MODEL = ModelRef("htdemucs", "r1")
HELPER = HelperVersion("1.0.0", 1)
NOW = datetime(2026, 1, 1)


class FakeSeparator:
    def __init__(
        self,
        fail_after: int | None = None,
        cancel_during: bool = False,
        bogus: Callable[[Path, Path], tuple[SeparationOutput, ...]] | None = None,
    ) -> None:
        self.fail_after = fail_after
        self.cancel_during = cancel_during
        self.bogus = bogus

    def separate(
        self,
        source: Path,
        out_dir: Path,
        model: ModelRef,
        mode: SeparationMode,
        on_progress: Callable[[float], None],
        cancel: CancelToken,
    ) -> SeparationResult:
        if self.bogus is not None:
            return SeparationResult(HELPER, self.bogus(out_dir, source))
        if isinstance(mode, SeparateAll):
            plan = [(k, False) for k in StemKind]
        else:
            plan = [(mode.kind, True)]
        outputs: list[SeparationOutput] = []
        for index, (kind, removed) in enumerate(plan):
            if self.fail_after is not None and index >= self.fail_after:
                raise RuntimeError("boom")
            path = out_dir / f"{kind.value}{'_removed' if removed else ''}.wav"
            path.write_bytes(b"new-" + kind.value.encode())
            outputs.append(SeparationOutput(kind, removed, path))
            on_progress((index + 1) / len(plan))
        if self.cancel_during:
            cancel.cancel()
        return SeparationResult(HELPER, tuple(outputs))


class MemoryRecords:
    def __init__(self) -> None:
        self.saved: list[tuple[SeparationRecord, Path]] = []

    def save(self, record: SeparationRecord, audio_path: Path) -> None:
        self.saved.append((record, audio_path))

    def load(self, audio_path: Path) -> SeparationRecord | None:
        return None


def _use_case(separator: FakeSeparator) -> tuple[SeparateMix, MemoryRecords]:
    records = MemoryRecords()
    return SeparateMix(separator, records, lambda: NOW), records


def _source(tmp_path: Path) -> Path:
    path = tmp_path / "mix.wav"
    path.write_bytes(b"src")
    return path


def _project(tmp_path: Path) -> Path:
    project = tmp_path / "proj"
    project.mkdir()
    return project


def _noop(_progress: float) -> None:
    pass


def test_separate_all_moves_stems_into_stems_dir_with_names(tmp_path: Path) -> None:
    use_case, _ = _use_case(FakeSeparator())
    project = _project(tmp_path)
    result = use_case.run(_source(tmp_path), project, MODEL, SeparateAll(), _noop, CancelToken())
    expected = {
        project / "stems" / f"mix__htdemucs__{k}.wav" for k in ("drums", "bass", "vocals", "other")
    }
    assert set(result) == expected
    for kind in StemKind:
        assert (project / "stems" / f"mix__htdemucs__{kind.value}.wav").read_bytes() == (
            b"new-" + kind.value.encode()
        )
    assert all(p.exists() for p in expected)
    assert not (project / ".separation-work").exists()


def test_remove_writes_no_kind_into_mixdowns(tmp_path: Path) -> None:
    use_case, _ = _use_case(FakeSeparator())
    project = _project(tmp_path)
    result = use_case.run(
        _source(tmp_path), project, MODEL, RemoveKind(StemKind.BASS), _noop, CancelToken()
    )
    assert result == (project / "mixdowns" / "mix__htdemucs__no_bass.wav",)
    assert result[0].read_bytes() == b"new-bass"
    assert not (project / "stems").exists()


def test_records_written_next_to_each_output(tmp_path: Path) -> None:
    use_case, records = _use_case(FakeSeparator())
    project = _project(tmp_path)
    mode = RemoveKind(StemKind.BASS)
    result = use_case.run(_source(tmp_path), project, MODEL, mode, _noop, CancelToken())
    assert [path for _, path in records.saved] == list(result)
    record = records.saved[0][0]
    assert record.helper == HELPER
    assert record.model == MODEL
    assert record.mode == mode
    assert record.source == "mix.wav"
    assert record.created == NOW


def test_rerun_replaces_outputs_whole(tmp_path: Path) -> None:
    project = _project(tmp_path)
    stems = project / "stems"
    stems.mkdir()
    old_bass = stems / "mix__htdemucs__bass.wav"
    old_drums = stems / "mix__htdemucs__drums.wav"
    old_bass.write_bytes(b"old-bass")
    old_drums.write_bytes(b"old-drums")
    for old in (old_bass, old_drums):  # our own earlier outputs carry a record
        old.with_name(old.name + RECORD_SUFFIX).write_text("{}")

    use_case, _ = _use_case(FakeSeparator())
    use_case.run(_source(tmp_path), project, MODEL, SeparateAll(), _noop, CancelToken())
    assert old_bass.read_bytes() == b"new-bass"
    assert old_drums.read_bytes() == b"new-drums"

    old_bass.write_bytes(b"old-bass")
    old_drums.write_bytes(b"old-drums")
    for old in (old_bass, old_drums):
        old.with_name(old.name + RECORD_SUFFIX).write_text("{}")
    failing, _ = _use_case(FakeSeparator(fail_after=2))
    with pytest.raises(RuntimeError):
        failing.run(_source(tmp_path), project, MODEL, SeparateAll(), _noop, CancelToken())
    assert old_bass.read_bytes() == b"old-bass"
    assert old_drums.read_bytes() == b"old-drums"
    assert not (project / ".separation-work").exists()
    assert sorted(p.name for p in stems.glob("*.wav")) == [
        "mix__htdemucs__bass.wav",
        "mix__htdemucs__drums.wav",
        "mix__htdemucs__other.wav",
        "mix__htdemucs__vocals.wav",
    ]


def test_cancel_removes_temp_output_and_raises(tmp_path: Path) -> None:
    project = _project(tmp_path)
    use_case, records = _use_case(FakeSeparator(cancel_during=True))
    with pytest.raises(JobCancelled):
        use_case.run(_source(tmp_path), project, MODEL, SeparateAll(), _noop, CancelToken())
    assert not (project / ".separation-work").exists()
    assert not (project / "stems").exists()
    assert records.saved == []


def test_cancel_during_publish_window_still_completes(tmp_path: Path) -> None:
    """Once publishing has started, files are replaced, so the run reports success."""
    project = _project(tmp_path)
    cancel = CancelToken()

    class CancellingRecords(MemoryRecords):
        def save(self, record: SeparationRecord, audio_path: Path) -> None:
            super().save(record, audio_path)
            cancel.cancel()

    records = CancellingRecords()
    use_case = SeparateMix(FakeSeparator(), records, lambda: NOW)
    result = use_case.run(_source(tmp_path), project, MODEL, SeparateAll(), _noop, cancel)
    assert len(result) == 4 and all(p.exists() for p in result)
    assert len(records.saved) == 4


def test_stale_workdir_from_crashed_run_is_cleared(tmp_path: Path) -> None:
    project = _project(tmp_path)
    leftover = project / ".separation-work" / "out" / "junk.wav"
    leftover.parent.mkdir(parents=True)
    leftover.write_bytes(b"junk")
    use_case, _ = _use_case(FakeSeparator())
    result = use_case.run(
        _source(tmp_path), project, MODEL, RemoveKind(StemKind.BASS), _noop, CancelToken()
    )
    assert len(result) == 1
    assert not (project / ".separation-work").exists()
    assert not (project / "mixdowns" / "junk.wav").exists()


def test_stale_record_is_removed_before_replacing(tmp_path: Path) -> None:
    project = _project(tmp_path)
    target = project / "mixdowns" / "mix__htdemucs__no_bass.wav"
    target.parent.mkdir()
    target.write_bytes(b"old")
    sidecar = target.with_name(target.name + ".separation.json")
    sidecar.write_text("{}")
    use_case, _ = _use_case(FakeSeparator())
    use_case.run(_source(tmp_path), project, MODEL, RemoveKind(StemKind.BASS), _noop, CancelToken())
    assert not sidecar.exists()


def _reject(
    tmp_path: Path,
    bogus: Callable[[Path, Path], tuple[SeparationOutput, ...]],
    mode: SeparationMode,
) -> None:
    project = _project(tmp_path)
    source = _source(tmp_path)
    mixdowns = project / "mixdowns"
    mixdowns.mkdir()
    old = mixdowns / "mix__htdemucs__no_bass.wav"
    old.write_bytes(b"old")
    use_case, records = _use_case(FakeSeparator(bogus=bogus))
    with pytest.raises(AudioWorkflowError):
        use_case.run(source, project, MODEL, mode, _noop, CancelToken())
    assert old.read_bytes() == b"old"
    assert source.read_bytes() == b"src"
    assert not (project / ".separation-work").exists()
    assert [p.name for p in mixdowns.iterdir()] == [old.name]
    assert records.saved == []


BASS = RemoveKind(StemKind.BASS)
ALL = SeparateAll()


def test_rejects_output_outside_out_dir(tmp_path: Path) -> None:
    _reject(tmp_path, lambda out, src: (SeparationOutput(StemKind.BASS, True, src),), BASS)


def test_rejects_missing_file(tmp_path: Path) -> None:
    _reject(
        tmp_path, lambda out, src: (SeparationOutput(StemKind.BASS, True, out / "nope.wav"),), BASS
    )


def _write(path: Path) -> Path:
    path.write_bytes(b"x")
    return path


def test_rejects_wrong_kind(tmp_path: Path) -> None:
    _reject(
        tmp_path,
        lambda out, src: (SeparationOutput(StemKind.DRUMS, True, _write(out / "a.wav")),),
        BASS,
    )


def test_rejects_zero_outputs(tmp_path: Path) -> None:
    _reject(tmp_path, lambda out, src: (), BASS)


def test_rejects_duplicate_target(tmp_path: Path) -> None:
    _reject(
        tmp_path,
        lambda out, src: (
            SeparationOutput(StemKind.BASS, True, _write(out / "a.wav")),
            SeparationOutput(StemKind.BASS, True, _write(out / "b.wav")),
        ),
        BASS,
    )


def _all(out: Path, kinds: list[StemKind], removed: bool = False) -> tuple[SeparationOutput, ...]:
    return tuple(SeparationOutput(k, removed, _write(out / f"{k.value}.wav")) for k in kinds)


def test_rejects_three_of_four_stems_in_all_mode(tmp_path: Path) -> None:
    _reject(
        tmp_path, lambda out, src: _all(out, [StemKind.DRUMS, StemKind.BASS, StemKind.VOCALS]), ALL
    )


def test_rejects_removed_output_in_all_mode(tmp_path: Path) -> None:
    _reject(tmp_path, lambda out, src: _all(out, list(StemKind), removed=True), ALL)


def test_rejects_two_outputs_sharing_one_path(tmp_path: Path) -> None:
    def shared(out: Path, src: Path) -> tuple[SeparationOutput, ...]:
        same = _write(out / "same.wav")
        return tuple(SeparationOutput(k, False, same) for k in StemKind)

    _reject(tmp_path, shared, ALL)


def test_rejects_symlink_outside_out_dir_pointing_inside(tmp_path: Path) -> None:
    def linked(out: Path, src: Path) -> tuple[SeparationOutput, ...]:
        real = _write(out / "a.wav")
        link = out.parent.parent.parent / "link.wav"
        link.symlink_to(real)
        return (SeparationOutput(StemKind.BASS, True, link),)

    _reject(tmp_path, linked, BASS)


def test_rejects_symlink_inside_out_dir_pointing_at_source(tmp_path: Path) -> None:
    def linked(out: Path, src: Path) -> tuple[SeparationOutput, ...]:
        link = out / "a.wav"
        link.symlink_to(src)
        return (SeparationOutput(StemKind.BASS, True, link),)

    _reject(tmp_path, linked, BASS)


def test_existing_file_without_a_record_is_never_replaced(tmp_path: Path) -> None:
    """A user's own file that happens to have an output's name is an original."""
    project = _project(tmp_path)
    stems = project / "stems"
    stems.mkdir()
    mine = stems / "mix__htdemucs__drums.wav"
    mine.write_bytes(b"my own recording")
    use_case, records = _use_case(FakeSeparator())
    with pytest.raises(AudioWorkflowError, match="mix__htdemucs__drums.wav"):
        use_case.run(_source(tmp_path), project, MODEL, SeparateAll(), _noop, CancelToken())
    assert mine.read_bytes() == b"my own recording"
    assert sorted(p.name for p in stems.iterdir()) == ["mix__htdemucs__drums.wav"]
    assert records.saved == []
    assert not (project / ".separation-work").exists()
