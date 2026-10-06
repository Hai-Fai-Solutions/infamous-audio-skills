"""A fake ``torch`` and ``demucs`` so the helper is testable without either installed."""

from __future__ import annotations

import sys
import types
from collections.abc import Iterator
from dataclasses import dataclass, field
from pathlib import Path
from typing import TypedDict

import pytest


@dataclass
class FakeCalls:
    loaded: list[str] = field(default_factory=list)
    bag: list[object] = field(default_factory=list)
    saved: list[Path] = field(default_factory=list)
    fail_with: Exception | None = None


class Stems(TypedDict):
    drums: FakeStem
    bass: FakeStem
    other: FakeStem
    vocals: FakeStem


class FakeStem:
    """Supports ``+`` like a tensor, so the helper can sum stems."""

    def __init__(self, parts: tuple[str, ...]):
        self.parts = parts

    def __add__(self, other: FakeStem) -> FakeStem:
        return FakeStem(self.parts + other.parts)


def _install(calls: FakeCalls) -> list[str]:
    torch = types.ModuleType("torch")
    torch.cuda = types.SimpleNamespace(is_available=lambda: False)  # type: ignore[attr-defined]

    demucs = types.ModuleType("demucs")
    api = types.ModuleType("demucs.api")
    apply_mod = types.ModuleType("demucs.apply")
    hf = types.ModuleType("demucs.hf")

    class LoadAudioError(Exception):
        pass

    class BagOfModels:
        def __init__(
            self, models: list[object], weights: object = None, segment: object = None
        ) -> None:
            self.models = models
            calls.bag.append((models, weights, segment))

    def load_safetensors_model(path: str | Path) -> object:
        calls.loaded.append(Path(path).name)
        return object()

    class Separator:
        samplerate = 44100

        def __init__(self, model: str = "htdemucs", **kwargs: object) -> None:
            self.callback = kwargs["callback"]
            # Like the real class, load the model through demucs.api.get_model
            self.bag = api.get_model(model, None)  # type: ignore[attr-defined]

        def separate_audio_file(self, path: Path) -> tuple[object, Stems]:
            if calls.fail_with is not None:
                raise calls.fail_with
            for offset in (0, 50, 100):
                payload = {
                    "state": "end",
                    "segment_offset": offset,
                    "audio_length": 200,
                    "model_idx_in_bag": 0,
                    "models": 1,
                    "shift_idx": 0,
                }
                assert callable(self.callback)
                self.callback(payload)
            return None, Stems(
                drums=FakeStem(("drums",)),
                bass=FakeStem(("bass",)),
                other=FakeStem(("other",)),
                vocals=FakeStem(("vocals",)),
            )

    def save_audio(wav: FakeStem, path: str | Path, samplerate: int, **_: object) -> None:
        assert samplerate == 44100
        Path(path).write_text("+".join(wav.parts))
        calls.saved.append(Path(path))

    def forbidden_get_model(name: str, repo: Path | None = None) -> object:
        raise AssertionError("the helper must never let demucs fetch a model")

    api.Separator = Separator  # type: ignore[attr-defined]
    api.save_audio = save_audio  # type: ignore[attr-defined]
    api.get_model = forbidden_get_model  # type: ignore[attr-defined]
    api.LoadAudioError = LoadAudioError  # type: ignore[attr-defined]
    apply_mod.BagOfModels = BagOfModels  # type: ignore[attr-defined]
    hf.load_safetensors_model = load_safetensors_model  # type: ignore[attr-defined]
    demucs.api = api  # type: ignore[attr-defined]
    demucs.apply = apply_mod  # type: ignore[attr-defined]
    demucs.hf = hf  # type: ignore[attr-defined]
    modules = {
        "torch": torch,
        "demucs": demucs,
        "demucs.api": api,
        "demucs.apply": apply_mod,
        "demucs.hf": hf,
    }
    sys.modules.update(modules)
    return list(modules)


@pytest.fixture
def fake_demucs() -> Iterator[FakeCalls]:
    calls = FakeCalls()
    names = _install(calls)
    yield calls
    for name in names:
        sys.modules.pop(name, None)


@pytest.fixture
def models_dir(tmp_path: Path) -> Path:
    """A models dir laid out as the app installer lays it out."""
    folder = tmp_path / "models" / "htdemucs" / "r1"
    folder.mkdir(parents=True)
    (folder / "htdemucs.yaml").write_text("models: ['abc123']\n")
    (folder / "abc123.safetensors").write_bytes(b"weights")
    return tmp_path / "models"


@pytest.fixture
def audio(tmp_path: Path) -> Path:
    path = tmp_path / "mix.wav"
    path.write_bytes(b"RIFF")
    return path
