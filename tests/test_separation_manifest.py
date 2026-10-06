import json
import platform
import sys
from typing import TypedDict

import pytest
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import (
    Ed25519PrivateKey,
    Ed25519PublicKey,
)

from infamous_audio.adapters.separation.manifest import ManifestInvalid, parse_manifest
from infamous_audio.adapters.separation.public_key import PUBLIC_KEY
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.separation_manifest import (
    HelperBuild,
    Manifest,
    current_platform,
)


class _HelperJson(TypedDict, total=False):
    version: str
    protocol: object
    platform: str
    url: str
    sha256: str
    size: object
    future: object


class _FileJson(TypedDict, total=False):
    name: str
    url: str
    sha256: str
    size: object


class _ModelJson(TypedDict, total=False):
    id: str
    revision: str
    files: list[_FileJson]
    license: str
    note: str


def _helper(version: str = "1.0.0", protocol: int = 1) -> _HelperJson:
    return {
        "version": version,
        "protocol": protocol,
        "platform": "linux-x86_64",
        "url": f"https://example.invalid/{version}.zip",
        "sha256": "a" * 64,
        "size": 1000,
    }


def _model_file(name: str = "m.th") -> _FileJson:
    return {
        "name": name,
        "url": f"https://example.invalid/{name}",
        "sha256": "b" * 64,
        "size": 5000,
    }


def _model() -> _ModelJson:
    return {
        "id": "htdemucs",
        "revision": "r1",
        "files": [_model_file()],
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
    neg["files"] = [{**_model_file(), "size": -1}]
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


def _rejects(
    helpers: list[_HelperJson] | None = None, models: list[_ModelJson] | None = None
) -> str:
    raw, sig, pub = _sign(_doc(helpers=helpers, models=models))
    with pytest.raises(ManifestInvalid) as info:
        parse_manifest(raw, sig, pub)
    return str(info.value)


def test_wrong_length_signature_or_key_is_rejected() -> None:
    raw, sig, pub = _sign(_doc())
    with pytest.raises(ManifestInvalid):
        parse_manifest(raw, sig[:-1], pub)
    with pytest.raises(ManifestInvalid):
        parse_manifest(raw, sig, pub[:-1])
    with pytest.raises(ManifestInvalid):
        parse_manifest(b"", b"", b"")


def test_bool_is_not_an_integer_for_size_or_protocol() -> None:
    helper = _helper()
    helper["size"] = True
    _rejects(helpers=[helper])
    helper = _helper()
    helper["protocol"] = True
    _rejects(helpers=[helper])


def test_zero_size_and_empty_strings_are_rejected() -> None:
    helper = _helper()
    helper["size"] = 0
    _rejects(helpers=[helper])
    model = _model()
    model["note"] = ""
    _rejects(models=[model])


@pytest.mark.parametrize(
    "url",
    [
        "http://example.com/a.zip",
        "file:///etc/passwd",
        "ftp://example.com/a.zip",
        "https:///nohost",
        "not a url",
    ],
)
def test_bad_urls_are_rejected(url: str) -> None:
    helper = _helper()
    helper["url"] = url
    _rejects(helpers=[helper])


@pytest.mark.parametrize(
    "url", ["http://localhost:8000/a", "http://127.0.0.1/a", "http://[::1]:9/a", "https://x.org/a"]
)
def test_https_and_loopback_http_urls_are_accepted(url: str) -> None:
    helper = _helper()
    helper["url"] = url
    raw, sig, pub = _sign(_doc(helpers=[helper]))
    assert parse_manifest(raw, sig, pub).helpers[0].url == url


@pytest.mark.parametrize("sha", ["A" * 64, "a" * 63, "g" * 64, "a" * 64 + "\n"])
def test_bad_sha256_is_rejected(sha: str) -> None:
    helper = _helper()
    helper["sha256"] = sha
    _rejects(helpers=[helper])


@pytest.mark.parametrize("bad", ["../x", "..", ".", "a/b", "a b", ""])
def test_path_like_identifiers_are_rejected(bad: str) -> None:
    helper = _helper(version=bad)
    _rejects(helpers=[helper])
    model = _model()
    model["id"] = bad
    _rejects(models=[model])
    model = _model()
    model["revision"] = bad
    _rejects(models=[model])


def test_prerelease_ranks_below_release() -> None:
    def build(version: str) -> HelperBuild:
        return HelperBuild(version, 1, "linux-x86_64", "u", "a" * 64, 1)

    both = Manifest(helpers=(build("1.0.0"), build("1.0.0-rc1")), models=())
    best = both.best_helper_for_platform("linux-x86_64", 1)
    assert best is not None and best.version == "1.0.0"
    pre = Manifest(helpers=(build("1.0.0-rc1"), build("1.0.0-rc2"), build("0.9.0")), models=())
    best = pre.best_helper_for_platform("linux-x86_64", 1)
    assert best is not None and best.version == "1.0.0-rc2"


def test_unparseable_versions_are_skipped_not_fatal() -> None:
    def build(version: str) -> HelperBuild:
        return HelperBuild(version, 1, "linux-x86_64", "u", "a" * 64, 1)

    manifest = Manifest(helpers=(build("1.\u00b2"), build("garbage"), build("1.1.0")), models=())
    best = manifest.best_helper_for_platform("linux-x86_64", 1)
    assert best is not None and best.version == "1.1.0"
    only_bad = Manifest(helpers=(build("1.\u00b2"),), models=())
    assert only_bad.best_helper_for_platform("linux-x86_64", 1) is None


@pytest.mark.parametrize(
    ("sys_platform", "machine", "expected"),
    [
        ("darwin", "arm64", "macos-arm64"),
        ("linux", "x86_64", "linux-x86_64"),
        ("linux", "aarch64", "linux-arm64"),
        ("win32", "AMD64", "windows-x86_64"),
        ("freebsd14", "amd64", "freebsd14-x86_64"),
    ],
)
def test_current_platform(
    monkeypatch: pytest.MonkeyPatch, sys_platform: str, machine: str, expected: str
) -> None:
    monkeypatch.setattr(sys, "platform", sys_platform)
    monkeypatch.setattr(platform, "machine", lambda: machine)
    assert current_platform() == expected


def test_signature_is_checked_before_json_is_parsed() -> None:
    with pytest.raises(ManifestInvalid, match="signature"):
        parse_manifest(b"not json", b"\x00" * 64, _public(Ed25519PrivateKey.generate()))


def test_committed_public_key_decodes_and_is_the_owners_key() -> None:
    Ed25519PublicKey.from_public_bytes(PUBLIC_KEY)  # no longer the undecodable placeholder
    assert PUBLIC_KEY.hex() == "24a469edcf73c1e7beb99bd9379a5fb0b71ea7178dcb615ad33a2cbdd3f2308a"
    raw, sig, _ = _sign(_doc())
    with pytest.raises(ManifestInvalid, match="signature"):
        parse_manifest(raw, sig, PUBLIC_KEY)  # a signature by any other key is rejected


def test_model_lists_its_files() -> None:
    model = _model()
    model["files"] = [_model_file("a.th"), _model_file("b.json")]
    raw, sig, pub = _sign(_doc(models=[model]))
    files = parse_manifest(raw, sig, pub).models[0].files
    assert [f.name for f in files] == ["a.th", "b.json"]
    assert files[0].size == 5000


def test_model_without_files_or_with_bad_file_is_rejected() -> None:
    empty = _model()
    empty["files"] = []
    _rejects(models=[empty])
    missing = _model()
    del missing["files"]
    _rejects(models=[missing])
    for bad in ({"name": "../x"}, {"size": 0}, {"url": "http://example.com/x"}):
        model = _model()
        model["files"] = [{**_model_file(), **bad}]  # type: ignore[typeddict-item]
        _rejects(models=[model])
    twice = _model()
    twice["files"] = [_model_file("a"), _model_file("a")]
    _rejects(models=[twice])


@pytest.mark.parametrize(
    "url", ["https://x.org/a b", "https://x.org/a\tb", "https://x.org/a\nb", "https://x.org/a\x00"]
)
def test_urls_with_whitespace_or_controls_are_rejected(url: str) -> None:
    helper = _helper()
    helper["url"] = url
    _rejects(helpers=[helper])


@pytest.mark.parametrize(
    "bad", ["CON", "nul", "Com1", "lpt9", "aux.txt", "prn.tar.gz", "a.", "1.0.0."]
)
def test_windows_reserved_and_trailing_dot_identifiers_are_rejected(bad: str) -> None:
    _rejects(helpers=[_helper(version=bad)])
    model = _model()
    model["id"] = bad
    _rejects(models=[model])


@pytest.mark.parametrize("good", ["console", "com10", "1.0.0", "a.th", "v1.0.0-rc1"])
def test_near_reserved_identifiers_are_accepted(good: str) -> None:
    raw, sig, pub = _sign(_doc(helpers=[_helper(version=good)]))
    assert parse_manifest(raw, sig, pub).helpers[0].version == good


@pytest.mark.parametrize(
    "bad", ["https://u:p@example.org/x", "https://:80/x", "http://example.org/x"]
)
def test_acceptable_url_rejects_userinfo_hostless_and_remote_http(bad: str) -> None:
    from infamous_audio.adapters.separation.manifest import is_acceptable_url

    assert not is_acceptable_url(bad)
