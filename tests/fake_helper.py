"""Stand-in for the separator helper executable, driven by FAKE_HELPER_SCENARIO.

The tests copy this file next to a shebang line naming the test interpreter.
"""

from __future__ import annotations

import json
import os
import signal
import subprocess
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
        if scenario == "slow_version":
            time.sleep(60)
        protocol = 99 if scenario == "old_protocol" else PROTOCOL
        emit({"version": "9.9.9", "protocol": protocol})
        return 0
    argv_log = os.environ.get("FAKE_HELPER_ARGV_LOG")
    if argv_log:
        Path(argv_log).write_text(json.dumps(argv))
    env_log = os.environ.get("FAKE_HELPER_ENV_LOG")
    if env_log:
        Path(env_log).write_text(json.dumps(sorted(os.environ.items())))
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
    if scenario == "orphan":
        # Like a PyInstaller onefile bootloader: the real worker is a child that
        # ignores SIGTERM and holds the stdout pipe; the parent ignores it too.
        signal.signal(signal.SIGTERM, signal.SIG_IGN)
        child = subprocess.Popen(
            [
                sys.executable,
                "-c",
                "import signal,time; signal.signal(signal.SIGTERM, signal.SIG_IGN); time.sleep(60)",
            ]
        )
        Path(os.environ["FAKE_HELPER_PID_FILE"]).write_text(str(child.pid))
        emit({"event": "progress", "pct": 1.0})
        while True:
            time.sleep(0.05)
    if scenario == "nan":
        sys.stdout.write('{"event": "progress", "pct": NaN}\n')
        sys.stdout.write('{"event": "progress", "pct": Infinity}\n')
        sys.stdout.flush()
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
    gate = os.environ.get("FAKE_HELPER_GATE")
    while gate and not Path(gate).exists():
        time.sleep(0.02)
    if scenario == "noisy":
        sys.stdout.write("{not json at all\n")
        sys.stdout.write("[1, 2]\n")
    for item in files:
        (out_dir / str(item["path"])).write_bytes(b"RIFF")
    emit({"event": "progress", "pct": 100.0})
    emit({"event": "done", "files": files})
    return 3 if scenario == "done_bad_exit" else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
