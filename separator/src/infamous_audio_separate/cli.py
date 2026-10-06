"""Command line of ``infamous-audio-separate``."""

from __future__ import annotations

import argparse
import contextlib
import os
import signal
import sys
from pathlib import Path
from types import FrameType
from typing import NoReturn

from infamous_audio_separate import __version__
from infamous_audio_separate.protocol import (
    PROTOCOL,
    DoneLine,
    ErrorLine,
    ProgressLine,
    VersionLine,
    write_line,
)


class _Parser(argparse.ArgumentParser):
    def error(self, message: str) -> NoReturn:
        raise _UsageError(message)


class _UsageError(Exception):
    pass


def _parser() -> argparse.ArgumentParser:
    parser = _Parser(prog="infamous-audio-separate", add_help=True)
    parser.add_argument("--version", action="store_true", help="print the version as JSON")
    parser.add_argument("--input", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--model")
    parser.add_argument("--revision")
    parser.add_argument("--models-dir", type=Path)
    parser.add_argument("--two-stems", metavar="KIND")
    return parser


def main(argv: list[str] | None = None) -> int:
    try:
        return _main(argv)
    except BrokenPipeError:
        # The app went away: nobody is listening, so exit quietly (and keep the
        # interpreter's final flush of stdout from raising again).
        with contextlib.suppress(OSError, ValueError):
            os.dup2(os.open(os.devnull, os.O_WRONLY), sys.stdout.fileno())
        return 1


def _terminate(signum: int, frame: FrameType | None) -> None:
    raise KeyboardInterrupt


def _main(argv: list[str] | None) -> int:
    args = sys.argv[1:] if argv is None else argv
    # The app ends its flags with a bare `--`; nothing may follow it.
    if "--" in args:
        args = args[: args.index("--")]
    stdout = sys.stdout
    try:
        parsed = _parser().parse_args(args)
    except _UsageError as error:
        write_line(stdout, ErrorLine(event="error", code="bad_arguments", message=str(error)))
        return 2
    if parsed.version:
        write_line(stdout, VersionLine(version=__version__, protocol=PROTOCOL))
        return 0
    missing = [
        flag
        for flag, value in (
            ("--input", parsed.input),
            ("--out", parsed.out),
            ("--model", parsed.model),
            ("--revision", parsed.revision),
            ("--models-dir", parsed.models_dir),
        )
        if value is None
    ]
    if missing:
        message = f"missing {', '.join(missing)}"
        write_line(stdout, ErrorLine(event="error", code="bad_arguments", message=message))
        return 2

    # Imported late so that --version never pays for (or needs) anything else.
    from infamous_audio_separate.run import Request, SeparationFailure, separate

    request = Request(
        input=parsed.input,
        out=parsed.out,
        model=parsed.model,
        revision=parsed.revision,
        models_dir=parsed.models_dir,
        two_stems=parsed.two_stems,
    )

    def report(pct: float) -> None:
        write_line(stdout, ProgressLine(event="progress", pct=pct))

    previous = {sig: signal.signal(sig, _terminate) for sig in _STOP_SIGNALS}
    try:
        files = separate(request, report)
    except KeyboardInterrupt:
        _remove_partials(request.out)
        return 130
    except BrokenPipeError:
        _remove_partials(request.out)
        raise
    except SeparationFailure as failure:
        write_line(stdout, ErrorLine(event="error", code=failure.code, message=failure.message))
        return 1
    except Exception as error:  # noqa: BLE001 - always answer in protocol lines
        message = f"{type(error).__name__}: {error}"
        write_line(stdout, ErrorLine(event="error", code="internal_error", message=message))
        return 1
    finally:
        for sig, handler in previous.items():
            signal.signal(sig, handler)
    write_line(stdout, DoneLine(event="done", files=files))
    return 0


_STOP_SIGNALS = (signal.SIGTERM, signal.SIGINT)


def _remove_partials(out: Path) -> None:
    if out.is_dir():
        for path in out.glob(".partial-*"):
            path.unlink(missing_ok=True)
