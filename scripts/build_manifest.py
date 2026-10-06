"""Build and sign ``separation-manifest.json`` for a separator release.

Run by the final job of .github/workflows/separator-release.yml:

    python scripts/build_manifest.py --assets-dir dist --base-url <release download URL> \\
        --models separator/models.json --out out

It hashes the helper binaries found in ``--assets-dir``, adds the models from
``separator/models.json``, signs the result with the base64 Ed25519 seed in the
``SEPARATOR_SIGNING_KEY`` environment variable, and refuses to write anything unless
the signature verifies with the app's committed public key.
"""

from __future__ import annotations

import argparse
import base64
import binascii
import hashlib
import json
import os
import re
import sys
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import TypedDict

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey, Ed25519PublicKey

SECRET_ENV = "SEPARATOR_SIGNING_KEY"
MANIFEST_NAME = "separation-manifest.json"
ASSET_PREFIX = "infamous-audio-separate-"
ASSET = re.compile(
    r"infamous-audio-separate-(?P<version>[0-9][0-9A-Za-z.-]*?)"
    r"-(?P<platform>macos-arm64|linux-x86_64|windows-x86_64)(?P<exe>\.exe)?"
)
PROTOCOL_LINE = re.compile(r"^PROTOCOL(?:: int)? = (\d+)$", re.MULTILINE)
PROTOCOL_FILE = (
    Path(__file__).resolve().parents[1]
    / "separator"
    / "src"
    / "infamous_audio_separate"
    / "protocol.py"
)


@dataclass(frozen=True)
class ArtifactInfo:
    """One helper binary of a release."""

    version: str
    protocol: int
    platform: str
    url: str
    sha256: str
    size: int


@dataclass(frozen=True)
class ModelFileInfo:
    name: str
    url: str
    sha256: str
    size: int


@dataclass(frozen=True)
class ModelInfo:
    id: str
    revision: str
    license: str
    note: str
    files: tuple[ModelFileInfo, ...]


class _ArtifactJson(TypedDict):
    version: str
    protocol: int
    platform: str
    url: str
    sha256: str
    size: int


class _FileJson(TypedDict):
    name: str
    url: str
    sha256: str
    size: int


class _ModelJson(TypedDict):
    id: str
    revision: str
    files: list[_FileJson]
    license: str
    note: str


class _ManifestJson(TypedDict):
    helpers: list[_ArtifactJson]
    models: list[_ModelJson]


def build_manifest(artifacts: Sequence[ArtifactInfo], models: Sequence[ModelInfo]) -> bytes:
    """Serialise the manifest deterministically (the exact bytes that get signed)."""
    document = _ManifestJson(
        helpers=[
            _ArtifactJson(
                version=a.version,
                protocol=a.protocol,
                platform=a.platform,
                url=a.url,
                sha256=a.sha256,
                size=a.size,
            )
            for a in artifacts
        ],
        models=[
            _ModelJson(
                id=m.id,
                revision=m.revision,
                files=[
                    _FileJson(name=f.name, url=f.url, sha256=f.sha256, size=f.size) for f in m.files
                ],
                license=m.license,
                note=m.note,
            )
            for m in models
        ],
    )
    return (json.dumps(document, indent=2, sort_keys=True) + "\n").encode()


def decode_signing_key(text: str) -> bytes:
    """The 32-byte seed from the base64 text stored in ``SEPARATOR_SIGNING_KEY``."""
    try:
        seed = base64.b64decode(text.strip(), validate=True)
    except (binascii.Error, ValueError) as error:
        raise ValueError("the signing key is not valid base64") from error
    if len(seed) != 32:
        raise ValueError(f"the signing key must decode to 32 bytes, not {len(seed)}")
    return seed


def sign(manifest: bytes, private_key: bytes) -> bytes:
    """Raw 64-byte Ed25519 signature of ``manifest``; ``private_key`` is the 32-byte seed."""
    return Ed25519PrivateKey.from_private_bytes(private_key).sign(manifest)


def load_models(path: Path) -> list[ModelInfo]:
    document: _ManifestJson = json.loads(path.read_text())
    return [
        ModelInfo(
            id=m["id"],
            revision=m["revision"],
            license=m["license"],
            note=m["note"],
            files=tuple(
                ModelFileInfo(f["name"], f["url"], f["sha256"], f["size"]) for f in m["files"]
            ),
        )
        for m in document["models"]
    ]


def helper_protocol() -> int:
    match = PROTOCOL_LINE.search(PROTOCOL_FILE.read_text())
    if match is None:
        raise ValueError(f"PROTOCOL not found in {PROTOCOL_FILE}")
    return int(match.group(1))


def _require_valid_version(version: str, what: str) -> None:
    """The app orders versions as X.Y.Z[-pre]; anything else would never be offered as an update."""
    from infamous_audio.domain.separation_manifest import is_valid_version

    if not is_valid_version(version):
        raise ValueError(
            f"{what} has version {version!r}, which the app cannot order. Use X.Y.Z, or "
            "X.Y.Z-rc.N for a pre-release (for example 0.2.0-rc.1, not 0.2.0rc1)."
        )


def scan_assets(
    assets_dir: Path, base_url: str, protocol: int, version: str | None = None
) -> list[ArtifactInfo]:
    """Describe the helper binaries in ``assets_dir``.

    Anything named like a helper asset must be well formed: a known platform, ``.exe``
    on Windows only, and (when ``version`` is given) the release's version.
    """
    found: list[ArtifactInfo] = []
    for path in sorted(assets_dir.iterdir()):
        if not path.is_file() or not path.name.startswith(ASSET_PREFIX):
            continue
        match = ASSET.fullmatch(path.name)
        if match is None or bool(match["exe"]) != (match["platform"] == "windows-x86_64"):
            raise ValueError(f"unexpected helper asset name: {path.name}")
        _require_valid_version(match["version"], f"asset {path.name}")
        if version is not None and match["version"] != version:
            raise ValueError(
                f"asset {path.name} has version {match['version']}, the release is {version}"
            )
        data = path.read_bytes()
        found.append(
            ArtifactInfo(
                version=match["version"],
                protocol=protocol,
                platform=match["platform"],
                url=f"{base_url.rstrip('/')}/{path.name}",
                sha256=hashlib.sha256(data).hexdigest(),
                size=len(data),
            )
        )
    return found


def _committed_public_key() -> bytes:
    from infamous_audio.adapters.separation.public_key import PUBLIC_KEY

    return PUBLIC_KEY


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Build and sign the separator manifest.")
    parser.add_argument("--assets-dir", type=Path, required=True)
    parser.add_argument("--base-url", required=True, help="URL the assets will be served under")
    parser.add_argument("--models", type=Path, required=True, help="separator/models.json")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--version", help="the release version every helper asset must carry")
    parser.add_argument(
        "--public-key-hex",
        help="verify against this key instead of the app's committed one (tests, rotation)",
    )
    args = parser.parse_args(argv)
    try:
        secret = os.environ.get(SECRET_ENV)
        if not secret:
            raise ValueError(f"{SECRET_ENV} is not set")
        seed = decode_signing_key(secret)
        if args.version is not None:
            _require_valid_version(args.version, "the release")
        artifacts = scan_assets(args.assets_dir, args.base_url, helper_protocol(), args.version)
        if not artifacts:
            raise ValueError(
                f"no infamous-audio-separate-<version>-<platform> in {args.assets_dir}"
            )
        manifest = build_manifest(artifacts, load_models(args.models))
        signature = sign(manifest, seed)
        public = (
            bytes.fromhex(args.public_key_hex) if args.public_key_hex else _committed_public_key()
        )
        try:
            Ed25519PublicKey.from_public_bytes(public).verify(signature, manifest)
        except (InvalidSignature, ValueError) as error:
            raise ValueError(
                f"{SECRET_ENV} does not match the public key the app trusts; not publishing"
            ) from error
        from infamous_audio.adapters.separation.manifest import parse_manifest

        parse_manifest(manifest, signature, public)
        args.out.mkdir(parents=True, exist_ok=True)
        (args.out / MANIFEST_NAME).write_bytes(manifest)
        (args.out / f"{MANIFEST_NAME}.sig").write_bytes(signature)
    except (OSError, ValueError, KeyError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    print(f"wrote {args.out / MANIFEST_NAME} (+ .sig) for {len(artifacts)} helper build(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
