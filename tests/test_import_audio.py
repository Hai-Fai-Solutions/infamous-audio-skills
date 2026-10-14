"""Tests for the ImportAudio use case."""

from pathlib import Path

from infamous_audio.application.import_audio import ImportAudio
from infamous_audio.domain.errors import AudioWorkflowError


class _StubImporter:
    def __init__(self, fail: set[str]) -> None:
        self.fail = fail
        self.calls: list[tuple[Path, Path]] = []

    def import_file(self, source: Path, dest_dir: Path) -> Path:
        self.calls.append((source, dest_dir))
        if source.name in self.fail:
            raise AudioWorkflowError("bad")
        return dest_dir / "x.wav"


def test_import_accepts_valid_and_reports_rejections(tmp_path: Path) -> None:
    importer = _StubImporter(fail={"skip.m4a"})
    result = ImportAudio(importer).execute([Path("a.wav"), Path("skip.m4a")], tmp_path)
    assert [f.source for f in result.imported] == [Path("a.wav")]
    assert [r.source for r in result.rejected] == [Path("skip.m4a")]
    assert result.rejected[0].reason == "bad"


def test_import_rejects_unknown_suffix_before_calling_importer(tmp_path: Path) -> None:
    importer = _StubImporter(fail=set())
    result = ImportAudio(importer).execute([Path("notes.txt")], tmp_path)
    assert result.imported == ()
    assert result.rejected[0].reason == "unsupported suffix: .txt"
    assert importer.calls == []
