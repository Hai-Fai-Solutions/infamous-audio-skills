"""The JSON-lines protocol spoken with the infamous-audio app.

Changing a line format or a CLI flag means bumping ``PROTOCOL`` here and
``SEPARATION_PROTOCOL`` in ``src/infamous_audio/domain/separation.py`` together
(``tests/test_protocol.py`` checks they agree).
"""

from __future__ import annotations

import json
from typing import TextIO, TypedDict

PROTOCOL: int = 1


class VersionLine(TypedDict):
    version: str
    protocol: int


class ProgressLine(TypedDict):
    event: str
    pct: float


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


def write_line(stream: TextIO, line: VersionLine | ProgressLine | DoneLine | ErrorLine) -> None:
    stream.write(json.dumps(line) + "\n")
    stream.flush()
