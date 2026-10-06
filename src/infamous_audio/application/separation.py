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
from infamous_audio.domain.errors import AudioWorkflowError, JobCancelled
from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.separation import (
    ModelRef,
    SeparateAll,
    SeparationMode,
    SeparationRecord,
    StemKind,
    output_name,
)

STEMS_DIR = "stems"
MIXDOWNS_DIR = "mixdowns"
WORK_DIR = ".separation-work"
RECORD_SUFFIX = ".separation.json"


class SeparateMix:
    """Run a separator into a scratch folder, then move the results into place.

    The separator's result is validated as a whole first. Nothing in `stems/` or
    `mixdowns/` is touched until the separator has finished and the result is
    accepted, so a failed, cancelled or rejected run leaves earlier results as
    they were. The final moves are per-file renames, not one atomic step; each
    target's old record is removed before its audio is replaced, so a record
    never describes audio it was not made from. A target that exists without a
    record is not ours (it may be an imported original) and is never replaced.

    The work dir is per project: the caller must serialise runs per project.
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
                raise JobCancelled("Separation was cancelled.")
            return self._publish(source, project_dir, out_dir, model, mode, result)
        finally:
            shutil.rmtree(workdir, ignore_errors=True)

    def _publish(
        self,
        source: Path,
        project_dir: Path,
        out_dir: Path,
        model: ModelRef,
        mode: SeparationMode,
        result: SeparationResult,
    ) -> tuple[Path, ...]:
        out_root = out_dir.resolve()
        expected = (
            {(k, False) for k in StemKind} if isinstance(mode, SeparateAll) else {(mode.kind, True)}
        )
        got = [(o.kind, o.removed) for o in result.outputs]
        if len(got) != len(set(got)) or set(got) != expected:
            raise AudioWorkflowError("The separator returned the wrong set of stems.")
        moves: list[tuple[Path, Path]] = []
        for output in result.outputs:
            if (
                output.path.is_symlink()
                or not output.path.is_file()
                or output.path.parent.resolve() != out_root
            ):
                raise AudioWorkflowError(f"The separator returned an unusable file: {output.path}")
            folder = project_dir / (MIXDOWNS_DIR if output.removed else STEMS_DIR)
            name = output_name(source.stem, model, output.kind, output.removed)
            moves.append((output.path, folder / f"{name}.wav"))
        if len({temp for temp, _ in moves}) != len(moves):
            raise AudioWorkflowError("The separator returned one file for two outputs.")
        if len({target for _, target in moves}) != len(moves):
            raise AudioWorkflowError("The separator returned two files for one output.")
        for _, target in moves:
            if target.exists() and not target.with_name(target.name + RECORD_SUFFIX).exists():
                raise AudioWorkflowError(
                    f"{target.name} already exists and was not made by a separation, "
                    "so it was left alone. Rename or move it, then run the separation again."
                )
        try:
            return self._move_and_record(source, moves, model, mode, result)
        except OSError as error:
            raise AudioWorkflowError(f"Could not store the separation results: {error}") from error

    def _move_and_record(
        self,
        source: Path,
        moves: list[tuple[Path, Path]],
        model: ModelRef,
        mode: SeparationMode,
        result: SeparationResult,
    ) -> tuple[Path, ...]:
        for _, target in moves:
            target.parent.mkdir(parents=True, exist_ok=True)
        for temp, target in moves:
            target.with_name(target.name + RECORD_SUFFIX).unlink(missing_ok=True)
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
