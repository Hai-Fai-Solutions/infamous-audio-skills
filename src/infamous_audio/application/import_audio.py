"""Import audio files: probe-and-copy, else transcode to WAV."""

from __future__ import annotations

from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from infamous_audio.domain.audio_formats import is_accepted_suffix
from infamous_audio.domain.errors import AudioWorkflowError


@dataclass(frozen=True)
class ImportedFile:
    """A file that was successfully imported."""

    source: Path
    stored: Path


@dataclass(frozen=True)
class RejectedFile:
    """A file that could not be imported."""

    source: Path
    reason: str


@dataclass(frozen=True)
class ImportResult:
    """Result of an import operation."""

    imported: tuple[ImportedFile, ...] = ()
    rejected: tuple[RejectedFile, ...] = ()


class ImportAudio:
    """Accept or reject files, delegate accepted ones to the importer."""

    def __init__(self, importer: Any) -> None:
        self._importer = importer

    def execute(self, sources: Sequence[Path], dest_dir: Path) -> ImportResult:
        imported: list[ImportedFile] = []
        rejected: list[RejectedFile] = []
        for source in sources:
            suffix = Path(source).suffix
            if not is_accepted_suffix(suffix):
                rejected.append(RejectedFile(source, f"unsupported suffix: {suffix}"))
                continue
            try:
                stored = self._importer.import_file(source, dest_dir)
                imported.append(ImportedFile(source, stored))
            except AudioWorkflowError as exc:
                rejected.append(RejectedFile(source, str(exc)))
        return ImportResult(tuple(imported), tuple(rejected))
