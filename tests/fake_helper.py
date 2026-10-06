"""Stand-in for the separator helper executable, driven by FAKE_HELPER_SCENARIO.

The tests copy this file next to a shebang line naming the test interpreter.
"""

from __future__ import annotations

import json
import os
import sys
import time
from pathlib import Path

PROTOCOL = 1


def emit(line: object) -> None:
    sys.stdout.write(json.dumps(line) + "\n")
    sys.stdout.flush()


def flag(argv: list[str], name: str) -> str | None:
    prefix = f"--{name}="
    for arg in argv:
        if arg.startswith(prefix):
            return arg[len(prefix) :]
    return None


def main(argv: list[str]) -> int:
    scenario = os.environ.get("FAKE_HELPER_SCENARIO", "ok")
    if argv == ["--version"]:
        protocol = 99 if scenario == "old_protocol" else PROTOCOL
        emit({"version": "9.9.9", "protocol": protocol})
        return 0
    argv_log = os.environ.get("FAKE_HELPER_ARGV_LOG")
    if argv_log:
        Path(argv_log).write_text(json.dumps(argv))
    out_dir = Path(flag(argv, "out") or ".")
    two_stems = flag(argv, "two-stems")
    if two_stems:
        files = [{"kind": two_stems, "removed": True, "path": f"no_{two_stems}.wav"}]
    else:
        files = [
            {"kind": kind, "removed": False, "path": f"{kind}.wav"}
            for kind in ("drums", "bass", "vocals", "other")
        ]
    if scenario == "error":
        emit({"event": "error", "code": "model_missing", "message": "weights not installed"})
        return 2
    if scenario == "slow":
        (out_dir / "partial.wav").write_bytes(b"partial")
        emit({"event": "progress", "pct": 1.0})
        while True:
            time.sleep(0.05)
    if scenario == "crash":
        (out_dir / "partial.wav").write_bytes(b"partial")
        emit({"event": "progress", "pct": 10.0})
        sys.stderr.write("boom: out of memory\n")
        sys.stderr.flush()
        return 137
    if scenario == "noisy":
        sys.stdout.write("UserWarning: something from a dependency\n")
        emit({"event": "log", "message": "unknown event"})
    emit({"event": "progress", "pct": 50.0})
    if scenario == "noisy":
        sys.stdout.write("{not json at all\n")
        sys.stdout.write("[1, 2]\n")
    for item in files:
        (out_dir / str(item["path"])).write_bytes(b"RIFF")
    emit({"event": "progress", "pct": 100.0})
    emit({"event": "done", "files": files})
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
