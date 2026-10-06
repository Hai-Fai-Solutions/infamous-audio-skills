from __future__ import annotations

import io
import json
import sys
from collections.abc import Iterator
from contextlib import redirect_stdout
from pathlib import Path
from typing import TypedDict

import pytest
from infamous_audio_separate.cli import main
from infamous_audio_separate.protocol import PROTOCOL

from conftest import FakeCalls


class DoneFileLine(TypedDict):
    kind: str
    removed: bool
    path: str


class Line(TypedDict, total=False):
    event: str
    pct: float
    code: str
    message: str
    files: list[DoneFileLine]
    version: str
    protocol: int


KINDS = ("drums", "bass", "vocals", "other")


def run_cli(*argv: str) -> tuple[int, list[Line]]:
    buffer = io.StringIO()
    with redirect_stdout(buffer):
        code = main(list(argv))
    lines = [json.loads(line) for line in buffer.getvalue().splitlines()]
    return code, lines


def separate_args(audio: Path, out: Path, models: Path, *extra: str) -> list[str]:
    return [
        f"--input={audio}",
        f"--out={out}",
        "--model=htdemucs",
        "--revision=r1",
        f"--models-dir={models}",
        *extra,
        "--",
    ]


def _heavy() -> list[str]:
    return [n for n in sys.modules if n.split(".")[0] in {"torch", "demucs"}]


@pytest.fixture
def no_torch() -> Iterator[None]:
    class Blocker:
        def find_spec(self, name: str, path: object = None, target: object = None) -> None:
            if name.split(".")[0] in {"torch", "demucs"}:
                raise AssertionError(f"--version imported {name}")

    for name in _heavy():
        del sys.modules[name]
    blocker = Blocker()
    sys.meta_path.insert(0, blocker)
    yield
    sys.meta_path.remove(blocker)


def test_version_prints_json_without_importing_torch(no_torch: None) -> None:
    code, lines = run_cli("--version")
    assert code == 0
    assert len(lines) == 1
    assert set(lines[0]) == {"version", "protocol"}
    assert lines[0]["protocol"] == PROTOCOL
    assert isinstance(lines[0]["version"], str)
    assert not _heavy()


def test_run_emits_progress_then_exactly_one_done(
    fake_demucs: FakeCalls, audio: Path, models_dir: Path, tmp_path: Path
) -> None:
    out = tmp_path / "out"
    code, lines = run_cli(*separate_args(audio, out, models_dir))
    assert code == 0
    events = [line["event"] for line in lines]
    assert events.count("done") == 1 and events[-1] == "done"
    assert events[:-1] and set(events[:-1]) == {"progress"}
    pcts = [float(line["pct"]) for line in lines[:-1]]
    assert pcts == sorted(pcts) and pcts[0] >= 0 and pcts[-1] <= 100
    files = lines[-1]["files"]
    assert {(f["kind"], f["removed"]) for f in files} == {(k, False) for k in KINDS}
    for f in files:
        assert Path(str(f["path"])).is_absolute() and Path(str(f["path"])).is_file()
    assert sorted(p.name for p in out.iterdir()) == sorted(f"{k}.wav" for k in KINDS)
    assert fake_demucs.loaded == ["abc123.safetensors"]


def test_two_stems_bass_emits_only_the_removed_output(
    fake_demucs: FakeCalls, audio: Path, models_dir: Path, tmp_path: Path
) -> None:
    code, lines = run_cli(*separate_args(audio, tmp_path / "out", models_dir, "--two-stems=bass"))
    assert code == 0
    files = lines[-1]["files"]
    # The app accepts exactly {(kind, removed=True)} for a removal (application/separation.py).
    assert [(f["kind"], f["removed"]) for f in files] == [("bass", True)]
    path = Path(str(files[0]["path"]))
    assert path.name == "no_bass.wav"
    # no_bass is the sum of every other stem
    assert sorted(path.read_text().split("+")) == ["drums", "other", "vocals"]


def test_failure_emits_one_error_and_exits_non_zero(
    fake_demucs: FakeCalls, audio: Path, models_dir: Path, tmp_path: Path
) -> None:
    fake_demucs.fail_with = RuntimeError("out of memory")
    out = tmp_path / "out"
    code, lines = run_cli(*separate_args(audio, out, models_dir))
    assert code != 0
    errors = [line for line in lines if line["event"] == "error"]
    assert len(errors) == 1 and not [line for line in lines if line["event"] == "done"]
    assert errors[0]["code"] == "separation_failed"
    assert "out of memory" in str(errors[0]["message"])
    assert not out.exists() or not list(out.iterdir())


def test_missing_model_dir_is_a_clean_error(
    fake_demucs: FakeCalls, audio: Path, tmp_path: Path
) -> None:
    code, lines = run_cli(*separate_args(audio, tmp_path / "out", tmp_path / "nothing"))
    assert code != 0
    assert [line["event"] for line in lines] == ["error"]
    assert lines[0]["code"] == "model_missing"


def test_missing_weights_file_is_model_missing(
    fake_demucs: FakeCalls, audio: Path, models_dir: Path, tmp_path: Path
) -> None:
    (models_dir / "htdemucs" / "r1" / "abc123.safetensors").unlink()
    code, lines = run_cli(*separate_args(audio, tmp_path / "out", models_dir))
    assert code != 0 and lines[-1]["code"] == "model_missing"


def test_missing_input_is_a_clean_error(
    fake_demucs: FakeCalls, models_dir: Path, tmp_path: Path
) -> None:
    code, lines = run_cli(*separate_args(tmp_path / "gone.wav", tmp_path / "o", models_dir))
    assert code != 0 and lines[-1]["code"] == "input_missing"


@pytest.mark.parametrize("bad", ["../x", "a/b", "..", ".hidden/.."])
def test_unsafe_model_identifiers_are_refused(
    fake_demucs: FakeCalls, audio: Path, models_dir: Path, tmp_path: Path, bad: str
) -> None:
    args = separate_args(audio, tmp_path / "o", models_dir)
    args[args.index("--model=htdemucs")] = f"--model={bad}"
    code, lines = run_cli(*args)
    assert code != 0 and lines[-1]["code"] == "bad_arguments"


def test_unknown_stem_kind_is_a_json_error(
    fake_demucs: FakeCalls, audio: Path, models_dir: Path, tmp_path: Path
) -> None:
    code, lines = run_cli(*separate_args(audio, tmp_path / "o", models_dir, "--two-stems=piano"))
    assert code != 0 and lines[-1]["event"] == "error"


def test_library_stdout_noise_does_not_corrupt_the_protocol(
    fake_demucs: FakeCalls,
    audio: Path,
    models_dir: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    from demucs import api  # the fake

    original = api.Separator.separate_audio_file

    def chatty(self: object, path: Path) -> object:
        print("hello from a library")
        return original(self, path)  # type: ignore[arg-type]

    monkeypatch.setattr(api.Separator, "separate_audio_file", chatty)
    code, lines = run_cli(*separate_args(audio, tmp_path / "o", models_dir))
    assert code == 0 and all("event" in line for line in lines)


def test_missing_demucs_reports_a_broken_helper(
    audio: Path, models_dir: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    for name in _heavy():
        monkeypatch.delitem(sys.modules, name)
    monkeypatch.setitem(sys.modules, "demucs", None)
    code, lines = run_cli(*separate_args(audio, tmp_path / "o", models_dir))
    assert code != 0 and lines[-1]["code"] == "helper_broken"


class _BrokenPipe(io.StringIO):
    def write(self, text: str) -> int:
        raise BrokenPipeError(32, "Broken pipe")


def test_a_closed_stdout_exits_quietly_and_leaves_no_partial_files(
    fake_demucs: FakeCalls,
    audio: Path,
    models_dir: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    monkeypatch.setattr(sys, "stdout", _BrokenPipe())
    out = tmp_path / "o"
    code = main(separate_args(audio, out, models_dir))
    assert code != 0
    assert not out.exists() or not list(out.iterdir())


def test_sigterm_during_separation_cleans_up_and_exits_non_zero(
    fake_demucs: FakeCalls, audio: Path, models_dir: Path, tmp_path: Path
) -> None:
    import signal

    import demucs.api as api  # the fake

    def killed(self: object, path: Path) -> object:
        signal.raise_signal(signal.SIGTERM)
        raise AssertionError("SIGTERM was not turned into an exit")

    previous = signal.getsignal(signal.SIGTERM)
    api.Separator.separate_audio_file = killed  # type: ignore[method-assign]
    out = tmp_path / "o"
    (out).mkdir()
    (out / ".partial-bass.wav").write_text("half")
    code, lines = run_cli(*separate_args(audio, out, models_dir))
    assert code != 0 and not [line for line in lines if line["event"] == "done"]
    assert signal.getsignal(signal.SIGTERM) is previous  # handler restored
    assert not list(out.glob(".partial-*"))


def _fake_torch(*, mps: bool, cuda: bool) -> object:
    import types

    return types.SimpleNamespace(
        cuda=types.SimpleNamespace(is_available=lambda: cuda),
        backends=types.SimpleNamespace(mps=types.SimpleNamespace(is_available=lambda: mps)),
    )


@pytest.mark.parametrize(
    ("mps", "cuda", "requested", "expected"),
    [
        (True, True, None, "mps"),
        (True, True, "auto", "mps"),
        (False, True, "auto", "cuda"),
        (False, False, None, "cpu"),
        (True, True, "cpu", "cpu"),
        (False, False, "mps", "mps"),
    ],
)
def test_select_device_prefers_mps_then_cuda_then_cpu(
    mps: bool, cuda: bool, requested: str | None, expected: str
) -> None:
    from infamous_audio_separate.run import select_device

    assert select_device(_fake_torch(mps=mps, cuda=cuda), requested) == expected


def test_select_device_without_mps_backend_attribute() -> None:
    import types

    from infamous_audio_separate.run import select_device

    torch = types.SimpleNamespace(cuda=types.SimpleNamespace(is_available=lambda: False))
    assert select_device(torch, None) == "cpu"
