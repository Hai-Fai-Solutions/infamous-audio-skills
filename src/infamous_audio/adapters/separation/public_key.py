"""Ed25519 public key that verifies the separator manifest signature."""

# TEST KEY PLACEHOLDER: this is NOT a production key and no matching private
# key is stored anywhere. It is replaced by the owner's real public key
# (32 raw bytes) before release. It is deliberately the wrong length, so a
# forgotten swap fails loudly instead of silently verifying nothing.
PUBLIC_KEY: bytes = b"TEST-PLACEHOLDER-NOT-A-REAL-KEY"
