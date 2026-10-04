"""Tests for the native folder-picker wrapper (no real dialogs are opened)."""

from __future__ import annotations

import subprocess
from pathlib import Path
from unittest.mock import patch

import pytest

from infamous_audio.ui import folder_picker
from infamous_audio.ui.folder_picker import PickerUnavailable, pick_folder


def _completed(stdout: str, returncode: int = 0) -> subprocess.CompletedProcess[str]:
    return subprocess.CompletedProcess(args=[], returncode=returncode, stdout=stdout, stderr="")


def test_macos_returns_chosen_folder(tmp_path: Path) -> None:
    with (
        patch.object(folder_picker.platform, "system", return_value="Darwin"),
        patch.object(
            folder_picker.subprocess, "run", return_value=_completed("/Users/x/Music/\n")
        ) as run,
    ):
        assert pick_folder(tmp_path) == Path("/Users/x/Music/")
    command = run.call_args.args[0]
    assert command[0] == "osascript"
    assert str(tmp_path) in command[2]


def test_macos_cancel_returns_none() -> None:
    with (
        patch.object(folder_picker.platform, "system", return_value="Darwin"),
        patch.object(folder_picker.subprocess, "run", return_value=_completed("", 1)),
    ):
        assert pick_folder() is None


def test_macos_quotes_in_path_are_escaped(tmp_path: Path) -> None:
    odd = tmp_path / 'we"ird'
    odd.mkdir()
    with (
        patch.object(folder_picker.platform, "system", return_value="Darwin"),
        patch.object(folder_picker.subprocess, "run", return_value=_completed("")) as run,
    ):
        pick_folder(odd)
    assert 'we\\"ird' in run.call_args.args[0][2]


def test_windows_uses_powershell() -> None:
    with (
        patch.object(folder_picker.platform, "system", return_value="Windows"),
        patch.object(
            folder_picker.subprocess, "run", return_value=_completed("C:\\Music\n")
        ) as run,
    ):
        assert pick_folder() == Path("C:\\Music")
    assert run.call_args.args[0][0] == "powershell"


def test_linux_prefers_zenity() -> None:
    with (
        patch.object(folder_picker.platform, "system", return_value="Linux"),
        patch.object(
            folder_picker.shutil, "which", side_effect=lambda n: n if n == "zenity" else None
        ),
        patch.object(folder_picker.subprocess, "run", return_value=_completed("/home/x\n")) as run,
    ):
        assert pick_folder() == Path("/home/x")
    assert run.call_args.args[0][0] == "zenity"


def test_linux_without_dialog_tool_is_unavailable() -> None:
    with (
        patch.object(folder_picker.platform, "system", return_value="Linux"),
        patch.object(folder_picker.shutil, "which", return_value=None),
        pytest.raises(PickerUnavailable),
    ):
        pick_folder()


def test_missing_binary_is_unavailable() -> None:
    with (
        patch.object(folder_picker.platform, "system", return_value="Darwin"),
        patch.object(folder_picker.subprocess, "run", side_effect=FileNotFoundError("osascript")),
        pytest.raises(PickerUnavailable),
    ):
        pick_folder()
