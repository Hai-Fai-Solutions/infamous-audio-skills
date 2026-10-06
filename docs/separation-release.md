# Releasing the separator

This page is for maintainers. The separator helper and its signed manifest are released
independently of the app, by pushing a tag named `separator-v<version>`
(`.github/workflows/separator-release.yml`).

## How trust works

The app downloads and **runs** the helper, so it must be sure the helper is ours. A signed
manifest carries the SHA-256 of each helper build and model file. The app has one Ed25519
**public key** built in (`src/infamous_audio/adapters/separation/public_key.py`) and trusts
only a manifest whose signature verifies with it. The matching **private key** exists only as
the `SEPARATOR_SIGNING_KEY` GitHub repository secret and in your own backup. It must never be
committed, pasted into an issue, or printed in a log.

The secret is the base64 text of the 32-byte Ed25519 seed.

## Generate the key pair (once)

Do this on your own machine, not in CI:

```bash
uv run python scripts/separator_keys.py generate ~/separator-signing.key
```

This writes the secret to that path with mode `0600` (it refuses to overwrite an existing
file) and prints **only the public key** as 64 hex characters. Put that value into
`public_key.py` as `PUBLIC_KEY = bytes.fromhex("...")`, and ship it in an app release.

## Store it as the repository secret

```bash
gh secret set SEPARATOR_SIGNING_KEY < ~/separator-signing.key
```

Reading from stdin keeps the value out of your shell history and process list. The workflow
exposes the secret to a single step, the one that runs `scripts/build_manifest.py`.

## Back it up

Keep at least one offline copy of `~/separator-signing.key`, for example in a password
manager or on an encrypted drive. GitHub secrets cannot be read back, so without a backup a
lost key means a rotation (below). Then delete the file from any place it does not belong.

## Check that the secret matches the committed public key

You cannot read a secret back, so check the pieces you can:

1. The public key derived from your stored seed equals the committed one:

    ```bash
    uv run python scripts/separator_keys.py public ~/separator-signing.key
    uv run python -c "from infamous_audio.adapters.separation.public_key import PUBLIC_KEY; print(PUBLIC_KEY.hex())"
    ```

    The two lines must be identical.

2. The release workflow proves the secret itself: `scripts/build_manifest.py` refuses to
   write a manifest unless its signature verifies with the committed `PUBLIC_KEY`. A wrong or
   stale secret therefore fails the release job and publishes nothing. You can rehearse it by
   pushing a tag such as `separator-v0.1.0` for a version you intend to release anyway.

## Releasing a new version

1. Bump the version in `separator/pyproject.toml` and
   `separator/src/infamous_audio_separate/__init__.py` (the workflow fails if the tag and
   both files disagree).
2. If you changed the JSON line format or the CLI flags, bump `PROTOCOL` in
   `separator/src/infamous_audio_separate/protocol.py` **and** `SEPARATION_PROTOCOL` in
   `src/infamous_audio/domain/separation.py` (a test keeps them equal), and ship the app too.
3. Models come from `separator/models.json`: the Hugging Face commit, and the size and
   SHA-256 of each file. To add or update a model, fetch each file at a pinned commit, hash
   it, and record the commit-pinned `resolve/<commit>/<file>` URL. Confirm the weights'
   licence first; use `unspecified (...)` honestly if there is none.
4. Tag and push: `git tag separator-v0.2.0 && git push origin separator-v0.2.0`.

The workflow builds the helper on Linux, macOS arm64 and Windows, runs the helper tests and
a `--version` smoke test, signs the manifest, attaches everything to the tag's release, and
also uploads the manifest and signature to the `separator-latest` release, which is the
default manifest URL the app uses.

## Rotation

Rotate on a schedule you are comfortable with, or when a maintainer who had the key leaves.

1. Generate the new pair (`separator_keys.py generate`) and keep the new secret **unused**.
2. Ship an **app release** whose `public_key.py` holds the **new** public key. Wait until
   users have had a reasonable time to update.
3. Only then replace the repository secret with the new private key and cut a separator
   release. Never sign with the new key before apps that trust it are out: apps still on the
   old key reject the new manifest, and the old key's manifest stops verifying on new apps.
4. Retire and securely delete the old private key once nothing needs it.

## If the key leaks

Assume an attacker can publish manifests that every installed app accepts. Act in this order:

1. Remove `SEPARATOR_SIGNING_KEY` from the repository secrets (`gh secret delete
   SEPARATOR_SIGNING_KEY`) so no workflow can sign, and delete the `separator-latest` release
   and any release you cannot account for.
2. Generate a new pair and ship an app release with the new public key at once. Apps that
   have not updated cannot be reached; say so in the release notes and the README.
3. Publish a separator release signed with the new key.
4. Work out how the key leaked, and rotate any other secret exposed the same way.
