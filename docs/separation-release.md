# Releasing the separator

This page is for maintainers. The separator helper and its signed manifest are released
independently of the app, by pushing a tag named `separator-v<version>`
(`.github/workflows/separator-release.yml`).

## How trust works

The app downloads and **runs** the helper, so it must be sure the helper is ours. A signed
manifest carries the SHA-256 of each helper build and model file. The app has one Ed25519
**public key** built in (`src/infamous_audio/adapters/separation/public_key.py`) and trusts
only a manifest whose signature verifies with it. The matching **private key** exists only as
the `SEPARATOR_SIGNING_KEY` secret of the `separator-release` GitHub environment and in your own
backup. It must never be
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

## Create the `separator-release` environment and store the secret in it

The secret lives in a GitHub **Environment** named `separator-release`, not in the repository
secrets, so that only the signing job (which declares that environment) can read it:

1. In the repository go to Settings, Environments, New environment, name it
   `separator-release`.
2. Under *Deployment branches and tags* choose *Selected branches and tags* and add a **tag**
   rule `separator-v*`. Jobs from any other ref then cannot use the environment or its secret.
3. Optional: tick *Required reviewers* and add yourself, so every release waits for an
   explicit approval before it can sign.
4. Store the key in that environment:

    ```bash
    gh secret set SEPARATOR_SIGNING_KEY --env separator-release < ~/separator-signing.key
    ```

Reading from stdin keeps the value out of your shell history and process list. If a
repository-level `SEPARATOR_SIGNING_KEY` secret exists from an earlier setup, delete it
(`gh secret delete SEPARATOR_SIGNING_KEY`).

The workflow has three stages. `build` compiles and smoke-tests the helper without secrets.
`sign` is a minimal job with a read-only token: it runs `scripts/build_manifest.py` and only
that step receives the secret. `publish` has a write token for the releases but never sees the
secret. All actions are pinned to full commit SHAs, so a moved tag in a third-party action
cannot run code next to the key; update a pin deliberately and review the diff.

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

## Tag and version format

The tag is `separator-v<version>`, and `<version>` must be the same text as `__version__` in
`separator/src/infamous_audio_separate/__init__.py` and `version` in `separator/pyproject.toml`.
The app orders versions as `X.Y.Z` (digits separated by dots), optionally followed by a
pre-release part after a hyphen, such as `0.2.0-rc.1`. A pre-release ranks below its release
(`0.2.0-rc.1` < `0.2.0`), and numeric parts compare as numbers (`rc.10` > `rc.2`).

Python's PEP 440 spellings such as `0.2.0rc1` or `0.2.0.dev1` are **not** valid: the app could
not order them, so a helper with that version would never be offered as an update.
`scripts/build_manifest.py` refuses them, so the release fails at the signing job and
publishes nothing. Write the hyphen form in the tag and in both files, so the workflow's
string comparison of the three still holds.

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

The workflow builds the helper on Linux, macOS arm64 and Windows. Per platform it checks that
the real torch and demucs stack imports, runs the helper tests, freezes the binary with
PyInstaller, then smoke-tests the binary: `--version`, and one real separation of a generated
10 second clip with the htdemucs weights downloaded from `separator/models.json` and verified
by sha256. It then signs the manifest and attaches everything to the tag's release.

The manifest and signature are also uploaded to the `separator-latest` release (the stable
default manifest URL), but only when the pushed tag is the highest `separator-v*` version, so
re-tagging an old version cannot roll users back. The two uploads are not atomic: for a moment
the manifest and its `.sig` can belong to different releases, and the app rejects that pair
(signature mismatch) until the second upload lands. A failed check just retries later.

## Rotation

Rotate on a schedule you are comfortable with, or when a maintainer who had the key leaves.

1. Generate the new pair (`separator_keys.py generate`) and keep the new secret **unused**.
2. Ship an **app release** whose `public_key.py` holds the **new** public key. Wait until
   users have had a reasonable time to update.
3. Only then replace the environment secret with the new private key and cut a separator
   release. Never sign with the new key before apps that trust it are out: apps still on the
   old key reject the new manifest, and the old key's manifest stops verifying on new apps.
4. Retire and securely delete the old private key once nothing needs it.

## If the key leaks

Assume an attacker can publish manifests that every installed app accepts. Act in this order:

1. Remove `SEPARATOR_SIGNING_KEY` from the `separator-release` environment (`gh secret delete
   SEPARATOR_SIGNING_KEY --env separator-release`) so no workflow can sign, and delete the `separator-latest` release
   and any release you cannot account for.
2. Generate a new pair and ship an app release with the new public key at once. Apps that
   have not updated cannot be reached; say so in the release notes and the README.
3. Publish a separator release signed with the new key.
4. Work out how the key leaked, and rotate any other secret exposed the same way.
