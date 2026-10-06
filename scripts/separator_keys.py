"""Manage the Ed25519 key pair that signs the separator manifest.

    python scripts/separator_keys.py generate PATH   # writes the secret, prints the public key
    python scripts/separator_keys.py public PATH|-   # prints the public key of a stored secret

The secret is the base64 text of the 32-byte Ed25519 seed (the format of the
``SEPARATOR_SIGNING_KEY`` repository secret). Only public keys are ever printed.
"""

from __future__ import annotations

import argparse
import base64
import binascii
import os
import sys
from pathlib import Path

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey


def _public_hex_of(seed: bytes) -> str:
    public = Ed25519PrivateKey.from_private_bytes(seed).public_key()
    return public.public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw).hex()


def public_hex(seed_text: str) -> str:
    """Public key (raw, hex) of a base64 seed."""
    try:
        seed = base64.b64decode(seed_text.strip(), validate=True)
    except (binascii.Error, ValueError) as error:
        raise ValueError("the signing key is not valid base64") from error
    if len(seed) != 32:
        raise ValueError(f"the signing key must decode to 32 bytes, not {len(seed)}")
    return _public_hex_of(seed)


def generate(path: Path) -> str:
    """Write a new base64 seed to ``path`` (mode 0600, never overwriting); return the public hex."""
    seed = os.urandom(32)
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL
    descriptor = os.open(path, flags, 0o600)
    with os.fdopen(descriptor, "w") as handle:
        handle.write(base64.b64encode(seed).decode() + "\n")
    return _public_hex_of(seed)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0] if __doc__ else None)
    commands = parser.add_subparsers(dest="command", required=True)
    make = commands.add_parser("generate", help="create a key and print its public half")
    make.add_argument("path", type=Path, help="where to write the secret (must not exist)")
    show = commands.add_parser("public", help="print the public half of a stored secret")
    show.add_argument("path", help="file holding the base64 seed, or - for stdin")
    args = parser.parse_args(argv)
    try:
        if args.command == "generate":
            print(generate(args.path))
        else:
            text = sys.stdin.read() if args.path == "-" else Path(args.path).read_text()
            print(public_hex(text))
    except (OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
