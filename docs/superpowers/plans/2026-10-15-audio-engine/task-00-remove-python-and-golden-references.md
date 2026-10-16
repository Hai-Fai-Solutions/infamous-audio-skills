# Phase 0 — Remove the Python implementation and capture golden references

> This is Task 0. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../../specs/2026-10-15-audio-engine-design.md).

### Task 0: Remove the Python implementation (with golden reference outputs)

**Files:**
- Create: `crates/adapters/engine/tests/golden/capture_v0_11_0.py`, `.../golden/README.md`,
  `.../golden/*.wav`, `.../golden/cases.json`
- Create: `.cz.toml`, `skills/README.md`
- Move: `src/infamous_audio/skills/*` → `skills/`
- Delete: `src/`, `tests/`, `separator/`, `scripts/build_manifest.py`,
  `scripts/pyinstaller_entry.py`, `scripts/pyinstaller_ui_entry.py`, `scripts/separator_keys.py`,
  `pyproject.toml`, `uv.lock`, `mkdocs.yml`, `.python-version`, `docs/index.md`,
  `docs/deployment/`, `docs/separation.md`, `docs/separation-release.md`,
  `.github/workflows/separator-release.yml`, `.github/workflows/release.yml`
- Modify: `mise.toml`, `.github/workflows/ci.yml`, `.github/workflows/bump.yml`,
  `.pre-commit-config.yaml`, `README.md`, `ARCHITECTURE.md`, `CONTRIBUTING.md`, `AGENTS.md`,
  `.gitignore`, `apps/cli/tests/cli.rs`

**Interfaces:**
- Consumes: tag `v0.11.0`; the Rust workspace of sub-project 0.
- Produces: a Rust-only repository; golden WAV fixtures at
  `crates/adapters/engine/tests/golden/{case}_stem{k}.wav` (inputs), `{case}_mix.wav` (sum after
  pan) and `{case}_final.wav` (after finalise), with parameters in `cases.json`.

- [x] **Step 1: Create the worktree and branch**

```bash
git worktree add ../infamous-audio-skills-engine -b feat/audio-engine design/rust-rewrite
cd ../infamous-audio-skills-engine && mise trust
```

All following steps run in `../infamous-audio-skills-engine`.

- [x] **Step 2: Verify the safety net (stop if it fails)**

```bash
git rev-parse --verify "v0.11.0^{commit}"
git ls-remote --tags origin v0.11.0
```

Expected: a commit hash from the first command and one line from the second. If the second prints
nothing, STOP and report BLOCKED: the tag is not on the remote and nothing may be deleted yet.

- [x] **Step 3: Write the golden capture script**

`crates/adapters/engine/tests/golden/capture_v0_11_0.py`:

```python
"""Capture reference outputs from infamous-audio v0.11.0 for the Rust engine's golden tests.

Run from a checkout of tag v0.11.0 (the old package must be importable):

    PYTHONPATH=src uv run --no-project --with numpy --with scipy \
        python capture_v0_11_0.py OUT_DIR

Per case it writes {case}_stem{k}.wav (inputs, float32), {case}_mix.wav (sum of the panned
stems) and {case}_final.wav (after finalize_mix_bus), plus cases.json with the parameters.
"""

import json
import sys
from pathlib import Path

import numpy as np
from scipy.io import wavfile

from infamous_audio.domain.loudness import finalize_mix_bus
from infamous_audio.domain.signal import apply_pan

RATE = 48_000
FRAMES = RATE  # one second


def sine(freq: float, amp: float) -> np.ndarray:
    t = np.arange(FRAMES) / RATE
    return (amp * np.sin(2.0 * np.pi * freq * t)).astype(np.float32)


# Each stem is (channels, pan); channels is a list of 1 (mono) or 2 (stereo) float32 arrays.
CASES = {
    "mono_pan": {
        "stems": [([sine(440, 0.5)], -0.5), ([sine(220, 0.3)], 0.5)],
        "compensate": True,
        "mode": "peak",
        "target_lufs": -23.0,
        "ceiling_db": -1.0,
    },
    "stereo_balance": {
        "stems": [([sine(330, 0.7), sine(550, 0.5)], 0.3), ([sine(110, 0.6)], -0.25)],
        "compensate": True,
        "mode": "peak",
        "target_lufs": -23.0,
        "ceiling_db": -1.0,
    },
    "loudness": {
        "stems": [
            ([sine(440, 0.4)], -1.0),
            ([sine(660, 0.3)], 1.0),
            ([sine(220, 0.25), sine(330, 0.25)], 0.0),
        ],
        "compensate": True,
        "mode": "loudness",
        "target_lufs": -23.0,
        "ceiling_db": -1.0,
    },
    "loudness_clamped": {
        "stems": [([sine(440, 0.5)], -1.0), ([sine(880, 0.5)], 1.0)],
        "compensate": True,
        "mode": "loudness",
        "target_lufs": -3.0,
        "ceiling_db": -1.0,
    },
}


def write_wav(path: Path, samples: np.ndarray) -> None:
    wavfile.write(str(path), RATE, np.ascontiguousarray(samples, dtype=np.float32))


def main(out_dir: Path) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    meta = {}
    for name, case in CASES.items():
        panned = []
        stems_meta = []
        for k, (channels, pan) in enumerate(case["stems"]):
            data = np.column_stack(channels).astype(np.float32)
            write_wav(out_dir / f"{name}_stem{k}.wav", data if data.shape[1] > 1 else data[:, 0])
            panned.append(apply_pan(data, pan, compensate_mono=case["compensate"]))
            stems_meta.append({"channels": len(channels), "pan": pan})
        # Every case contains at least one widened or stereo stem, so the sum is stereo.
        mix = np.zeros((FRAMES, 2), dtype=np.float32)
        for arr in panned:
            mix += arr if arr.shape[1] == 2 else np.repeat(arr, 2, axis=1)
        write_wav(out_dir / f"{name}_mix.wav", mix)
        final = finalize_mix_bus(
            mix,
            RATE,
            mode=case["mode"],
            target_lufs=case["target_lufs"],
            ceiling_db=case["ceiling_db"],
        )
        write_wav(out_dir / f"{name}_final.wav", final)
        meta[name] = {
            "rate": RATE,
            "stems": stems_meta,
            "compensate": case["compensate"],
            "mode": case["mode"],
            "target_lufs": case["target_lufs"],
            "ceiling_db": case["ceiling_db"],
        }
    (out_dir / "cases.json").write_text(json.dumps(meta, indent=2) + "\n")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
```

The `loudness` case contains hard-panned stems and a stereo stem, so v0.11.0 also produced a
stereo mix there. An all-mono mix panned to the centre would be a mono file in v0.11.0 and is
therefore not a golden case (the engine master is always stereo; see the README written in
Step 5).

- [x] **Step 4: Run it against the tag in a throwaway worktree**

```bash
SCRIPT="$PWD/crates/adapters/engine/tests/golden/capture_v0_11_0.py"
OUT="$PWD/crates/adapters/engine/tests/golden"
git worktree add --detach /tmp/ia-v0.11.0 v0.11.0
(cd /tmp/ia-v0.11.0 && PYTHONPATH=src uv run --no-project --with numpy --with scipy \
    python "$SCRIPT" "$OUT")
git worktree remove --force /tmp/ia-v0.11.0
ls -l crates/adapters/engine/tests/golden/
```

Expected: `cases.json` and, per case, `_stem0.wav`…, `_mix.wav`, `_final.wav`. Every file must be
below 500 kB (`find crates/adapters/engine/tests/golden -size +500k` prints nothing; each is
about 192 kB mono or 384 kB stereo). If the import of `infamous_audio` fails because the package
`__init__` pulls in heavy dependencies, add `--with soundfile --with librosa --with typer` to the
`uv run` line, nothing else.

- [x] **Step 5: Write the fixtures README and commit the fixtures**

`crates/adapters/engine/tests/golden/README.md`:

```markdown
# Golden fixtures from infamous-audio v0.11.0

Generated once by `capture_v0_11_0.py` against tag `v0.11.0` (the last Python version). The Rust
engine tests compare their renders with these files: `{case}_mix.wav` is the sum of the panned
stems (pan law), `{case}_final.wav` is the mix after finalising (`finalize_mix_bus`).

Known, intended difference: in v0.11.0 an all-mono mix panned to the centre stayed a mono file and
its loudness was measured on one channel. The engine master is always stereo, so the same mix is
measured on two channels (+3 LU). No golden case covers that situation.
```

```bash
git add crates/adapters/engine/tests/golden
git commit -m "test(engine): add golden reference outputs captured from v0.11.0"
```

- [x] **Step 6: Move the skills, then delete the Python code**

```bash
mkdir -p skills
git mv src/infamous_audio/skills/bass-to-midi skills/bass-to-midi
git mv src/infamous_audio/skills/drums-to-midi skills/drums-to-midi
git mv src/infamous_audio/skills/tempo-align skills/tempo-align
printf '%s\n' \
  '# Skills' '' \
  'These Claude Code skills describe the commands of the last Python version (`v0.11.0`).' \
  'The Rust CLI does not provide those commands yet; the skills are updated in sub-project 9.' \
  > skills/README.md
git add skills
git commit -m "chore: move Claude skills to a top-level directory"

git rm -r -q src tests separator \
  scripts/build_manifest.py scripts/pyinstaller_entry.py scripts/pyinstaller_ui_entry.py \
  scripts/separator_keys.py pyproject.toml uv.lock mkdocs.yml .python-version \
  docs/index.md docs/deployment docs/separation.md docs/separation-release.md \
  .github/workflows/separator-release.yml .github/workflows/release.yml
```

If `git rm` reports a path that no longer exists, drop that path and continue. Do not commit yet:
the tooling files in the next steps must change in the same commit so the tree is never broken.

- [x] **Step 7: Commitizen configuration**

`.cz.toml`:

```toml
[tool.commitizen]
name = "cz_conventional_commits"
version_provider = "scm"
tag_format = "v$version"
update_changelog_on_bump = true
annotated_tag = true
version_files = ["Cargo.toml:^version ="]
```

`version_provider = "scm"` derives the current version from the latest tag, and `version_files`
writes the new version into the workspace `Cargo.toml`.

- [x] **Step 8: `mise.toml`**

Replace the whole file with:

```toml
[tools]
uv = "latest"
"aqua:gitleaks/gitleaks" = "8.30.1"
rust = "1.99.0"
"cargo:cargo-deny" = "0.20.2"

[env]
_.file = ".env"

# uv is only used as tooling (commitizen and pre-commit run through it); there is no Python code.

[tasks.rs-check]
description = "Rust workspace: format check, clippy, tests, architecture rules, licence policy"
run = [
    "cargo fmt --all --check",
    "cargo clippy --workspace --all-targets --all-features -- -D warnings",
    "cargo test --workspace --all-features",
    "cargo test --manifest-path rust/audiofx/Cargo.toml",
    "cargo xtask arch-check",
    "cargo deny check",
]

[tasks.rs-test]
description = "Run the Rust workspace tests"
run = "cargo test --workspace --all-features"

[tasks.rs-bench]
description = "Run the engine stress benchmark (reports only)"
run = "cargo bench -p infamous-adapter-engine"

[tasks.precommit-install]
description = "Install git hooks via pre-commit (safe to re-run; repairs hook loops with Entire)"
run = ["uvx pre-commit install", "sh scripts/repair-entire-hooks.sh"]

[tasks.secrets-scan]
description = "Scan the full commit history for committed secrets"
run = "gitleaks git --redact --verbose"

[tasks.observability-up]
description = "Start Grafana, Tempo, Loki and Prometheus for OTLP export (UI: http://localhost:3000)"
run = "docker compose -f dev/observability/compose.yaml up -d"

[tasks.observability-down]
description = "Stop the local observability stack"
run = "docker compose -f dev/observability/compose.yaml down"
```

- [x] **Step 9: CI workflows**

Replace `.github/workflows/ci.yml` with:

```yaml
---
name: CI

on:
  pull_request:
    branches: [main]
  push:
    branches: [main]

jobs:
  secrets:
    runs-on: ubuntu-latest
    permissions:
      contents: read

    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0

      - uses: jdx/mise-action@v2
        with:
          install_args: aqua:gitleaks/gitleaks

      - name: Scan new commits for secrets
        env:
          BASE_SHA: ${{ github.event.pull_request.base.sha || github.event.before }}
          HEAD_SHA: ${{ github.event.pull_request.head.sha || github.sha }}
        run: gitleaks git --redact --verbose --log-opts="${BASE_SHA}..${HEAD_SHA}"

  rust:
    if: github.event_name == 'pull_request'
    strategy:
      fail-fast: false
      matrix:
        os: [ubuntu-latest, macos-latest]
    runs-on: ${{ matrix.os }}
    timeout-minutes: 30
    permissions:
      contents: read

    steps:
      - uses: actions/checkout@v4

      - uses: jdx/mise-action@v2
        with:
          install_args: rust

      - uses: Swatinem/rust-cache@v2

      - name: Format
        run: cargo fmt --all --check

      - name: Clippy
        run: cargo clippy --workspace --all-targets --all-features -- -D warnings

      - name: Test
        run: cargo test --workspace --all-features

      - name: Test audiofx (outside the workspace until sub-project 2)
        run: cargo test --manifest-path rust/audiofx/Cargo.toml

      - name: Architecture rules
        run: cargo xtask arch-check

  rust-deny:
    if: github.event_name == 'pull_request'
    runs-on: ubuntu-latest
    timeout-minutes: 10
    permissions:
      contents: read

    steps:
      - uses: actions/checkout@v4

      - uses: EmbarkStudios/cargo-deny-action@v2
        with:
          command: check
```

In `.github/workflows/bump.yml` replace the `Install dependencies` step (`mise run install`)
with `run: mise install`, and replace `uv run cz bump --yes` with
`uvx --from commitizen==4.19.1 cz bump --yes`.

- [x] **Step 10: Pre-commit hooks**

In `.pre-commit-config.yaml` delete the `ruff-pre-commit` repo block (hooks `ruff-format`, `ruff`)
and the local `mypy` hook block. Keep every other hook (hygiene, gitleaks, commitizen, Entire,
CodeGraph, `cargo-fmt`, `cargo-arch-check`, `cargo-clippy`).

- [x] **Step 11: Documentation**

Rewrite `README.md` completely:

```markdown
# infamous-audio

A native audio workstation for band recordings: tempo alignment, stem separation and
audio-to-MIDI, built around a real-time engine in Rust. Work in progress (hard rewrite of the
Python version).

- Design: `docs/superpowers/specs/`
- Plans: `docs/superpowers/plans/`
- Last Python version: tag `v0.11.0`

## Development

```sh
mise install            # toolchain and tools
mise run rs-check       # fmt, clippy, tests, architecture rules, licence policy
infamous-audio logs settings   # (cargo run -p infamous-cli -- logs settings)
```

The Claude Code skills in `skills/` still describe the v0.11.0 commands and are updated in
sub-project 9.
```

In `ARCHITECTURE.md` delete everything above the heading `## Rust workspace (rewrite in progress)`
and replace that heading line with `# Architecture`. In `CONTRIBUTING.md` and `AGENTS.md` remove
every instruction about `uv`, `pytest`, `ruff`, `mypy`, the web UI and Python packaging, and
replace the build and test instructions with `mise run rs-check`; keep the commit conventions and
any CodeGraph or agent-workflow guidance unchanged.

- [x] **Step 12: Verify**

```bash
mise run rs-check
git grep -n -i -E '\buv run\b|pytest|ruff|mypy|infamous_audio' -- . \
  ':!docs/superpowers' ':!CHANGELOG.md' ':!skills' ':!.superpowers' ':!crates/adapters/engine/tests/golden' \
  ':!mise.toml' ':!.pre-commit-config.yaml' ':!.github/workflows/bump.yml'
uvx --from commitizen==4.19.1 cz bump --dry-run --yes
```

Expected: `rs-check` exits 0; the `git grep` prints nothing (`mise.toml`, the pre-commit file and
`bump.yml` legitimately mention `uv`/`uvx`); `cz bump --dry-run` prints a version line and exits 0
or 21 (nothing to bump), and creates no tag or commit (`git tag --list 'v*' | tail -1` is
unchanged).

- [x] **Step 13: Commit**

```bash
git add -A
git commit -m "chore: remove the Python implementation (hard rewrite, last version v0.11.0)"
```
