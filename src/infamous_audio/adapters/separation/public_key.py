"""Ed25519 public key that verifies the separator manifest signature.

This is the raw 32-byte public half of the maintainers' signing key pair. The private half
is only ever the ``SEPARATOR_SIGNING_KEY`` secret of the release workflow. Rotation and
leak response are described in docs/separation-release.md: ship an app release carrying the
new public key before signing anything with the new private key.
"""

PUBLIC_KEY: bytes = bytes.fromhex(
    "f32fd2fc95a77087464602aaf23371766384613fd8dcc86e9fa637d07409bbee"
)
