"""The environment a separator helper child process gets."""

from __future__ import annotations

import os
import sys

import pytest

from infamous_audio.adapters.separation.environment import DEVICE_ENV, helper_environment


@pytest.fixture
def clean(monkeypatch: pytest.MonkeyPatch) -> pytest.MonkeyPatch:
    for name in (
        "LD_LIBRARY_PATH",
        "LD_LIBRARY_PATH_ORIG",
        "DYLD_LIBRARY_PATH",
        "DYLD_LIBRARY_PATH_ORIG",
        "PYTHONHOME",
        "PYTHONPATH",
        "PYTHONSAFEPATH",
        "PYTHONEXECUTABLE",
        DEVICE_ENV,
    ):
        monkeypatch.delenv(name, raising=False)
    monkeypatch.delattr(sys, "frozen", raising=False)
    return monkeypatch


def test_unfrozen_environment_is_a_plain_copy(clean: pytest.MonkeyPatch) -> None:
    clean.setenv("LD_LIBRARY_PATH", "/dev/libs")
    clean.setenv("PYTHONPATH", "/dev/src")
    env = helper_environment("auto")
    assert env["LD_LIBRARY_PATH"] == "/dev/libs" and env["PYTHONPATH"] == "/dev/src"
    assert DEVICE_ENV not in env


def test_device_is_set_unless_auto(clean: pytest.MonkeyPatch) -> None:
    clean.setenv(DEVICE_ENV, "stale")
    assert DEVICE_ENV not in helper_environment("auto")
    assert helper_environment("mps")[DEVICE_ENV] == "mps"
    assert helper_environment("cpu")[DEVICE_ENV] == "cpu"


def test_frozen_restores_library_paths_from_the_originals(clean: pytest.MonkeyPatch) -> None:
    clean.setattr(sys, "frozen", True, raising=False)
    clean.setenv("LD_LIBRARY_PATH", "/tmp/_MEIxyz")
    clean.setenv("LD_LIBRARY_PATH_ORIG", "/usr/lib/custom")
    clean.setenv("DYLD_LIBRARY_PATH", "/tmp/_MEIxyz")
    clean.setenv("DYLD_LIBRARY_PATH_ORIG", "/opt/dyld")
    env = helper_environment("auto")
    assert env["LD_LIBRARY_PATH"] == "/usr/lib/custom"
    assert env["DYLD_LIBRARY_PATH"] == "/opt/dyld"


def test_frozen_removes_library_paths_that_had_no_original(clean: pytest.MonkeyPatch) -> None:
    clean.setattr(sys, "frozen", True, raising=False)
    clean.setenv("LD_LIBRARY_PATH", "/tmp/_MEIxyz")
    clean.setenv("DYLD_LIBRARY_PATH", "/tmp/_MEIxyz")
    env = helper_environment("auto")
    assert "LD_LIBRARY_PATH" not in env and "DYLD_LIBRARY_PATH" not in env


def test_frozen_drops_python_variables_and_keeps_the_rest(clean: pytest.MonkeyPatch) -> None:
    # Clean up any PYTHON* variables already in the environment
    for name in [n for n in os.environ if n.startswith("PYTHON")]:
        clean.delenv(name, raising=False)
    clean.setattr(sys, "frozen", True, raising=False)
    for name in ("PYTHONHOME", "PYTHONPATH", "PYTHONSAFEPATH", "PYTHONEXECUTABLE"):
        clean.setenv(name, "/tmp/_MEIxyz")
    clean.setenv("PYTHONIOENCODING", "utf-8")
    clean.setenv("HOME", "/home/someone")
    env = helper_environment("cpu")
    assert [name for name in env if name.startswith("PYTHON")] == ["PYTHONIOENCODING"]
    assert env["HOME"] == "/home/someone" and env[DEVICE_ENV] == "cpu"


def test_the_process_environment_is_not_modified(clean: pytest.MonkeyPatch) -> None:
    import os

    clean.setattr(sys, "frozen", True, raising=False)
    clean.setenv("LD_LIBRARY_PATH", "/tmp/_MEIxyz")
    helper_environment("mps")
    assert os.environ["LD_LIBRARY_PATH"] == "/tmp/_MEIxyz" and DEVICE_ENV not in os.environ
