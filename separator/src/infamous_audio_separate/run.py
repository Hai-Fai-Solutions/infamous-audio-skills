"""Run demucs on one file. torch and demucs are imported here and only here."""

from __future__ import annotations

import contextlib
import functools
import operator
import os
import re
import sys
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from infamous_audio_separate.protocol import DoneFile

KINDS = ("drums", "bass", "vocals", "other")
IDENTIFIER = re.compile(r"[A-Za-z0-9._-]+")
DEVICE_ENV = "INFAMOUS_AUDIO_SEPARATE_DEVICE"


class SeparationFailure(Exception):
    """An expected failure, reported to the app as an ``error`` line."""

    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code
        self.message = message


@dataclass(frozen=True)
class Request:
    input: Path
    out: Path
    model: str
    revision: str
    models_dir: Path
    two_stems: str | None


def is_safe_identifier(value: str) -> bool:
    return IDENTIFIER.fullmatch(value) is not None and not value.endswith(".") and ".." not in value


def model_dir(request: Request) -> Path:
    """Where the app's installer put this model's files."""
    return request.models_dir / request.model / request.revision


def separate(request: Request, report: Callable[[float], None]) -> list[DoneFile]:
    """Separate ``request.input`` into ``request.out``; return the files written.

    ``report`` receives percentages in 0..100. Weights come only from
    ``<models-dir>/<model>/<revision>/``; nothing is downloaded.
    """
    for value in (request.model, request.revision):
        if not is_safe_identifier(value):
            raise SeparationFailure("bad_arguments", f"Unsafe model identifier: {value!r}")
    if request.two_stems is not None and request.two_stems not in KINDS:
        raise SeparationFailure("bad_arguments", f"Unknown stem kind: {request.two_stems}")
    if not request.input.is_file():
        raise SeparationFailure("input_missing", f"Input file not found: {request.input}")
    folder = model_dir(request)
    definition = folder / f"{request.model}.yaml"
    if not definition.is_file():
        raise SeparationFailure("model_missing", f"Model definition not found: {definition}")
    # Torch and demucs print progress and warnings; keep stdout for the protocol.
    with contextlib.redirect_stdout(sys.stderr):
        return _separate(request, definition, report)


def _import_demucs() -> tuple[Any, Any, Any, Any]:
    try:
        import torch
        from demucs import api
        from demucs.apply import BagOfModels
        from demucs.hf import load_safetensors_model
    except ImportError as error:
        raise SeparationFailure(
            "helper_broken", f"torch/demucs are unavailable: {error}"
        ) from error
    return api, BagOfModels, load_safetensors_model, torch


def _load_bag(definition: Path, bag_class: Any, load: Any) -> Any:
    """Build the model bag the way ``demucs.hf.get_hf_model`` does, from local files.

    demucs' own ``repo=`` option only understands the legacy ``.th`` layout, so the
    Hugging Face layout (``<name>.yaml`` plus one ``<signature>.safetensors`` each)
    is read here without touching the network.
    """
    import yaml

    document = yaml.safe_load(definition.read_text())
    signatures = document["models"] if isinstance(document, dict) else None
    if not isinstance(signatures, list) or not signatures:
        raise SeparationFailure("model_invalid", f"{definition.name} lists no models")
    models = []
    for signature in signatures:
        if not isinstance(signature, str) or not is_safe_identifier(signature):
            raise SeparationFailure("model_invalid", f"Bad model signature in {definition.name}")
        weights = definition.parent / f"{signature}.safetensors"
        if not weights.is_file():
            raise SeparationFailure("model_missing", f"Model weights not found: {weights}")
        models.append(load(weights))
    return bag_class(models, document.get("weights"), document.get("segment"))


def select_device(torch: Any, requested: str | None) -> str:
    """The torch device: what the app asked for, else mps, else cuda, else cpu."""
    if requested and requested != "auto":
        return requested
    mps = getattr(getattr(torch, "backends", None), "mps", None)
    if mps is not None and mps.is_available():
        return "mps"
    return "cuda" if torch.cuda.is_available() else "cpu"


def _separate(
    request: Request, definition: Path, report: Callable[[float], None]
) -> list[DoneFile]:
    api, bag_class, load, torch = _import_demucs()
    bag = _load_bag(definition, bag_class, load)
    device = select_device(torch, os.environ.get(DEVICE_ENV))
    progress = _Progress(report)
    real_get_model = api.get_model
    # Separator loads its model through this module-level name, with network access.
    api.get_model = lambda name, repo=None: bag
    try:
        separator = api.Separator(
            model=request.model, device=device, progress=False, callback=progress.update
        )
        try:
            _, stems = separator.separate_audio_file(request.input)
        except api.LoadAudioError as error:
            raise SeparationFailure("input_unreadable", str(error)) from error
        except BrokenPipeError:
            raise
        except Exception as error:
            raise SeparationFailure(
                "separation_failed", f"{type(error).__name__}: {error}"
            ) from error
        return _write(request, api, separator.samplerate, stems)
    finally:
        api.get_model = real_get_model


class _Progress:
    """Turns demucs' per-chunk callbacks into a non-decreasing percentage."""

    def __init__(self, report: Callable[[float], None]):
        self._report = report
        self._last = -1.0

    def update(self, info: Any) -> None:
        if info.get("state") != "end":
            return
        length = max(int(info.get("audio_length", 0)), 1)
        models = max(int(info.get("models", 1)), 1)
        done = int(info.get("model_idx_in_bag", 0)) + min(int(info["segment_offset"]) / length, 1.0)
        pct = min(done / models * 100.0, 99.0)
        if pct >= self._last + 0.5:
            self._last = pct
            self._report(round(pct, 1))


def _write(request: Request, api: Any, samplerate: int, stems: Any) -> list[DoneFile]:
    if set(stems) != set(KINDS):
        raise SeparationFailure(
            "unsupported_model", f"Model {request.model} yields stems {sorted(stems)}, not {KINDS}"
        )
    request.out.mkdir(parents=True, exist_ok=True)
    if request.two_stems is None:
        planned = [(kind, False, f"{kind}.wav", stems[kind]) for kind in KINDS]
    else:
        kind = request.two_stems
        rest = functools.reduce(operator.add, [stems[other] for other in KINDS if other != kind])
        planned = [(kind, True, f"no_{kind}.wav", rest)]
    written: list[Path] = []
    files: list[DoneFile] = []
    try:
        for kind, removed, name, wav in planned:
            final = (request.out / name).resolve()
            partial = final.with_name(f".partial-{name}")
            api.save_audio(wav, partial, samplerate=samplerate)
            os.replace(partial, final)
            written.append(final)
            files.append(DoneFile(kind=kind, removed=removed, path=str(final)))
    except BaseException as error:
        for path in written:
            path.unlink(missing_ok=True)
        for _, _, name, _ in planned:
            (request.out / f".partial-{name}").unlink(missing_ok=True)
        if isinstance(error, SeparationFailure | KeyboardInterrupt):
            raise
        raise SeparationFailure("write_failed", f"Could not write the stems: {error}") from error
    return files
