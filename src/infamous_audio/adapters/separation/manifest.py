"""Verify and parse the signed separator manifest."""

from __future__ import annotations

import json
import re
from collections.abc import Callable
from typing import TypeVar
from urllib.parse import urlsplit

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.separation_manifest import HelperBuild, Manifest, ModelEntry, ModelFile

_T = TypeVar("_T")

_SHA256 = re.compile(r"[0-9a-f]{64}")
_IDENT = re.compile(r"[A-Za-z0-9._-]+")
_URL_FORBIDDEN = re.compile(r"[\s\x00-\x1f\x7f]")
_WINDOWS_RESERVED = frozenset(
    {"con", "prn", "aux", "nul"}
    | {f"com{n}" for n in range(1, 10)}
    | {f"lpt{n}" for n in range(1, 10)}
)
_LOOPBACK = frozenset({"localhost", "127.0.0.1", "::1"})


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
    if not value:
        raise ManifestInvalid(f"manifest field '{key}' must not be empty")
    return value


def is_safe_identifier(value: str) -> bool:
    """True if ``value`` may be used as a single path component."""
    if _IDENT.fullmatch(value) is None or value in {".", ".."} or value.endswith("."):
        return False
    return value.split(".")[0].lower() not in _WINDOWS_RESERVED


def _ident(entry: dict[object, object], key: str) -> str:
    """A string that becomes a single path component."""
    value = _text(entry, key)
    if not is_safe_identifier(value):
        raise ManifestInvalid(f"manifest field '{key}' is not a safe identifier: {value!r}")
    return value


def _sha256(entry: dict[object, object], key: str) -> str:
    value = _text(entry, key)
    if _SHA256.fullmatch(value) is None:
        raise ManifestInvalid(f"manifest field '{key}' must be 64 lowercase hex characters")
    return value


def is_acceptable_url(value: str) -> bool:
    """True for an https URL, or http to a loopback host, without whitespace or controls."""
    if _URL_FORBIDDEN.search(value):
        return False
    try:
        parts = urlsplit(value)
        host = parts.hostname
    except ValueError:
        return False
    secure = parts.scheme == "https"
    local = parts.scheme == "http" and host in _LOOPBACK
    return bool(host) and (secure or local) and parts.username is None and parts.password is None


def _url(entry: dict[object, object], key: str) -> str:
    value = _text(entry, key)
    if not is_acceptable_url(value):
        raise ManifestInvalid(
            f"manifest field '{key}' must be an https URL (or loopback http) without whitespace"
        )
    return value


def _count(entry: dict[object, object], key: str) -> int:
    value = entry.get(key)
    if isinstance(value, bool) or not isinstance(value, int):
        raise ManifestInvalid(f"manifest field '{key}' must be an integer")
    if value <= 0:
        raise ManifestInvalid(f"manifest field '{key}' must be positive")
    return value


def _helper(entry: dict[object, object]) -> HelperBuild:
    return HelperBuild(
        version=_ident(entry, "version"),
        protocol=_count(entry, "protocol"),
        platform=_text(entry, "platform"),
        url=_url(entry, "url"),
        sha256=_sha256(entry, "sha256"),
        size=_count(entry, "size"),
    )


def _model_file(entry: dict[object, object]) -> ModelFile:
    return ModelFile(
        name=_ident(entry, "name"),
        url=_url(entry, "url"),
        sha256=_sha256(entry, "sha256"),
        size=_count(entry, "size"),
    )


def _model(entry: dict[object, object]) -> ModelEntry:
    files = _array(entry, "files", _model_file)
    if not files:
        raise ManifestInvalid("manifest model must list at least one file")
    names = [f.name for f in files]
    if len(set(names)) != len(names):
        raise ManifestInvalid("manifest model lists a file name twice")
    return ModelEntry(
        id=_ident(entry, "id"),
        revision=_ident(entry, "revision"),
        files=files,
        license=_text(entry, "license"),
        note=_text(entry, "note"),
    )
