"""The environment for a separator helper child process."""

from __future__ import annotations

import os
import sys
from collections.abc import Mapping

DEVICE_ENV = "INFAMOUS_AUDIO_SEPARATE_DEVICE"
AUTO_DEVICE = "auto"

# PyInstaller's bootloader of the frozen main app points these at its own unpack folder;
# the helper is a separate frozen program and must load its own libraries.
_LIBRARY_PATHS = ("LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH")
_PYTHON_VARIABLES = (
    "PYTHONHOME",
    "PYTHONPATH",
    "PYTHONSAFEPATH",
    "PYTHONEXECUTABLE",
    "PYTHONPLATLIBDIR",
    "PYTHONUSERBASE",
)


def helper_environment(device: str = AUTO_DEVICE) -> Mapping[str, str]:
    """A copy of this process's environment that is safe to hand to the helper.

    When this app is frozen, the library search paths are restored to what they were before
    the bootloader changed them (or removed), and the Python variables are dropped. The
    configured compute device is passed on unless it is ``auto``, which leaves the helper to pick.
    """
    env = os.environ.copy()
    if getattr(sys, "frozen", False):
        for name in _LIBRARY_PATHS:
            original = env.pop(f"{name}_ORIG", None)
            if original is None:
                env.pop(name, None)
            else:
                env[name] = original
        for name in _PYTHON_VARIABLES:
            env.pop(name, None)
    env.pop(DEVICE_ENV, None)
    if device != AUTO_DEVICE:
        env[DEVICE_ENV] = device
    return env
