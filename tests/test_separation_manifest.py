import json

import pytest
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from infamous_audio.adapters.separation.manifest import ManifestInvalid, parse_manifest
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.separation_manifest import HelperBuild, Manifest


def _helper(
    version: str = "1.0.0", protocol: int = 1, platform: str = "linux-x86_64"
) -> dict[str, object]:
    return {
        "version": version,
        "protocol": protocol,
        "platform": platform,
        "url": f"https://example.invalid/{version}.zip",
        "sha256": "a" * 64,
        "size": 1000,
    }


def _model() -> dict[str, object]:
    return {
        "id": "htdemucs",
        "revision": "r1",
        "url": "https://example.invalid/m.th",
        "sha256": "b" * 64,
        "size": 5000,
        "license": "MIT",
        "note": "default",
    }


def _public(key: Ed25519PrivateKey) -> bytes:
    return key.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)


def _sign(body: object) -> tuple[bytes, bytes, bytes]:
    key = Ed25519PrivateKey.generate()
    raw = json.dumps(body).encode()
    return raw, key.sign(raw), _public(key)


def _doc(helpers: object = None, models: object = None, **extra: object) -> object:
    return {
        "helpers": [_helper()] if helpers is None else helpers,
        "models": [_model()] if models is None else models,
        **extra,
    }


def test_valid_signature_parses_to_manifest() -> None:
    raw, sig, pub = _sign(_doc())
    manifest = parse_manifest(raw, sig, pub)
    assert manifest.helpers[0].version == "1.0.0"
    assert manifest.helpers[0].size == 1000
    assert manifest.models[0].id == "htdemucs"
    assert manifest.models[0].license == "MIT"


def test_tampered_manifest_is_rejected() -> None:
    raw, sig, pub = _sign(_doc())
    with pytest.raises(ManifestInvalid):
        parse_manifest(raw.replace(b"1.0.0", b"9.9.9"), sig, pub)


def test_wrong_key_is_rejected() -> None:
    raw, sig, _ = _sign(_doc())
    _, _, other_pub = _sign(_doc())
    with pytest.raises(ManifestInvalid):
        parse_manifest(raw, sig, other_pub)


def test_manifest_invalid_is_a_workflow_error() -> None:
    assert issubclass(ManifestInvalid, AudioWorkflowError)


def test_signed_garbage_json_is_rejected() -> None:
    key = Ed25519PrivateKey.generate()
    raw = b"not json"
    with pytest.raises(ManifestInvalid):
        parse_manifest(raw, key.sign(raw), _public(key))


def test_missing_field_or_negative_size_is_rejected() -> None:
    bad_helper = _helper()
    del bad_helper["sha256"]
    neg = _model()
    neg["size"] = -1
    wrong_type = _helper()
    wrong_type["protocol"] = "1"
    for doc in (
        _doc(helpers=[bad_helper]),
        _doc(models=[neg]),
        _doc(helpers=[wrong_type]),
        {"helpers": []},
    ):
        raw, sig, pub = _sign(doc)
        with pytest.raises(ManifestInvalid):
            parse_manifest(raw, sig, pub)


def test_unknown_extra_fields_are_ignored() -> None:
    helper = _helper()
    helper["future"] = {"x": 1}
    raw, sig, pub = _sign(_doc(helpers=[helper], extra="ignored"))
    assert len(parse_manifest(raw, sig, pub).helpers) == 1


def test_best_helper_for_platform_picks_highest_compatible_protocol_match() -> None:
    def build(version: str, protocol: int, platform: str) -> HelperBuild:
        return HelperBuild(version, protocol, platform, "u", "a" * 64, 1)

    manifest = Manifest(
        helpers=(
            build("1.2.0", 1, "linux-x86_64"),
            build("1.10.0", 1, "linux-x86_64"),
            build("2.0.0", 2, "linux-x86_64"),
            build("3.0.0", 1, "macos-arm64"),
        ),
        models=(),
    )
    best = manifest.best_helper_for_platform("linux-x86_64", protocol=1)
    assert best is not None and best.version == "1.10.0"
    assert manifest.best_helper_for_platform("windows-x86_64", protocol=1) is None
