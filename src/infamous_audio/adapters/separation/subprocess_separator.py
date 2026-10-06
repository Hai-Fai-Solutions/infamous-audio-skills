"""Run the separator helper executable as a subprocess and speak its JSON-lines protocol."""

from __future__ import annotations

import contextlib
import json
import math
import os
import signal
import subprocess
import sys
import threading
from collections import deque
from collections.abc import Callable
from pathlib import Path
from typing import IO, TypedDict

from infamous_audio.adapters.separation.environment import AUTO_DEVICE, helper_environment
from infamous_audio.application.ports import SeparationOutput, SeparationResult
from infamous_audio.domain.errors import AudioWorkflowError, JobCancelled
from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.separation import (
    SEPARATION_PROTOCOL,
    HelperVersion,
    ModelRef,
    RemoveKind,
    SeparationMode,
    StemKind,
)

VERSION_TIMEOUT_SECONDS = 60.0
KILL_GRACE_SECONDS = 5.0
STDERR_TAIL_BYTES = 4096
CANCEL_POLL_SECONDS = 0.05


class NewGroupOptions(TypedDict, total=False):
    creationflags: int
    start_new_session: bool


class DoneFile(TypedDict):
    kind: str
    removed: bool
    path: str


class DoneLine(TypedDict):
    event: str
    files: list[DoneFile]


class ErrorLine(TypedDict):
    event: str
    code: str
    message: str


class HelperIncompatible(AudioWorkflowError):
    """The helper speaks a different protocol than this app."""

    def __init__(self, helper: HelperVersion, app_protocol: int):
        super().__init__(
            f"The separator helper {helper.version} speaks protocol {helper.protocol}, "
            f"but this app needs protocol {app_protocol}."
        )
        self.helper = helper
        self.app_protocol = app_protocol


_VersionKey = tuple[str, int, int]
_version_cache: dict[_VersionKey, HelperVersion] = {}
_version_lock = threading.Lock()


def read_helper_version(helper: Path, timeout: float = VERSION_TIMEOUT_SECONDS) -> HelperVersion:
    """Ask the helper for its version; cached until the file changes."""
    try:
        stat = helper.stat()
        key: _VersionKey = (str(helper.resolve()), stat.st_mtime_ns, stat.st_size)
    except OSError as error:
        raise AudioWorkflowError(
            f"The separator helper is not available: {helper} ({error})"
        ) from error
    with _version_lock:
        cached = _version_cache.get(key)
    if cached is not None:
        return cached
    try:
        completed = subprocess.run(
            [str(helper), "--version"],
            capture_output=True,
            text=True,
            timeout=timeout,
            stdin=subprocess.DEVNULL,
            env=helper_environment(),
        )
    except subprocess.TimeoutExpired as error:
        raise AudioWorkflowError(
            f"The separator helper {helper} did not report its version in {timeout:g} s."
        ) from error
    except OSError as error:
        raise AudioWorkflowError(f"Could not run the separator helper {helper}: {error}") from error
    version = _parse_version(helper, completed.stdout)
    if version is None:
        raise AudioWorkflowError(
            f"The separator helper {helper} gave an unreadable version "
            f"(exit {completed.returncode}): {completed.stdout.strip()[:200]}"
        )
    with _version_lock:
        _version_cache[key] = version
    return version


def _parse_version(helper: Path, text: str) -> HelperVersion | None:
    for line in reversed(text.splitlines()):
        document = _json_object(line)
        if document is None:
            continue
        version, protocol = document.get("version"), document.get("protocol")
        if (
            isinstance(version, str)
            and isinstance(protocol, int)
            and not isinstance(protocol, bool)
        ):
            return HelperVersion(version, protocol)
    return None


def _json_object(line: str) -> dict[object, object] | None:
    try:
        value: object = json.loads(line)
    except ValueError:
        return None
    if not isinstance(value, dict):
        return None
    return dict(value)


class _StderrTail:
    """Drains a pipe on a daemon thread, keeping only the last few KB."""

    def __init__(self, stream: IO[bytes]):
        self._stream = stream
        self._chunks: deque[bytes] = deque()
        self._size = 0
        self._thread = threading.Thread(target=self._drain, daemon=True)
        self._thread.start()

    def _drain(self) -> None:
        for chunk in iter(lambda: self._stream.read1(1024), b""):  # type: ignore[attr-defined]
            self._chunks.append(chunk)
            self._size += len(chunk)
            while self._size - len(self._chunks[0]) >= STDERR_TAIL_BYTES:
                self._size -= len(self._chunks.popleft())

    def text(self) -> str:
        self._thread.join(timeout=2.0)
        if not self._thread.is_alive():
            self._stream.close()
        data = b"".join(self._chunks)[-STDERR_TAIL_BYTES:]
        return data.decode("utf-8", errors="replace").strip()


class SubprocessStemSeparator:
    def __init__(
        self,
        helper: Path,
        models_dir: Path,
        kill_grace_seconds: float = KILL_GRACE_SECONDS,
        version_timeout: float = VERSION_TIMEOUT_SECONDS,
        device: str = AUTO_DEVICE,
    ):
        self._helper = helper
        self._models_dir = models_dir
        self._kill_grace = kill_grace_seconds
        self._version_timeout = version_timeout
        self._device = device

    def separate(
        self,
        source: Path,
        out_dir: Path,
        model: ModelRef,
        mode: SeparationMode,
        on_progress: Callable[[float], None],
        cancel: CancelToken,
    ) -> SeparationResult:
        helper_version = read_helper_version(self._helper, self._version_timeout)
        if not helper_version.is_compatible:
            raise HelperIncompatible(helper_version, SEPARATION_PROTOCOL)
        command = self._command(source, out_dir, model, mode)
        try:
            process = subprocess.Popen(
                command,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                env=helper_environment(self._device),
                **_new_group_options(),
            )
        except OSError as error:
            raise AudioWorkflowError(
                f"Could not start the separator helper {self._helper}: {error}"
            ) from error
        assert process.stdout is not None and process.stderr is not None
        stderr = _StderrTail(process.stderr)
        finished = threading.Event()
        watcher = threading.Thread(
            target=self._watch_cancel, args=(process, cancel, finished), daemon=True
        )
        watcher.start()
        try:
            done, error_line = self._read_events(process.stdout, on_progress)
            code = process.wait()
        finally:
            finished.set()
            try:
                _signal_group(process, force=True)
            finally:
                try:
                    process.wait()
                finally:
                    process.stdout.close()
                    watcher.join()
        tail = stderr.text()
        if cancel.cancelled:
            raise JobCancelled("The separation was cancelled.")
        if error_line is not None:
            raise AudioWorkflowError(
                f"Separation failed ({error_line['code']}): {error_line['message']}"
            )
        if done is not None and code != 0:
            raise AudioWorkflowError(
                f"The separator helper exited with code {code} after reporting it was done."
                + (f" {tail}" if tail else "")
            )
        if done is None:
            raise AudioWorkflowError(
                f"The separator helper stopped without finishing (exit {code})."
                + (f" {tail}" if tail else "")
            )
        return SeparationResult(helper_version, self._outputs(done, out_dir))

    def _command(
        self, source: Path, out_dir: Path, model: ModelRef, mode: SeparationMode
    ) -> list[str]:
        command = [
            str(self._helper),
            f"--input={source}",
            f"--out={out_dir}",
            f"--model={model.id}",
            f"--revision={model.revision}",
            f"--models-dir={self._models_dir}",
        ]
        if isinstance(mode, RemoveKind):
            command.append(f"--two-stems={mode.kind.value}")
        command.append("--")
        return command

    def _watch_cancel(
        self, process: subprocess.Popen[bytes], cancel: CancelToken, finished: threading.Event
    ) -> None:
        while not finished.wait(CANCEL_POLL_SECONDS):
            if cancel.cancelled:
                _signal_group(process, force=False)
                # The direct child may exit on SIGTERM while a forked worker lingers
                # and keeps the pipe open, so `finished` (pipe closed) is what we wait for.
                if not finished.wait(self._kill_grace) and not finished.is_set():
                    _signal_group(process, force=True)
                return

    @staticmethod
    def _read_events(
        stdout: IO[bytes], on_progress: Callable[[float], None]
    ) -> tuple[DoneLine | None, ErrorLine | None]:
        done: DoneLine | None = None
        error: ErrorLine | None = None
        for raw in stdout:
            document = _json_object(raw.decode("utf-8", errors="replace"))
            if document is None:
                continue
            event = document.get("event")
            if event == "progress":
                pct = document.get("pct")
                if (
                    isinstance(pct, (int, float))
                    and not isinstance(pct, bool)
                    and math.isfinite(pct)
                ):
                    on_progress(min(max(float(pct) / 100.0, 0.0), 1.0))
            elif event == "done":
                files = document.get("files")
                if isinstance(files, list):
                    done = DoneLine(event="done", files=_done_files(files))
            elif event == "error":
                error = ErrorLine(
                    event="error",
                    code=str(document.get("code", "unknown")),
                    message=str(document.get("message", "")),
                )
        return done, error

    @staticmethod
    def _outputs(done: DoneLine, out_dir: Path) -> tuple[SeparationOutput, ...]:
        outputs: list[SeparationOutput] = []
        for item in done["files"]:
            try:
                kind = StemKind(item["kind"])
            except ValueError as error:
                raise AudioWorkflowError(
                    f"The separator reported an unknown stem kind: {item['kind']}"
                ) from error
            path = Path(item["path"])
            if not path.is_absolute():
                path = out_dir / path
            outputs.append(SeparationOutput(kind, item["removed"], path.resolve()))
        return tuple(outputs)


def _done_files(files: list[object]) -> list[DoneFile]:
    result: list[DoneFile] = []
    for item in files:
        if not isinstance(item, dict):
            raise AudioWorkflowError("The separator reported a malformed file entry.")
        kind, removed, path = item.get("kind"), item.get("removed"), item.get("path")
        if not (isinstance(kind, str) and isinstance(removed, bool) and isinstance(path, str)):
            raise AudioWorkflowError("The separator reported a malformed file entry.")
        result.append(DoneFile(kind=kind, removed=removed, path=path))
    return result


def _new_group_options() -> NewGroupOptions:
    """Popen options that put the helper (and whatever it forks) in its own group."""
    if sys.platform == "win32":
        return {"creationflags": subprocess.CREATE_NEW_PROCESS_GROUP}
    return {"start_new_session": True}


def _signal_group(process: subprocess.Popen[bytes], force: bool) -> None:
    """Stop the helper and its forked workers (a onefile bootloader forks the real process)."""
    if sys.platform == "win32":
        process.kill() if force else process.terminate()
        return
    if process.returncode is not None:
        return
    # macOS raises PermissionError instead of ProcessLookupError when every
    # member of the group is an unreaped zombie.
    with contextlib.suppress(ProcessLookupError, PermissionError):
        os.killpg(process.pid, signal.SIGKILL if force else signal.SIGTERM)
