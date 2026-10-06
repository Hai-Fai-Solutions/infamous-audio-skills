from __future__ import annotations

import contextlib
import json
import os
import signal
import stat
import sys
import threading
import time
from collections.abc import Iterator, Mapping
from pathlib import Path

import pytest

from infamous_audio.adapters.separation.subprocess_separator import (
    HelperIncompatible,
    SubprocessStemSeparator,
    read_helper_version,
)
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.separation import (
    SEPARATION_PROTOCOL,
    ModelRef,
    RemoveKind,
    SeparateAll,
    StemKind,
)

pytestmark = pytest.mark.skipif(
    sys.platform == "win32", reason="the fake helper is a shebang script (macOS/Linux only)"
)

MODEL = ModelRef("htdemucs", "rev1")


def _write_helper(path: Path) -> Path:
    source = Path(__file__).with_name("fake_helper.py").read_text()
    path.write_text(f"#!{sys.executable}\n{source}")
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    return path


@pytest.fixture
def helper(tmp_path: Path) -> Path:
    return _write_helper(tmp_path / "fake-helper")


@pytest.fixture
def out_dir(tmp_path: Path) -> Path:
    path = tmp_path / "out"
    path.mkdir()
    return path


def _separator(helper: Path, tmp_path: Path) -> SubprocessStemSeparator:
    return SubprocessStemSeparator(helper, tmp_path / "models", kill_grace_seconds=0.2)


def test_progress_and_done_become_result_and_callbacks(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "ok")
    progress: list[float] = []
    result = _separator(helper, tmp_path).separate(
        tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), progress.append, CancelToken()
    )
    assert progress == [0.5, 1.0]
    assert result.helper.version == "9.9.9"
    assert {(o.kind, o.removed) for o in result.outputs} == {(k, False) for k in StemKind}
    assert all(o.path == (out_dir / f"{o.kind.value}.wav").resolve() for o in result.outputs)


def test_remove_kind_passes_two_stems(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "ok")
    log = tmp_path / "argv.json"
    monkeypatch.setenv("FAKE_HELPER_ARGV_LOG", str(log))
    result = _separator(helper, tmp_path).separate(
        tmp_path / "mix.wav",
        out_dir,
        MODEL,
        RemoveKind(StemKind.DRUMS),
        lambda _: None,
        CancelToken(),
    )
    assert [(o.kind, o.removed) for o in result.outputs] == [(StemKind.DRUMS, True)]
    argv = json.loads(log.read_text())
    assert "--two-stems=drums" in argv
    assert "--model=htdemucs" in argv
    assert "--revision=rev1" in argv
    assert f"--models-dir={tmp_path / 'models'}" in argv


def test_noisy_stdout_lines_are_ignored(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "noisy")
    progress: list[float] = []
    result = _separator(helper, tmp_path).separate(
        tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), progress.append, CancelToken()
    )
    assert progress == [0.5, 1.0]
    assert len(result.outputs) == 4


def test_crash_without_done_raises_with_stderr_tail_and_no_files(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "crash")
    with pytest.raises(AudioWorkflowError, match="boom: out of memory") as raised:
        _separator(helper, tmp_path).separate(
            tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), lambda _: None, CancelToken()
        )
    assert "137" in str(raised.value)


def test_error_event_becomes_audio_workflow_error_with_message(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "error")
    with pytest.raises(AudioWorkflowError, match="weights not installed"):
        _separator(helper, tmp_path).separate(
            tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), lambda _: None, CancelToken()
        )


def test_cancel_terminates_process_and_raises_cancelled(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "slow")
    cancel = CancelToken()
    with pytest.raises(AudioWorkflowError, match="cancelled"):
        _separator(helper, tmp_path).separate(
            tmp_path / "mix.wav",
            out_dir,
            MODEL,
            SeparateAll(),
            lambda _: cancel.cancel(),
            cancel,
        )


def test_incompatible_protocol_raises_helper_incompatible_before_running(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "old_protocol")
    log = tmp_path / "argv.json"
    monkeypatch.setenv("FAKE_HELPER_ARGV_LOG", str(log))
    with pytest.raises(HelperIncompatible) as raised:
        _separator(helper, tmp_path).separate(
            tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), lambda _: None, CancelToken()
        )
    assert raised.value.helper.protocol == 99
    assert raised.value.app_protocol == SEPARATION_PROTOCOL
    assert not log.exists()


@pytest.mark.parametrize("name", ["-rf x.wav", "mix é 1.wav", "a b.wav"])
def test_awkward_source_names_pass_as_argv(
    name: str, helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "ok")
    log = tmp_path / "argv.json"
    monkeypatch.setenv("FAKE_HELPER_ARGV_LOG", str(log))
    source = tmp_path / name
    _separator(helper, tmp_path).separate(
        source, out_dir, MODEL, SeparateAll(), lambda _: None, CancelToken()
    )
    argv = json.loads(log.read_text())
    assert f"--input={source}" in argv
    assert argv[-1] == "--"


def test_missing_helper_raises_clear_error(out_dir: Path, tmp_path: Path) -> None:
    missing = tmp_path / "nope"
    with pytest.raises(AudioWorkflowError, match="nope"):
        _separator(missing, tmp_path).separate(
            tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), lambda _: None, CancelToken()
        )
    with pytest.raises(AudioWorkflowError, match="nope"):
        read_helper_version(missing)


def test_version_is_cached_until_the_file_changes(
    helper: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "ok")
    first = read_helper_version(helper)
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "old_protocol")
    assert read_helper_version(helper) == first
    helper.write_text(helper.read_text() + "\n# changed\n")
    assert read_helper_version(helper).protocol == 99


def test_garbage_version_output_raises(tmp_path: Path) -> None:
    helper = tmp_path / "garbage"
    helper.write_text(f"#!{sys.executable}\nprint('hello')\n")
    helper.chmod(0o755)
    with pytest.raises(AudioWorkflowError, match="version"):
        read_helper_version(helper)


def _alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


@pytest.fixture
def grandchild_pid_file(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[Path]:
    pid_file = tmp_path / "child.pid"
    monkeypatch.setenv("FAKE_HELPER_PID_FILE", str(pid_file))
    yield pid_file
    if pid_file.exists():
        with contextlib.suppress(ProcessLookupError):
            os.kill(int(pid_file.read_text()), signal.SIGKILL)


def test_cancel_kills_the_whole_process_group_after_the_grace_period(
    helper: Path,
    out_dir: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    grandchild_pid_file: Path,
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "orphan")
    cancel = CancelToken()
    errors: list[BaseException] = []

    def run() -> None:
        try:
            _separator(helper, tmp_path).separate(
                tmp_path / "mix.wav",
                out_dir,
                MODEL,
                SeparateAll(),
                lambda _: cancel.cancel(),
                cancel,
            )
        except BaseException as error:
            errors.append(error)

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    thread.join(timeout=15)
    assert not thread.is_alive(), "cancel did not end the call"
    assert len(errors) == 1 and "cancelled" in str(errors[0])
    child = int(grandchild_pid_file.read_text())
    deadline = time.monotonic() + 5
    while _alive(child) and time.monotonic() < deadline:
        time.sleep(0.02)
    assert not _alive(child)


def test_permission_error_from_killpg_is_tolerated(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "slow")
    real_killpg = os.killpg

    def killpg_then_deny(pgid: int, sig: int) -> None:
        real_killpg(pgid, sig)
        raise PermissionError("group is all zombies")

    monkeypatch.setattr(os, "killpg", killpg_then_deny)
    thread_errors: list[threading.ExceptHookArgs] = []
    monkeypatch.setattr(threading, "excepthook", thread_errors.append)
    cancel = CancelToken()
    with pytest.raises(AudioWorkflowError, match="cancelled"):
        _separator(helper, tmp_path).separate(
            tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), lambda _: cancel.cancel(), cancel
        )
    assert thread_errors == []


def test_non_finite_progress_is_ignored(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "nan")
    progress: list[float] = []
    _separator(helper, tmp_path).separate(
        tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), progress.append, CancelToken()
    )
    assert progress == [0.5, 1.0]


def test_done_with_nonzero_exit_has_its_own_message(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "done_bad_exit")
    with pytest.raises(AudioWorkflowError, match="exited with code 3 after reporting") as raised:
        _separator(helper, tmp_path).separate(
            tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), lambda _: None, CancelToken()
        )
    assert "without finishing" not in str(raised.value)


def test_version_timeout_raises(helper: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "slow_version")
    with pytest.raises(AudioWorkflowError, match="did not report its version"):
        read_helper_version(helper, timeout=0.3)


def test_separator_version_timeout_is_injectable(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "slow_version")
    separator = SubprocessStemSeparator(helper, tmp_path / "m", version_timeout=0.3)
    with pytest.raises(AudioWorkflowError, match="did not report its version"):
        separator.separate(
            tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), lambda _: None, CancelToken()
        )


def _child_env(log: Path) -> Mapping[str, str]:
    return dict(json.loads(log.read_text()))


def test_device_setting_reaches_the_helper_environment(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "ok")
    log = tmp_path / "env.json"
    monkeypatch.setenv("FAKE_HELPER_ENV_LOG", str(log))
    monkeypatch.setenv("INFAMOUS_AUDIO_SEPARATE_DEVICE", "stale-from-parent")
    separator = SubprocessStemSeparator(helper, tmp_path / "models", device="mps")
    separator.separate(
        tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), lambda _: None, CancelToken()
    )
    assert _child_env(log)["INFAMOUS_AUDIO_SEPARATE_DEVICE"] == "mps"


def test_auto_device_leaves_the_choice_to_the_helper(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "ok")
    log = tmp_path / "env.json"
    monkeypatch.setenv("FAKE_HELPER_ENV_LOG", str(log))
    monkeypatch.setenv("INFAMOUS_AUDIO_SEPARATE_DEVICE", "stale-from-parent")
    _separator(helper, tmp_path).separate(
        tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), lambda _: None, CancelToken()
    )
    assert "INFAMOUS_AUDIO_SEPARATE_DEVICE" not in _child_env(log)


def test_frozen_app_does_not_leak_its_library_path_to_the_helper(
    helper: Path, out_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("FAKE_HELPER_SCENARIO", "ok")
    log = tmp_path / "env.json"
    monkeypatch.setenv("FAKE_HELPER_ENV_LOG", str(log))
    monkeypatch.setattr(sys, "frozen", True, raising=False)
    monkeypatch.setenv("LD_LIBRARY_PATH", "/tmp/_MEIxyz")
    monkeypatch.setenv("LD_LIBRARY_PATH_ORIG", "/usr/lib/real")
    monkeypatch.setenv("PYTHONHOME", "/tmp/_MEIxyz")
    _separator(helper, tmp_path).separate(
        tmp_path / "mix.wav", out_dir, MODEL, SeparateAll(), lambda _: None, CancelToken()
    )
    child = _child_env(log)
    assert child["LD_LIBRARY_PATH"] == "/usr/lib/real" and "PYTHONHOME" not in child
