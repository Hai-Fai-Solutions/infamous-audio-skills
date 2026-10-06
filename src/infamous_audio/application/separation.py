"""Split a mix into stems, or take one stem out of it."""

from __future__ import annotations

import shutil
from collections.abc import Callable
from datetime import datetime
from pathlib import Path

from infamous_audio.application.ports import (
    SeparationRecordStore,
    SeparationResult,
    StemSeparator,
)
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.separation import (
    ModelRef,
    SeparationMode,
    SeparationRecord,
    output_name,
)

STEMS_DIR = "stems"
MIXDOWNS_DIR = "mixdowns"
WORK_DIR = ".separation-work"


class SeparateMix:
    """Run a separator into a scratch folder, then replace the outputs in one go.

    Nothing in `stems/` or `mixdowns/` is touched until every file is finished,
    so a failed or cancelled run leaves earlier results as they were.
    """

    def __init__(
        self,
        separator: StemSeparator,
        records: SeparationRecordStore,
        clock: Callable[[], datetime],
    ):
        self._separator, self._records, self._clock = separator, records, clock

    def run(
        self,
        source: Path,
        project_dir: Path,
        model: ModelRef,
        mode: SeparationMode,
        on_progress: Callable[[float], None],
        cancel: CancelToken,
    ) -> tuple[Path, ...]:
        workdir = project_dir / WORK_DIR
        out_dir = workdir / "out"
        try:
            if workdir.exists():
                shutil.rmtree(workdir)
            out_dir.mkdir(parents=True)
            result = self._separator.separate(source, out_dir, model, mode, on_progress, cancel)
            if cancel.cancelled:
                raise AudioWorkflowError("Separation was cancelled.")
            return self._publish(source, project_dir, model, mode, result)
        finally:
            shutil.rmtree(workdir, ignore_errors=True)

    def _publish(
        self,
        source: Path,
        project_dir: Path,
        model: ModelRef,
        mode: SeparationMode,
        result: SeparationResult,
    ) -> tuple[Path, ...]:
        moves: list[tuple[Path, Path]] = []
        for output in result.outputs:
            folder = project_dir / (MIXDOWNS_DIR if output.removed else STEMS_DIR)
            name = output_name(source.stem, model, output.kind, output.removed)
            moves.append((output.path, folder / f"{name}.wav"))
        for _, target in moves:
            target.parent.mkdir(parents=True, exist_ok=True)
        for temp, target in moves:
            temp.replace(target)
        record = SeparationRecord(
            source=source.name,
            mode=mode,
            helper=result.helper,
            model=model,
            created=self._clock(),
        )
        for _, target in moves:
            self._records.save(record, target)
        return tuple(target for _, target in moves)
