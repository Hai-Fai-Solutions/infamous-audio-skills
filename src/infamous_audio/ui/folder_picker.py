"""Native folder-picker dialogs. The UI runs on the user's machine, so the server opens them."""

from __future__ import annotations

import platform
import shutil
import subprocess
from pathlib import Path

_TITLE = "Select projects folder"
_TIMEOUT_SECONDS = 600


class PickerUnavailable(RuntimeError):
    """No native folder dialog could be started on this machine."""


def _run(command: list[str]) -> str | None:
    """Run a dialog command; None means the user cancelled."""
    try:
        proc = subprocess.run(
            command, capture_output=True, text=True, timeout=_TIMEOUT_SECONDS, check=False
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise PickerUnavailable(str(exc)) from exc
    chosen = proc.stdout.strip()
    if proc.returncode != 0 or not chosen:
        return None
    return chosen


def _applescript_string(text: str) -> str:
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def _macos_command(initial: Path | None) -> list[str]:
    script = f"choose folder with prompt {_applescript_string(_TITLE)}"
    if initial is not None and initial.is_dir():
        script += f" default location POSIX file {_applescript_string(str(initial))}"
    return ["osascript", "-e", f"POSIX path of ({script})"]


def _windows_command(initial: Path | None) -> list[str]:
    selected = ""
    if initial is not None and initial.is_dir():
        selected = "$d.SelectedPath = '" + str(initial).replace("'", "''") + "'; "
    script = (
        "Add-Type -AssemblyName System.Windows.Forms; "
        "$d = New-Object System.Windows.Forms.FolderBrowserDialog; "
        f"$d.Description = '{_TITLE}'; {selected}"
        "if ($d.ShowDialog() -eq 'OK') { Write-Output $d.SelectedPath }"
    )
    return ["powershell", "-NoProfile", "-STA", "-Command", script]


def _linux_command(initial: Path | None) -> list[str]:
    start = str(initial) + "/" if initial is not None and initial.is_dir() else ""
    if shutil.which("zenity"):
        command = ["zenity", "--file-selection", "--directory", f"--title={_TITLE}"]
        return command + ([f"--filename={start}"] if start else [])
    if shutil.which("kdialog"):
        return ["kdialog", "--getexistingdirectory", start or str(Path.home()), "--title", _TITLE]
    raise PickerUnavailable("Install zenity or kdialog to enable the folder picker.")


def pick_folder(initial: Path | None = None) -> Path | None:
    """Open the OS folder dialog. Returns the chosen folder, or None if cancelled."""
    system = platform.system()
    if system == "Darwin":
        command = _macos_command(initial)
    elif system == "Windows":
        command = _windows_command(initial)
    else:
        command = _linux_command(initial)
    chosen = _run(command)
    return Path(chosen) if chosen else None
