"""Verify and parse the signed separator manifest."""

from __future__ import annotations

import json
from collections.abc import Callable
from typing import TypeVar

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.separation_manifest import HelperBuild, Manifest, ModelEntry

_T = TypeVar("_T")


class ManifestInvalid(AudioWorkflowError):
    """The manifest signature, JSON or fields are not acceptable."""


def parse_manifest(signed: bytes, signature: bytes, public_key: bytes) -> Manifest:
    """Verify ``signature`` over ``signed`` and only then parse it."""
    try:
        Ed25519PublicKey.from_public_bytes(public_key).verify(signature, signed)
    except (InvalidSignature, ValueError) as exc:
        raise ManifestInvalid("manifest signature is not valid") from exc
    try:
        document: object = json.loads(signed)
    except ValueError as exc:
        raise ManifestInvalid("manifest is not valid JSON") from exc
    if not isinstance(document, dict):
        raise ManifestInvalid("manifest must be a JSON object")
    return Manifest(
        helpers=_array(document, "helpers", _helper),
        models=_array(document, "models", _model),
    )


def _array(
    parent: dict[object, object], key: str, build: Callable[[dict[object, object]], _T]
) -> tuple[_T, ...]:
    items = parent.get(key)
    if not isinstance(items, list):
        raise ManifestInvalid(f"manifest field '{key}' must be a list")
    out: list[_T] = []
    for item in items:
        if not isinstance(item, dict):
            raise ManifestInvalid(f"entries of '{key}' must be objects")
        out.append(build(item))
    return tuple(out)


def _text(entry: dict[object, object], key: str) -> str:
    value = entry.get(key)
    if not isinstance(value, str):
        raise ManifestInvalid(f"manifest field '{key}' must be a string")
    return value


def _count(entry: dict[object, object], key: str) -> int:
    value = entry.get(key)
    if isinstance(value, bool) or not isinstance(value, int):
        raise ManifestInvalid(f"manifest field '{key}' must be an integer")
    if value < 0:
        raise ManifestInvalid(f"manifest field '{key}' must not be negative")
    return value


def _helper(entry: dict[object, object]) -> HelperBuild:
    return HelperBuild(
        version=_text(entry, "version"),
        protocol=_count(entry, "protocol"),
        platform=_text(entry, "platform"),
        url=_text(entry, "url"),
        sha256=_text(entry, "sha256"),
        size=_count(entry, "size"),
    )


def _model(entry: dict[object, object]) -> ModelEntry:
    return ModelEntry(
        id=_text(entry, "id"),
        revision=_text(entry, "revision"),
        url=_text(entry, "url"),
        sha256=_text(entry, "sha256"),
        size=_count(entry, "size"),
        license=_text(entry, "license"),
        note=_text(entry, "note"),
    )
