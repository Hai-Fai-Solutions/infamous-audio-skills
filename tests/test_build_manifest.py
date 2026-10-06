"""scripts/build_manifest.py and scripts/separator_keys.py against the app's own verifier."""

from __future__ import annotations

import base64
import hashlib
import importlib.util
import json
import os
import stat
import sys
from pathlib import Path
from types import ModuleType

import pytest
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from infamous_audio.adapters.separation.manifest import ManifestInvalid, parse_manifest
from infamous_audio.adapters.separation.public_key import PUBLIC_KEY
from infamous_audio.domain.separation import SEPARATION_PROTOCOL

SCRIPTS = Path(__file__).resolve().parents[1] / "scripts"
MODELS_JSON = Path(__file__).resolve().parents[1] / "separator" / "models.json"


def _load(name: str) -> ModuleType:
    spec = importlib.util.spec_from_file_location(name, SCRIPTS / f"{name}.py")
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


bm = _load("build_manifest")
keys = _load("separator_keys")


def _seed_b64(seed: bytes) -> str:
    return base64.b64encode(seed).decode()


def _public(seed: bytes) -> bytes:
    return (
        Ed25519PrivateKey.from_private_bytes(seed)
        .public_key()
        .public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)
    )


def _artifacts() -> list[object]:
    return [
        bm.ArtifactInfo(
            version="1.2.3",
            protocol=SEPARATION_PROTOCOL,
            platform="macos-arm64",
            url="https://example.com/dl/infamous-audio-separate-1.2.3-macos-arm64",
            sha256="a" * 64,
            size=1234,
        ),
        bm.ArtifactInfo(
            version="1.2.3",
            protocol=SEPARATION_PROTOCOL,
            platform="linux-x86_64",
            url="https://example.com/dl/infamous-audio-separate-1.2.3-linux-x86_64",
            sha256="b" * 64,
            size=4321,
        ),
    ]


def _models() -> list[object]:
    return [
        bm.ModelInfo(
            id="htdemucs",
            revision="r1",
            license="unspecified (code: MIT)",
            note="default",
            files=(
                bm.ModelFileInfo(
                    "htdemucs.yaml", "https://example.com/m/htdemucs.yaml", "c" * 64, 21
                ),
                bm.ModelFileInfo(
                    "a.safetensors", "https://example.com/m/a.safetensors", "d" * 64, 99
                ),
            ),
        )
    ]


def test_signed_manifest_verifies_with_main_app_parser() -> None:
    seed = os.urandom(32)
    manifest = bm.build_manifest(_artifacts(), _models())
    signature = bm.sign(manifest, seed)
    parsed = parse_manifest(manifest, signature, _public(seed))
    assert [(h.platform, h.version, h.size) for h in parsed.helpers] == [
        ("macos-arm64", "1.2.3", 1234),
        ("linux-x86_64", "1.2.3", 4321),
    ]
    assert parsed.models[0].id == "htdemucs"
    assert [f.name for f in parsed.models[0].files] == ["htdemucs.yaml", "a.safetensors"]
    assert parsed.models[0].license == "unspecified (code: MIT)"


def test_a_tampered_manifest_or_wrong_key_is_rejected() -> None:
    seed = os.urandom(32)
    manifest = bm.build_manifest(_artifacts(), _models())
    signature = bm.sign(manifest, seed)
    with pytest.raises(ManifestInvalid):
        parse_manifest(manifest.replace(b"1.2.3", b"9.9.9"), signature, _public(seed))
    with pytest.raises(ManifestInvalid):
        parse_manifest(manifest, signature, _public(os.urandom(32)))


def test_manifest_bytes_are_deterministic() -> None:
    assert bm.build_manifest(_artifacts(), _models()) == bm.build_manifest(_artifacts(), _models())


def test_generated_seed_round_trips_with_sign_and_the_app_parser(tmp_path: Path) -> None:
    path = tmp_path / "signing.key"
    public_hex = keys.generate(path)
    seed_text = path.read_text()
    assert bm.decode_signing_key(seed_text) == base64.b64decode(seed_text)
    manifest = bm.build_manifest(_artifacts(), _models())
    signature = bm.sign(manifest, bm.decode_signing_key(seed_text))
    parsed = parse_manifest(manifest, signature, bytes.fromhex(public_hex))
    assert parsed.helpers
    assert keys.public_hex(seed_text) == public_hex


def test_generate_writes_mode_0600_refuses_to_overwrite_and_prints_only_the_public_key(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    path = tmp_path / "signing.key"
    assert keys.main(["generate", str(path)]) == 0
    out = capsys.readouterr().out.strip()
    assert len(bytes.fromhex(out)) == 32
    assert out == keys.public_hex(path.read_text())
    assert path.read_text().strip() not in out
    if sys.platform != "win32":
        assert stat.S_IMODE(path.stat().st_mode) == 0o600
    before = path.read_text()
    assert keys.main(["generate", str(path)]) != 0
    assert path.read_text() == before


def test_public_reads_a_file_or_stdin(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    seed = os.urandom(32)
    path = tmp_path / "k"
    path.write_text(_seed_b64(seed) + "\n")
    assert keys.main(["public", str(path)]) == 0
    assert capsys.readouterr().out.strip() == _public(seed).hex()
    import io

    monkeypatch.setattr(sys, "stdin", io.StringIO(_seed_b64(seed)))
    assert keys.main(["public", "-"]) == 0
    assert capsys.readouterr().out.strip() == _public(seed).hex()


@pytest.mark.parametrize("bad", ["", "not base64!!", _seed_b64(b"short")])
def test_bad_signing_keys_are_refused(bad: str) -> None:
    with pytest.raises(ValueError):
        bm.decode_signing_key(bad)


def test_committed_public_key_is_the_owners_real_key() -> None:
    assert (
        bytes.fromhex("24a469edcf73c1e7beb99bd9379a5fb0b71ea7178dcb615ad33a2cbdd3f2308a")
        == PUBLIC_KEY
    )


def test_cli_builds_signs_and_self_verifies_from_an_assets_dir(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    assets = tmp_path / "assets"
    assets.mkdir()
    payload = b"binary"
    (assets / "infamous-audio-separate-2.0.0-linux-x86_64").write_bytes(payload)
    (assets / "infamous-audio-separate-2.0.0-windows-x86_64.exe").write_bytes(b"win")
    (assets / "README.txt").write_text("ignored")
    seed = os.urandom(32)
    monkeypatch.setenv("SEPARATOR_SIGNING_KEY", _seed_b64(seed))
    out = tmp_path / "out"
    code = bm.main(
        [
            "--assets-dir",
            str(assets),
            "--base-url",
            "https://github.com/o/r/releases/download/separator-v2.0.0",
            "--models",
            str(MODELS_JSON),
            "--out",
            str(out),
            "--public-key-hex",
            _public(seed).hex(),
        ]
    )
    assert code == 0
    signed = (out / "separation-manifest.json").read_bytes()
    signature = (out / "separation-manifest.json.sig").read_bytes()
    manifest = parse_manifest(signed, signature, _public(seed))
    by_platform = {h.platform: h for h in manifest.helpers}
    assert set(by_platform) == {"linux-x86_64", "windows-x86_64"}
    linux = by_platform["linux-x86_64"]
    assert linux.sha256 == hashlib.sha256(payload).hexdigest() and linux.size == len(payload)
    assert linux.version == "2.0.0" and linux.protocol == SEPARATION_PROTOCOL
    assert linux.url.endswith("/separator-v2.0.0/infamous-audio-separate-2.0.0-linux-x86_64")
    assert by_platform["windows-x86_64"].url.endswith("-windows-x86_64.exe")
    assert manifest.models[0].id == "htdemucs"


def test_cli_refuses_when_the_secret_does_not_match_the_committed_public_key(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    assets = tmp_path / "assets"
    assets.mkdir()
    (assets / "infamous-audio-separate-2.0.0-linux-x86_64").write_bytes(b"x")
    monkeypatch.setenv("SEPARATOR_SIGNING_KEY", _seed_b64(os.urandom(32)))
    args = [
        "--assets-dir",
        str(assets),
        "--base-url",
        "https://example.com",
        "--models",
        str(MODELS_JSON),
        "--out",
        str(tmp_path / "out"),
    ]
    assert bm.main(args) != 0  # random key is not the committed PUBLIC_KEY
    assert not (tmp_path / "out" / "separation-manifest.json.sig").exists()


def test_cli_without_a_signing_key_fails(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("SEPARATOR_SIGNING_KEY", raising=False)
    assert (
        bm.main(
            [
                "--assets-dir",
                str(tmp_path),
                "--base-url",
                "https://x.y",
                "--models",
                str(MODELS_JSON),
                "--out",
                str(tmp_path / "o"),
            ]
        )
        != 0
    )


def test_checked_in_models_json_is_valid_for_the_app() -> None:
    models = bm.load_models(MODELS_JSON)
    seed = os.urandom(32)
    manifest = bm.build_manifest([], models)
    parsed = parse_manifest(manifest, bm.sign(manifest, seed), _public(seed))
    assert parsed.models[0].id == "htdemucs"
    assert {f.name for f in parsed.models[0].files} == {"htdemucs.yaml", "955717e8.safetensors"}
    assert "REPLACE_ME" not in MODELS_JSON.read_text()
    assert json.loads(MODELS_JSON.read_text())["models"][0]["license"] == "unspecified (code: MIT)"


def _assets(tmp_path: Path, *names: str) -> Path:
    folder = tmp_path / "assets"
    folder.mkdir()
    for name in names:
        (folder / name).write_bytes(b"x")
    return folder


def test_asset_version_must_equal_the_tag_version(tmp_path: Path) -> None:
    folder = _assets(tmp_path, "infamous-audio-separate-1.0.0-linux-x86_64")
    assert bm.scan_assets(folder, "https://x.y", 1, "1.0.0")[0].version == "1.0.0"
    with pytest.raises(ValueError, match="version"):
        bm.scan_assets(folder, "https://x.y", 1, "2.0.0")


@pytest.mark.parametrize(
    "name",
    [
        "infamous-audio-separate-1.0.0-linux-x86_64.exe",
        "infamous-audio-separate-1.0.0-macos-arm64.exe",
        "infamous-audio-separate-1.0.0-windows-x86_64",
        "infamous-audio-separate-1.0.0-freebsd-x86_64",
    ],
)
def test_misnamed_helper_assets_are_rejected(tmp_path: Path, name: str) -> None:
    folder = _assets(tmp_path, name)
    with pytest.raises(ValueError, match="asset"):
        bm.scan_assets(folder, "https://x.y", 1, "1.0.0")


def test_cli_takes_the_tag_version_and_rejects_a_stale_asset(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    folder = _assets(tmp_path, "infamous-audio-separate-1.0.0-linux-x86_64")
    seed = os.urandom(32)
    monkeypatch.setenv("SEPARATOR_SIGNING_KEY", _seed_b64(seed))
    args = [
        "--assets-dir", str(folder), "--base-url", "https://x.y", "--models", str(MODELS_JSON),
        "--out", str(tmp_path / "o"), "--public-key-hex", _public(seed).hex(),
    ]  # fmt: skip
    assert bm.main([*args, "--version", "1.0.0"]) == 0
    assert bm.main([*args, "--version", "1.0.1"]) != 0


@pytest.mark.parametrize("version", ["0.2.0rc1", "1.0.0-", "1.0.0.dev1"])
def test_versions_the_app_cannot_order_are_rejected(tmp_path: Path, version: str) -> None:
    folder = _assets(tmp_path, f"infamous-audio-separate-{version}-linux-x86_64")
    with pytest.raises(ValueError, match="cannot order"):
        bm.scan_assets(folder, "https://x.y", 1, version)


def test_cli_rejects_a_pep440_version_with_a_clear_error(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    folder = _assets(tmp_path, "infamous-audio-separate-0.2.0rc1-linux-x86_64")
    seed = os.urandom(32)
    monkeypatch.setenv("SEPARATOR_SIGNING_KEY", _seed_b64(seed))
    args = [
        "--assets-dir", str(folder), "--base-url", "https://x.y", "--models", str(MODELS_JSON),
        "--out", str(tmp_path / "o"), "--public-key-hex", _public(seed).hex(),
        "--version", "0.2.0rc1",
    ]  # fmt: skip
    assert bm.main(args) == 1
    error = capsys.readouterr().err
    assert "0.2.0rc1" in error and "0.2.0-rc.1" in error
    assert not (tmp_path / "o").exists()


def test_a_prerelease_version_in_the_documented_form_is_accepted(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    folder = _assets(tmp_path, "infamous-audio-separate-0.2.0-rc.1-linux-x86_64")
    seed = os.urandom(32)
    monkeypatch.setenv("SEPARATOR_SIGNING_KEY", _seed_b64(seed))
    args = [
        "--assets-dir", str(folder), "--base-url", "https://x.y", "--models", str(MODELS_JSON),
        "--out", str(tmp_path / "o"), "--public-key-hex", _public(seed).hex(),
        "--version", "0.2.0-rc.1",
    ]  # fmt: skip
    assert bm.main(args) == 0
