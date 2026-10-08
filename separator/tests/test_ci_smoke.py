"""The workflow's smoke script must accept a good helper and reject a bad one."""

from __future__ import annotations

import importlib.util
import json
import stat
import sys
import wave
from pathlib import Path
from types import ModuleType

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "ci_smoke.py"


def _load() -> ModuleType:
    spec = importlib.util.spec_from_file_location("ci_smoke", SCRIPT)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


smoke = _load()

FAKE = """#!{python}
import json, sys
from pathlib import Path
out = Path([a for a in sys.argv if a.startswith("--out=")][0][6:])
out.mkdir(parents=True)
files = []
for kind in ("drums", "bass", "vocals", "other"):
    path = out / (kind + ".wav")
    path.write_bytes(b"x" * 2000)
    files.append({{"kind": kind, "removed": False, "path": str(path)}})
print(json.dumps({{"event": "progress", "pct": 50.0}}))
for _ in range({dones}):
    print(json.dumps({{"event": "done", "files": files}}))
"""


def _fake(tmp_path: Path, dones: int) -> Path:
    path = tmp_path / "helper"
    path.write_text(FAKE.format(python=sys.executable, dones=dones))
    path.chmod(path.stat().st_mode | stat.S_IEXEC)
    return path


@pytest.fixture
def models(tmp_path: Path) -> Path:
    (tmp_path / "models" / "htdemucs" / "rev").mkdir(parents=True)
    return tmp_path / "models"


@pytest.mark.skipif(sys.platform == "win32", reason="shebang helper")
def test_a_well_behaved_helper_passes(tmp_path: Path, models: Path) -> None:
    assert smoke.main([str(_fake(tmp_path, 1)), f"--models-dir={models}"]) == 0


@pytest.mark.skipif(sys.platform == "win32", reason="shebang helper")
def test_two_done_lines_fail(tmp_path: Path, models: Path) -> None:
    with pytest.raises(SystemExit, match="exactly one"):
        smoke.main([str(_fake(tmp_path, 2)), f"--models-dir={models}"])


def test_fixture_is_stereo_44k(tmp_path: Path) -> None:
    path = tmp_path / "f.wav"
    smoke.write_fixture(path, seconds=1)
    with wave.open(str(path)) as handle:
        assert (handle.getnchannels(), handle.getframerate()) == (2, 44100)


def test_models_json_matches_what_the_script_downloads() -> None:
    document = json.loads(smoke.MODELS_JSON.read_text())
    assert document["models"][0]["id"] == "htdemucs"
