# Audio Engine (Sub-project 1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove the Python implementation and build the native real-time audio engine as a tested
library: per-stem chains, mixer, master with safety limiter, transport with gapless loop and fast
seek, live structural changes, device backend with output resampler, source preparation (decode,
resample, f32 cache) and offline export with loudness finalising.

**Architecture:** Clean-architecture crates under the layer rules of the overview spec. Pure DSP in
`dsp`, domain values in `domain`/`units`, ports and use cases in `application`, and two adapters:
`adapters/audio-files` (symphonia, rubato, cache format, WAV output) and `adapters/engine`
(real-time core, prefetch readers, device backend). The real-time core never allocates, locks or
logs; everything crosses threads through lock-free queues.

**Tech Stack:** Rust 1.99 (edition 2024), `rtrb` (SPSC ring buffers), `symphonia` (decode),
`rubato` (resample), `cpal` (device), `ebur128` (loudness), `blake3` (content hash), `hound`
(WAV), `assert_no_alloc`, `proptest`, `criterion`, `tracing`.

**Spec:** `docs/superpowers/specs/2026-10-15-audio-engine-design.md` (all sections) and
`docs/superpowers/specs/2026-10-15-rust-architecture-overview-design.md` (sections 1, 3, 8). Read
the engine spec before starting.

## Global Constraints

- Rust `1.99.0`, edition `2024`; workspace lints from the root `Cargo.toml` apply to every crate
  (`unwrap`, `expect`, `panic`, `todo`, `dbg_macro`, `print_stdout` denied outside tests;
  `unsafe_code` forbidden; every public item documented).
- Layer rules (enforced by `cargo xtask arch-check`, amended by Task 1): `units` → nothing;
  `domain` → `units`; `dsp` → `units`; `mir` → `units`, `dsp`; `application` → `units`, `domain`,
  `dsp`, `mir`; `adapters/*` → `units`, `application`, `domain`, `dsp`, `mir` (never another
  adapter); `apps/*` → everything; `plugins/*` → `units`, `dsp`, `ui-kit`.
- Real-time rules: nothing in the audio callback (the `RealtimeCore::process` path and everything
  it calls) may allocate, lock, do I/O, log or call into OpenTelemetry. Cross-thread data moves
  only through `rtrb` queues and atomics.
- Channel model: stems have 1 or 2 channels; buses and master are stereo; internal blocks are
  planar `f32`; devices and cache files are interleaved `f32`.
- Defaults: project rate chosen by the caller; block size 256 frames, maximum block 4096; seek and
  transport fades 5 ms; parameter ramps 5 ms; safety limiter on, ceiling −1 dBFS; slot limits
  3 input, 8 insert, 8 master.
- Pan law: mono → equal-power, gains `cos`/`sin` of `(pan+1)·π/4`, times √2 when
  `mono_pan_compensation` (default true), exactly `(1, 1)` at pan 0 when compensated; stereo →
  W3C balance, bit-exact pass-through at pan 0.
- Export finalise (`mix_render_mode`): `loudness` or `peak`, defaults −23.0 LUFS and −1.0 dBFS
  ceiling; a single static gain per export (see Task 11); the live safety limiter is disabled
  during export.
- Cache file: 32-byte header (`IAF1` magic), raw interleaved f32 little-endian body, written to a
  temporary name and renamed.
- Licences: only MIT/Apache/BSD/ISC/Zlib/CC0/Unicode and MPL-2.0 (unmodified); `cargo deny check`
  must pass after every dependency change. Resolve each new external crate to its newest release
  with `cargo search <crate> --limit 1` and write the exact `major.minor` into the workspace
  `Cargo.toml` (wildcards are denied). The code below targets the APIs of `rtrb` 0.3, `symphonia`
  0.5, `rubato` 0.16, `cpal` 0.15–0.17, `ebur128` 0.1, `hound` 3, `blake3` 1; where a newer major
  renamed a method, make the smallest rename that keeps the behaviour and record it in the report.
  API-touching code is isolated in `decode.rs`, `resample.rs`, `loudness.rs`,
  `backend/cpal_backend.rs` and `ring.rs` for exactly this reason.
- Commits: Conventional Commits; the commitizen hook runs; never `--no-verify`; never commit to
  `main` or `design/rust-rewrite`; work on `feat/audio-engine`.

## Review Focus

1. **Corrupt, truncated or foreign cache file** → `open` returns a typed error or a short read,
   never a panic or an out-of-bounds read. Test: Task 6 `truncated_cache_file_is_an_error_or_short_read`.
2. **Stem shorter or longer than the project; seek beyond the end; loop region reaching past a
   source** → silence for missing frames, transport stops at the project end, nothing panics.
   Tests: Task 4 `loop_region_must_be_non_empty`, Task 8 `seek_beyond_end_clamps_and_stops`,
   `short_stem_plays_silence_after_its_end`.
3. **Device refuses the project rate, or disappears while playing** → negotiated fallback with the
   resampler, an error event, and no panic. Tests: Task 10 `rate_fallback_uses_the_resampler`,
   `device_loss_emits_an_event_and_recovers_on_the_default_device`,
   `a_failed_recovery_is_reported_not_panicked`.
4. **Digital silence everywhere** → loudness is `None`, finalise leaves gain at 1, the limiter and
   the renderer produce zeros, never NaN. Tests: Task 3 `silence_stays_silent`, Task 11
   `silent_mix_finalises_to_silence`.
5. **NaN or infinite samples in a decoded file** → replaced by zeros at import, so they never reach
   the graph. Test: Task 6 `non_finite_samples_are_zeroed`.

---

## File Structure

```
Cargo.toml                                       workspace members and deps                  (Tasks 1,2,4,5,6,7)
crates/units/{Cargo.toml,src/lib.rs}             Db, Hz, FrameCount, Seconds, SampleRate     (Task 1)
xtask/src/arch.rs                                Units layer + rules                         (Task 1)
crates/dsp/src/
  lib.rs                                         module wiring                               (Tasks 2,3)
  ramp.rs  pan.rs  crossfade.rs  delay.rs        primitives                                  (Task 2)
  effect.rs  effects.rs                          AudioEffect trait, Gain, LowPass            (Task 2)
  true_peak.rs  limiter.rs  loudness.rs          measurement and limiting                    (Task 3)
crates/domain/src/
  lib.rs  stem.rs  graph.rs  transport.rs        values and GraphSpec                        (Task 4)
crates/application/src/
  engine_ports.rs  source_ports.rs               AudioEngine, SourceOpener, … ports          (Task 5)
  engine_handler.rs  router.rs                   command handling                            (Task 5)
  prepare_source.rs  render_mix.rs  health.rs    use cases and metrics sampler               (Tasks 5,6,11)
  command.rs  event.rs  error.rs  ports.rs       extended                                    (Task 5)
crates/adapters/audio-files/src/
  lib.rs  cache.rs  decode.rs  resample.rs       cache format, decoder, resampler            (Task 6)
  wav.rs                                         WAV output                                  (Task 11)
crates/adapters/engine/src/
  lib.rs  planar.rs  registry.rs  chain.rs       building blocks                             (Task 7)
  input.rs  voice.rs  core.rs  compile.rs        inputs, voices, mixing core, graph compile  (Task 7)
  memory.rs  render.rs  testing.rs               memory sources, offline render, test helpers (Task 7)
  ring.rs  prefetch.rs  transport.rs  live.rs    streams, reader threads, transport          (Task 8)
  retire.rs  live_changes_tests.rs               retire queue, live-change tests             (Task 9)
  backend/{mod.rs,fake.rs,cpal_backend.rs}       device trait, fake, cpal                    (Task 10)
  output_resampler.rs  engine.rs                 device-rate conversion, NativeEngine        (Task 10)
  benches/stress.rs  tests/{golden.rs,device_smoke.rs}                                       (Tasks 7,10,11)
  tests/golden/                                  reference WAVs from v0.11.0                 (Task 0)
skills/                                          moved SKILL.md files                        (Task 0)
.cz.toml  mise.toml  .github/workflows/ci.yml    tooling                                     (Task 0)
```

---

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
  `.pre-commit-config.yaml`, `README.md`, `ARCHITECTURE.md`, `CONTRIBUTING.md`, `AGENTS.md`

**Interfaces:**
- Consumes: tag `v0.11.0`; the Rust workspace of sub-project 0.
- Produces: a Rust-only repository; golden WAV fixtures at
  `crates/adapters/engine/tests/golden/{case}_stem{k}.wav` (inputs), `{case}_mix.wav` (sum after
  pan) and `{case}_final.wav` (after finalise), with parameters in `cases.json`.

- [ ] **Step 1: Create the worktree and branch**

```bash
git worktree add ../infamous-audio-skills-engine -b feat/audio-engine design/rust-rewrite
cd ../infamous-audio-skills-engine && mise trust
```

All following steps run in `../infamous-audio-skills-engine`.

- [ ] **Step 2: Verify the safety net (stop if it fails)**

```bash
git rev-parse --verify "v0.11.0^{commit}"
git ls-remote --tags origin v0.11.0
```

Expected: a commit hash from the first command and one line from the second. If the second prints
nothing, STOP and report BLOCKED: the tag is not on the remote and nothing may be deleted yet.

- [ ] **Step 3: Write the golden capture script**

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

- [ ] **Step 4: Run it against the tag in a throwaway worktree**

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

- [ ] **Step 5: Write the fixtures README and commit the fixtures**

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

- [ ] **Step 6: Move the skills, then delete the Python code**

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

- [ ] **Step 7: Commitizen configuration**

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

- [ ] **Step 8: `mise.toml`**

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

- [ ] **Step 9: CI workflows**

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

- [ ] **Step 10: Pre-commit hooks**

In `.pre-commit-config.yaml` delete the `ruff-pre-commit` repo block (hooks `ruff-format`, `ruff`)
and the local `mypy` hook block. Keep every other hook (hygiene, gitleaks, commitizen, Entire,
CodeGraph, `cargo-fmt`, `cargo-arch-check`, `cargo-clippy`).

- [ ] **Step 11: Documentation**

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

- [ ] **Step 12: Verify**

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

- [ ] **Step 13: Commit**

```bash
git add -A
git commit -m "chore: remove the Python implementation (hard rewrite, last version v0.11.0)"
```

---

### Task 1: `units` crate and the `arch-check` update

**Files:**
- Create: `crates/units/Cargo.toml`, `crates/units/src/lib.rs`
- Modify: `Cargo.toml` (member, workspace dependency), `crates/domain/Cargo.toml`,
  `crates/dsp/Cargo.toml`, `crates/mir/Cargo.toml`, `xtask/src/arch.rs`

**Interfaces:**
- Consumes: the workspace from sub-project 0.
- Produces (`infamous_units`):
  `Db(pub f32)` with `Db::ZERO`, `to_linear(self) -> f32`, `from_linear(f32) -> Db`;
  `Hz(pub f32)`; `Seconds(pub f64)`; `SampleRate(pub u32)` with
  `frames_in(self, Seconds) -> FrameCount`; `FrameCount(pub u64)` with
  `to_seconds(self, SampleRate) -> Seconds`, `saturating_sub`, `min`. All derive
  `Debug, Clone, Copy, PartialEq, PartialOrd` (`FrameCount`, `SampleRate` also `Eq, Ord, Hash`).
  `xtask`: `Layer::Units`; every layer except `Tool` may depend on `Units`.

- [ ] **Step 1: Write the failing tests in `crates/units/src/lib.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_round_trips_through_linear_gain() {
        assert!((Db(0.0).to_linear() - 1.0).abs() < 1e-6);
        assert!((Db(-6.0206).to_linear() - 0.5).abs() < 1e-4);
        assert!((Db::from_linear(2.0).0 - 6.0206).abs() < 1e-3);
        assert_eq!(Db::from_linear(0.0), Db(-120.0));
    }

    #[test]
    fn seconds_and_frames_convert_at_a_rate() {
        let rate = SampleRate(48_000);
        assert_eq!(rate.frames_in(Seconds(0.5)), FrameCount(24_000));
        assert!((FrameCount(48_000).to_seconds(rate).0 - 1.0).abs() < 1e-12);
    }

    #[test]
    fn frame_counts_saturate() {
        assert_eq!(FrameCount(3).saturating_sub(FrameCount(5)), FrameCount(0));
        assert_eq!(FrameCount(3).min(FrameCount(5)), FrameCount(3));
    }
}
```

- [ ] **Step 2: Run to verify failure**

Register the crate first: add `"crates/units"` to `members` and
`infamous-units = { path = "crates/units" }` to `[workspace.dependencies]` in the root
`Cargo.toml`; create `crates/units/Cargo.toml` (same shape as the other skeleton crates, package
`infamous-units`, `[lints] workspace = true`).

Run: `cargo test -p infamous-units`
Expected: FAIL to compile (`Db` etc. not found).

- [ ] **Step 3: Implement above the tests**

```rust
//! Unit newtypes shared by every layer: decibels, frequencies, time and frame counts.
//!
//! Mixing up dB and linear gain or samples and seconds is the classic audio bug; these types make
//! it a compile error. No dependency on any other crate of this workspace.

/// A level in decibels (power ratio of 20·log10 for amplitudes).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Db(pub f32);

impl Db {
    /// 0 dB, unity gain.
    pub const ZERO: Self = Self(0.0);
    /// Level used for "no signal" when converting from a zero amplitude.
    pub const FLOOR: Self = Self(-120.0);

    /// Linear amplitude factor of this level.
    pub fn to_linear(self) -> f32 {
        10.0_f32.powf(self.0 / 20.0)
    }

    /// Level of a linear amplitude factor; zero or negative maps to [`Db::FLOOR`].
    pub fn from_linear(gain: f32) -> Self {
        if gain <= 0.0 {
            return Self::FLOOR;
        }
        Self((20.0 * gain.log10()).max(Self::FLOOR.0))
    }
}

/// A frequency in hertz.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Hz(pub f32);

/// A duration or position in seconds.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Seconds(pub f64);

/// A number of audio frames (one sample per channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct FrameCount(pub u64);

impl FrameCount {
    /// This many frames as seconds at `rate`.
    pub fn to_seconds(self, rate: SampleRate) -> Seconds {
        Seconds(self.0 as f64 / f64::from(rate.0))
    }

    /// Difference that stops at zero.
    pub fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }

    /// The smaller of two counts.
    pub fn min(self, other: Self) -> Self {
        Self(self.0.min(other.0))
    }
}

/// A sample rate in hertz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SampleRate(pub u32);

impl SampleRate {
    /// Whole frames in `duration`, rounded to nearest.
    pub fn frames_in(self, duration: Seconds) -> FrameCount {
        FrameCount((duration.0 * f64::from(self.0)).round().max(0.0) as u64)
    }
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-units`
Expected: PASS (3 tests).

- [ ] **Step 5: Add the dependency edges and update `arch-check`**

Add `infamous-units.workspace = true` under `[dependencies]` of `crates/domain/Cargo.toml`,
`crates/dsp/Cargo.toml` and `crates/mir/Cargo.toml` (create the section if absent; `mir` already
has `infamous-dsp`).

In `xtask/src/arch.rs`:

1. Add `Units` to the `Layer` enum (doc: `/// \`crates/units\``).
2. In `Layer::of`, add the arm `["crates", "units"] => Some(Self::Units),`.
3. Replace `may_depend_on` with:

```rust
    pub fn may_depend_on(self, target: Self) -> bool {
        match self {
            Self::Units | Self::UiKit | Self::Tool => false,
            Self::Domain | Self::Dsp => target == Self::Units,
            Self::Mir => matches!(target, Self::Units | Self::Dsp),
            Self::Application => {
                matches!(target, Self::Units | Self::Domain | Self::Dsp | Self::Mir)
            }
            Self::Adapter => matches!(
                target,
                Self::Units | Self::Application | Self::Domain | Self::Dsp | Self::Mir
            ),
            Self::App => target != Self::Tool,
            Self::Plugin => matches!(target, Self::Units | Self::Dsp | Self::UiKit),
        }
    }
```

4. Extend the tests module with:

```rust
    #[test]
    fn units_is_the_bottom_layer() {
        assert_eq!(Layer::of(Path::new("crates/units")), Some(Layer::Units));
        assert!(Layer::Domain.may_depend_on(Layer::Units));
        assert!(Layer::Dsp.may_depend_on(Layer::Units));
        assert!(Layer::Adapter.may_depend_on(Layer::Units));
        assert!(!Layer::Units.may_depend_on(Layer::Dsp));
        assert!(!Layer::Domain.may_depend_on(Layer::Dsp));
        assert!(!Layer::Dsp.may_depend_on(Layer::Domain));
    }
```

- [ ] **Step 6: Verify and commit**

Run: `cargo test -p xtask && cargo xtask arch-check && cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo deny check`
Expected: all pass, `arch-check: ok`.

```bash
git add Cargo.toml Cargo.lock crates/units crates/domain/Cargo.toml crates/dsp/Cargo.toml crates/mir/Cargo.toml xtask
git commit -m "feat(units): add the units crate and allow it in the layer rules"
```

---

### Task 2: `dsp` primitives — ramps, pan law, crossfade, delay, effect trait

**Files:**
- Create: `crates/dsp/src/ramp.rs`, `pan.rs`, `crossfade.rs`, `delay.rs`, `effect.rs`, `effects.rs`
- Modify: `crates/dsp/src/lib.rs`

**Interfaces:**
- Consumes: `infamous_units::{Db, Hz, SampleRate}` (Task 1).
- Produces (`infamous_dsp`):
  - `Ramp::new(f32)`, `set_target(&mut self, f32, frames: u32)`, `next(&mut self) -> f32`,
    `value(&self) -> f32`, `is_idle(&self) -> bool`.
  - `mono_gains(pan: f32, compensate: bool) -> (f32, f32)`;
    `balance_gains(pan: f32) -> BalanceGains { l_from_l, l_from_r, r_from_r, r_from_l }`;
    `apply_balance(l: &mut [f32], r: &mut [f32], &BalanceGains)`.
  - `FadeShape::{Linear, EqualPower}`; `Crossfade::new(FadeShape, frames: u32)`,
    `next(&mut self) -> (f32 /*old*/, f32 /*new*/)`, `is_done(&self) -> bool`.
  - `DelayLine::new(frames: usize)`, `delay(&self) -> usize`, `process_sample(&mut self, f32) -> f32`,
    `process(&mut self, &mut [f32])`, `reset(&mut self)`.
  - `ChannelSupport::{Either, MonoOnly, StereoOnly}`;
    `trait AudioEffect: Send { fn channel_support(&self) -> ChannelSupport; fn latency(&self) -> u32 { 0 } fn reset(&mut self); fn process(&mut self, channels: &mut [&mut [f32]]); }`.
  - `GainEffect::new(Db)`; `LowPass::new(Hz, q: f32, SampleRate)`.

- [ ] **Step 1: Write the failing tests**

Create the six module files with only their `#[cfg(test)]` modules (below), declare them in
`lib.rs` (`mod ramp; mod pan; mod crossfade; mod delay; mod effect; mod effects;` plus the `pub use`
lines from the interface list), and add `infamous-units.workspace = true` if Task 1 did not.

`ramp.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_reaches_the_target_in_exactly_n_frames() {
        let mut r = Ramp::new(0.0);
        r.set_target(1.0, 4);
        let values: Vec<f32> = (0..6).map(|_| r.next()).collect();
        assert_eq!(values, vec![0.25, 0.5, 0.75, 1.0, 1.0, 1.0]);
        assert!(r.is_idle());
    }

    #[test]
    fn zero_frames_jumps_immediately() {
        let mut r = Ramp::new(0.5);
        r.set_target(2.0, 0);
        assert_eq!(r.next(), 2.0);
        assert!(r.is_idle());
    }

    #[test]
    fn retargeting_mid_ramp_starts_from_the_current_value() {
        let mut r = Ramp::new(0.0);
        r.set_target(1.0, 4);
        r.next();
        r.next(); // 0.5
        r.set_target(0.0, 2);
        assert_eq!(r.next(), 0.25);
        assert_eq!(r.next(), 0.0);
    }
}
```

`pan.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, SQRT_2};

    fn ref_mono(pan: f64, compensate: bool) -> (f64, f64) {
        let x = (pan + 1.0) / 2.0;
        let k = if compensate { SQRT_2 } else { 1.0 };
        ((x * FRAC_PI_2).cos() * k, (x * FRAC_PI_2).sin() * k)
    }

    #[test]
    fn mono_gains_follow_the_equal_power_law() {
        for pan in [-1.0_f32, -0.5, -0.1, 0.3, 0.75, 1.0] {
            for compensate in [false, true] {
                let (l, r) = mono_gains(pan, compensate);
                let (el, er) = ref_mono(f64::from(pan), compensate);
                assert!((f64::from(l) - el).abs() < 1e-6, "pan {pan}");
                assert!((f64::from(r) - er).abs() < 1e-6, "pan {pan}");
            }
        }
    }

    #[test]
    fn mono_centre_is_unity_when_compensated_and_minus_3db_otherwise() {
        assert_eq!(mono_gains(0.0, true), (1.0, 1.0));
        let (l, r) = mono_gains(0.0, false);
        assert!((l - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-7);
        assert_eq!(l, r);
    }

    #[test]
    fn stereo_balance_centre_is_an_exact_passthrough() {
        let g = balance_gains(0.0);
        let mut l = vec![0.3_f32, -0.7, 1e-12];
        let mut r = vec![0.1_f32, 0.9, -1e-12];
        let (l0, r0) = (l.clone(), r.clone());
        apply_balance(&mut l, &mut r, &g);
        assert_eq!(l, l0);
        assert_eq!(r, r0);
    }

    #[test]
    fn stereo_balance_matches_the_w3c_formulas() {
        // pan <= 0: x = pan + 1; outL = L + R*cos(x*pi/2); outR = R*sin(x*pi/2)
        let g = balance_gains(-0.5);
        let (mut l, mut r) = (vec![0.4_f32], vec![0.6_f32]);
        apply_balance(&mut l, &mut r, &g);
        let x = 0.5_f64;
        assert!((f64::from(l[0]) - (0.4 + 0.6 * (x * FRAC_PI_2).cos())).abs() < 1e-6);
        assert!((f64::from(r[0]) - 0.6 * (x * FRAC_PI_2).sin()).abs() < 1e-6);
        // pan > 0: x = pan; outL = L*cos(x*pi/2); outR = R + L*sin(x*pi/2)
        let g = balance_gains(0.25);
        let (mut l, mut r) = (vec![0.4_f32], vec![0.6_f32]);
        apply_balance(&mut l, &mut r, &g);
        let x = 0.25_f64;
        assert!((f64::from(l[0]) - 0.4 * (x * FRAC_PI_2).cos()).abs() < 1e-6);
        assert!((f64::from(r[0]) - (0.6 + 0.4 * (x * FRAC_PI_2).sin())).abs() < 1e-6);
    }

    #[test]
    fn pan_outside_the_range_is_clamped() {
        assert_eq!(mono_gains(5.0, true), mono_gains(1.0, true));
        assert_eq!(balance_gains(-3.0), balance_gains(-1.0));
    }
}
```

`crossfade.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_gains_sum_to_one_and_end_on_the_new_signal() {
        let mut f = Crossfade::new(FadeShape::Linear, 8);
        for _ in 0..8 {
            let (old, new) = f.next();
            assert!((old + new - 1.0).abs() < 1e-6);
        }
        assert!(f.is_done());
        assert_eq!(f.next(), (0.0, 1.0));
    }

    #[test]
    fn equal_power_squares_sum_to_one() {
        let mut f = Crossfade::new(FadeShape::EqualPower, 16);
        for _ in 0..16 {
            let (old, new) = f.next();
            assert!((old * old + new * new - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn zero_length_is_done_immediately() {
        let mut f = Crossfade::new(FadeShape::Linear, 0);
        assert!(f.is_done());
        assert_eq!(f.next(), (0.0, 1.0));
    }
}
```

`delay.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_impulse_appears_after_the_delay() {
        let mut d = DelayLine::new(3);
        let mut buf = vec![1.0, 0.0, 0.0, 0.0, 0.0];
        d.process(&mut buf);
        assert_eq!(buf, vec![0.0, 0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn splitting_the_input_into_blocks_changes_nothing() {
        let input: Vec<f32> = (0..20).map(|i| i as f32).collect();
        let mut whole = input.clone();
        DelayLine::new(5).process(&mut whole);
        let mut split = input;
        let mut d = DelayLine::new(5);
        let (a, b) = split.split_at_mut(7);
        d.process(a);
        d.process(b);
        assert_eq!(whole, split);
    }

    #[test]
    fn zero_delay_is_a_passthrough() {
        let mut d = DelayLine::new(0);
        let mut buf = vec![0.5, -0.5];
        d.process(&mut buf);
        assert_eq!(buf, vec![0.5, -0.5]);
    }
}
```

`effects.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_scales_every_channel() {
        let mut g = GainEffect::new(Db(-6.0206));
        let (mut a, mut b) = (vec![1.0_f32; 4], vec![-1.0_f32; 4]);
        g.process(&mut [&mut a[..], &mut b[..]]);
        assert!((a[0] - 0.5).abs() < 1e-3 && (b[0] + 0.5).abs() < 1e-3);
        assert_eq!(g.channel_support(), ChannelSupport::Either);
    }

    #[test]
    fn lowpass_passes_dc_and_removes_high_frequencies() {
        let mut lp = LowPass::new(Hz(1_000.0), 0.707, SampleRate(48_000));
        let mut dc = vec![1.0_f32; 4_800];
        lp.process(&mut [&mut dc[..]]);
        assert!((dc[4_799] - 1.0).abs() < 1e-3);

        let mut lp = LowPass::new(Hz(1_000.0), 0.707, SampleRate(48_000));
        let mut hf: Vec<f32> = (0..4_800)
            .map(|n| (2.0 * std::f32::consts::PI * 12_000.0 * n as f32 / 48_000.0).sin())
            .collect();
        lp.process(&mut [&mut hf[..]]);
        let peak = hf[2_400..].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(peak < 0.02, "peak {peak}");
    }

    #[test]
    fn lowpass_state_survives_block_boundaries() {
        let input: Vec<f32> = (0..256).map(|n| ((n * 37) % 17) as f32 / 17.0 - 0.5).collect();
        let mut whole = input.clone();
        LowPass::new(Hz(2_000.0), 0.9, SampleRate(44_100)).process(&mut [&mut whole[..]]);
        let mut split = input;
        let mut lp = LowPass::new(Hz(2_000.0), 0.9, SampleRate(44_100));
        let (a, b) = split.split_at_mut(100);
        lp.process(&mut [a]);
        lp.process(&mut [b]);
        assert_eq!(whole, split);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-dsp`
Expected: FAIL to compile (items not found).

- [ ] **Step 3: Implement**

`ramp.rs` (above the tests):

```rust
//! Linear value ramps. State advances per frame, so results never depend on the block size.

/// A value that moves linearly to a target over a number of frames.
#[derive(Debug, Clone, Copy)]
pub struct Ramp {
    current: f32,
    target: f32,
    step: f32,
    remaining: u32,
}

impl Ramp {
    /// A ramp resting at `value`.
    pub fn new(value: f32) -> Self {
        Self { current: value, target: value, step: 0.0, remaining: 0 }
    }

    /// Starts moving to `target`, reaching it after exactly `frames` calls to [`Ramp::next`].
    pub fn set_target(&mut self, target: f32, frames: u32) {
        if frames == 0 {
            self.current = target;
            self.target = target;
            self.step = 0.0;
            self.remaining = 0;
        } else {
            self.target = target;
            self.step = (target - self.current) / frames as f32;
            self.remaining = frames;
        }
    }

    /// Value for the next frame.
    pub fn next(&mut self) -> f32 {
        if self.remaining == 0 {
            return self.current;
        }
        self.remaining -= 1;
        if self.remaining == 0 {
            self.current = self.target;
        } else {
            self.current += self.step;
        }
        self.current
    }

    /// Current value without advancing.
    pub fn value(&self) -> f32 {
        self.current
    }

    /// True when the target has been reached.
    pub fn is_idle(&self) -> bool {
        self.remaining == 0
    }
}
```

`pan.rs`:

```rust
//! Pan law of the v0.11.0 mixer: W3C Web Audio `StereoPannerNode` (§6.3.3), with the optional
//! √2 compensation for mono sources.

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, SQRT_2};

/// Gains for a stereo input: `outL = l_from_l·L + l_from_r·R`, `outR = r_from_r·R + r_from_l·L`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BalanceGains {
    /// Left output from left input.
    pub l_from_l: f32,
    /// Left output from right input.
    pub l_from_r: f32,
    /// Right output from right input.
    pub r_from_r: f32,
    /// Right output from left input.
    pub r_from_l: f32,
}

/// Left and right gains placing a mono source at `pan` (−1 left … +1 right).
pub fn mono_gains(pan: f32, compensate: bool) -> (f32, f32) {
    let pan = pan.clamp(-1.0, 1.0);
    if pan == 0.0 {
        return if compensate { (1.0, 1.0) } else { (FRAC_1_SQRT_2, FRAC_1_SQRT_2) };
    }
    let x = (pan + 1.0) * 0.5;
    let (sin, cos) = (x * FRAC_PI_2).sin_cos();
    let k = if compensate { SQRT_2 } else { 1.0 };
    (cos * k, sin * k)
}

/// Balance gains for a stereo source; exactly the identity at `pan == 0`.
pub fn balance_gains(pan: f32) -> BalanceGains {
    let pan = pan.clamp(-1.0, 1.0);
    if pan == 0.0 {
        return BalanceGains { l_from_l: 1.0, l_from_r: 0.0, r_from_r: 1.0, r_from_l: 0.0 };
    }
    if pan < 0.0 {
        let (sin, cos) = ((pan + 1.0) * FRAC_PI_2).sin_cos();
        BalanceGains { l_from_l: 1.0, l_from_r: cos, r_from_r: sin, r_from_l: 0.0 }
    } else {
        let (sin, cos) = (pan * FRAC_PI_2).sin_cos();
        BalanceGains { l_from_l: cos, l_from_r: 0.0, r_from_r: 1.0, r_from_l: sin }
    }
}

/// Applies balance gains in place to a stereo pair.
pub fn apply_balance(l: &mut [f32], r: &mut [f32], g: &BalanceGains) {
    for (a, b) in l.iter_mut().zip(r.iter_mut()) {
        let (x, y) = (*a, *b);
        *a = x * g.l_from_l + y * g.l_from_r;
        *b = y * g.r_from_r + x * g.r_from_l;
    }
}
```

`crossfade.rs`:

```rust
//! Block-independent crossfades between an old and a new signal.

/// Gain curve of a crossfade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FadeShape {
    /// Gains sum to 1: right for two versions of the same (correlated) signal.
    Linear,
    /// Squared gains sum to 1: right for unrelated signals.
    EqualPower,
}

/// A crossfade of fixed length, advanced one frame at a time.
#[derive(Debug, Clone, Copy)]
pub struct Crossfade {
    shape: FadeShape,
    length: u32,
    position: u32,
}

impl Crossfade {
    /// A fade over `frames` frames.
    pub fn new(shape: FadeShape, frames: u32) -> Self {
        Self { shape, length: frames, position: 0 }
    }

    /// `(old, new)` gains for the next frame; ends at `(0, 1)`.
    pub fn next(&mut self) -> (f32, f32) {
        if self.position >= self.length {
            return (0.0, 1.0);
        }
        self.position += 1;
        let t = self.position as f32 / self.length as f32;
        match self.shape {
            FadeShape::Linear => (1.0 - t, t),
            FadeShape::EqualPower => {
                let (sin, cos) = (t * std::f32::consts::FRAC_PI_2).sin_cos();
                (cos, sin)
            }
        }
    }

    /// True once every frame of the fade has been produced.
    pub fn is_done(&self) -> bool {
        self.position >= self.length
    }
}
```

`delay.rs`:

```rust
//! Fixed sample delay used for latency compensation and the limiter's lookahead.

/// A delay of a fixed number of frames for one channel.
#[derive(Debug, Clone)]
pub struct DelayLine {
    buffer: Vec<f32>,
    position: usize,
}

impl DelayLine {
    /// A delay of `frames` frames (zero is a passthrough).
    pub fn new(frames: usize) -> Self {
        Self { buffer: vec![0.0; frames], position: 0 }
    }

    /// Delay in frames.
    pub fn delay(&self) -> usize {
        self.buffer.len()
    }

    /// Pushes one sample and returns the one from `delay` frames ago.
    pub fn process_sample(&mut self, input: f32) -> f32 {
        if self.buffer.is_empty() {
            return input;
        }
        let output = self.buffer[self.position];
        self.buffer[self.position] = input;
        self.position += 1;
        if self.position == self.buffer.len() {
            self.position = 0;
        }
        output
    }

    /// Delays a block in place.
    pub fn process(&mut self, block: &mut [f32]) {
        for sample in block {
            *sample = self.process_sample(*sample);
        }
    }

    /// Clears the delayed signal.
    pub fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.position = 0;
    }
}
```

`effect.rs`:

```rust
//! The effect interface shared by the engine and (later) the plugins.

/// Which channel layouts an effect accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelSupport {
    /// Runs on one or two channels.
    Either,
    /// One channel only; on a stereo signal the engine runs two copies.
    MonoOnly,
    /// Two channels only; a mono signal is duplicated to L/R before it.
    StereoOnly,
}

/// A real-time audio effect. `process` must not allocate, lock or block.
pub trait AudioEffect: Send {
    /// Accepted channel layouts.
    fn channel_support(&self) -> ChannelSupport;

    /// Latency in frames that the engine compensates on the other stems.
    fn latency(&self) -> u32 {
        0
    }

    /// Clears internal state (called on seek).
    fn reset(&mut self);

    /// Processes one block in place; all channel slices have the same length.
    fn process(&mut self, channels: &mut [&mut [f32]]);
}
```

`effects.rs`:

```rust
//! Small built-in effects: a gain and a low-pass filter (used by tests and the stress benchmark).

use infamous_units::{Db, Hz, SampleRate};

use crate::effect::{AudioEffect, ChannelSupport};

/// A fixed gain.
#[derive(Debug, Clone)]
pub struct GainEffect {
    gain: f32,
}

impl GainEffect {
    /// A gain of `level`.
    pub fn new(level: Db) -> Self {
        Self { gain: level.to_linear() }
    }
}

impl AudioEffect for GainEffect {
    fn channel_support(&self) -> ChannelSupport {
        ChannelSupport::Either
    }

    fn reset(&mut self) {}

    fn process(&mut self, channels: &mut [&mut [f32]]) {
        for channel in channels.iter_mut() {
            for sample in channel.iter_mut() {
                *sample *= self.gain;
            }
        }
    }
}

/// A second-order low-pass filter (RBJ cookbook), up to two channels.
#[derive(Debug, Clone)]
pub struct LowPass {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: [f32; 2],
    z2: [f32; 2],
}

impl LowPass {
    /// A low-pass at `cutoff` with quality `q`.
    pub fn new(cutoff: Hz, q: f32, rate: SampleRate) -> Self {
        let w0 = 2.0 * std::f32::consts::PI * cutoff.0 / rate.0 as f32;
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 - cos) / 2.0 / a0,
            b1: (1.0 - cos) / a0,
            b2: (1.0 - cos) / 2.0 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            z1: [0.0; 2],
            z2: [0.0; 2],
        }
    }
}

impl AudioEffect for LowPass {
    fn channel_support(&self) -> ChannelSupport {
        ChannelSupport::Either
    }

    fn reset(&mut self) {
        self.z1 = [0.0; 2];
        self.z2 = [0.0; 2];
    }

    fn process(&mut self, channels: &mut [&mut [f32]]) {
        for (c, channel) in channels.iter_mut().enumerate().take(2) {
            for sample in channel.iter_mut() {
                let x = *sample;
                let y = self.b0 * x + self.z1[c];
                self.z1[c] = self.b1 * x - self.a1 * y + self.z2[c];
                self.z2[c] = self.b2 * x - self.a2 * y;
                *sample = y;
            }
        }
    }
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-dsp`
Expected: PASS (all tests above).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/dsp
git commit -m "feat(dsp): add ramps, pan law, crossfade, delay line and the effect trait"
```

---

### Task 3: `dsp` true-peak measurement, safety limiter and loudness

**Files:**
- Create: `crates/dsp/src/true_peak.rs`, `crates/dsp/src/limiter.rs`, `crates/dsp/src/loudness.rs`
- Modify: `crates/dsp/src/lib.rs`, `crates/dsp/Cargo.toml`, root `Cargo.toml` (`ebur128`)

**Interfaces:**
- Consumes: `Ramp`, `DelayLine` (Task 2), `Db`, `SampleRate`.
- Produces:
  - `TruePeakDetector::new(channels: usize)`, `prime(&mut self, frame: &[f32])`,
    `push(&mut self, frame: &[f32]) -> f32` (peak around the frame pushed `TRUE_PEAK_LATENCY`
    frames ago), `reset(&mut self)`; `pub const TRUE_PEAK_LATENCY: usize = 10`.
  - `TruePeakMeter::new(channels)`, `push_planar(&mut self, &[&[f32]])`, `finish(&mut self) -> f32`;
    `true_peak(channels: &[&[f32]]) -> f32` (linear, 4× oversampled).
  - `TruePeakLimiter::new(SampleRate, channels: usize, ceiling: Db, lookahead_ms: f32, release_ms: f32)`,
    `latency(&self) -> u32`, `set_enabled(&mut self, bool)`, `reset(&mut self)`,
    `process(&mut self, &mut [&mut [f32]])`.
  - `LoudnessMeter::new(SampleRate, channels: u32) -> Result<Self, String>`,
    `push_planar(&mut self, &[&[f32]]) -> Result<(), String>`, `integrated(&self) -> Option<f64>`.
  - `FinalizeMode::{Loudness, Peak}`;
    `finalize_gain(mode, lufs: Option<f64>, true_peak: f64, target_lufs: f64, ceiling_db: f64) -> f64`.

- [ ] **Step 1: Write the failing tests**

Add to `crates/dsp/src/lib.rs`: `mod true_peak; mod limiter; mod loudness;` and
`pub use true_peak::{true_peak, TruePeakDetector, TruePeakMeter, TRUE_PEAK_LATENCY};`
`pub use limiter::TruePeakLimiter;`
`pub use loudness::{finalize_gain, FinalizeMode, LoudnessMeter};`. Add
`ebur128 = "0.1"` (resolved per the Global Constraints) to the root `[workspace.dependencies]`
and `ebur128.workspace = true` to `crates/dsp/Cargo.toml`.

`true_peak.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq_over_rate: f64, phase: f64, amp: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| (amp * (2.0 * std::f64::consts::PI * freq_over_rate * n as f64 + phase).sin()) as f32)
            .collect()
    }

    #[test]
    fn inter_sample_peak_is_found() {
        // fs/4 with a pi/4 phase: every sample is +-0.7071 but the waveform peaks at 1.0.
        let x = sine(0.25, std::f64::consts::FRAC_PI_4, 1.0, 4_800);
        let sample_peak = x.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!((sample_peak - 0.7071).abs() < 1e-3);
        let tp = true_peak(&[&x]);
        assert!(tp > 0.98 && tp < 1.02, "true peak {tp}");
    }

    #[test]
    fn silence_has_no_peak() {
        let x = vec![0.0_f32; 1_000];
        assert_eq!(true_peak(&[&x, &x]), 0.0);
    }

    #[test]
    fn meter_matches_the_one_shot_helper_across_blocks() {
        let x = sine(0.031, 0.3, 0.8, 3_000);
        let mut m = TruePeakMeter::new(1);
        m.push_planar(&[&x[..1_234]]);
        m.push_planar(&[&x[1_234..]]);
        assert!((m.finish() - true_peak(&[&x])).abs() < 1e-6);
    }
}
```

`limiter.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::true_peak::true_peak;

    fn noise(frames: usize, amp: f32, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..frames)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
            })
            .collect()
    }

    fn run(limiter: &mut TruePeakLimiter, l: &mut [f32], r: &mut [f32]) {
        limiter.process(&mut [l, r]);
    }

    #[test]
    fn output_never_exceeds_the_ceiling() {
        let mut l = noise(24_000, 3.0, 12345);
        let mut r = noise(24_000, 3.0, 54321);
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        run(&mut lim, &mut l, &mut r);
        let ceiling = Db(-1.0).to_linear();
        // Skip the initial latency; allow 0.2 dB for gain variation between samples.
        let skip = lim.latency() as usize;
        let tp = true_peak(&[&l[skip..], &r[skip..]]);
        assert!(tp <= ceiling * 1.023, "true peak {tp} above {ceiling}");
    }

    #[test]
    fn quiet_signals_pass_unchanged_but_delayed() {
        let input = noise(2_000, 0.1, 7);
        let (mut l, mut r) = (input.clone(), input.clone());
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        let d = lim.latency() as usize;
        run(&mut lim, &mut l, &mut r);
        assert_eq!(&l[d..], &input[..input.len() - d]);
        assert_eq!(l, r);
    }

    #[test]
    fn disabled_limiter_only_delays() {
        let input = noise(4_000, 3.0, 99);
        let (mut l, mut r) = (input.clone(), input.clone());
        let mut lim = TruePeakLimiter::new(SampleRate(48_000), 2, Db(-1.0), 1.0, 100.0);
        lim.set_enabled(false);
        let d = lim.latency() as usize;
        // The enable ramp (5 ms = 240 frames) must finish before the comparison window.
        run(&mut lim, &mut l, &mut r);
        let from = d + 1_000;
        assert_eq!(&l[from..], &input[from - d..input.len() - d]);
    }

    #[test]
    fn silence_stays_silent() {
        let (mut l, mut r) = (vec![0.0_f32; 1_000], vec![0.0_f32; 1_000]);
        let mut lim = TruePeakLimiter::new(SampleRate(44_100), 2, Db(-1.0), 1.0, 100.0);
        run(&mut lim, &mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = noise(3_000, 2.0, 4242);
        let render = |block: usize| {
            let mut out = input.clone();
            let mut lim = TruePeakLimiter::new(SampleRate(48_000), 1, Db(-3.0), 1.0, 50.0);
            for chunk in out.chunks_mut(block) {
                lim.process(&mut [chunk]);
            }
            out
        };
        assert_eq!(render(64), render(1_000));
        assert_eq!(render(64), render(3_000));
    }
}
```

`loudness.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| amp * (2.0 * std::f32::consts::PI * 997.0 * n as f32 / 48_000.0).sin())
            .collect()
    }

    #[test]
    fn a_stereo_tone_measures_close_to_its_level() {
        let x = tone(0.1, 96_000);
        let mut m = LoudnessMeter::new(SampleRate(48_000), 2).unwrap();
        m.push_planar(&[&x, &x]).unwrap();
        let lufs = m.integrated().unwrap();
        assert!((lufs + 20.0).abs() < 0.15, "lufs {lufs}");
    }

    #[test]
    fn digital_silence_has_no_loudness() {
        let x = vec![0.0_f32; 96_000];
        let mut m = LoudnessMeter::new(SampleRate(48_000), 2).unwrap();
        m.push_planar(&[&x, &x]).unwrap();
        assert_eq!(m.integrated(), None);
    }

    #[test]
    fn loudness_mode_gains_to_the_target() {
        let g = finalize_gain(FinalizeMode::Loudness, Some(-30.0), 0.01, -23.0, -1.0);
        assert!((g - 10.0_f64.powf(7.0 / 20.0)).abs() < 1e-9);
    }

    #[test]
    fn the_ceiling_clamps_after_the_loudness_gain() {
        // +7 dB would put a 0.8 peak (-1.94 dBFS) at +5.06 dBFS; the ceiling pulls it back.
        let g = finalize_gain(FinalizeMode::Loudness, Some(-30.0), 0.8, -23.0, -1.0);
        let final_peak_db = 20.0 * (0.8 * g).log10();
        assert!((final_peak_db + 1.0).abs() < 1e-9);
    }

    #[test]
    fn peak_mode_never_boosts() {
        assert_eq!(finalize_gain(FinalizeMode::Peak, Some(-40.0), 0.1, -23.0, -1.0), 1.0);
        let g = finalize_gain(FinalizeMode::Peak, None, 2.0, -23.0, -1.0);
        assert!((20.0 * (2.0 * g).log10() + 1.0).abs() < 1e-9);
    }

    #[test]
    fn unmeasurable_loudness_skips_the_gain_step_only() {
        assert_eq!(finalize_gain(FinalizeMode::Loudness, None, 0.5, -23.0, -1.0), 1.0);
        assert_eq!(finalize_gain(FinalizeMode::Loudness, None, 0.0, -23.0, -1.0), 1.0);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-dsp`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`true_peak.rs`:

```rust
//! True-peak (inter-sample peak) measurement with 4× oversampling.
//!
//! The interpolation filter is the Kaiser-windowed sinc (β = 5, 81 taps) that `scipy`'s
//! `resample_poly(x, 4, 1)` uses, so results agree with the v0.11.0 reference.

use std::f64::consts::PI;

const UP: usize = 4;
const HALF: usize = 40;
const TAPS: usize = 2 * HALF + 1;
const PHASE_TAPS: usize = TAPS.div_ceil(UP);

/// Frames between a pushed frame and the instant the detector's estimate refers to.
pub const TRUE_PEAK_LATENCY: usize = HALF / UP;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..64 {
        term *= q / (f64::from(k) * f64::from(k));
        sum += term;
        if term < 1e-18 * sum {
            break;
        }
    }
    sum
}

fn design() -> [[f32; PHASE_TAPS]; UP] {
    let beta = 5.0;
    let norm = bessel_i0(beta);
    let mut h = [0.0_f64; TAPS];
    for (n, tap) in h.iter_mut().enumerate() {
        let m = n as f64 - HALF as f64;
        let sinc = if m == 0.0 { 1.0 } else { (PI * m / UP as f64).sin() / (PI * m / UP as f64) };
        let r = m / HALF as f64;
        *tap = sinc * bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / norm;
    }
    let scale = UP as f64 / h.iter().sum::<f64>();
    let mut phases = [[0.0_f32; PHASE_TAPS]; UP];
    for (p, phase) in phases.iter_mut().enumerate() {
        for (k, tap) in phase.iter_mut().enumerate() {
            let index = UP * k + p;
            if index < TAPS {
                *tap = (h[index] * scale) as f32;
            }
        }
    }
    phases
}

/// Streaming 4× oversampled peak detector for up to a few channels.
#[derive(Debug, Clone)]
pub struct TruePeakDetector {
    phases: [[f32; PHASE_TAPS]; UP],
    history: Vec<[f32; PHASE_TAPS]>,
}

impl TruePeakDetector {
    /// A detector for `channels` channels, history cleared.
    pub fn new(channels: usize) -> Self {
        Self { phases: design(), history: vec![[0.0; PHASE_TAPS]; channels] }
    }

    /// Fills the history with `frame` (edge padding, as `padtype="edge"` does).
    pub fn prime(&mut self, frame: &[f32]) {
        for (hist, sample) in self.history.iter_mut().zip(frame) {
            *hist = [*sample; PHASE_TAPS];
        }
    }

    /// Clears the history to silence.
    pub fn reset(&mut self) {
        for hist in &mut self.history {
            *hist = [0.0; PHASE_TAPS];
        }
    }

    /// Pushes one frame; returns the largest absolute oversampled value in the interval that
    /// starts [`TRUE_PEAK_LATENCY`] frames before the pushed frame.
    pub fn push(&mut self, frame: &[f32]) -> f32 {
        let mut peak = 0.0_f32;
        for (hist, sample) in self.history.iter_mut().zip(frame) {
            hist.rotate_right(1);
            hist[0] = *sample;
            for phase in &self.phases {
                let y: f32 = phase.iter().zip(hist.iter()).map(|(h, x)| h * x).sum();
                peak = peak.max(y.abs());
            }
        }
        peak
    }
}

/// Accumulates the true peak of a whole signal delivered in planar blocks.
#[derive(Debug, Clone)]
pub struct TruePeakMeter {
    detector: TruePeakDetector,
    peak: f32,
    last: Vec<f32>,
    started: bool,
}

impl TruePeakMeter {
    /// A meter for `channels` channels.
    pub fn new(channels: usize) -> Self {
        Self { detector: TruePeakDetector::new(channels), peak: 0.0, last: vec![0.0; channels], started: false }
    }

    /// Adds a planar block (one slice per channel, equal lengths).
    pub fn push_planar(&mut self, channels: &[&[f32]]) {
        let frames = channels.first().map_or(0, |c| c.len());
        for i in 0..frames {
            for (c, channel) in channels.iter().enumerate() {
                self.last[c] = channel[i];
            }
            if !self.started {
                self.detector.prime(&self.last);
                self.started = true;
            }
            self.peak = self.peak.max(self.detector.push(&self.last));
        }
    }

    /// Flushes the filter tail and returns the linear true peak.
    pub fn finish(&mut self) -> f32 {
        if self.started {
            for _ in 0..TRUE_PEAK_LATENCY {
                self.peak = self.peak.max(self.detector.push(&self.last));
            }
        }
        self.peak
    }
}

/// Linear true peak of planar channels (0.0 for empty input).
pub fn true_peak(channels: &[&[f32]]) -> f32 {
    let mut meter = TruePeakMeter::new(channels.len());
    meter.push_planar(channels);
    meter.finish()
}
```

`limiter.rs`:

```rust
//! A transparent look-ahead true-peak limiter used as the master safety stage.
//!
//! Per frame: the true-peak estimate gives the gain `needed` to stay under the ceiling; a sliding
//! minimum over the look-ahead window and a moving average over the same window turn that into a
//! smooth attack that is provably ≤ `needed` for every sample; a one-pole release slews the gain
//! back up. The audio is delayed by the same look-ahead, so the gain meets the audio it was
//! computed for. Disabling ramps the gain reduction away but keeps the delay constant.

use infamous_units::{Db, SampleRate};

use crate::delay::DelayLine;
use crate::ramp::Ramp;
use crate::true_peak::{TruePeakDetector, TRUE_PEAK_LATENCY};

const ENABLE_RAMP_MS: f32 = 5.0;

/// Look-ahead true-peak limiter for up to two linked channels.
#[derive(Debug, Clone)]
pub struct TruePeakLimiter {
    channels: usize,
    ceiling: f32,
    look: usize,
    release_coef: f32,
    detector: TruePeakDetector,
    audio: Vec<DelayLine>,
    needed: Vec<f32>,
    needed_pos: usize,
    mins: Vec<f32>,
    mins_pos: usize,
    mins_sum: f64,
    gain_prev: f32,
    depth: Ramp,
    ramp_frames: u32,
}

impl TruePeakLimiter {
    /// A limiter with the given ceiling, look-ahead and release time.
    pub fn new(rate: SampleRate, channels: usize, ceiling: Db, lookahead_ms: f32, release_ms: f32) -> Self {
        let sr = rate.0 as f32;
        let look = ((lookahead_ms * sr / 1_000.0).round() as usize).max(1);
        let release_frames = (release_ms * sr / 1_000.0).max(1.0);
        Self {
            channels: channels.clamp(1, 2),
            ceiling: ceiling.to_linear(),
            look,
            release_coef: 1.0 - (-1.0 / release_frames).exp(),
            detector: TruePeakDetector::new(channels.clamp(1, 2)),
            audio: (0..channels.clamp(1, 2)).map(|_| DelayLine::new(look + TRUE_PEAK_LATENCY - 1)).collect(),
            needed: vec![1.0; look],
            needed_pos: 0,
            mins: vec![1.0; look],
            mins_pos: 0,
            mins_sum: look as f64,
            gain_prev: 1.0,
            depth: Ramp::new(1.0),
            ramp_frames: (ENABLE_RAMP_MS * sr / 1_000.0).round() as u32,
        }
    }

    /// Delay in frames that the limiter adds (constant, also when disabled).
    pub fn latency(&self) -> u32 {
        (self.look + TRUE_PEAK_LATENCY - 1) as u32
    }

    /// Ramps the gain reduction in (true) or out (false) over about 5 ms.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.depth.set_target(if enabled { 1.0 } else { 0.0 }, self.ramp_frames);
    }

    /// Clears all internal state.
    pub fn reset(&mut self) {
        self.detector.reset();
        for line in &mut self.audio {
            line.reset();
        }
        self.needed.fill(1.0);
        self.mins.fill(1.0);
        self.mins_sum = self.look as f64;
        self.gain_prev = 1.0;
    }

    /// Limits a block in place (channel slices have equal length).
    pub fn process(&mut self, channels: &mut [&mut [f32]]) {
        let frames = channels.first().map_or(0, |c| c.len());
        let n = self.channels.min(channels.len());
        for i in 0..frames {
            let mut frame = [0.0_f32; 2];
            for c in 0..n {
                frame[c] = channels[c][i];
            }
            let estimate = self.detector.push(&frame[..n]);
            let need = if estimate > self.ceiling { self.ceiling / estimate } else { 1.0 };
            self.needed[self.needed_pos] = need;
            self.needed_pos = (self.needed_pos + 1) % self.look;
            let minimum = self.needed.iter().copied().fold(1.0_f32, f32::min);

            self.mins_sum += f64::from(minimum) - f64::from(self.mins[self.mins_pos]);
            self.mins[self.mins_pos] = minimum;
            self.mins_pos = (self.mins_pos + 1) % self.look;
            let average = (self.mins_sum / self.look as f64) as f32;

            let released = self.gain_prev + (1.0 - self.gain_prev) * self.release_coef;
            let gain = average.min(released).min(1.0);
            self.gain_prev = gain;

            let effective = 1.0 + self.depth.next() * (gain - 1.0);
            for c in 0..n {
                channels[c][i] = self.audio[c].process_sample(channels[c][i]) * effective;
            }
        }
    }
}
```

`loudness.rs`:

```rust
//! Integrated loudness (ITU-R BS.1770-4 / EBU R128) and the export finalise gain.

use ebur128::{EbuR128, Mode};
use infamous_units::SampleRate;

/// Streaming integrated-loudness meter.
pub struct LoudnessMeter {
    inner: EbuR128,
}

impl LoudnessMeter {
    /// A meter for `channels` channels at `rate`.
    pub fn new(rate: SampleRate, channels: u32) -> Result<Self, String> {
        EbuR128::new(channels, rate.0, Mode::I)
            .map(|inner| Self { inner })
            .map_err(|e| e.to_string())
    }

    /// Adds a planar block.
    pub fn push_planar(&mut self, channels: &[&[f32]]) -> Result<(), String> {
        self.inner.add_frames_planar_f32(channels).map_err(|e| e.to_string())
    }

    /// Gated integrated loudness in LUFS, or `None` when nothing is loud enough to measure.
    pub fn integrated(&self) -> Option<f64> {
        self.inner.loudness_global().ok().filter(|v| v.is_finite())
    }
}

/// How an export is finalised (setting `mix_render_mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalizeMode {
    /// Gain to the loudness target, then down-only to the true-peak ceiling.
    Loudness,
    /// Down-only to the true-peak ceiling.
    Peak,
}

/// The single static gain that finalises a mix, as v0.11.0's `finalize_mix_bus` did.
///
/// `true_peak` is the linear true peak of the un-gained mix; `ceiling_db` the true-peak ceiling.
pub fn finalize_gain(mode: FinalizeMode, lufs: Option<f64>, true_peak: f64, target_lufs: f64, ceiling_db: f64) -> f64 {
    let mut gain = 1.0;
    if mode == FinalizeMode::Loudness {
        if let Some(measured) = lufs {
            gain = 10.0_f64.powf((target_lufs - measured) / 20.0);
        }
    }
    let peak = true_peak * gain;
    if peak > 0.0 {
        let peak_db = 20.0 * peak.log10();
        if peak_db > ceiling_db {
            gain *= 10.0_f64.powf((ceiling_db - peak_db) / 20.0);
        }
    }
    gain
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-dsp`
Expected: PASS. If `output_never_exceeds_the_ceiling` fails by a hair, print the measured true
peak: a failure above `ceiling × 1.04` means a bug in the min/average windowing (re-check that
`needed`, `mins` and the audio delay use the same `look`); a failure inside that band is a
tolerance question and must be reported, not silently widened.

- [ ] **Step 5: Lint, licence check and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check && cargo deny check`
Expected: clean (stop and report if `ebur128` brings a licence that is not allowed).

```bash
git add Cargo.toml Cargo.lock crates/dsp
git commit -m "feat(dsp): add true-peak measurement, safety limiter and loudness"
```

---

### Task 4: Domain types — stems, mix state, slots, loop, time map, graph

**Files:**
- Create: `crates/domain/src/stem.rs`, `crates/domain/src/transport.rs`, `crates/domain/src/graph.rs`
- Modify: `crates/domain/src/lib.rs`, `crates/domain/Cargo.toml` (add `thiserror`)

**Interfaces:**
- Consumes: `infamous_units::{Db, FrameCount, SampleRate}`.
- Produces (`infamous_domain`):
  - `StemId(pub u32)`, `SlotId(pub u32)`, `CacheKey(pub String)`, `EffectKind(pub String)`,
    `BusId::Master`, `Channels::{Mono, Stereo}` (`count(self) -> usize`, `from_count(usize) -> Option<Self>`).
  - `EffectSlot { id: SlotId, kind: EffectKind, bypassed: bool, params: BTreeMap<String, f32> }`.
  - `StemMix { trim: Db, fader: Db, pan: f32, mute: bool, solo: bool, polarity_inverted: bool }`
    (`Default`; `audible(&self, any_solo: bool) -> bool`).
  - `LoopRegion::new(start, end) -> Result<Self, LoopError>`, `start()`, `end()`;
    `TimeMap::identity()`, `source_frame(&self, FrameCount) -> FrameCount`.
  - `StemSpec`, `MasterSpec`, `GraphSpec { sample_rate, mono_pan_compensation, stems, master }`
    with `new(SampleRate)`, `validate()`, `length()`, `any_solo()`, `stem(StemId)`;
    `GraphError`; constants `MAX_INPUT_SLOTS = 3`, `MAX_INSERT_SLOTS = 8`, `MAX_MASTER_SLOTS = 8`,
    `MAX_STEMS = 64`.

- [ ] **Step 1: Write the failing tests**

`crates/domain/src/transport.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_region_must_be_non_empty() {
        assert_eq!(LoopRegion::new(FrameCount(10), FrameCount(10)), Err(LoopError::Empty));
        assert_eq!(LoopRegion::new(FrameCount(10), FrameCount(5)), Err(LoopError::Empty));
        let r = LoopRegion::new(FrameCount(10), FrameCount(20)).unwrap();
        assert_eq!((r.start(), r.end()), (FrameCount(10), FrameCount(20)));
    }

    #[test]
    fn identity_time_map_returns_the_same_frame() {
        assert_eq!(TimeMap::identity().source_frame(FrameCount(12_345)), FrameCount(12_345));
    }
}
```

`crates/domain/src/graph.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::stem::{BusId, CacheKey, Channels, EffectKind, EffectSlot, SlotId, StemId, StemMix};
    use crate::transport::TimeMap;
    use infamous_units::{FrameCount, SampleRate};
    use std::collections::BTreeMap;

    fn slot(id: u32) -> EffectSlot {
        EffectSlot { id: SlotId(id), kind: EffectKind("gain".into()), bypassed: false, params: BTreeMap::new() }
    }

    fn stem(id: u32, frames: u64) -> StemSpec {
        StemSpec {
            id: StemId(id),
            name: format!("stem {id}"),
            source: CacheKey(format!("k{id}")),
            channels: Channels::Mono,
            frames: FrameCount(frames),
            output: BusId::Master,
            mix: StemMix::default(),
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        }
    }

    fn graph(stems: Vec<StemSpec>) -> GraphSpec {
        let mut g = GraphSpec::new(SampleRate(48_000));
        g.stems = stems;
        g
    }

    #[test]
    fn a_plain_graph_is_valid_and_has_the_longest_stem_as_length() {
        let g = graph(vec![stem(1, 1_000), stem(2, 5_000)]);
        assert_eq!(g.validate(), Ok(()));
        assert_eq!(g.length(), FrameCount(5_000));
        assert!(g.stem(StemId(2)).is_some() && g.stem(StemId(9)).is_none());
    }

    #[test]
    fn duplicate_stem_ids_are_rejected() {
        let g = graph(vec![stem(1, 10), stem(1, 20)]);
        assert_eq!(g.validate(), Err(GraphError::DuplicateStem(StemId(1))));
    }

    #[test]
    fn slot_limits_are_enforced_per_section() {
        let mut s = stem(1, 10);
        s.input_slots = (0..4).map(slot).collect();
        assert_eq!(
            graph(vec![s]).validate(),
            Err(GraphError::TooManySlots { section: "input", count: 4, max: MAX_INPUT_SLOTS })
        );
        let mut s = stem(1, 10);
        s.insert_slots = (0..9).map(slot).collect();
        assert!(matches!(
            graph(vec![s]).validate(),
            Err(GraphError::TooManySlots { section: "insert", .. })
        ));
        let mut g = graph(vec![]);
        g.master.slots = (0..9).map(slot).collect();
        assert!(matches!(g.validate(), Err(GraphError::TooManySlots { section: "master", .. })));
    }

    #[test]
    fn slot_ids_must_be_unique_across_the_graph() {
        let mut a = stem(1, 10);
        a.input_slots = vec![slot(7)];
        let mut b = stem(2, 10);
        b.insert_slots = vec![slot(7)];
        assert_eq!(graph(vec![a, b]).validate(), Err(GraphError::DuplicateSlot(SlotId(7))));
    }

    #[test]
    fn pan_must_be_within_range_and_finite() {
        let mut s = stem(1, 10);
        s.mix.pan = 1.5;
        assert_eq!(graph(vec![s]).validate(), Err(GraphError::PanOutOfRange(StemId(1))));
        let mut s = stem(1, 10);
        s.mix.pan = f32::NAN;
        assert_eq!(graph(vec![s]).validate(), Err(GraphError::PanOutOfRange(StemId(1))));
    }

    #[test]
    fn solo_overrides_mute_and_silences_the_rest() {
        let mut a = stem(1, 10);
        a.mix.mute = true;
        a.mix.solo = true;
        let b = stem(2, 10);
        let g = graph(vec![a, b]);
        assert!(g.any_solo());
        assert!(g.stems[0].mix.audible(true));
        assert!(!g.stems[1].mix.audible(true));
        assert!(g.stems[1].mix.audible(false));
    }
}
```

- [ ] **Step 2: Run to verify failure**

Declare the modules in `lib.rs` (`mod graph; mod stem; mod transport;` and the `pub use` lines
from the interface list) and add `thiserror.workspace = true` to `crates/domain/Cargo.toml`.

Run: `cargo test -p infamous-domain`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`stem.rs`:

```rust
//! Identifiers and per-stem values.

use std::collections::BTreeMap;

use infamous_units::Db;

/// Identifies a stem within a graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StemId(pub u32);

/// Identifies an effect slot; unique across the whole graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlotId(pub u32);

/// Name of a prepared source in the cache.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey(pub String);

/// Which effect a slot holds; the engine resolves it through its effect registry.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EffectKind(pub String);

/// Where a stem is routed. Only the master exists today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BusId {
    /// The master bus.
    Master,
}

/// Channel layout of a stem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channels {
    /// One channel.
    Mono,
    /// Two channels.
    Stereo,
}

impl Channels {
    /// Number of channels.
    pub fn count(self) -> usize {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
        }
    }

    /// Layout for a channel count, if supported.
    pub fn from_count(count: usize) -> Option<Self> {
        match count {
            1 => Some(Self::Mono),
            2 => Some(Self::Stereo),
            _ => None,
        }
    }
}

/// One effect in a chain.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectSlot {
    /// Graph-wide unique id.
    pub id: SlotId,
    /// Effect to instantiate.
    pub kind: EffectKind,
    /// Skipped when true.
    pub bypassed: bool,
    /// Construction parameters of the effect.
    pub params: BTreeMap<String, f32>,
}

/// Mixer state of one stem.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StemMix {
    /// Input gain before the chain.
    pub trim: Db,
    /// Fader after the chain.
    pub fader: Db,
    /// −1 (left) … +1 (right).
    pub pan: f32,
    /// Silences the stem unless a solo is active.
    pub mute: bool,
    /// Solo; overrides mute.
    pub solo: bool,
    /// Inverts the polarity at the trim stage.
    pub polarity_inverted: bool,
}

impl Default for StemMix {
    fn default() -> Self {
        Self { trim: Db::ZERO, fader: Db::ZERO, pan: 0.0, mute: false, solo: false, polarity_inverted: false }
    }
}

impl StemMix {
    /// Whether the stem is heard, given whether any stem in the graph is soloed.
    pub fn audible(&self, any_solo: bool) -> bool {
        if any_solo { self.solo } else { !self.mute }
    }
}
```

`transport.rs`:

```rust
//! Loop region and time map.

use infamous_units::FrameCount;

/// A loop over `[start, end)` in project frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopRegion {
    start: FrameCount,
    end: FrameCount,
}

/// Why a loop region was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LoopError {
    /// `end` is not after `start`.
    #[error("a loop region must end after it starts")]
    Empty,
}

impl LoopRegion {
    /// A loop over `[start, end)`.
    pub fn new(start: FrameCount, end: FrameCount) -> Result<Self, LoopError> {
        if end <= start {
            return Err(LoopError::Empty);
        }
        Ok(Self { start, end })
    }

    /// First frame of the loop.
    pub fn start(&self) -> FrameCount {
        self.start
    }

    /// Frame after the last frame of the loop.
    pub fn end(&self) -> FrameCount {
        self.end
    }
}

/// Maps output (project) time to source time. Only the identity exists until sub-project 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TimeMap;

impl TimeMap {
    /// The identity map: source frame = output frame.
    pub fn identity() -> Self {
        Self
    }

    /// Source frame that plays at `output`.
    pub fn source_frame(&self, output: FrameCount) -> FrameCount {
        output
    }
}
```

`graph.rs` (above the tests):

```rust
//! The graph description the engine plays: stems, their chains and the master.

use std::collections::HashSet;

use infamous_units::{Db, FrameCount, SampleRate};

use crate::stem::{BusId, CacheKey, Channels, EffectSlot, SlotId, StemId, StemMix};
use crate::transport::TimeMap;

/// Most input slots per stem (mic-amp style section).
pub const MAX_INPUT_SLOTS: usize = 3;
/// Most insert slots per stem.
pub const MAX_INSERT_SLOTS: usize = 8;
/// Most slots on the master chain.
pub const MAX_MASTER_SLOTS: usize = 8;
/// Most stems in a graph.
pub const MAX_STEMS: usize = 64;

/// One stem of the graph.
#[derive(Debug, Clone, PartialEq)]
pub struct StemSpec {
    /// Unique id.
    pub id: StemId,
    /// Display name.
    pub name: String,
    /// Prepared source (cache key).
    pub source: CacheKey,
    /// Channel layout of the source.
    pub channels: Channels,
    /// Length of the source in project frames.
    pub frames: FrameCount,
    /// Output bus.
    pub output: BusId,
    /// Mixer state.
    pub mix: StemMix,
    /// Input slots (before the inserts).
    pub input_slots: Vec<EffectSlot>,
    /// Insert slots.
    pub insert_slots: Vec<EffectSlot>,
    /// Warp stage map (identity today).
    pub time_map: TimeMap,
}

/// The master section.
#[derive(Debug, Clone, PartialEq)]
pub struct MasterSpec {
    /// Master effect chain.
    pub slots: Vec<EffectSlot>,
    /// Whether the true-peak safety limiter is active.
    pub safety_limiter: bool,
    /// Ceiling of the safety limiter.
    pub ceiling: Db,
}

impl Default for MasterSpec {
    fn default() -> Self {
        Self { slots: Vec::new(), safety_limiter: true, ceiling: Db(-1.0) }
    }
}

/// Everything the engine needs to play a project.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphSpec {
    /// Project sample rate the engine runs at.
    pub sample_rate: SampleRate,
    /// Whether mono sources get the √2 pan compensation.
    pub mono_pan_compensation: bool,
    /// The stems.
    pub stems: Vec<StemSpec>,
    /// The master section.
    pub master: MasterSpec,
}

/// Why a graph is invalid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphError {
    /// More stems than [`MAX_STEMS`].
    #[error("too many stems: {0}")]
    TooManyStems(usize),
    /// Two stems share an id.
    #[error("duplicate stem id {0:?}")]
    DuplicateStem(StemId),
    /// A slot section is over its limit.
    #[error("too many {section} slots: {count} (max {max})")]
    TooManySlots {
        /// `input`, `insert` or `master`.
        section: &'static str,
        /// Slots present.
        count: usize,
        /// Slots allowed.
        max: usize,
    },
    /// Two slots share an id.
    #[error("duplicate slot id {0:?}")]
    DuplicateSlot(SlotId),
    /// Pan outside −1…+1 or not finite.
    #[error("pan out of range on stem {0:?}")]
    PanOutOfRange(StemId),
}

impl GraphSpec {
    /// An empty graph at `sample_rate`.
    pub fn new(sample_rate: SampleRate) -> Self {
        Self { sample_rate, mono_pan_compensation: true, stems: Vec::new(), master: MasterSpec::default() }
    }

    /// Checks limits, unique ids and pan ranges.
    pub fn validate(&self) -> Result<(), GraphError> {
        if self.stems.len() > MAX_STEMS {
            return Err(GraphError::TooManyStems(self.stems.len()));
        }
        let mut stem_ids = HashSet::new();
        let mut slot_ids = HashSet::new();
        let mut check_slots = |section: &'static str, slots: &[EffectSlot], max: usize| {
            if slots.len() > max {
                return Err(GraphError::TooManySlots { section, count: slots.len(), max });
            }
            for slot in slots {
                if !slot_ids.insert(slot.id) {
                    return Err(GraphError::DuplicateSlot(slot.id));
                }
            }
            Ok(())
        };
        for stem in &self.stems {
            if !stem_ids.insert(stem.id) {
                return Err(GraphError::DuplicateStem(stem.id));
            }
            if !stem.mix.pan.is_finite() || stem.mix.pan.abs() > 1.0 {
                return Err(GraphError::PanOutOfRange(stem.id));
            }
            check_slots("input", &stem.input_slots, MAX_INPUT_SLOTS)?;
            check_slots("insert", &stem.insert_slots, MAX_INSERT_SLOTS)?;
        }
        check_slots("master", &self.master.slots, MAX_MASTER_SLOTS)
    }

    /// Length of the longest stem.
    pub fn length(&self) -> FrameCount {
        self.stems.iter().map(|s| s.frames).max().unwrap_or_default()
    }

    /// True when at least one stem is soloed.
    pub fn any_solo(&self) -> bool {
        self.stems.iter().any(|s| s.mix.solo)
    }

    /// The stem with `id`.
    pub fn stem(&self, id: StemId) -> Option<&StemSpec> {
        self.stems.iter().find(|s| s.id == id)
    }
}
```

`lib.rs`:

```rust
//! Pure domain model of infamous-audio: stems, mixer state, effect slots, loop and graph.
//!
//! Rules (architecture spec, section 1): no I/O, no threads, no serialization, no logging.
//! Errors are returned as values.

mod graph;
mod stem;
mod transport;

pub use graph::{
    GraphError, GraphSpec, MasterSpec, StemSpec, MAX_INPUT_SLOTS, MAX_INSERT_SLOTS,
    MAX_MASTER_SLOTS, MAX_STEMS,
};
pub use stem::{BusId, CacheKey, Channels, EffectKind, EffectSlot, SlotId, StemId, StemMix};
pub use transport::{LoopError, LoopRegion, TimeMap};
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-domain`
Expected: PASS (8 tests).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/domain Cargo.lock
git commit -m "feat(domain): add stems, mix state, effect slots, loop region, time map and graph spec"
```

---

### Task 5: Application layer — ports, commands, engine handler, router

**Files:**
- Create: `crates/application/src/source_ports.rs`, `engine_ports.rs`, `engine_handler.rs`, `router.rs`
- Modify: `crates/application/src/command.rs`, `event.rs`, `error.rs`, `ports.rs`, `fakes.rs`,
  `lib.rs`, `crates/application/Cargo.toml`

**Interfaces:**
- Consumes: Task 4 domain types; the pipeline of sub-project 0 (`CommandHandler`, `Pipeline`).
- Produces (`infamous_application`):
  - Source ports: `SourceInfo { frames: FrameCount, channels: Channels, sample_rate: SampleRate }`;
    `trait SourceReader: Send { fn info(&self) -> SourceInfo; fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError>; }`
    (interleaved, returns frames read, 0 at or after the end);
    `trait SourceOpener: Send + Sync { fn open(&self, &CacheKey) -> Result<Box<dyn SourceReader>, PortError>; }`;
    `DecodedInfo { sample_rate, channels }`; `trait DecodeStream: Send { fn info(&self) -> DecodedInfo; fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, PortError>; }`;
    `trait AudioDecoder { fn open(&self, &Path) -> Result<Box<dyn DecodeStream>, PortError>; fn version(&self) -> u32; }`;
    `trait Resampler: Send { fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), PortError>; fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), PortError>; }`;
    `trait ResamplerFactory { fn create(&self, from: SampleRate, to: SampleRate, Channels) -> Result<Box<dyn Resampler>, PortError>; fn version(&self) -> u32; }`;
    `ContentHash(pub String)`;
    `trait CacheWriter: Send { fn write(&mut self, &[f32]) -> Result<(), PortError>; fn commit(self: Box<Self>) -> Result<SourceInfo, PortError>; }`;
    `trait SourceCache { fn fingerprint(&self, &Path) -> Result<ContentHash, PortError>; fn lookup(&self, &CacheKey) -> Result<Option<SourceInfo>, PortError>; fn begin(&self, &CacheKey, Channels, SampleRate) -> Result<Box<dyn CacheWriter>, PortError>; }`;
    `CancelToken` (`new`, `cancel`, `is_cancelled`, `Clone`).
  - Engine ports: `EngineHealth { dsp_load: f32, xruns: u64, underruns: u64, sample_rate: SampleRate, buffer_frames: u32, resampling: bool, playing: bool, position: FrameCount }`;
    `trait AudioEngine { load, set_mix, set_safety_limiter, play, pause, seek, set_loop, health }`
    (signatures in Step 3); `trait RenderSink { fn write(&mut self, &[f32]) -> Result<(), PortError>; }`;
    `RenderRequest<'a> { spec: &'a GraphSpec, start: FrameCount, end: FrameCount, block_frames: u32 }`;
    `trait OfflineRenderer { fn render(&self, &RenderRequest<'_>, &mut dyn RenderSink, &CancelToken, &mut dyn FnMut(FrameCount)) -> Result<FrameCount, PortError>; }`.
  - Commands: `LoadGraph(GraphSpec)`, `Play`, `Pause`, `Seek(FrameCount)`, `SetLoop(Option<LoopRegion>)`,
    `SetTrim { stem, trim: Db }`, `SetGain { stem, fader: Db }`, `SetPan { stem, pan: f32 }`,
    `Mute { stem, muted: bool }`, `Solo { stem, solo: bool }`, `SetSafetyLimiter(bool)`,
    `GetEngineHealth`; `Command::target() -> CommandTarget::{Diagnostics, Engine}`.
  - Events: `GraphLoaded { stems: usize }`, `MixChanged { stem, mix }`, `Played`, `Paused`,
    `Sought(FrameCount)`, `LoopChanged(Option<LoopRegion>)`, `SafetyLimiterChanged(bool)`,
    `EngineHealthReported(EngineHealth)`.
  - `AppError::{InvalidGraph(GraphError), UnknownStem(StemId)}`.
  - `EngineHandler::new(engine)`, `RouterHandler::new(diagnostics, engine)`;
    `Metrics::record_engine(&self, &EngineHealth)` (default no-op).
  - Fakes: `FakeEngine` (`new()`, `calls()`, `fail_with(&str)`, `set_health(EngineHealth)`),
    `EngineCall` enum.

- [ ] **Step 1: Write the failing tests**

`crates/application/src/engine_handler.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{EngineCall, FakeEngine};
    use infamous_domain::{BusId, CacheKey, Channels, StemMix, StemSpec, TimeMap};
    use infamous_units::{Db, FrameCount, SampleRate};

    fn spec() -> GraphSpec {
        let mut g = GraphSpec::new(SampleRate(48_000));
        g.stems.push(StemSpec {
            id: StemId(1),
            name: "kick".into(),
            source: CacheKey("k".into()),
            channels: Channels::Mono,
            frames: FrameCount(1_000),
            output: BusId::Master,
            mix: StemMix::default(),
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        });
        g
    }

    fn handler() -> (EngineHandler<FakeEngine>, FakeEngine) {
        let engine = FakeEngine::new();
        (EngineHandler::new(engine.clone()), engine)
    }

    fn run(h: &mut EngineHandler<FakeEngine>, c: Command) -> Result<Vec<Event>, AppError> {
        h.handle(CommandId(1), &c)
    }

    #[test]
    fn loading_a_valid_graph_reaches_the_engine() {
        let (mut h, engine) = handler();
        let events = run(&mut h, Command::LoadGraph(spec())).unwrap();
        assert_eq!(events, vec![Event::GraphLoaded { stems: 1 }]);
        assert!(matches!(engine.calls().as_slice(), [EngineCall::Load(_)]));
    }

    #[test]
    fn an_invalid_graph_is_rejected_before_the_engine() {
        let (mut h, engine) = handler();
        let mut g = spec();
        g.stems[0].mix.pan = 2.0;
        assert!(matches!(run(&mut h, Command::LoadGraph(g)), Err(AppError::InvalidGraph(_))));
        assert!(engine.calls().is_empty());
    }

    #[test]
    fn mix_commands_update_the_stem_and_notify() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = run(&mut h, Command::SetPan { stem: StemId(1), pan: -0.4 }).unwrap();
        let mix = match &events[0] {
            Event::MixChanged { stem, mix } => {
                assert_eq!(*stem, StemId(1));
                *mix
            }
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(mix.pan, -0.4);
        run(&mut h, Command::SetGain { stem: StemId(1), fader: Db(-3.0) }).unwrap();
        run(&mut h, Command::Solo { stem: StemId(1), solo: true }).unwrap();
        let last = engine.calls().into_iter().last().unwrap();
        match last {
            EngineCall::SetMix(id, m) => {
                assert_eq!(id, StemId(1));
                assert_eq!((m.pan, m.fader, m.solo), (-0.4, Db(-3.0), true));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn pan_out_of_range_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let before = engine.calls().len();
        assert!(matches!(
            run(&mut h, Command::SetPan { stem: StemId(1), pan: 1.5 }),
            Err(AppError::InvalidGraph(_))
        ));
        assert_eq!(engine.calls().len(), before);
    }

    #[test]
    fn unknown_stems_and_missing_graph_are_errors() {
        let (mut h, _) = handler();
        assert_eq!(
            run(&mut h, Command::Mute { stem: StemId(1), muted: true }),
            Err(AppError::UnknownStem(StemId(1)))
        );
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        assert_eq!(
            run(&mut h, Command::Mute { stem: StemId(9), muted: true }),
            Err(AppError::UnknownStem(StemId(9)))
        );
    }

    #[test]
    fn transport_commands_map_to_events() {
        let (mut h, engine) = handler();
        assert_eq!(run(&mut h, Command::Play).unwrap(), vec![Event::Played]);
        assert_eq!(run(&mut h, Command::Pause).unwrap(), vec![Event::Paused]);
        assert_eq!(
            run(&mut h, Command::Seek(FrameCount(480))).unwrap(),
            vec![Event::Sought(FrameCount(480))]
        );
        assert_eq!(
            run(&mut h, Command::SetSafetyLimiter(false)).unwrap(),
            vec![Event::SafetyLimiterChanged(false)]
        );
        assert_eq!(engine.calls().len(), 4);
    }

    #[test]
    fn engine_failures_become_port_errors_and_leave_state_alone() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        engine.fail_with("device lost");
        let err = run(&mut h, Command::SetPan { stem: StemId(1), pan: 0.5 }).unwrap_err();
        assert_eq!(err, AppError::Port { port: "AudioEngine", message: "device lost".into() });
        // The stored mix did not change: a later valid command starts from pan 0.
        engine.clear_failure();
        let events = run(&mut h, Command::Mute { stem: StemId(1), muted: true }).unwrap();
        match &events[0] {
            Event::MixChanged { mix, .. } => assert_eq!(mix.pan, 0.0),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn health_is_reported_from_the_engine() {
        let (mut h, _) = handler();
        let events = run(&mut h, Command::GetEngineHealth).unwrap();
        assert!(matches!(events.as_slice(), [Event::EngineHealthReported(_)]));
    }
}
```

`crates/application/src/router.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeEngine, FakeLogControl, FakeLogStore};
    use crate::{DiagnosticsHandler, EngineHandler, LogSettings};
    use std::path::PathBuf;

    #[test]
    fn commands_go_to_the_handler_of_their_target() {
        let control = FakeLogControl::new(LogSettings::with_directory(PathBuf::from("/logs")));
        let engine = FakeEngine::new();
        let mut router = RouterHandler::new(
            DiagnosticsHandler::new(control, FakeLogStore::default()),
            EngineHandler::new(engine.clone()),
        );
        let events = router.handle(CommandId(1), &Command::GetLogSettings).unwrap();
        assert!(matches!(events.as_slice(), [Event::LogSettingsReported(_)]));
        let events = router.handle(CommandId(2), &Command::Play).unwrap();
        assert_eq!(events, vec![Event::Played]);
        assert_eq!(engine.calls().len(), 1);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-application`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`crates/application/Cargo.toml`: add `infamous-units.workspace = true` under `[dependencies]`.

`source_ports.rs`:

```rust
//! Ports for preparing and reading audio sources.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use infamous_domain::{CacheKey, Channels};
use infamous_units::{FrameCount, SampleRate};

use crate::ports::PortError;

/// Format of a prepared (cached) source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceInfo {
    /// Length in frames at the project rate.
    pub frames: FrameCount,
    /// Channel layout.
    pub channels: Channels,
    /// Sample rate of the cached audio (the project rate).
    pub sample_rate: SampleRate,
}

/// Positioned reader over one prepared source; interleaved `f32`.
pub trait SourceReader: Send {
    /// Format of the source.
    fn info(&self) -> SourceInfo;

    /// Reads up to `out.len() / channels` frames starting at `start`; returns the frames read
    /// (0 at or after the end). Must be safe to call from a non-real-time worker thread.
    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError>;
}

/// Opens prepared sources by cache key.
pub trait SourceOpener: Send + Sync {
    /// Opens the source, or reports why it cannot be read.
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError>;
}

/// Format of a decoded stream before resampling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedInfo {
    /// Sample rate of the file.
    pub sample_rate: SampleRate,
    /// Channel layout of the file.
    pub channels: Channels,
}

/// A decoder reading one file chunk by chunk.
pub trait DecodeStream: Send {
    /// Format of the stream.
    fn info(&self) -> DecodedInfo;

    /// Appends the next chunk of interleaved samples to `out`; `false` at the end of the stream.
    fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, PortError>;
}

/// Opens audio files for decoding.
pub trait AudioDecoder {
    /// Opens `path`; unsupported formats and channel layouts are errors.
    fn open(&self, path: &Path) -> Result<Box<dyn DecodeStream>, PortError>;

    /// Version of the decoder behaviour; part of the cache key.
    fn version(&self) -> u32;
}

/// An offline streaming sample-rate converter.
pub trait Resampler: Send {
    /// Converts interleaved input, appending interleaved output.
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), PortError>;

    /// Flushes buffered samples at the end of the stream.
    fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), PortError>;
}

/// Creates resamplers.
pub trait ResamplerFactory {
    /// A converter from `from` to `to`.
    fn create(
        &self,
        from: SampleRate,
        to: SampleRate,
        channels: Channels,
    ) -> Result<Box<dyn Resampler>, PortError>;

    /// Version of the resampling behaviour; part of the cache key.
    fn version(&self) -> u32;
}

/// Hash of a file's content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentHash(pub String);

/// Writes one cache entry; dropping it without `commit` leaves no file behind.
pub trait CacheWriter: Send {
    /// Appends interleaved samples.
    fn write(&mut self, interleaved: &[f32]) -> Result<(), PortError>;

    /// Finishes the entry atomically and returns its format.
    fn commit(self: Box<Self>) -> Result<SourceInfo, PortError>;
}

/// The cache of prepared sources.
pub trait SourceCache {
    /// Content hash of the file at `path`.
    fn fingerprint(&self, path: &Path) -> Result<ContentHash, PortError>;

    /// Format of an existing entry.
    fn lookup(&self, key: &CacheKey) -> Result<Option<SourceInfo>, PortError>;

    /// Starts a new entry.
    fn begin(
        &self,
        key: &CacheKey,
        channels: Channels,
        rate: SampleRate,
    ) -> Result<Box<dyn CacheWriter>, PortError>;
}

/// Cooperative cancellation shared between a job and its controller.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A token that is not cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
```

`engine_ports.rs`:

```rust
//! Ports of the audio engine.

use infamous_domain::{GraphSpec, LoopRegion, StemId, StemMix};
use infamous_units::{FrameCount, SampleRate};

use crate::ports::PortError;
use crate::source_ports::CancelToken;

/// Read-only health snapshot of the engine (spec section 5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineHealth {
    /// Share of the callback time budget in use, 0…1 (can exceed 1 on overrun).
    pub dsp_load: f32,
    /// Callbacks that exceeded their time budget.
    pub xruns: u64,
    /// Stream refills that were not ready in time.
    pub underruns: u64,
    /// Engine (project) sample rate.
    pub sample_rate: SampleRate,
    /// Device buffer size in frames.
    pub buffer_frames: u32,
    /// True when the output resampler is in use.
    pub resampling: bool,
    /// Whether the transport is playing.
    pub playing: bool,
    /// Position being heard.
    pub position: FrameCount,
}

/// The real-time engine as seen by the application layer.
pub trait AudioEngine {
    /// Loads or updates the whole graph (diffed against the running one).
    fn load(&mut self, spec: &GraphSpec) -> Result<(), PortError>;
    /// Updates one stem's mixer state with ramps; solo/mute interplay is resolved by the engine.
    fn set_mix(&mut self, stem: StemId, mix: &StemMix) -> Result<(), PortError>;
    /// Enables or disables the master safety limiter.
    fn set_safety_limiter(&mut self, enabled: bool) -> Result<(), PortError>;
    /// Starts playback.
    fn play(&mut self) -> Result<(), PortError>;
    /// Pauses playback.
    fn pause(&mut self) -> Result<(), PortError>;
    /// Moves the transport.
    fn seek(&mut self, position: FrameCount) -> Result<(), PortError>;
    /// Sets or clears the loop region.
    fn set_loop(&mut self, region: Option<LoopRegion>) -> Result<(), PortError>;
    /// Current health.
    fn health(&self) -> EngineHealth;
}

/// Receives rendered interleaved stereo frames.
pub trait RenderSink {
    /// Writes a block of interleaved stereo samples.
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError>;
}

/// What to render offline.
#[derive(Debug, Clone, Copy)]
pub struct RenderRequest<'a> {
    /// The graph to render; the safety limiter is disabled during export.
    pub spec: &'a GraphSpec,
    /// First frame (inclusive).
    pub start: FrameCount,
    /// End frame (exclusive).
    pub end: FrameCount,
    /// Processing block size in frames.
    pub block_frames: u32,
}

/// Renders a graph faster than real time without a device.
pub trait OfflineRenderer {
    /// Renders `[start, end)` into `sink`; returns the frames written.
    fn render(
        &self,
        request: &RenderRequest<'_>,
        sink: &mut dyn RenderSink,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(FrameCount),
    ) -> Result<FrameCount, PortError>;
}
```

`command.rs` (replace the whole file):

```rust
//! Commands: the single way to ask the application to do something (spec section 2).

use infamous_domain::{GraphSpec, LoopRegion, StemId};
use infamous_units::{Db, FrameCount};

use crate::diagnostics::{LogQuery, LogSettings};

/// Identifies one command execution; appears in logs as `command.id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandId(pub u64);

/// Which handler executes a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandTarget {
    /// Logging and diagnostics.
    Diagnostics,
    /// The audio engine.
    Engine,
}

/// Every action the application accepts. Later sub-projects add variants.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Report the active log settings.
    GetLogSettings,
    /// Validate and apply new log settings at runtime.
    SetLogSettings(LogSettings),
    /// Read stored log records.
    QueryLogs(LogQuery),
    /// Load or update the whole graph.
    LoadGraph(GraphSpec),
    /// Start playback.
    Play,
    /// Pause playback.
    Pause,
    /// Move the transport.
    Seek(FrameCount),
    /// Set or clear the loop region.
    SetLoop(Option<LoopRegion>),
    /// Set a stem's trim.
    SetTrim {
        /// Target stem.
        stem: StemId,
        /// New trim.
        trim: Db,
    },
    /// Set a stem's fader.
    SetGain {
        /// Target stem.
        stem: StemId,
        /// New fader level.
        fader: Db,
    },
    /// Set a stem's pan.
    SetPan {
        /// Target stem.
        stem: StemId,
        /// −1 … +1.
        pan: f32,
    },
    /// Mute or unmute a stem.
    Mute {
        /// Target stem.
        stem: StemId,
        /// New state.
        muted: bool,
    },
    /// Solo or unsolo a stem.
    Solo {
        /// Target stem.
        stem: StemId,
        /// New state.
        solo: bool,
    },
    /// Enable or disable the master safety limiter.
    SetSafetyLimiter(bool),
    /// Report the engine health.
    GetEngineHealth,
}

impl Command {
    /// Stable name used in logs (`command.kind`) and metrics.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::GetLogSettings => "GetLogSettings",
            Self::SetLogSettings(_) => "SetLogSettings",
            Self::QueryLogs(_) => "QueryLogs",
            Self::LoadGraph(_) => "LoadGraph",
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::Seek(_) => "Seek",
            Self::SetLoop(_) => "SetLoop",
            Self::SetTrim { .. } => "SetTrim",
            Self::SetGain { .. } => "SetGain",
            Self::SetPan { .. } => "SetPan",
            Self::Mute { .. } => "Mute",
            Self::Solo { .. } => "Solo",
            Self::SetSafetyLimiter(_) => "SetSafetyLimiter",
            Self::GetEngineHealth => "GetEngineHealth",
        }
    }

    /// The handler responsible for this command.
    pub fn target(&self) -> CommandTarget {
        match self {
            Self::GetLogSettings | Self::SetLogSettings(_) | Self::QueryLogs(_) => {
                CommandTarget::Diagnostics
            }
            _ => CommandTarget::Engine,
        }
    }
}
```

`event.rs` (replace):

```rust
//! Events: what happened as a result of a command. The UI updates only from events.

use infamous_domain::{LoopRegion, StemId, StemMix};
use infamous_units::FrameCount;

use crate::diagnostics::{LogQueryResult, LogSettings};
use crate::engine_ports::EngineHealth;

/// Outcome notifications emitted by command handlers.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Answer to `GetLogSettings`.
    LogSettingsReported(LogSettings),
    /// New log settings are active.
    LogSettingsChanged(LogSettings),
    /// Answer to `QueryLogs`.
    LogsQueried(LogQueryResult),
    /// The graph was loaded.
    GraphLoaded {
        /// Number of stems.
        stems: usize,
    },
    /// A stem's mix state changed.
    MixChanged {
        /// The stem.
        stem: StemId,
        /// Its new mix state.
        mix: StemMix,
    },
    /// Playback started.
    Played,
    /// Playback paused.
    Paused,
    /// The transport moved.
    Sought(FrameCount),
    /// The loop region changed.
    LoopChanged(Option<LoopRegion>),
    /// The safety limiter was switched.
    SafetyLimiterChanged(bool),
    /// Answer to `GetEngineHealth`.
    EngineHealthReported(EngineHealth),
}
```

`error.rs` (replace):

```rust
//! Errors returned by `Application::execute`. A failed command changes nothing.

use infamous_domain::{GraphError, StemId};

use crate::diagnostics::{QueryError, SettingsError};

/// Why a command failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppError {
    /// Log settings failed validation.
    #[error("invalid log settings")]
    InvalidSettings(#[from] SettingsError),
    /// Log query failed validation.
    #[error("invalid log query")]
    InvalidQuery(#[from] QueryError),
    /// The graph or a mix value failed validation.
    #[error("invalid graph")]
    InvalidGraph(#[from] GraphError),
    /// No such stem in the loaded graph.
    #[error("unknown stem {0:?}")]
    UnknownStem(StemId),
    /// An adapter behind a port failed.
    #[error("{port} failed: {message}")]
    Port {
        /// Name of the port.
        port: &'static str,
        /// Adapter error message.
        message: String,
    },
}
```

`ports.rs`: add `use crate::engine_ports::EngineHealth;` to the imports and extend `Metrics`:

```rust
/// Records application metrics (spec section 3.3).
pub trait Metrics {
    /// One finished command.
    fn record_command(&self, kind: &'static str, outcome: Outcome, duration: Duration);

    /// A health snapshot of the audio engine (sampled periodically by the composition root).
    fn record_engine(&self, _health: &EngineHealth) {}
}
```

`engine_handler.rs` (above its tests):

```rust
//! Executes the engine commands against the `AudioEngine` port.

use infamous_domain::{GraphError, GraphSpec, StemId, StemMix};

use crate::command::{Command, CommandId};
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::pipeline::CommandHandler;
use crate::ports::PortError;

/// Holds the loaded graph (the session's mix state) and drives the engine.
pub struct EngineHandler<E> {
    engine: E,
    graph: Option<GraphSpec>,
}

fn port(error: PortError) -> AppError {
    AppError::Port { port: "AudioEngine", message: error.0 }
}

impl<E: AudioEngine> EngineHandler<E> {
    /// A handler driving `engine`.
    pub fn new(engine: E) -> Self {
        Self { engine, graph: None }
    }

    fn update_mix(
        &mut self,
        stem: StemId,
        change: impl FnOnce(&mut StemMix),
    ) -> Result<Vec<Event>, AppError> {
        let graph = self.graph.as_mut().ok_or(AppError::UnknownStem(stem))?;
        let spec = graph
            .stems
            .iter_mut()
            .find(|s| s.id == stem)
            .ok_or(AppError::UnknownStem(stem))?;
        let mut mix = spec.mix;
        change(&mut mix);
        if !mix.pan.is_finite() || mix.pan.abs() > 1.0 {
            return Err(AppError::InvalidGraph(GraphError::PanOutOfRange(stem)));
        }
        self.engine.set_mix(stem, &mix).map_err(port)?;
        spec.mix = mix;
        Ok(vec![Event::MixChanged { stem, mix }])
    }
}

impl<E: AudioEngine> CommandHandler for EngineHandler<E> {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::LoadGraph(spec) => {
                spec.validate()?;
                self.engine.load(spec).map_err(port)?;
                self.graph = Some(spec.clone());
                Ok(vec![Event::GraphLoaded { stems: spec.stems.len() }])
            }
            Command::SetTrim { stem, trim } => self.update_mix(*stem, |m| m.trim = *trim),
            Command::SetGain { stem, fader } => self.update_mix(*stem, |m| m.fader = *fader),
            Command::SetPan { stem, pan } => self.update_mix(*stem, |m| m.pan = *pan),
            Command::Mute { stem, muted } => self.update_mix(*stem, |m| m.mute = *muted),
            Command::Solo { stem, solo } => self.update_mix(*stem, |m| m.solo = *solo),
            Command::Play => {
                self.engine.play().map_err(port)?;
                Ok(vec![Event::Played])
            }
            Command::Pause => {
                self.engine.pause().map_err(port)?;
                Ok(vec![Event::Paused])
            }
            Command::Seek(position) => {
                self.engine.seek(*position).map_err(port)?;
                Ok(vec![Event::Sought(*position)])
            }
            Command::SetLoop(region) => {
                self.engine.set_loop(*region).map_err(port)?;
                Ok(vec![Event::LoopChanged(*region)])
            }
            Command::SetSafetyLimiter(enabled) => {
                self.engine.set_safety_limiter(*enabled).map_err(port)?;
                if let Some(graph) = self.graph.as_mut() {
                    graph.master.safety_limiter = *enabled;
                }
                Ok(vec![Event::SafetyLimiterChanged(*enabled)])
            }
            Command::GetEngineHealth => Ok(vec![Event::EngineHealthReported(self.engine.health())]),
            other => Err(AppError::Port {
                port: "EngineHandler",
                message: format!("not an engine command: {}", other.kind()),
            }),
        }
    }
}
```

`router.rs` (above its tests):

```rust
//! Sends each command to the handler responsible for it.

use crate::command::{Command, CommandId, CommandTarget};
use crate::error::AppError;
use crate::event::Event;
use crate::pipeline::CommandHandler;

/// Routes by [`Command::target`].
pub struct RouterHandler<D, E> {
    diagnostics: D,
    engine: E,
}

impl<D: CommandHandler, E: CommandHandler> RouterHandler<D, E> {
    /// A router over the diagnostics and engine handlers.
    pub fn new(diagnostics: D, engine: E) -> Self {
        Self { diagnostics, engine }
    }
}

impl<D: CommandHandler, E: CommandHandler> CommandHandler for RouterHandler<D, E> {
    fn handle(&mut self, id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command.target() {
            CommandTarget::Diagnostics => self.diagnostics.handle(id, command),
            CommandTarget::Engine => self.engine.handle(id, command),
        }
    }
}
```

`fakes.rs` — append (and add `use std::cell::RefCell; use std::rc::Rc;` if not present, plus
`use infamous_domain::{GraphSpec, LoopRegion, StemId, StemMix}; use infamous_units::{FrameCount, SampleRate};
use crate::engine_ports::{AudioEngine, EngineHealth};`):

```rust
/// One call received by [`FakeEngine`].
#[derive(Debug, Clone, PartialEq)]
pub enum EngineCall {
    /// `load`
    Load(GraphSpec),
    /// `set_mix`
    SetMix(StemId, StemMix),
    /// `set_safety_limiter`
    SetSafetyLimiter(bool),
    /// `play`
    Play,
    /// `pause`
    Pause,
    /// `seek`
    Seek(FrameCount),
    /// `set_loop`
    SetLoop(Option<LoopRegion>),
}

/// `AudioEngine` that records its calls; clones share state.
#[derive(Debug, Clone)]
pub struct FakeEngine {
    calls: Rc<RefCell<Vec<EngineCall>>>,
    failure: Rc<RefCell<Option<String>>>,
    health: Rc<RefCell<EngineHealth>>,
}

impl FakeEngine {
    /// An engine that accepts everything and reports idle health.
    pub fn new() -> Self {
        Self {
            calls: Rc::default(),
            failure: Rc::default(),
            health: Rc::new(RefCell::new(EngineHealth {
                dsp_load: 0.0,
                xruns: 0,
                underruns: 0,
                sample_rate: SampleRate(48_000),
                buffer_frames: 256,
                resampling: false,
                playing: false,
                position: FrameCount(0),
            })),
        }
    }

    /// Calls received so far.
    pub fn calls(&self) -> Vec<EngineCall> {
        self.calls.borrow().clone()
    }

    /// Makes every later call fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *self.failure.borrow_mut() = Some(message.to_owned());
    }

    /// Stops failing.
    pub fn clear_failure(&self) {
        *self.failure.borrow_mut() = None;
    }

    /// Replaces the reported health.
    pub fn set_health(&self, health: EngineHealth) {
        *self.health.borrow_mut() = health;
    }

    fn record(&self, call: EngineCall) -> Result<(), PortError> {
        if let Some(message) = self.failure.borrow().clone() {
            return Err(PortError(message));
        }
        self.calls.borrow_mut().push(call);
        Ok(())
    }
}

impl Default for FakeEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine for FakeEngine {
    fn load(&mut self, spec: &GraphSpec) -> Result<(), PortError> {
        self.record(EngineCall::Load(spec.clone()))
    }
    fn set_mix(&mut self, stem: StemId, mix: &StemMix) -> Result<(), PortError> {
        self.record(EngineCall::SetMix(stem, *mix))
    }
    fn set_safety_limiter(&mut self, enabled: bool) -> Result<(), PortError> {
        self.record(EngineCall::SetSafetyLimiter(enabled))
    }
    fn play(&mut self) -> Result<(), PortError> {
        self.record(EngineCall::Play)
    }
    fn pause(&mut self) -> Result<(), PortError> {
        self.record(EngineCall::Pause)
    }
    fn seek(&mut self, position: FrameCount) -> Result<(), PortError> {
        self.record(EngineCall::Seek(position))
    }
    fn set_loop(&mut self, region: Option<LoopRegion>) -> Result<(), PortError> {
        self.record(EngineCall::SetLoop(region))
    }
    fn health(&self) -> EngineHealth {
        *self.health.borrow()
    }
}
```

`lib.rs` (replace):

```rust
//! Application layer: use cases, the command layer, middleware and ports.
//!
//! Everything a user (or later the MCP interface) does enters as a [`Command`]. See the
//! architecture spec, sections 2 and 3.

mod app;
mod command;
mod diagnostics;
mod diagnostics_handler;
mod engine_handler;
mod engine_ports;
mod error;
mod event;
mod middleware;
mod pipeline;
mod ports;
mod router;
mod source_ports;

#[cfg(any(test, feature = "fakes"))]
pub mod fakes;

pub use app::Application;
pub use command::{Command, CommandId, CommandTarget};
pub use diagnostics::{
    LogLevel, LogQuery, LogQueryResult, LogRecord, LogSettings, QueryError, SettingsError,
};
pub use diagnostics_handler::DiagnosticsHandler;
pub use engine_handler::EngineHandler;
pub use engine_ports::{
    AudioEngine, EngineHealth, OfflineRenderer, RenderRequest, RenderSink,
};
pub use error::AppError;
pub use event::Event;
pub use middleware::{MetricsMiddleware, TracingMiddleware};
pub use pipeline::{CommandHandler, Middleware, Next, Pipeline};
pub use ports::{Clock, LogControl, LogStore, Metrics, Outcome, PortError};
pub use router::RouterHandler;
pub use source_ports::{
    AudioDecoder, CacheWriter, CancelToken, ContentHash, DecodeStream, DecodedInfo, Resampler,
    ResamplerFactory, SourceCache, SourceInfo, SourceOpener, SourceReader,
};
```

Update the CLI composition root so the workspace keeps compiling: in `apps/cli/src/main.rs` the
`Pipeline::new(DiagnosticsHandler::new(...))` call stays valid (the pipeline accepts any
`CommandHandler`); no change is needed unless the compiler reports an exhaustive `match` on
`Command` or `Event` in `apps/cli` — if it does, add a catch-all arm that prints nothing.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test --workspace --all-features`
Expected: PASS, including the 7 engine-handler tests and the router test.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/application apps/cli Cargo.lock
git commit -m "feat(application): add engine and source ports, engine commands, handler and router"
```

---

### Task 6: Source preparation — `PrepareSource` use case and the `audio-files` adapter

**Files:**
- Create: `crates/application/src/prepare_source.rs`
- Modify: `crates/application/src/fakes.rs`, `crates/application/src/lib.rs`
- Create: `crates/adapters/audio-files/Cargo.toml`, `src/lib.rs`, `src/cache.rs`, `src/decode.rs`,
  `src/resample.rs`, `tests/prepare.rs`
- Modify: root `Cargo.toml` (member, dependencies `symphonia`, `rubato`, `blake3`, `hound`)

**Interfaces:**
- Consumes: the source ports of Task 5.
- Produces:
  - `PrepareSource::new(&dyn AudioDecoder, &dyn ResamplerFactory, &dyn SourceCache)`,
    `run(&self, path: &Path, project_rate: SampleRate, cancel: &CancelToken, progress: &mut dyn FnMut(u64)) -> Result<PreparedSource, PrepareError>`
    (`progress` receives cumulative decoded input frames);
    `PreparedSource { key: CacheKey, info: SourceInfo, from_cache: bool }`;
    `PrepareError::{Port(PortError), Cancelled, Empty}`;
    `cache_key(hash: &ContentHash, rate: SampleRate, decoder: u32, resampler: u32) -> CacheKey`.
  - Fakes (`feature = "fakes"`): `FakeDecoder::new(rate, channels, samples)` (`with_chunk_frames`,
    `opens()`), `FakeResamplerFactory` (integer-factor upsampling by repetition), `FakeSourceCache`
    (`entry_count()`, `samples(&CacheKey)`, `begins()`); all `Send` and clone-shared.
  - `infamous_adapter_audio_files::{FileSourceCache, SymphoniaDecoder, RubatoFactory}`;
    `FileSourceCache::new(dir)` implements `SourceCache` and `SourceOpener`.
  - Cache file: 32-byte header `IAF1`, version `1u32`, rate `u32`, channels `u32`, frames `u64`,
    hash `u64` (all little-endian), then raw interleaved f32 LE; name `{key}.f32`.

- [ ] **Step 1: Write the failing use-case tests**

`crates/application/src/prepare_source.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeDecoder, FakeResamplerFactory, FakeSourceCache};
    use infamous_domain::Channels;
    use std::path::PathBuf;

    const RATE: SampleRate = SampleRate(48_000);

    fn path() -> PathBuf {
        PathBuf::from("/music/kick.wav")
    }

    fn prepare(
        decoder: &FakeDecoder,
        cache: &FakeSourceCache,
        rate: SampleRate,
        cancel: &CancelToken,
    ) -> Result<PreparedSource, PrepareError> {
        let factory = FakeResamplerFactory;
        PrepareSource::new(decoder, &factory, cache).run(&path(), rate, cancel, &mut |_| {})
    }

    #[test]
    fn decodes_and_writes_a_cache_entry() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![0.1, 0.2, 0.3, 0.4]);
        let cache = FakeSourceCache::default();
        let prepared = prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        assert!(!prepared.from_cache);
        assert_eq!(prepared.info.frames.0, 4);
        assert_eq!(cache.samples(&prepared.key), Some(vec![0.1, 0.2, 0.3, 0.4]));
    }

    #[test]
    fn a_second_run_is_served_from_the_cache() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![0.5; 100]);
        let cache = FakeSourceCache::default();
        prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        let again = prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        assert!(again.from_cache);
        assert_eq!(decoder.opens(), 1);
        assert_eq!(cache.begins(), 1);
    }

    #[test]
    fn non_finite_samples_are_zeroed() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![f32::NAN, 1.0, f32::INFINITY, -f32::INFINITY]);
        let cache = FakeSourceCache::default();
        let prepared = prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        assert_eq!(cache.samples(&prepared.key), Some(vec![0.0, 1.0, 0.0, 0.0]));
    }

    #[test]
    fn other_rates_go_through_the_resampler() {
        let decoder = FakeDecoder::new(SampleRate(24_000), Channels::Mono, vec![1.0, 2.0, 3.0]);
        let cache = FakeSourceCache::default();
        let prepared = prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        assert_eq!(prepared.info.sample_rate, RATE);
        assert_eq!(cache.samples(&prepared.key), Some(vec![1.0, 1.0, 2.0, 2.0, 3.0, 3.0]));
    }

    #[test]
    fn the_project_rate_is_part_of_the_cache_key() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![0.5; 10]);
        let cache = FakeSourceCache::default();
        let a = prepare(&decoder, &cache, RATE, &CancelToken::new()).unwrap();
        let b = prepare(&decoder, &cache, SampleRate(96_000), &CancelToken::new()).unwrap();
        assert_ne!(a.key, b.key);
        assert_eq!(cache.entry_count(), 2);
    }

    #[test]
    fn cancelling_leaves_no_entry() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![0.5; 1_000]).with_chunk_frames(10);
        let cache = FakeSourceCache::default();
        let cancel = CancelToken::new();
        let factory = FakeResamplerFactory;
        let c2 = cancel.clone();
        let result = PrepareSource::new(&decoder, &factory, &cache).run(&path(), RATE, &cancel, &mut |done| {
            if done >= 30 {
                c2.cancel();
            }
        });
        assert_eq!(result, Err(PrepareError::Cancelled));
        assert_eq!(cache.entry_count(), 0);
    }

    #[test]
    fn an_empty_file_is_an_error() {
        let decoder = FakeDecoder::new(RATE, Channels::Mono, vec![]);
        let cache = FakeSourceCache::default();
        assert_eq!(prepare(&decoder, &cache, RATE, &CancelToken::new()), Err(PrepareError::Empty));
        assert_eq!(cache.entry_count(), 0);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-application prepare_source`
Expected: FAIL to compile.

- [ ] **Step 3: Implement the use case and the fakes**

`prepare_source.rs` (above the tests):

```rust
//! Prepares an audio file for the engine: decode, resample to the project rate, write the cache.

use std::path::Path;

use infamous_domain::CacheKey;
use infamous_units::SampleRate;

use crate::ports::PortError;
use crate::source_ports::{
    AudioDecoder, CancelToken, ContentHash, ResamplerFactory, SourceCache, SourceInfo,
};

/// The prepared source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedSource {
    /// Name of the cache entry.
    pub key: CacheKey,
    /// Format of the entry.
    pub info: SourceInfo,
    /// True when an existing entry was reused.
    pub from_cache: bool,
}

/// Why preparation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PrepareError {
    /// An adapter failed (decode error, unsupported layout, disk).
    #[error("{0}")]
    Port(#[from] PortError),
    /// The job was cancelled; no cache entry was left behind.
    #[error("preparation was cancelled")]
    Cancelled,
    /// The file decoded to zero frames.
    #[error("the file contains no audio")]
    Empty,
}

/// Cache key: content hash, project rate and the decoder/resampler versions.
pub fn cache_key(hash: &ContentHash, rate: SampleRate, decoder: u32, resampler: u32) -> CacheKey {
    CacheKey(format!("{}-{}-d{}-r{}", hash.0, rate.0, decoder, resampler))
}

/// The use case; a plain function over ports so a job runner can wrap it unchanged.
pub struct PrepareSource<'a> {
    decoder: &'a dyn AudioDecoder,
    resamplers: &'a dyn ResamplerFactory,
    cache: &'a dyn SourceCache,
}

impl<'a> PrepareSource<'a> {
    /// A use case over the given ports.
    pub fn new(
        decoder: &'a dyn AudioDecoder,
        resamplers: &'a dyn ResamplerFactory,
        cache: &'a dyn SourceCache,
    ) -> Self {
        Self { decoder, resamplers, cache }
    }

    /// Prepares `path` for `project_rate`; `progress` receives the cumulative decoded frames.
    pub fn run(
        &self,
        path: &Path,
        project_rate: SampleRate,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(u64),
    ) -> Result<PreparedSource, PrepareError> {
        let hash = self.cache.fingerprint(path)?;
        let key = cache_key(&hash, project_rate, self.decoder.version(), self.resamplers.version());
        if let Some(info) = self.cache.lookup(&key)? {
            return Ok(PreparedSource { key, info, from_cache: true });
        }

        let mut stream = self.decoder.open(path)?;
        let source = stream.info();
        let channels = source.channels.count();
        let mut resampler = if source.sample_rate == project_rate {
            None
        } else {
            Some(self.resamplers.create(source.sample_rate, project_rate, source.channels)?)
        };
        let mut writer = self.cache.begin(&key, source.channels, project_rate)?;

        let mut decoded: Vec<f32> = Vec::new();
        let mut converted: Vec<f32> = Vec::new();
        let mut input_frames = 0_u64;
        let mut written_frames = 0_u64;
        loop {
            if cancel.is_cancelled() {
                return Err(PrepareError::Cancelled);
            }
            decoded.clear();
            if !stream.next_chunk(&mut decoded)? {
                break;
            }
            for sample in &mut decoded {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
            input_frames += (decoded.len() / channels) as u64;
            progress(input_frames);
            if cancel.is_cancelled() {
                return Err(PrepareError::Cancelled);
            }
            match resampler.as_mut() {
                Some(r) => {
                    converted.clear();
                    r.process(&decoded, &mut converted)?;
                    written_frames += (converted.len() / channels) as u64;
                    writer.write(&converted)?;
                }
                None => {
                    written_frames += (decoded.len() / channels) as u64;
                    writer.write(&decoded)?;
                }
            }
        }
        if let Some(r) = resampler.as_mut() {
            converted.clear();
            r.finish(&mut converted)?;
            written_frames += (converted.len() / channels) as u64;
            writer.write(&converted)?;
        }
        if written_frames == 0 {
            return Err(PrepareError::Empty);
        }
        let info = writer.commit()?;
        Ok(PreparedSource { key, info, from_cache: false })
    }
}
```

Add to `fakes.rs` (and the needed `use` lines: `std::collections::HashMap`,
`std::sync::{Arc, Mutex, MutexGuard, PoisonError}`, `std::sync::atomic::{AtomicUsize, Ordering}`,
`std::path::Path`, `infamous_domain::{CacheKey, Channels}`, and the source ports):

```rust
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Decoder over in-memory samples; clones share the `opens` counter.
#[derive(Debug, Clone)]
pub struct FakeDecoder {
    info: DecodedInfo,
    samples: Arc<Vec<f32>>,
    chunk_samples: usize,
    opens: Arc<AtomicUsize>,
}

impl FakeDecoder {
    /// Decodes `samples` (interleaved) in chunks of 4096 frames.
    pub fn new(rate: SampleRate, channels: Channels, samples: Vec<f32>) -> Self {
        Self {
            info: DecodedInfo { sample_rate: rate, channels },
            samples: Arc::new(samples),
            chunk_samples: 4096 * channels.count(),
            opens: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Chunk size in frames.
    #[must_use]
    pub fn with_chunk_frames(mut self, frames: usize) -> Self {
        self.chunk_samples = frames.max(1) * self.info.channels.count();
        self
    }

    /// How many times `open` was called.
    pub fn opens(&self) -> usize {
        self.opens.load(Ordering::Relaxed)
    }
}

struct FakeStream {
    info: DecodedInfo,
    samples: Arc<Vec<f32>>,
    position: usize,
    chunk_samples: usize,
}

impl DecodeStream for FakeStream {
    fn info(&self) -> DecodedInfo {
        self.info
    }

    fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, PortError> {
        if self.position >= self.samples.len() {
            return Ok(false);
        }
        let end = (self.position + self.chunk_samples).min(self.samples.len());
        out.extend_from_slice(&self.samples[self.position..end]);
        self.position = end;
        Ok(true)
    }
}

impl AudioDecoder for FakeDecoder {
    fn open(&self, _path: &Path) -> Result<Box<dyn DecodeStream>, PortError> {
        self.opens.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(FakeStream {
            info: self.info,
            samples: Arc::clone(&self.samples),
            position: 0,
            chunk_samples: self.chunk_samples,
        }))
    }

    fn version(&self) -> u32 {
        1
    }
}

/// Resampler that repeats each frame `to / from` times (integer factors only).
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeResamplerFactory;

struct FakeResampler {
    channels: usize,
    factor: usize,
}

impl Resampler for FakeResampler {
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), PortError> {
        for frame in input.chunks_exact(self.channels) {
            for _ in 0..self.factor {
                out.extend_from_slice(frame);
            }
        }
        Ok(())
    }

    fn finish(&mut self, _out: &mut Vec<f32>) -> Result<(), PortError> {
        Ok(())
    }
}

impl ResamplerFactory for FakeResamplerFactory {
    fn create(
        &self,
        from: SampleRate,
        to: SampleRate,
        channels: Channels,
    ) -> Result<Box<dyn Resampler>, PortError> {
        if to.0 % from.0 != 0 {
            return Err(PortError("fake resampler needs an integer factor".into()));
        }
        Ok(Box::new(FakeResampler { channels: channels.count(), factor: (to.0 / from.0) as usize }))
    }

    fn version(&self) -> u32 {
        1
    }
}

type Entries = Arc<Mutex<HashMap<String, (SourceInfo, Vec<f32>)>>>;

/// In-memory source cache; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakeSourceCache {
    entries: Entries,
    begins: Arc<AtomicUsize>,
}

impl FakeSourceCache {
    /// Number of committed entries.
    pub fn entry_count(&self) -> usize {
        locked(&self.entries).len()
    }

    /// Samples of an entry.
    pub fn samples(&self, key: &CacheKey) -> Option<Vec<f32>> {
        locked(&self.entries).get(&key.0).map(|(_, s)| s.clone())
    }

    /// How many entries were begun.
    pub fn begins(&self) -> usize {
        self.begins.load(Ordering::Relaxed)
    }
}

struct FakeCacheWriter {
    entries: Entries,
    key: String,
    info: SourceInfo,
    data: Vec<f32>,
}

impl CacheWriter for FakeCacheWriter {
    fn write(&mut self, interleaved: &[f32]) -> Result<(), PortError> {
        self.data.extend_from_slice(interleaved);
        Ok(())
    }

    fn commit(self: Box<Self>) -> Result<SourceInfo, PortError> {
        let channels = self.info.channels.count();
        let info = SourceInfo { frames: FrameCount((self.data.len() / channels) as u64), ..self.info };
        locked(&self.entries).insert(self.key.clone(), (info, self.data.clone()));
        Ok(info)
    }
}

impl SourceCache for FakeSourceCache {
    fn fingerprint(&self, path: &Path) -> Result<ContentHash, PortError> {
        Ok(ContentHash(path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())))
    }

    fn lookup(&self, key: &CacheKey) -> Result<Option<SourceInfo>, PortError> {
        Ok(locked(&self.entries).get(&key.0).map(|(info, _)| *info))
    }

    fn begin(
        &self,
        key: &CacheKey,
        channels: Channels,
        rate: SampleRate,
    ) -> Result<Box<dyn CacheWriter>, PortError> {
        self.begins.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(FakeCacheWriter {
            entries: Arc::clone(&self.entries),
            key: key.0.clone(),
            info: SourceInfo { frames: FrameCount(0), channels, sample_rate: rate },
            data: Vec::new(),
        }))
    }
}
```

In `lib.rs` add `mod prepare_source;` and
`pub use prepare_source::{cache_key, PrepareError, PrepareSource, PreparedSource};`.

- [ ] **Step 4: Run to verify the use-case tests pass**

Run: `cargo test -p infamous-application`
Expected: PASS (the 7 new tests plus the earlier ones).

- [ ] **Step 5: Create the adapter crate and write its failing tests**

Root `Cargo.toml`: add `"crates/adapters/audio-files"` to `members` and
`infamous-adapter-audio-files = { path = "crates/adapters/audio-files" }`,
`symphonia = { version = "0.5", default-features = false, features = ["all"] }`,
`rubato = "0.16"`, `blake3 = "1"`, `hound = "3"` to `[workspace.dependencies]` (resolve each to
its newest `major.minor` per the Global Constraints).

`crates/adapters/audio-files/Cargo.toml`:

```toml
[package]
name = "infamous-adapter-audio-files"
description = "Audio file adapter: symphonia decoding, rubato resampling and the f32 cache format."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
infamous-application.workspace = true
infamous-domain.workspace = true
infamous-units.workspace = true
symphonia.workspace = true
rubato.workspace = true
blake3.workspace = true

[dev-dependencies]
hound.workspace = true
tempfile.workspace = true

[lints]
workspace = true
```

`src/lib.rs`:

```rust
//! Audio file adapter: decoding (symphonia), resampling (rubato), the f32 source cache and the
//! positioned reader the engine streams from.

mod cache;
mod decode;
mod resample;

pub use cache::FileSourceCache;
pub use decode::SymphoniaDecoder;
pub use resample::RubatoFactory;
```

Tests, each at the bottom of its file:

`cache.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn key(name: &str) -> CacheKey {
        CacheKey(format!("{name}-48000-d1-r1"))
    }

    fn write_entry(cache: &FileSourceCache, k: &CacheKey, channels: Channels, samples: &[f32]) {
        let mut w = cache.begin(k, channels, SampleRate(48_000)).unwrap();
        w.write(samples).unwrap();
        w.commit().unwrap();
    }

    #[test]
    fn written_entries_can_be_looked_up_and_read_by_position() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let k = key("a");
        let samples: Vec<f32> = (0..20).map(|i| i as f32 / 10.0).collect();
        write_entry(&cache, &k, Channels::Stereo, &samples);

        let info = cache.lookup(&k).unwrap().unwrap();
        assert_eq!((info.frames.0, info.channels, info.sample_rate), (10, Channels::Stereo, SampleRate(48_000)));

        let mut reader = cache.open(&k).unwrap();
        let mut out = vec![0.0_f32; 8];
        assert_eq!(reader.read(FrameCount(3), &mut out).unwrap(), 4);
        assert_eq!(out, samples[6..14]);
        // A read that crosses the end returns the frames that exist; beyond the end returns 0.
        assert_eq!(reader.read(FrameCount(8), &mut out).unwrap(), 2);
        assert_eq!(&out[..4], &samples[16..20]);
        assert_eq!(reader.read(FrameCount(10), &mut out).unwrap(), 0);
        assert_eq!(reader.read(FrameCount(99), &mut out).unwrap(), 0);
    }

    #[test]
    fn dropping_a_writer_leaves_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let k = key("gone");
        {
            let mut w = cache.begin(&k, Channels::Mono, SampleRate(48_000)).unwrap();
            w.write(&[0.1, 0.2]).unwrap();
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        assert_eq!(cache.lookup(&k).unwrap(), None);
    }

    #[test]
    fn truncated_cache_file_is_an_error_or_short_read() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let k = key("cut");
        write_entry(&cache, &k, Channels::Mono, &[0.5; 100]);
        let path = dir.path().join(format!("{}.f32", k.0));
        let len = fs::metadata(&path).unwrap().len();
        fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(len - 40).unwrap();
        assert_eq!(cache.lookup(&k).unwrap(), None);
        assert!(cache.open(&k).is_err());
    }

    #[test]
    fn foreign_files_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let k = key("foreign");
        fs::write(dir.path().join(format!("{}.f32", k.0)), vec![7_u8; 200]).unwrap();
        assert_eq!(cache.lookup(&k).unwrap(), None);
        assert!(cache.open(&k).is_err());
        assert!(cache.open(&key("missing")).is_err());
    }

    #[test]
    fn fingerprints_follow_the_content_not_the_name() {
        let dir = tempfile::tempdir().unwrap();
        let cache = FileSourceCache::new(dir.path());
        let (a, b, c) = (dir.path().join("a.bin"), dir.path().join("b.bin"), dir.path().join("c.bin"));
        fs::write(&a, b"same bytes").unwrap();
        fs::write(&b, b"same bytes").unwrap();
        fs::write(&c, b"other bytes").unwrap();
        assert_eq!(cache.fingerprint(&a).unwrap(), cache.fingerprint(&b).unwrap());
        assert_ne!(cache.fingerprint(&a).unwrap(), cache.fingerprint(&c).unwrap());
    }
}
```

`decode.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn write_wav(path: &Path, channels: u16, rate: u32, frames: usize) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for n in 0..frames {
            for c in 0..channels {
                w.write_sample((((n + usize::from(c)) % 100) as i16) * 100).unwrap();
            }
        }
        w.finalize().unwrap();
    }

    fn decode_all(path: &Path) -> (DecodedInfo, Vec<f32>) {
        let mut stream = SymphoniaDecoder.open(path).unwrap();
        let info = stream.info();
        let mut all = Vec::new();
        while stream.next_chunk(&mut all).unwrap() {}
        (info, all)
    }

    #[test]
    fn decodes_a_stereo_wav() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.wav");
        write_wav(&p, 2, 8_000, 500);
        let (info, samples) = decode_all(&p);
        assert_eq!((info.sample_rate, info.channels), (SampleRate(8_000), Channels::Stereo));
        assert_eq!(samples.len(), 1_000);
        assert!((samples[2] - (1.0 * 100.0 / 32_768.0)).abs() < 1e-6);
    }

    #[test]
    fn decodes_a_mono_wav() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("m.wav");
        write_wav(&p, 1, 44_100, 300);
        let (info, samples) = decode_all(&p);
        assert_eq!((info.sample_rate, info.channels), (SampleRate(44_100), Channels::Mono));
        assert_eq!(samples.len(), 300);
    }

    #[test]
    fn more_than_two_channels_is_a_typed_error() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("six.wav");
        write_wav(&p, 6, 48_000, 100);
        let err = SymphoniaDecoder.open(&p).err().unwrap();
        assert!(err.0.contains("unsupported channel layout"), "{}", err.0);
    }

    #[test]
    fn missing_and_garbage_files_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert!(SymphoniaDecoder.open(&dir.path().join("nope.wav")).is_err());
        let junk = dir.path().join("junk.wav");
        std::fs::write(&junk, vec![1_u8; 64]).unwrap();
        assert!(SymphoniaDecoder.open(&junk).is_err());
    }
}
```

`resample.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|n| (2.0 * std::f32::consts::PI * freq * n as f32 / rate as f32).sin() * 0.8)
            .collect()
    }

    fn convert(input: &[f32], from: u32, to: u32, channels: Channels, block: usize) -> Vec<f32> {
        let mut r = RubatoFactory.create(SampleRate(from), SampleRate(to), channels).unwrap();
        let mut out = Vec::new();
        for chunk in input.chunks(block * channels.count()) {
            r.process(chunk, &mut out).unwrap();
        }
        r.finish(&mut out).unwrap();
        out
    }

    #[test]
    fn length_follows_the_rate_ratio_exactly() {
        let out = convert(&sine(440.0, 44_100, 44_100), 44_100, 48_000, Channels::Mono, 1_000);
        assert_eq!(out.len(), 48_000);
        let out = convert(&sine(440.0, 96_000, 9_600), 96_000, 48_000, Channels::Mono, 777);
        assert_eq!(out.len(), 4_800);
    }

    #[test]
    fn frequency_and_level_are_preserved() {
        let out = convert(&sine(1_000.0, 44_100, 44_100), 44_100, 48_000, Channels::Mono, 4_096);
        let crossings = out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((999..=1_001).contains(&crossings), "crossings {crossings}");
        let peak = out[4_000..44_000].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.8).abs() < 0.02, "peak {peak}");
    }

    #[test]
    fn stereo_channels_stay_separate() {
        let left = sine(300.0, 44_100, 22_050);
        let mut interleaved = Vec::new();
        for l in &left {
            interleaved.push(*l);
            interleaved.push(0.0);
        }
        let out = convert(&interleaved, 44_100, 48_000, Channels::Stereo, 2_048);
        assert_eq!(out.len(), 2 * 24_000);
        let right_peak = out.iter().skip(1).step_by(2).fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(right_peak < 1e-4, "right peak {right_peak}");
    }

    #[test]
    fn block_size_of_the_input_does_not_change_the_result() {
        let input = sine(500.0, 44_100, 20_000);
        let a = convert(&input, 44_100, 48_000, Channels::Mono, 512);
        let b = convert(&input, 44_100, 48_000, Channels::Mono, 7_001);
        assert_eq!(a.len(), b.len());
        let max_diff = a.iter().zip(&b).fold(0.0_f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(max_diff < 1e-4, "max diff {max_diff}");
    }
}
```

`tests/prepare.rs` (integration):

```rust
//! The real adapters behind the use case: WAV at 44.1 kHz becomes a 48 kHz cache entry.

use infamous_adapter_audio_files::{FileSourceCache, RubatoFactory, SymphoniaDecoder};
use infamous_application::{CancelToken, PrepareSource, SourceOpener};
use infamous_units::{FrameCount, SampleRate};

#[test]
fn a_wav_file_is_prepared_and_readable_at_the_project_rate() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("tone.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(&wav, spec).unwrap();
    for n in 0..44_100 {
        let v = (2.0 * std::f32::consts::PI * 440.0 * n as f32 / 44_100.0).sin() * 0.5;
        w.write_sample((v * 32_767.0) as i16).unwrap();
    }
    w.finalize().unwrap();

    let cache = FileSourceCache::new(dir.path().join("cache"));
    let factory = RubatoFactory;
    let prepared = PrepareSource::new(&SymphoniaDecoder, &factory, &cache)
        .run(&wav, SampleRate(48_000), &CancelToken::new(), &mut |_| {})
        .unwrap();
    assert!(!prepared.from_cache);
    assert_eq!(prepared.info.frames, FrameCount(48_000));

    let mut reader = cache.open(&prepared.key).unwrap();
    let mut out = vec![0.0_f32; 48_000];
    assert_eq!(reader.read(FrameCount(0), &mut out).unwrap(), 48_000);
    let peak = out[2_000..46_000].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
    assert!((peak - 0.5).abs() < 0.02, "peak {peak}");

    let again = PrepareSource::new(&SymphoniaDecoder, &factory, &cache)
        .run(&wav, SampleRate(48_000), &CancelToken::new(), &mut |_| {})
        .unwrap();
    assert!(again.from_cache);
}
```

- [ ] **Step 6: Run to verify failure**

Run: `cargo test -p infamous-adapter-audio-files`
Expected: FAIL to compile.

- [ ] **Step 7: Implement the adapter**

`cache.rs` (above the tests):

```rust
//! The f32 source cache: file format, writer, positioned reader.

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use infamous_application::{
    CacheWriter, ContentHash, PortError, SourceCache, SourceInfo, SourceOpener, SourceReader,
};
use infamous_domain::{CacheKey, Channels};
use infamous_units::{FrameCount, SampleRate};

const MAGIC: [u8; 4] = *b"IAF1";
const VERSION: u32 = 1;
const HEADER_LEN: u64 = 32;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy)]
struct Header {
    rate: u32,
    channels: u32,
    frames: u64,
    hash: u64,
}

impl Header {
    fn to_bytes(self) -> [u8; 32] {
        let mut b = [0_u8; 32];
        b[0..4].copy_from_slice(&MAGIC);
        b[4..8].copy_from_slice(&VERSION.to_le_bytes());
        b[8..12].copy_from_slice(&self.rate.to_le_bytes());
        b[12..16].copy_from_slice(&self.channels.to_le_bytes());
        b[16..24].copy_from_slice(&self.frames.to_le_bytes());
        b[24..32].copy_from_slice(&self.hash.to_le_bytes());
        b
    }

    fn parse(b: &[u8; 32]) -> Result<Self, String> {
        if b[0..4] != MAGIC {
            return Err("not an infamous-audio cache file".into());
        }
        let version = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        if version != VERSION {
            return Err(format!("unsupported cache format version {version}"));
        }
        let rate = u32::from_le_bytes([b[8], b[9], b[10], b[11]]);
        let channels = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
        if rate == 0 || !(1..=2).contains(&channels) {
            return Err("invalid cache header".into());
        }
        let mut frames = [0_u8; 8];
        frames.copy_from_slice(&b[16..24]);
        let mut hash = [0_u8; 8];
        hash.copy_from_slice(&b[24..32]);
        Ok(Self { rate, channels, frames: u64::from_le_bytes(frames), hash: u64::from_le_bytes(hash) })
    }

    fn info(self) -> Option<SourceInfo> {
        Some(SourceInfo {
            frames: FrameCount(self.frames),
            channels: Channels::from_count(self.channels as usize)?,
            sample_rate: SampleRate(self.rate),
        })
    }
}

fn io_error(context: &str, error: std::io::Error) -> PortError {
    PortError(format!("{context}: {error}"))
}

/// Reads and validates the header, including that the file has exactly the promised length.
fn validated_header(file: &File) -> Result<(Header, SourceInfo), String> {
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let mut bytes = [0_u8; 32];
    file.read_exact_at(&mut bytes, 0).map_err(|e| format!("cannot read the header: {e}"))?;
    let header = Header::parse(&bytes)?;
    let expected = HEADER_LEN + header.frames * u64::from(header.channels) * 4;
    if length != expected {
        return Err(format!("cache file has {length} bytes, expected {expected}"));
    }
    let info = header.info().ok_or("unsupported channel count")?;
    Ok((header, info))
}

fn key_hash(key: &CacheKey) -> u64 {
    let hex = key.0.split('-').next().unwrap_or("");
    u64::from_str_radix(&hex[..hex.len().min(16)], 16).unwrap_or(0)
}

/// The cache directory with its entries `{key}.f32`.
#[derive(Debug, Clone)]
pub struct FileSourceCache {
    directory: PathBuf,
}

impl FileSourceCache {
    /// A cache in `directory` (created on first write).
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self { directory: directory.into() }
    }

    fn path_for(&self, key: &CacheKey) -> PathBuf {
        self.directory.join(format!("{}.f32", key.0))
    }
}

impl SourceCache for FileSourceCache {
    fn fingerprint(&self, path: &Path) -> Result<ContentHash, PortError> {
        let mut file = File::open(path).map_err(|e| io_error(&format!("cannot open {}", path.display()), e))?;
        let mut hasher = blake3::Hasher::new();
        let mut buffer = vec![0_u8; 1 << 20];
        loop {
            let read = file.read(&mut buffer).map_err(|e| io_error("cannot read the file", e))?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok(ContentHash(hasher.finalize().to_hex().as_str()[..32].to_owned()))
    }

    fn lookup(&self, key: &CacheKey) -> Result<Option<SourceInfo>, PortError> {
        let file = match File::open(self.path_for(key)) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_error("cannot open the cache entry", e)),
        };
        // A damaged entry is treated as absent so that it is rebuilt.
        Ok(validated_header(&file).ok().map(|(_, info)| info))
    }

    fn begin(
        &self,
        key: &CacheKey,
        channels: Channels,
        rate: SampleRate,
    ) -> Result<Box<dyn CacheWriter>, PortError> {
        fs::create_dir_all(&self.directory).map_err(|e| io_error("cannot create the cache directory", e))?;
        let target = self.path_for(key);
        let name = target.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let temp = self.directory.join(format!(
            "{name}.tmp-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| io_error("cannot create the cache file", e))?;
        let header = Header { rate: rate.0, channels: channels.count() as u32, frames: 0, hash: key_hash(key) };
        let mut out = BufWriter::new(file);
        out.write_all(&header.to_bytes()).map_err(|e| io_error("cannot write the header", e))?;
        Ok(Box::new(FileCacheWriter { temp, target, out, header, samples: 0, committed: false }))
    }
}

struct FileCacheWriter {
    temp: PathBuf,
    target: PathBuf,
    out: BufWriter<File>,
    header: Header,
    samples: u64,
    committed: bool,
}

impl CacheWriter for FileCacheWriter {
    fn write(&mut self, interleaved: &[f32]) -> Result<(), PortError> {
        for sample in interleaved {
            self.out
                .write_all(&sample.to_le_bytes())
                .map_err(|e| io_error("cannot write the cache file", e))?;
        }
        self.samples += interleaved.len() as u64;
        Ok(())
    }

    fn commit(mut self: Box<Self>) -> Result<SourceInfo, PortError> {
        let channels = u64::from(self.header.channels);
        if self.samples % channels != 0 {
            return Err(PortError("sample count is not a multiple of the channel count".into()));
        }
        let frames = self.samples / channels;
        let header = Header { frames, ..self.header };
        self.out.flush().map_err(|e| io_error("cannot flush the cache file", e))?;
        let file = self.out.get_ref();
        file.write_all_at(&header.to_bytes(), 0).map_err(|e| io_error("cannot finish the header", e))?;
        file.sync_all().map_err(|e| io_error("cannot sync the cache file", e))?;
        fs::rename(&self.temp, &self.target).map_err(|e| io_error("cannot publish the cache file", e))?;
        self.committed = true;
        header.info().ok_or_else(|| PortError("unsupported channel count".into()))
    }
}

impl Drop for FileCacheWriter {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.temp);
        }
    }
}

impl SourceOpener for FileSourceCache {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        let path = self.path_for(key);
        let file = File::open(&path).map_err(|e| io_error(&format!("cannot open {}", path.display()), e))?;
        let (_, info) = validated_header(&file).map_err(PortError)?;
        Ok(Box::new(FileSourceReader { file, info, scratch: Vec::new() }))
    }
}

struct FileSourceReader {
    file: File,
    info: SourceInfo,
    scratch: Vec<u8>,
}

impl SourceReader for FileSourceReader {
    fn info(&self) -> SourceInfo {
        self.info
    }

    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError> {
        let channels = self.info.channels.count();
        let total = self.info.frames.0;
        if start.0 >= total || out.len() < channels {
            return Ok(0);
        }
        let wanted = ((out.len() / channels) as u64).min(total - start.0) as usize;
        self.scratch.resize(wanted * channels * 4, 0);
        let offset = HEADER_LEN + start.0 * channels as u64 * 4;
        let mut read = 0;
        while read < self.scratch.len() {
            match self.file.read_at(&mut self.scratch[read..], offset + read as u64) {
                Ok(0) => break,
                Ok(n) => read += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(io_error("cannot read the cache file", e)),
            }
        }
        let frames = read / (channels * 4);
        for (slot, bytes) in out.iter_mut().zip(self.scratch[..frames * channels * 4].chunks_exact(4)) {
            *slot = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        Ok(frames)
    }
}
```

`decode.rs` (above the tests; this file touches the `symphonia` API, adjust names per the pinned
version if needed):

```rust
//! Decoding with symphonia: WAV, FLAC, MP3, OGG/Vorbis, AAC/M4A, AIFF and more.

use std::fs::File;
use std::path::Path;

use infamous_application::{AudioDecoder, DecodeStream, DecodedInfo, PortError};
use infamous_domain::Channels;
use infamous_units::SampleRate;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// The symphonia-based decoder.
#[derive(Debug, Clone, Copy, Default)]
pub struct SymphoniaDecoder;

struct SymphoniaStream {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    info: DecodedInfo,
}

fn error(context: &str, e: impl std::fmt::Display) -> PortError {
    PortError(format!("{context}: {e}"))
}

impl AudioDecoder for SymphoniaDecoder {
    fn open(&self, path: &Path) -> Result<Box<dyn DecodeStream>, PortError> {
        let file = File::open(path).map_err(|e| error(&format!("cannot open {}", path.display()), e))?;
        let source = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(extension);
        }
        let probed = symphonia::default::get_probe()
            .format(&hint, source, &FormatOptions::default(), &MetadataOptions::default())
            .map_err(|e| error("unsupported or damaged audio file", e))?;
        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| PortError("the file has no audio track".into()))?;
        let rate = track
            .codec_params
            .sample_rate
            .ok_or_else(|| PortError("the file does not state a sample rate".into()))?;
        let count = track
            .codec_params
            .channels
            .map(|c| c.count())
            .ok_or_else(|| PortError("the file does not state its channels".into()))?;
        let channels = Channels::from_count(count)
            .ok_or_else(|| PortError(format!("unsupported channel layout: {count} channels")))?;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| error("unsupported codec", e))?;
        let track_id = track.id;
        Ok(Box::new(SymphoniaStream {
            format,
            decoder,
            track_id,
            info: DecodedInfo { sample_rate: SampleRate(rate), channels },
        }))
    }

    fn version(&self) -> u32 {
        1
    }
}

impl DecodeStream for SymphoniaStream {
    fn info(&self) -> DecodedInfo {
        self.info
    }

    fn next_chunk(&mut self, out: &mut Vec<f32>) -> Result<bool, PortError> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(false);
                }
                Err(SymphoniaError::ResetRequired) => return Ok(false),
                Err(e) => return Err(error("cannot read the audio stream", e)),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
                    buffer.copy_interleaved_ref(decoded);
                    out.extend_from_slice(buffer.samples());
                    return Ok(true);
                }
                // A damaged packet is skipped, as players do.
                Err(SymphoniaError::DecodeError(_)) => continue,
                Err(e) => return Err(error("cannot decode the audio stream", e)),
            }
        }
    }
}
```

`resample.rs` (above the tests; touches the `rubato` API, adjust per the pinned version):

```rust
//! Offline sample-rate conversion with rubato's FFT resampler.

use infamous_application::{PortError, Resampler, ResamplerFactory};
use infamous_domain::Channels;
use infamous_units::SampleRate;
use rubato::{FftFixedIn, Resampler as _};

const CHUNK_FRAMES: usize = 1_024;

/// Creates rubato-based converters.
#[derive(Debug, Clone, Copy, Default)]
pub struct RubatoFactory;

struct RubatoResampler {
    inner: FftFixedIn<f32>,
    channels: usize,
    pending: Vec<Vec<f32>>,
    ratio: f64,
    frames_in: u64,
    frames_out: u64,
    skip: usize,
}

fn error(e: impl std::fmt::Display) -> PortError {
    PortError(format!("resampling failed: {e}"))
}

impl ResamplerFactory for RubatoFactory {
    fn create(
        &self,
        from: SampleRate,
        to: SampleRate,
        channels: Channels,
    ) -> Result<Box<dyn Resampler>, PortError> {
        let inner = FftFixedIn::<f32>::new(from.0 as usize, to.0 as usize, CHUNK_FRAMES, 2, channels.count())
            .map_err(error)?;
        let skip = inner.output_delay();
        Ok(Box::new(RubatoResampler {
            inner,
            channels: channels.count(),
            pending: vec![Vec::new(); channels.count()],
            ratio: f64::from(to.0) / f64::from(from.0),
            frames_in: 0,
            frames_out: 0,
            skip,
        }))
    }

    fn version(&self) -> u32 {
        1
    }
}

impl RubatoResampler {
    fn run_chunks(&mut self, out: &mut Vec<f32>) -> Result<(), PortError> {
        loop {
            let need = self.inner.input_frames_next();
            if self.pending[0].len() < need {
                return Ok(());
            }
            let chunk: Vec<Vec<f32>> = self.pending.iter_mut().map(|p| p.drain(..need).collect()).collect();
            let produced = self.inner.process(&chunk, None).map_err(error)?;
            self.emit(&produced, out);
        }
    }

    fn emit(&mut self, planar: &[Vec<f32>], out: &mut Vec<f32>) {
        let frames = planar.first().map_or(0, Vec::len);
        for i in 0..frames {
            if self.skip > 0 {
                self.skip -= 1;
                continue;
            }
            for channel in planar {
                out.push(channel[i]);
            }
            self.frames_out += 1;
        }
    }
}

impl Resampler for RubatoResampler {
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), PortError> {
        for frame in input.chunks_exact(self.channels) {
            for (c, sample) in frame.iter().enumerate() {
                self.pending[c].push(*sample);
            }
        }
        self.frames_in += (input.len() / self.channels) as u64;
        self.run_chunks(out)
    }

    fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), PortError> {
        let expected = (self.frames_in as f64 * self.ratio).round() as u64;
        // Zero-pad: feed silent chunks until every real frame has come out of the filter.
        while self.frames_out < expected {
            let need = self.inner.input_frames_next();
            for p in &mut self.pending {
                p.resize(need.max(p.len()), 0.0);
            }
            self.run_chunks(out)?;
        }
        let extra = (self.frames_out - expected) as usize;
        out.truncate(out.len() - extra * self.channels);
        self.frames_out = expected;
        Ok(())
    }
}
```

- [ ] **Step 8: Run to verify everything passes**

Run: `cargo test -p infamous-adapter-audio-files && cargo test --workspace --all-features`
Expected: PASS. If `block_size_of_the_input_does_not_change_the_result` fails because rubato's
chunking makes tiny differences larger than `1e-4`, report the measured maximum difference; do
not silently widen the tolerance.

- [ ] **Step 9: Lint, licence check and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check && cargo deny check`
Expected: clean. `symphonia` is MPL-2.0: allowed since the user's decision (unmodified
dependency); any other new licence that is not on the allow list must be reported, not added.

```bash
git add Cargo.toml Cargo.lock crates/application crates/adapters/audio-files
git commit -m "feat(audio-files): add source preparation, f32 cache, symphonia decoder and rubato resampler"
```

---

### Task 7: Engine core — chains, voices, master and offline render

**Files:**
- Create: `crates/adapters/engine/Cargo.toml`, `src/lib.rs`, `src/planar.rs`, `src/registry.rs`,
  `src/chain.rs`, `src/input.rs`, `src/voice.rs`, `src/core.rs`, `src/compile.rs`,
  `src/memory.rs`, `src/render.rs`, `src/testing.rs`, `tests/golden.rs`
- Modify: root `Cargo.toml` (member, `rtrb`, `assert_no_alloc`)

**Interfaces:**
- Consumes: Tasks 2–5 (`dsp`, `domain`, ports).
- Produces (`infamous_adapter_engine`):
  - `EffectRegistry::new()`, `with_builtin()` (kinds `"gain"` param `db`; `"lowpass"` params `hz`,
    `q`), `register(kind, EffectBuilder)`; `EffectBuilder = Box<dyn Fn(&BTreeMap<String, f32>, SampleRate) -> Result<Box<dyn AudioEffect>, String> + Send + Sync>`;
    `CompileError::{UnknownEffect, EffectFailed, Source, ChannelMismatch, Invalid}`.
  - `MemorySourceOpener::new()`, `insert(CacheKey, Channels, SampleRate, Vec<f32>)` (interleaved).
  - `OfflineEngine::new(EffectRegistry, Arc<dyn SourceOpener>)` implementing `OfflineRenderer`.
  - crate-internal: `Planar`, `ChainRuntime`, `StemInput` (+ `DirectInput`), `Voice`,
    `RealtimeCore`, `MasterRuntime`, `CompileContext`, `build_voices`, `build_master`, with the
    signatures in the code below (Task 8 and 9 build on them).

- [ ] **Step 1: Crate skeleton and shared test helpers**

Root `Cargo.toml`: add `"crates/adapters/engine"` to `members`;
`infamous-adapter-engine = { path = "crates/adapters/engine" }`, `rtrb = "0.3"`,
`assert_no_alloc = "1"` to `[workspace.dependencies]` (resolve per the Global Constraints).

`crates/adapters/engine/Cargo.toml`:

```toml
[package]
name = "infamous-adapter-engine"
description = "Real-time audio engine: graph, voices, transport, prefetch and the device backend."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
infamous-application.workspace = true
infamous-domain.workspace = true
infamous-dsp.workspace = true
infamous-units.workspace = true
rtrb.workspace = true
thiserror.workspace = true
tracing.workspace = true

[dev-dependencies]
assert_no_alloc.workspace = true
hound.workspace = true
serde_json.workspace = true
tempfile.workspace = true

[lints]
workspace = true
```

`src/lib.rs`:

```rust
//! Real-time audio engine adapter.
//!
//! The real-time core (`core`, `voice`, `chain`) never allocates, locks, logs or does I/O inside
//! `process_block`; sources are read by worker threads (`prefetch`, Task 8) or directly for
//! offline renders (`render`).

// Some internals are only used by the live engine of Tasks 8–10; Task 10 removes this allowance.
#![allow(dead_code)]

mod chain;
mod compile;
mod core;
mod input;
mod memory;
mod planar;
mod registry;
mod render;
mod voice;

#[cfg(test)]
mod testing;

pub use memory::MemorySourceOpener;
pub use registry::{CompileError, EffectBuilder, EffectRegistry};
pub use render::OfflineEngine;
```

`src/testing.rs`:

```rust
//! Helpers shared by the unit tests of this crate.

use std::sync::Arc;

use infamous_application::{CancelToken, OfflineRenderer, RenderRequest, RenderSink, PortError};
use infamous_domain::{BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap};
use infamous_units::{FrameCount, SampleRate};

use crate::{EffectRegistry, MemorySourceOpener, OfflineEngine};

/// One allocator for the whole unit-test binary: `assert_no_alloc` blocks (the real-time
/// tests) abort when they allocate; everywhere else it behaves like the system allocator.
#[global_allocator]
pub static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

pub const RATE: SampleRate = SampleRate(48_000);

pub fn stem(id: u32, key: &str, channels: Channels, frames: u64) -> StemSpec {
    StemSpec {
        id: StemId(id),
        name: format!("stem {id}"),
        source: CacheKey(key.to_owned()),
        channels,
        frames: FrameCount(frames),
        output: BusId::Master,
        mix: StemMix::default(),
        input_slots: vec![],
        insert_slots: vec![],
        time_map: TimeMap::identity(),
    }
}

pub fn graph(stems: Vec<StemSpec>) -> GraphSpec {
    let mut g = GraphSpec::new(RATE);
    g.stems = stems;
    g
}

pub fn sine(freq: f32, amp: f32, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|n| amp * (2.0 * std::f32::consts::PI * freq * n as f32 / RATE.0 as f32).sin())
        .collect()
}

/// `value(n) = n * 1e-6`: every frame is identifiable from its sample value.
pub fn ramp_signal(frames: usize) -> Vec<f32> {
    (0..frames).map(|n| n as f32 * 1e-6).collect()
}

pub fn opener(sources: Vec<(&str, Channels, Vec<f32>)>) -> MemorySourceOpener {
    let mut o = MemorySourceOpener::new();
    for (key, channels, data) in sources {
        o.insert(CacheKey(key.to_owned()), channels, RATE, data);
    }
    o
}

struct VecSink(Vec<f32>);

impl RenderSink for VecSink {
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError> {
        self.0.extend_from_slice(interleaved_stereo);
        Ok(())
    }
}

/// Renders the whole graph offline and returns interleaved stereo.
pub fn render_all(spec: &GraphSpec, opener: MemorySourceOpener, block: u32) -> Vec<f32> {
    let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(opener));
    let mut sink = VecSink(Vec::new());
    let request = RenderRequest { spec, start: FrameCount(0), end: spec.length(), block_frames: block };
    engine.render(&request, &mut sink, &CancelToken::new(), &mut |_| {}).unwrap();
    sink.0
}
```

- [ ] **Step 2: Write the failing tests**

`src/render.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use crate::testing::*;
    use infamous_domain::{Channels, EffectKind, EffectSlot, SlotId};
    use infamous_units::Db;
    use std::collections::BTreeMap;

    fn lowpass_slot(id: u32) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind("lowpass".into()),
            bypassed: false,
            params: BTreeMap::from([("hz".to_owned(), 2_000.0), ("q".to_owned(), 0.7)]),
        }
    }

    fn gain_slot(id: u32, db: f32) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind("gain".into()),
            bypassed: false,
            params: BTreeMap::from([("db".to_owned(), db)]),
        }
    }

    #[test]
    fn a_centred_mono_stem_renders_to_both_channels_unchanged() {
        let x = sine(440.0, 0.5, 4_800);
        let spec = graph(vec![stem(1, "a", Channels::Mono, 4_800)]);
        let out = render_all(&spec, opener(vec![("a", Channels::Mono, x.clone())]), 256);
        assert_eq!(out.len(), 2 * 4_800);
        for (n, v) in x.iter().enumerate() {
            assert_eq!(out[2 * n], *v);
            assert_eq!(out[2 * n + 1], *v);
        }
    }

    #[test]
    fn mono_pan_uses_the_equal_power_law_with_compensation() {
        let x = vec![0.5_f32; 1_000];
        let mut s = stem(1, "a", Channels::Mono, 1_000);
        s.mix.pan = -1.0;
        let out = render_all(&graph(vec![s]), opener(vec![("a", Channels::Mono, x)]), 256);
        // pan -1: left gain cos(0)*sqrt2, right gain sin(0)*sqrt2.
        assert!((out[2_000 - 2] - 0.5 * std::f32::consts::SQRT_2).abs() < 1e-6);
        assert!(out[2_000 - 1].abs() < 1e-6);
    }

    #[test]
    fn stereo_balance_passes_the_centre_through_bit_exactly() {
        let l = sine(300.0, 0.4, 2_000);
        let r = sine(500.0, 0.3, 2_000);
        let inter: Vec<f32> = l.iter().zip(&r).flat_map(|(a, b)| [*a, *b]).collect();
        let spec = graph(vec![stem(1, "a", Channels::Stereo, 2_000)]);
        let out = render_all(&spec, opener(vec![("a", Channels::Stereo, inter.clone())]), 128);
        assert_eq!(out, inter);
    }

    #[test]
    fn trim_fader_and_polarity_apply_in_order() {
        let x = vec![0.8_f32; 500];
        let mut s = stem(1, "a", Channels::Mono, 500);
        s.mix.trim = Db(-6.0206);
        s.mix.fader = Db(-6.0206);
        s.mix.polarity_inverted = true;
        let out = render_all(&graph(vec![s]), opener(vec![("a", Channels::Mono, x)]), 256);
        assert!((out[2 * 499] + 0.2).abs() < 1e-3);
    }

    #[test]
    fn solo_overrides_mute_and_silences_the_others() {
        let a = vec![0.25_f32; 100];
        let b = vec![0.5_f32; 100];
        let mut sa = stem(1, "a", Channels::Mono, 100);
        sa.mix.mute = true;
        sa.mix.solo = true;
        let sb = stem(2, "b", Channels::Mono, 100);
        let spec = graph(vec![sa, sb]);
        let out = render_all(
            &spec,
            opener(vec![("a", Channels::Mono, a), ("b", Channels::Mono, b)]),
            64,
        );
        assert!((out[2 * 99] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn input_slots_and_inserts_run_in_order() {
        let x = vec![1.0_f32; 4_800];
        let mut s = stem(1, "a", Channels::Mono, 4_800);
        s.input_slots = vec![gain_slot(1, -6.0206)];
        s.insert_slots = vec![gain_slot(2, -6.0206)];
        let out = render_all(&graph(vec![s]), opener(vec![("a", Channels::Mono, x)]), 256);
        assert!((out[2 * 4_799] - 0.25).abs() < 1e-3);
    }

    #[test]
    fn a_stem_that_ends_early_plays_silence_afterwards() {
        let short = vec![0.5_f32; 100];
        let long = vec![0.25_f32; 400];
        let spec = graph(vec![stem(1, "s", Channels::Mono, 100), stem(2, "l", Channels::Mono, 400)]);
        let out = render_all(
            &spec,
            opener(vec![("s", Channels::Mono, short), ("l", Channels::Mono, long)]),
            64,
        );
        assert_eq!(out.len(), 2 * 400);
        assert!((out[2 * 50] - 0.75).abs() < 1e-6);
        assert!((out[2 * 300] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn output_is_identical_for_any_block_size() {
        let a = sine(220.0, 0.4, 20_000);
        let b = sine(330.0, 0.3, 20_000);
        let mut sa = stem(1, "a", Channels::Mono, 20_000);
        sa.mix.pan = -0.6;
        sa.input_slots = vec![gain_slot(1, -3.0)];
        sa.insert_slots = vec![lowpass_slot(2)];
        let mut sb = stem(2, "b", Channels::Mono, 20_000);
        sb.mix.pan = 0.35;
        let mut spec = graph(vec![sa, sb]);
        spec.master.slots = vec![lowpass_slot(3)];
        let render = |block: u32| {
            render_all(
                &spec,
                opener(vec![("a", Channels::Mono, a.clone()), ("b", Channels::Mono, b.clone())]),
                block,
            )
        };
        let reference = render(64);
        for block in [128, 256, 1_000, 4_096] {
            assert_eq!(reference, render(block), "block size {block}");
        }
    }

    #[test]
    fn silent_sources_render_exact_zeros() {
        let spec = graph(vec![stem(1, "a", Channels::Stereo, 3_000)]);
        let out = render_all(&spec, opener(vec![("a", Channels::Stereo, vec![0.0; 6_000])]), 256);
        assert!(out.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn unknown_effects_and_mismatched_sources_are_compile_errors() {
        use crate::{EffectRegistry, OfflineEngine};
        use infamous_application::{CancelToken, OfflineRenderer, RenderRequest, RenderSink};
        use infamous_units::FrameCount;
        use std::sync::Arc;

        struct Null;
        impl RenderSink for Null {
            fn write(&mut self, _: &[f32]) -> Result<(), infamous_application::PortError> {
                Ok(())
            }
        }
        let mut s = stem(1, "a", Channels::Mono, 100);
        s.insert_slots = vec![EffectSlot {
            id: SlotId(1),
            kind: EffectKind("nope".into()),
            bypassed: false,
            params: BTreeMap::new(),
        }];
        let spec = graph(vec![s]);
        let engine = OfflineEngine::new(
            EffectRegistry::with_builtin(),
            Arc::new(opener(vec![("a", Channels::Mono, vec![0.0; 100])])),
        );
        let request = RenderRequest { spec: &spec, start: FrameCount(0), end: FrameCount(100), block_frames: 64 };
        let err = engine.render(&request, &mut Null, &CancelToken::new(), &mut |_| {}).unwrap_err();
        assert!(err.0.contains("nope"), "{}", err.0);

        // The spec says stereo, the prepared source is mono.
        let spec = graph(vec![stem(1, "a", Channels::Stereo, 100)]);
        let request = RenderRequest { spec: &spec, start: FrameCount(0), end: FrameCount(100), block_frames: 64 };
        let engine = OfflineEngine::new(
            EffectRegistry::with_builtin(),
            Arc::new(opener(vec![("a", Channels::Mono, vec![0.0; 100])])),
        );
        assert!(engine.render(&request, &mut Null, &CancelToken::new(), &mut |_| {}).is_err());
    }
}
```

`src/chain.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_dsp::{AudioEffect, ChannelSupport};
    use infamous_domain::{EffectKind, SlotId};
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct Latent(u32, infamous_dsp::DelayLine);
    impl AudioEffect for Latent {
        fn channel_support(&self) -> ChannelSupport {
            ChannelSupport::Either
        }
        fn latency(&self) -> u32 {
            self.0
        }
        fn reset(&mut self) {
            self.1.reset();
        }
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            for c in channels.iter_mut() {
                self.1.process(c);
            }
        }
    }

    struct Negate;
    impl AudioEffect for Negate {
        fn channel_support(&self) -> ChannelSupport {
            ChannelSupport::StereoOnly
        }
        fn reset(&mut self) {}
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            // Right becomes the inverted left: obviously stereo.
            let (l, r) = channels.split_at_mut(1);
            for (a, b) in l[0].iter().zip(r[0].iter_mut()) {
                *b = -*a;
            }
        }
    }

    struct MonoCounter(Arc<AtomicUsize>);
    impl AudioEffect for MonoCounter {
        fn channel_support(&self) -> ChannelSupport {
            ChannelSupport::MonoOnly
        }
        fn reset(&mut self) {}
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            assert_eq!(channels.len(), 1);
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn slot(id: u32, kind: &str) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind(kind.into()),
            bypassed: false,
            params: BTreeMap::new(),
        }
    }

    fn registry(counter: Arc<AtomicUsize>) -> EffectRegistry {
        let mut r = EffectRegistry::with_builtin();
        r.register("latent10", Box::new(|_, _| Ok(Box::new(Latent(10, infamous_dsp::DelayLine::new(10))))));
        r.register("negate", Box::new(|_, _| Ok(Box::new(Negate))));
        r.register("monocount", Box::new(move |_, _| Ok(Box::new(MonoCounter(Arc::clone(&counter))))));
        r
    }

    const RATE: SampleRate = SampleRate(48_000);

    #[test]
    fn latency_adds_up_and_pdc_delays_the_signal() {
        let reg = registry(Arc::default());
        let slots = [slot(1, "latent10"), slot(2, "latent10")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let mut chain = ChainRuntime::build(&refs, 1, &reg, RATE).unwrap();
        assert_eq!(chain.latency(), 20);
        chain.set_pdc(5);
        assert_eq!(chain.total_latency(), 25);
        let mut buf = Planar::new(64);
        buf.pair(64).0[0] = 1.0;
        chain.process(&mut buf, 64);
        let (l, _) = buf.pair(64);
        assert_eq!(l.iter().position(|v| *v == 1.0), Some(25));
    }

    #[test]
    fn stereo_only_effects_widen_a_mono_chain() {
        let reg = registry(Arc::default());
        let slots = [slot(1, "negate")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let mut chain = ChainRuntime::build(&refs, 1, &reg, RATE).unwrap();
        assert_eq!(chain.out_channels(), 2);
        let mut buf = Planar::new(8);
        buf.pair(8).0.fill(0.5);
        chain.process(&mut buf, 8);
        let (l, r) = buf.pair(8);
        assert_eq!((l[3], r[3]), (0.5, -0.5));
    }

    #[test]
    fn mono_only_effects_run_once_per_channel_on_stereo() {
        let counter = Arc::new(AtomicUsize::new(0));
        let reg = registry(Arc::clone(&counter));
        let slots = [slot(1, "monocount")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let mut chain = ChainRuntime::build(&refs, 2, &reg, RATE).unwrap();
        let mut buf = Planar::new(16);
        chain.process(&mut buf, 16);
        assert_eq!(counter.load(Ordering::Relaxed), 2);
        assert_eq!(chain.out_channels(), 2);
    }

    #[test]
    fn bypassed_slots_are_skipped_and_unknown_kinds_fail() {
        let reg = registry(Arc::default());
        let mut bypassed = slot(1, "latent10");
        bypassed.bypassed = true;
        let slots = [bypassed];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let chain = ChainRuntime::build(&refs, 1, &reg, RATE).unwrap();
        assert_eq!(chain.latency(), 0);

        let slots = [slot(2, "missing")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        assert!(matches!(
            ChainRuntime::build(&refs, 1, &reg, RATE),
            Err(CompileError::UnknownEffect(kind)) if kind == "missing"
        ));
    }
}
```

`src/core.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use crate::testing::*;
    use assert_no_alloc::assert_no_alloc;
    use infamous_domain::Channels;

    #[test]
    fn process_block_never_allocates() {
        use crate::compile::{CompileContext, build_master, build_voices};
        use crate::core::RealtimeCore;
        use crate::input::DirectInput;
        use crate::EffectRegistry;
        use infamous_application::SourceOpener;

        let mut spec = graph(vec![stem(1, "a", Channels::Mono, 20_000), stem(2, "b", Channels::Stereo, 20_000)]);
        spec.master.safety_limiter = true;
        let o = opener(vec![
            ("a", Channels::Mono, sine(220.0, 0.3, 20_000)),
            ("b", Channels::Stereo, sine(330.0, 0.3, 40_000)),
        ]);
        let registry = EffectRegistry::with_builtin();
        let ctx = CompileContext { registry: &registry, max_block: 512, ramp_frames: 240 };
        let voices = build_voices(&spec, &ctx, &mut |s| {
            let reader = o.open(&s.source).map_err(|e| crate::CompileError::Source { stem: s.id, message: e.0 })?;
            Ok(Box::new(DirectInput::new(reader)))
        })
        .unwrap();
        let master = build_master(&spec, &ctx, true).unwrap();
        let mut core = RealtimeCore::new(voices, master, 512);
        let mut out = vec![0.0_f32; 2 * 256];
        assert_no_alloc(|| {
            for _ in 0..20 {
                core.process_block(&mut out, 256);
            }
        });
        assert!(out.iter().any(|v| *v != 0.0));
    }
}
```

`tests/golden.rs`:

```rust
//! The engine's pan law against the reference renders captured from v0.11.0.

use std::path::PathBuf;
use std::sync::Arc;

use infamous_adapter_engine::{EffectRegistry, MemorySourceOpener, OfflineEngine};
use infamous_application::{CancelToken, OfflineRenderer, PortError, RenderRequest, RenderSink};
use infamous_domain::{
    BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap,
};
use infamous_units::{FrameCount, SampleRate};

struct VecSink(Vec<f32>);

impl RenderSink for VecSink {
    fn write(&mut self, block: &[f32]) -> Result<(), PortError> {
        self.0.extend_from_slice(block);
        Ok(())
    }
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn read_wav(name: &str) -> (u16, Vec<f32>) {
    let mut reader = hound::WavReader::open(golden_dir().join(name)).unwrap();
    let spec = reader.spec();
    let samples: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
    (spec.channels, samples)
}

/// Renders the case's stems with the engine and compares with `{case}_mix.wav`.
fn check_case(case: &str) {
    let meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(golden_dir().join("cases.json")).unwrap()).unwrap();
    let case_meta = &meta[case];
    let rate = SampleRate(case_meta["rate"].as_u64().unwrap() as u32);
    let mut spec = GraphSpec::new(rate);
    spec.mono_pan_compensation = case_meta["compensate"].as_bool().unwrap();
    let mut opener = MemorySourceOpener::new();
    for (k, stem) in case_meta["stems"].as_array().unwrap().iter().enumerate() {
        let (channels, samples) = read_wav(&format!("{case}_stem{k}.wav"));
        let layout = Channels::from_count(usize::from(channels)).unwrap();
        let key = CacheKey(format!("{case}-{k}"));
        let frames = (samples.len() / layout.count()) as u64;
        opener.insert(key.clone(), layout, rate, samples);
        spec.stems.push(StemSpec {
            id: StemId(k as u32),
            name: format!("stem {k}"),
            source: key,
            channels: layout,
            frames: FrameCount(frames),
            output: BusId::Master,
            mix: StemMix { pan: stem["pan"].as_f64().unwrap() as f32, ..StemMix::default() },
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        });
    }
    let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(opener));
    let mut sink = VecSink(Vec::new());
    let request = RenderRequest { spec: &spec, start: FrameCount(0), end: spec.length(), block_frames: 256 };
    engine.render(&request, &mut sink, &CancelToken::new(), &mut |_| {}).unwrap();

    let (channels, expected) = read_wav(&format!("{case}_mix.wav"));
    assert_eq!(channels, 2);
    assert_eq!(sink.0.len(), expected.len(), "{case}: length");
    let max_diff = sink.0.iter().zip(&expected).fold(0.0_f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(max_diff < 1e-5, "{case}: max difference {max_diff}");
}

#[test]
fn mono_pan_matches_v0_11_0() {
    check_case("mono_pan");
}

#[test]
fn stereo_balance_matches_v0_11_0() {
    check_case("stereo_balance");
}

#[test]
fn mixed_layouts_match_v0_11_0() {
    check_case("loudness");
    check_case("loudness_clamped");
}
```

- [ ] **Step 3: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile (modules not implemented).

- [ ] **Step 4: Implement the building blocks**

`src/planar.rs`:

```rust
//! Planar stereo scratch buffers sized once for the maximum block.

/// Two preallocated channel buffers.
#[derive(Debug, Clone)]
pub(crate) struct Planar {
    data: [Vec<f32>; 2],
}

impl Planar {
    pub fn new(max_frames: usize) -> Self {
        Self { data: [vec![0.0; max_frames], vec![0.0; max_frames]] }
    }

    /// Both channels, limited to `frames`.
    pub fn pair(&mut self, frames: usize) -> (&mut [f32], &mut [f32]) {
        let [left, right] = &mut self.data;
        (&mut left[..frames], &mut right[..frames])
    }

    pub fn clear(&mut self, frames: usize) {
        let (l, r) = self.pair(frames);
        l.fill(0.0);
        r.fill(0.0);
    }
}
```

`src/registry.rs`:

```rust
//! Maps effect kinds to constructors.

use std::collections::{BTreeMap, HashMap};

use infamous_domain::{EffectSlot, GraphError, StemId};
use infamous_dsp::{AudioEffect, GainEffect, LowPass};
use infamous_units::{Db, Hz, SampleRate};

/// Builds an effect from its slot parameters.
pub type EffectBuilder = Box<
    dyn Fn(&BTreeMap<String, f32>, SampleRate) -> Result<Box<dyn AudioEffect>, String> + Send + Sync,
>;

/// Why a graph could not be turned into a runnable schedule.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompileError {
    /// No builder registered for this effect kind.
    #[error("unknown effect kind {0:?}")]
    UnknownEffect(String),
    /// A builder rejected its parameters.
    #[error("effect {kind:?} could not be created: {message}")]
    EffectFailed {
        /// Effect kind.
        kind: String,
        /// Builder message.
        message: String,
    },
    /// A source could not be opened or does not match the stem.
    #[error("stem {stem:?}: {message}")]
    Source {
        /// The stem.
        stem: StemId,
        /// What is wrong.
        message: String,
    },
    /// The graph itself is invalid.
    #[error("invalid graph")]
    Invalid(#[from] GraphError),
}

/// The effects the engine can instantiate.
#[derive(Default)]
pub struct EffectRegistry {
    builders: HashMap<String, EffectBuilder>,
}

impl EffectRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry with the built-in `gain` (`db`) and `lowpass` (`hz`, `q`) effects.
    pub fn with_builtin() -> Self {
        let mut registry = Self::new();
        registry.register(
            "gain",
            Box::new(|params, _| {
                let db = params.get("db").copied().unwrap_or(0.0);
                Ok(Box::new(GainEffect::new(Db(db))) as Box<dyn AudioEffect>)
            }),
        );
        registry.register(
            "lowpass",
            Box::new(|params, rate| {
                let hz = params.get("hz").copied().unwrap_or(1_000.0);
                let q = params.get("q").copied().unwrap_or(0.707);
                if hz <= 0.0 || hz >= rate.0 as f32 / 2.0 || q <= 0.0 {
                    return Err("cutoff or q out of range".to_owned());
                }
                Ok(Box::new(LowPass::new(Hz(hz), q, rate)) as Box<dyn AudioEffect>)
            }),
        );
        registry
    }

    /// Registers (or replaces) a builder.
    pub fn register(&mut self, kind: impl Into<String>, builder: EffectBuilder) {
        self.builders.insert(kind.into(), builder);
    }

    pub(crate) fn create(
        &self,
        slot: &EffectSlot,
        rate: SampleRate,
    ) -> Result<Box<dyn AudioEffect>, CompileError> {
        let builder = self
            .builders
            .get(&slot.kind.0)
            .ok_or_else(|| CompileError::UnknownEffect(slot.kind.0.clone()))?;
        builder(&slot.params, rate).map_err(|message| CompileError::EffectFailed {
            kind: slot.kind.0.clone(),
            message,
        })
    }
}
```

`src/chain.rs` (above its tests):

```rust
//! A compiled effect chain with channel handling and latency compensation.

use infamous_domain::EffectSlot;
use infamous_dsp::{AudioEffect, ChannelSupport, DelayLine};
use infamous_units::SampleRate;

use crate::planar::Planar;
use crate::registry::{CompileError, EffectRegistry};

struct Stage {
    copies: Vec<Box<dyn AudioEffect>>,
    widen_before: bool,
    channels: usize,
}

/// The effects of one chain, ready to run on the audio thread.
pub(crate) struct ChainRuntime {
    stages: Vec<Stage>,
    out_channels: usize,
    latency: u32,
    delay: Vec<DelayLine>,
}

impl ChainRuntime {
    /// Instantiates the non-bypassed slots for a signal with `in_channels` channels.
    pub fn build(
        slots: &[&EffectSlot],
        in_channels: usize,
        registry: &EffectRegistry,
        rate: SampleRate,
    ) -> Result<Self, CompileError> {
        let mut channels = in_channels;
        let mut latency = 0;
        let mut stages = Vec::new();
        for slot in slots.iter().filter(|s| !s.bypassed) {
            let first = registry.create(slot, rate)?;
            let support = first.channel_support();
            latency += first.latency();
            let (copies, widen_before) = match support {
                ChannelSupport::Either => (vec![first], false),
                ChannelSupport::StereoOnly => {
                    let widen = channels == 1;
                    channels = 2;
                    (vec![first], widen)
                }
                ChannelSupport::MonoOnly if channels == 1 => (vec![first], false),
                ChannelSupport::MonoOnly => (vec![first, registry.create(slot, rate)?], false),
            };
            stages.push(Stage { copies, widen_before, channels });
        }
        Ok(Self { stages, out_channels: channels, latency, delay: Vec::new() })
    }

    /// Adds a fixed delay after the chain so that stems with less latency stay aligned.
    pub fn set_pdc(&mut self, frames: u32) {
        self.delay = if frames == 0 {
            Vec::new()
        } else {
            (0..self.out_channels).map(|_| DelayLine::new(frames as usize)).collect()
        };
    }

    /// Latency of the effects.
    pub fn latency(&self) -> u32 {
        self.latency
    }

    /// Effects latency plus compensation delay.
    pub fn total_latency(&self) -> u32 {
        self.latency + self.delay.first().map_or(0, |d| d.delay() as u32)
    }

    /// Channel count after the chain.
    pub fn out_channels(&self) -> usize {
        self.out_channels
    }

    /// Clears the state of every effect and delay.
    pub fn reset(&mut self) {
        for stage in &mut self.stages {
            for effect in &mut stage.copies {
                effect.reset();
            }
        }
        for line in &mut self.delay {
            line.reset();
        }
    }

    /// Runs the chain in place on the first `frames` frames of `buf`.
    pub fn process(&mut self, buf: &mut Planar, frames: usize) {
        for stage in &mut self.stages {
            let (a, b) = buf.pair(frames);
            if stage.widen_before {
                b.copy_from_slice(a);
            }
            match stage.copies.as_mut_slice() {
                [one] if stage.channels == 2 => one.process(&mut [&mut *a, &mut *b]),
                [one] => one.process(&mut [&mut *a]),
                [first, second] => {
                    first.process(&mut [&mut *a]);
                    second.process(&mut [&mut *b]);
                }
                _ => {}
            }
        }
        if !self.delay.is_empty() {
            let (a, b) = buf.pair(frames);
            self.delay[0].process(a);
            if self.out_channels == 2 {
                self.delay[1].process(b);
            }
        }
    }
}
```

`src/input.rs`:

```rust
//! Where a voice gets its frames from: the stream of a worker thread (live) or a direct reader
//! (offline).

use infamous_application::SourceReader;
use infamous_units::FrameCount;

/// A source of interleaved frames for one stem.
pub(crate) trait StemInput: Send {
    /// Channels of the delivered frames (1 or 2).
    fn channels(&self) -> usize;

    /// Writes up to `frames` interleaved frames into `out` and returns how many were delivered;
    /// the caller silences the rest. Must not block, allocate or lock when used live.
    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize;

    /// Repositions the input at `start`, optionally looping over `[start, end)`.
    fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>);

    /// Whether at least `min_frames` are buffered (or the source has ended).
    fn ready(&mut self, min_frames: usize) -> bool;
}

/// Frames that can be read from `position` before the loop wraps.
pub(crate) fn run_length(position: u64, loop_region: Option<(u64, u64)>, want: usize) -> usize {
    match loop_region {
        Some((_, end)) if position < end => (end - position).min(want as u64) as usize,
        _ => want,
    }
}

/// Position after reading up to the loop end.
pub(crate) fn wrap(position: u64, loop_region: Option<(u64, u64)>) -> u64 {
    match loop_region {
        Some((start, end)) if position == end => start,
        _ => position,
    }
}

/// Reads straight from a [`SourceReader`]; used by offline renders and tests.
pub(crate) struct DirectInput {
    reader: Box<dyn SourceReader>,
    channels: usize,
    position: u64,
    loop_region: Option<(u64, u64)>,
}

impl DirectInput {
    pub fn new(reader: Box<dyn SourceReader>) -> Self {
        let channels = reader.info().channels.count();
        Self { reader, channels, position: 0, loop_region: None }
    }
}

impl StemInput for DirectInput {
    fn channels(&self) -> usize {
        self.channels
    }

    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        let ch = self.channels;
        let mut done = 0;
        while done < frames {
            let limit = run_length(self.position, self.loop_region, frames - done);
            let slice = &mut out[done * ch..(done + limit) * ch];
            let read = self.reader.read(FrameCount(self.position), slice).unwrap_or(0);
            done += read;
            self.position += read as u64;
            if read < limit {
                break;
            }
            self.position = wrap(self.position, self.loop_region);
        }
        done
    }

    fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>) {
        self.position = start;
        self.loop_region = loop_region;
    }

    fn ready(&mut self, _min_frames: usize) -> bool {
        true
    }
}
```

`src/memory.rs`:

```rust
//! In-memory sources for tests, tools and offline use.

use std::collections::HashMap;
use std::sync::Arc;

use infamous_application::{PortError, SourceInfo, SourceOpener, SourceReader};
use infamous_domain::{CacheKey, Channels};
use infamous_units::{FrameCount, SampleRate};

/// A [`SourceOpener`] over interleaved samples held in memory.
#[derive(Debug, Default, Clone)]
pub struct MemorySourceOpener {
    sources: HashMap<CacheKey, (SourceInfo, Arc<Vec<f32>>)>,
}

impl MemorySourceOpener {
    /// An opener without sources.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a source from interleaved samples.
    pub fn insert(&mut self, key: CacheKey, channels: Channels, rate: SampleRate, interleaved: Vec<f32>) {
        let frames = FrameCount((interleaved.len() / channels.count()) as u64);
        let info = SourceInfo { frames, channels, sample_rate: rate };
        self.sources.insert(key, (info, Arc::new(interleaved)));
    }
}

struct MemoryReader {
    info: SourceInfo,
    data: Arc<Vec<f32>>,
}

impl SourceReader for MemoryReader {
    fn info(&self) -> SourceInfo {
        self.info
    }

    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError> {
        let ch = self.info.channels.count();
        let begin = (start.0 as usize).saturating_mul(ch);
        if begin >= self.data.len() {
            return Ok(0);
        }
        let n = (out.len().min(self.data.len() - begin) / ch) * ch;
        out[..n].copy_from_slice(&self.data[begin..begin + n]);
        Ok(n / ch)
    }
}

impl SourceOpener for MemorySourceOpener {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        let (info, data) = self
            .sources
            .get(key)
            .ok_or_else(|| PortError(format!("no source {}", key.0)))?;
        Ok(Box::new(MemoryReader { info: *info, data: Arc::clone(data) }))
    }
}
```

`src/voice.rs`:

```rust
//! One stem at run time: input, trim, chain, fader and pan, summed into the bus.

use infamous_domain::{StemId, StemMix, StemSpec};
use infamous_dsp::{balance_gains, mono_gains, Ramp};

use crate::chain::ChainRuntime;
use crate::input::StemInput;
use crate::planar::Planar;

pub(crate) struct Voice {
    pub id: StemId,
    /// Length of the source in frames (for transport end and underrun accounting).
    pub length: u64,
    /// Frames delivered by the input in the last block.
    pub last_delivered: usize,
    input: Box<dyn StemInput>,
    in_channels: usize,
    trim: Ramp,
    level: Ramp,
    pan: Ramp,
    compensate: bool,
    chain: Box<ChainRuntime>,
    scratch: Planar,
    interleaved: Vec<f32>,
    ramp_frames: u32,
}

fn trim_gain(mix: &StemMix) -> f32 {
    mix.trim.to_linear() * if mix.polarity_inverted { -1.0 } else { 1.0 }
}

fn level_gain(mix: &StemMix, audible: bool) -> f32 {
    if audible { mix.fader.to_linear() } else { 0.0 }
}

impl Voice {
    pub fn new(
        spec: &StemSpec,
        audible: bool,
        input: Box<dyn StemInput>,
        chain: ChainRuntime,
        compensate: bool,
        max_block: usize,
        ramp_frames: u32,
    ) -> Self {
        let in_channels = input.channels();
        Self {
            id: spec.id,
            length: spec.frames.0,
            last_delivered: 0,
            input,
            in_channels,
            trim: Ramp::new(trim_gain(&spec.mix)),
            level: Ramp::new(level_gain(&spec.mix, audible)),
            pan: Ramp::new(spec.mix.pan),
            compensate,
            chain: Box::new(chain),
            scratch: Planar::new(max_block),
            interleaved: vec![0.0; max_block * 2],
            ramp_frames,
        }
    }

    pub fn latency(&self) -> u32 {
        self.chain.total_latency()
    }

    pub fn set_mix(&mut self, mix: &StemMix, audible: bool) {
        self.trim.set_target(trim_gain(mix), self.ramp_frames);
        self.level.set_target(level_gain(mix, audible), self.ramp_frames);
        self.pan.set_target(mix.pan, self.ramp_frames);
    }

    pub fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>) {
        self.input.restart(start, loop_region);
        self.chain.reset();
    }

    pub fn ready(&mut self, min_frames: usize) -> bool {
        self.input.ready(min_frames)
    }

    /// Mixes `frames` frames into `bus` (which accumulates).
    pub fn process_block(&mut self, frames: usize, bus: &mut Planar) {
        let ch = self.in_channels;
        let got = self.input.pull(&mut self.interleaved, frames);
        self.last_delivered = got;
        self.interleaved[got * ch..frames * ch].fill(0.0);
        {
            let (l, r) = self.scratch.pair(frames);
            for i in 0..frames {
                let g = self.trim.next();
                l[i] = self.interleaved[i * ch] * g;
                if ch == 2 {
                    r[i] = self.interleaved[i * ch + 1] * g;
                }
            }
        }
        self.chain.process(&mut self.scratch, frames);
        let out_ch = self.chain.out_channels();
        let ramping = !self.pan.is_idle();
        let (sl, sr) = self.scratch.pair(frames);
        let (bl, br) = bus.pair(frames);
        let fixed_mono = mono_gains(self.pan.value(), self.compensate);
        let fixed_balance = balance_gains(self.pan.value());
        for i in 0..frames {
            let level = self.level.next();
            let pan = self.pan.next();
            if out_ch == 1 {
                let (gl, gr) = if ramping { mono_gains(pan, self.compensate) } else { fixed_mono };
                let x = sl[i] * level;
                bl[i] += x * gl;
                br[i] += x * gr;
            } else {
                let g = if ramping { balance_gains(pan) } else { fixed_balance };
                let (a, b) = (sl[i] * level, sr[i] * level);
                bl[i] += a * g.l_from_l + b * g.l_from_r;
                br[i] += b * g.r_from_r + a * g.r_from_l;
            }
        }
    }
}
```

`src/core.rs` (above its tests):

```rust
//! The mixing core shared by live playback and offline render.

use infamous_dsp::TruePeakLimiter;

use crate::chain::ChainRuntime;
use crate::planar::Planar;
use crate::voice::Voice;

/// Master chain and the optional safety limiter.
pub(crate) struct MasterRuntime {
    pub chain: Box<ChainRuntime>,
    pub limiter: Option<TruePeakLimiter>,
}

impl MasterRuntime {
    pub fn latency(&self) -> u32 {
        self.chain.total_latency() + self.limiter.as_ref().map_or(0, TruePeakLimiter::latency)
    }
}

/// Voices, master and the bus. `process_block` is the only real-time entry point.
pub(crate) struct RealtimeCore {
    /// Boxed so that voices can be handed over and retired without moving large structs.
    pub voices: Vec<Box<Voice>>,
    pub master: MasterRuntime,
    bus: Planar,
    max_block: usize,
}

impl RealtimeCore {
    pub fn new(voices: Vec<Box<Voice>>, master: MasterRuntime, max_block: usize) -> Self {
        Self { voices, master, bus: Planar::new(max_block), max_block }
    }

    /// Total latency from source frame to output frame.
    pub fn latency(&self) -> u32 {
        self.voices.iter().map(|v| v.latency()).max().unwrap_or(0) + self.master.latency()
    }

    /// Renders `frames` (≤ the maximum block) of interleaved stereo into `out`.
    pub fn process_block(&mut self, out: &mut [f32], frames: usize) {
        debug_assert!(frames <= self.max_block);
        self.bus.clear(frames);
        for voice in &mut self.voices {
            voice.process_block(frames, &mut self.bus);
        }
        self.master.chain.process(&mut self.bus, frames);
        let (l, r) = self.bus.pair(frames);
        if let Some(limiter) = self.master.limiter.as_mut() {
            limiter.process(&mut [&mut *l, &mut *r]);
        }
        for i in 0..frames {
            out[2 * i] = l[i];
            out[2 * i + 1] = r[i];
        }
    }
}
```

`src/compile.rs`:

```rust
//! Turns a `GraphSpec` into voices and a master.

use infamous_domain::{EffectSlot, GraphSpec, StemSpec};
use infamous_dsp::TruePeakLimiter;

use crate::chain::ChainRuntime;
use crate::core::MasterRuntime;
use crate::input::StemInput;
use crate::registry::{CompileError, EffectRegistry};
use crate::voice::Voice;

/// Limiter settings of the safety stage.
pub(crate) const LIMITER_LOOKAHEAD_MS: f32 = 1.0;
pub(crate) const LIMITER_RELEASE_MS: f32 = 100.0;

pub(crate) struct CompileContext<'a> {
    pub registry: &'a EffectRegistry,
    pub max_block: usize,
    pub ramp_frames: u32,
}

/// Effects chain of a stem: input slots followed by insert slots.
pub(crate) fn stem_chain(stem: &StemSpec, ctx: &CompileContext<'_>, rate: infamous_units::SampleRate) -> Result<ChainRuntime, CompileError> {
    let slots: Vec<&EffectSlot> = stem.input_slots.iter().chain(stem.insert_slots.iter()).collect();
    ChainRuntime::build(&slots, stem.channels.count(), ctx.registry, rate)
}

/// Builds every voice; latency compensation is applied so all stems stay aligned.
pub(crate) fn build_voices(
    spec: &GraphSpec,
    ctx: &CompileContext<'_>,
    make_input: &mut dyn FnMut(&StemSpec) -> Result<Box<dyn StemInput>, CompileError>,
) -> Result<Vec<Box<Voice>>, CompileError> {
    spec.validate()?;
    let any_solo = spec.any_solo();
    let mut chains = Vec::with_capacity(spec.stems.len());
    for stem in &spec.stems {
        chains.push(stem_chain(stem, ctx, spec.sample_rate)?);
    }
    let longest = chains.iter().map(ChainRuntime::latency).max().unwrap_or(0);
    let mut voices = Vec::with_capacity(spec.stems.len());
    for (stem, mut chain) in spec.stems.iter().zip(chains) {
        chain.set_pdc(longest - chain.latency());
        let input = make_input(stem)?;
        voices.push(Box::new(Voice::new(
            stem,
            stem.mix.audible(any_solo),
            input,
            chain,
            spec.mono_pan_compensation,
            ctx.max_block,
            ctx.ramp_frames,
        )));
    }
    Ok(voices)
}

/// Builds the master chain and, for live playback, the safety limiter.
pub(crate) fn build_master(
    spec: &GraphSpec,
    ctx: &CompileContext<'_>,
    with_limiter: bool,
) -> Result<MasterRuntime, CompileError> {
    let slots: Vec<&EffectSlot> = spec.master.slots.iter().collect();
    let chain = ChainRuntime::build(&slots, 2, ctx.registry, spec.sample_rate)?;
    let limiter = with_limiter.then(|| {
        let mut limiter = TruePeakLimiter::new(
            spec.sample_rate,
            2,
            spec.master.ceiling,
            LIMITER_LOOKAHEAD_MS,
            LIMITER_RELEASE_MS,
        );
        limiter.set_enabled(spec.master.safety_limiter);
        limiter
    });
    Ok(MasterRuntime { chain: Box::new(chain), limiter })
}
```

`src/render.rs` (above its tests):

```rust
//! Offline render through the same core, without a device.

use std::sync::Arc;

use infamous_application::{
    CancelToken, OfflineRenderer, PortError, RenderRequest, RenderSink, SourceOpener,
};
use infamous_units::FrameCount;

use crate::compile::{CompileContext, build_master, build_voices};
use crate::core::RealtimeCore;
use crate::input::DirectInput;
use crate::registry::{CompileError, EffectRegistry};

const MAX_BLOCK: usize = 4_096;
const RAMP_FRAMES: u32 = 240;

/// Renders graphs offline; the safety limiter is not part of an export.
pub struct OfflineEngine {
    registry: EffectRegistry,
    opener: Arc<dyn SourceOpener>,
}

impl OfflineEngine {
    /// An engine resolving effects through `registry` and sources through `opener`.
    pub fn new(registry: EffectRegistry, opener: Arc<dyn SourceOpener>) -> Self {
        Self { registry, opener }
    }
}

impl OfflineRenderer for OfflineEngine {
    fn render(
        &self,
        request: &RenderRequest<'_>,
        sink: &mut dyn RenderSink,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(FrameCount),
    ) -> Result<FrameCount, PortError> {
        let spec = request.spec;
        let ctx = CompileContext { registry: &self.registry, max_block: MAX_BLOCK, ramp_frames: RAMP_FRAMES };
        let opener = &self.opener;
        let voices = build_voices(spec, &ctx, &mut |stem| {
            let reader = opener
                .open(&stem.source)
                .map_err(|e| CompileError::Source { stem: stem.id, message: e.0 })?;
            let info = reader.info();
            if info.channels != stem.channels {
                return Err(CompileError::Source {
                    stem: stem.id,
                    message: format!("source has {:?}, the stem says {:?}", info.channels, stem.channels),
                });
            }
            Ok(Box::new(DirectInput::new(reader)))
        })
        .map_err(|e| PortError(e.to_string()))?;
        let master = build_master(spec, &ctx, false).map_err(|e| PortError(e.to_string()))?;
        let mut core = RealtimeCore::new(voices, master, MAX_BLOCK);
        for voice in &mut core.voices {
            voice.restart(request.start.0, None);
        }

        let latency = u64::from(core.latency());
        let total = request.end.0.saturating_sub(request.start.0);
        let block = (request.block_frames as usize).clamp(1, MAX_BLOCK);
        let mut out = vec![0.0_f32; block * 2];
        let mut to_drop = latency;
        let mut remaining = total + latency;
        let mut written = 0_u64;
        while remaining > 0 {
            if cancel.is_cancelled() {
                return Err(PortError("render cancelled".into()));
            }
            let frames = (remaining as usize).min(block);
            core.process_block(&mut out, frames);
            remaining -= frames as u64;
            let skip = (to_drop as usize).min(frames);
            to_drop -= skip as u64;
            if skip < frames {
                sink.write(&out[skip * 2..frames * 2])?;
                written += (frames - skip) as u64;
                progress(FrameCount(written));
            }
        }
        Ok(FrameCount(written))
    }
}
```

- [ ] **Step 5: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS (render tests, chain tests, the no-allocation test and the golden tests). If a
golden case fails by more than `1e-5`, print the case and the index of the largest difference;
a difference that grows with the sample index points to a pan-law formula error, not rounding.

- [ ] **Step 6: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check && cargo deny check`
Expected: clean.

```bash
git add Cargo.toml Cargo.lock crates/adapters/engine
git commit -m "feat(engine): add chains, voices, master and the offline renderer with golden tests"
```

---

### Task 8: Streams, prefetch readers and the live transport (play, pause, seek, loop)

**Files:**
- Create: `crates/adapters/engine/src/ring.rs`, `prefetch.rs`, `transport.rs`, `live.rs`
- Modify: `crates/adapters/engine/src/lib.rs`, `src/testing.rs`

**Interfaces:**
- Consumes: Task 7 (`StemInput`, `Voice`, `RealtimeCore`, `compile`, `MemorySourceOpener`).
- Produces (crate-internal unless noted):
  - `ring::{FrameProducer, FrameConsumer, frame_ring(capacity) -> (FrameProducer, FrameConsumer),
    message_ring::<T>(capacity)}` — thin wrappers over `rtrb` (API isolation).
  - `Prefetcher::new(threads: usize)`; `open_stream(&Prefetcher, Box<dyn SourceReader>, ring_frames: usize) -> StreamInput`
    (implements `StemInput`).
  - `Transport` (position/loop/phase state machine, see Step 3) and `advance(position, frames, loop, length) -> u64`.
  - `Shared` telemetry: `position: AtomicU64`, `playing: AtomicBool`, `underruns: AtomicU64`,
    `xruns: AtomicU64`, `dsp_load_bits: AtomicU32`.
  - `LiveCore::new(core: RealtimeCore, messages: MessageConsumer, shared: Arc<Shared>, length: u64, fade_frames: u32)`,
    `process(&mut self, out: &mut [f32], frames: usize)` (any `frames`, chunked internally),
    `Message::{Play, Pause, Seek(u64), SetLoop(Option<(u64, u64)>)}`.

- [ ] **Step 1: Test helpers and the failing tests**

Append to `src/testing.rs`:

```rust
use std::time::{Duration, Instant};

use infamous_application::{SourceInfo, SourceOpener, SourceReader};

/// Wraps an opener so that every read sleeps, to provoke underruns.
pub struct SlowOpener {
    pub inner: MemorySourceOpener,
    pub delay: Duration,
}

struct SlowReader {
    inner: Box<dyn SourceReader>,
    delay: Duration,
}

impl SourceReader for SlowReader {
    fn info(&self) -> SourceInfo {
        self.inner.info()
    }

    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError> {
        std::thread::sleep(self.delay);
        self.inner.read(start, out)
    }
}

impl SourceOpener for SlowOpener {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        Ok(Box::new(SlowReader { inner: self.inner.open(key)?, delay: self.delay }))
    }
}

/// Polls `condition` for up to two seconds.
pub fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    false
}
```

`src/transport.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advance_wraps_exactly_at_the_loop_end() {
        let region = Some((1_000, 3_000));
        assert_eq!(advance(2_998, 5, region, 10_000), 1_003);
        assert_eq!(advance(1_000, 2_000, region, 10_000), 1_000);
        assert_eq!(advance(1_000, 4_500, region, 10_000), 1_500);
    }

    #[test]
    fn advance_ignores_a_loop_that_is_already_behind() {
        assert_eq!(advance(5_000, 100, Some((1_000, 3_000)), 10_000), 5_100);
    }

    #[test]
    fn advance_stops_at_the_end_without_a_loop() {
        assert_eq!(advance(9_990, 100, None, 10_000), 10_000);
        assert_eq!(advance(10_000, 100, None, 10_000), 10_000);
    }
}
```

`src/live.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;
    use infamous_domain::Channels;

    /// A live core over memory sources; blocks are 256 frames.
    struct Rig {
        core: LiveCore,
        messages: MessageProducer,
        shared: Arc<Shared>,
        _prefetcher: Prefetcher,
    }

    fn rig(stems: Vec<(&str, Channels, Vec<f32>)>, configure: impl FnOnce(&mut infamous_domain::GraphSpec)) -> Rig {
        rig_with(stems, configure, None, 16_384)
    }

    fn rig_with(
        stems: Vec<(&str, Channels, Vec<f32>)>,
        configure: impl FnOnce(&mut infamous_domain::GraphSpec),
        delay: Option<Duration>,
        ring_frames: usize,
    ) -> Rig {
        let mut specs = Vec::new();
        for (i, (key, channels, data)) in stems.iter().enumerate() {
            specs.push(stem(i as u32 + 1, key, *channels, (data.len() / channels.count()) as u64));
        }
        let mut spec = graph(specs);
        configure(&mut spec);
        let memory = opener(stems);
        let opener: Arc<dyn SourceOpener> = match delay {
            Some(delay) => Arc::new(SlowOpener { inner: memory, delay }),
            None => Arc::new(memory),
        };
        let prefetcher = Prefetcher::new(2);
        let registry = EffectRegistry::with_builtin();
        let ctx = CompileContext { registry: &registry, max_block: 512, ramp_frames: 240 };
        let voices = build_voices(&spec, &ctx, &mut |s| {
            let reader = opener.open(&s.source).map_err(|e| crate::CompileError::Source { stem: s.id, message: e.0 })?;
            Ok(Box::new(open_stream(&prefetcher, reader, ring_frames)))
        })
        .unwrap();
        let master = build_master(&spec, &ctx, true).unwrap();
        let core = RealtimeCore::new(voices, master, 512);
        let (producer, consumer) = message_ring(64);
        let shared = Arc::new(Shared::default());
        let length = spec.length().0;
        let core = LiveCore::new(core, consumer, Arc::clone(&shared), length, 240);
        Rig { core, messages: producer, shared, _prefetcher: prefetcher }
    }

    impl Rig {
        fn send(&mut self, m: Message) {
            assert!(self.messages.push(m).is_ok());
        }

        /// Renders `blocks` blocks of 256 frames and returns the interleaved output.
        fn run(&mut self, blocks: usize) -> Vec<f32> {
            let mut all = Vec::new();
            let mut out = vec![0.0_f32; 512];
            for _ in 0..blocks {
                self.core.process(&mut out, 256);
                all.extend_from_slice(&out);
            }
            all
        }

        fn left(out: &[f32]) -> Vec<f32> {
            out.iter().step_by(2).copied().collect()
        }
    }

    fn quiet_ramp(frames: usize) -> Vec<f32> {
        // Values below the limiter ceiling so the safety limiter stays out of the way.
        ramp_signal(frames).into_iter().map(|v| v * 0.5).collect()
    }

    #[test]
    fn playing_reproduces_the_source_after_the_latency() {
        let src = quiet_ramp(300_000);
        let mut r = rig(vec![("a", Channels::Mono, src)], |_| {});
        r.send(Message::Play);
        // Wait for the streams to fill and the fade-in to finish.
        let out = {
            let mut collected = Vec::new();
            assert!(wait_until(|| {
                collected = r.run(40);
                Rig::left(&collected).iter().any(|v| *v != 0.0)
            }));
            let mut more = r.run(40);
            collected.append(&mut more);
            collected
        };
        let left = Rig::left(&out);
        // After the 5 ms fade-in, consecutive samples are consecutive source frames.
        let tail = &left[left.len() - 2_000..];
        for pair in tail.windows(2) {
            assert!((pair[1] - pair[0] - 0.5e-6).abs() < 1e-8, "{} -> {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn seek_lands_on_the_requested_frame() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(300_000))], |_| {});
        r.send(Message::Seek(50_000));
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(20);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        let more = r.run(20);
        let left = Rig::left(&more);
        let first_frame = (left[left.len() - 1_000] / 0.5e-6).round() as u64;
        assert!(first_frame >= 50_000, "played frame {first_frame}");
        assert!(first_frame < 50_000 + 20_000, "played frame {first_frame}");
    }

    #[test]
    fn the_loop_wraps_without_a_gap() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(10_000))], |_| {});
        r.send(Message::SetLoop(Some((1_000, 3_000))));
        r.send(Message::Seek(1_000));
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(30);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        let out = r.run(80);
        let left = Rig::left(&out);
        let mut wraps = 0;
        for pair in left[500..].windows(2) {
            let step = pair[1] - pair[0];
            if (step - 0.5e-6).abs() < 1e-8 {
                continue;
            }
            // The only other allowed step is the jump from frame 2999 back to 1000.
            assert!((pair[0] - 2_999.0 * 0.5e-6).abs() < 1e-7, "unexpected jump {} -> {}", pair[0], pair[1]);
            assert!((pair[1] - 1_000.0 * 0.5e-6).abs() < 1e-7, "unexpected jump {} -> {}", pair[0], pair[1]);
            wraps += 1;
        }
        assert!(wraps >= 3, "wraps {wraps}");
    }

    #[test]
    fn seek_beyond_the_end_clamps_and_stops() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(10_000))], |_| {});
        r.send(Message::Play);
        r.run(10);
        r.send(Message::Seek(1_000_000));
        let out = r.run(60);
        assert_eq!(r.shared.position.load(Ordering::Relaxed), 10_000);
        assert!(!r.shared.playing.load(Ordering::Relaxed));
        assert!(Rig::left(&out)[out.len() / 2 - 512..].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn short_stem_plays_silence_after_its_end() {
        let mut r = rig(
            vec![("s", Channels::Mono, vec![0.2; 1_000]), ("l", Channels::Mono, vec![0.1; 20_000])],
            |_| {},
        );
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(10);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        let more = Rig::left(&r.run(30));
        // Once the short stem has ended only the long one (0.1) remains.
        let tail = &more[more.len() - 512..];
        assert!(tail.iter().all(|v| (*v - 0.1).abs() < 1e-6), "{:?}", &tail[..4]);
    }

    #[test]
    fn pausing_stops_consuming_and_resuming_continues_in_place() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(300_000))], |_| {});
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(10);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        r.run(20);
        r.send(Message::Pause);
        r.run(10); // fade-out
        let paused_at = r.shared.position.load(Ordering::Relaxed);
        let silent = r.run(10);
        assert!(silent.iter().all(|v| *v == 0.0));
        assert_eq!(r.shared.position.load(Ordering::Relaxed), paused_at);
        r.send(Message::Play);
        let resumed = Rig::left(&r.run(30));
        let tail = &resumed[resumed.len() - 256..];
        let frame = (tail[0] / 0.5e-6).round() as u64;
        assert!(frame >= paused_at, "resumed at {frame}, paused at {paused_at}");
    }

    #[test]
    fn a_slow_source_is_counted_as_underruns_and_playback_continues() {
        let mut r = rig_with(
            vec![("a", Channels::Mono, quiet_ramp(200_000))],
            |_| {},
            Some(Duration::from_millis(20)),
            1_024,
        );
        r.send(Message::Play);
        let out = {
            let mut all = Vec::new();
            for _ in 0..80 {
                all.extend(r.run(1));
                std::thread::sleep(Duration::from_millis(3));
            }
            all
        };
        assert!(out.iter().all(|v| v.is_finite()));
        assert!(r.shared.underruns.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn live_processing_never_allocates() {
        use assert_no_alloc::assert_no_alloc;
        let mut r = rig(vec![("a", Channels::Stereo, vec![0.1; 40_000])], |_| {});
        r.send(Message::Play);
        let mut out = vec![0.0_f32; 512];
        assert!(wait_until(|| {
            r.core.process(&mut out, 256);
            out.iter().any(|v| *v != 0.0)
        }));
        r.send(Message::Seek(2_000));
        assert_no_alloc(|| {
            for _ in 0..30 {
                r.core.process(&mut out, 256);
            }
        });
    }
}
```

(The test binary's single global allocator is declared in `src/testing.rs` since Task 7.)

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile (`LiveCore`, `Prefetcher`, … not found).

- [ ] **Step 3: Implement**

`src/lib.rs`: add `mod live; mod prefetch; mod ring; mod transport;`.
Root `Cargo.toml` needs no change.

`src/ring.rs` (all `rtrb` calls live here):

```rust
//! Lock-free single-producer single-consumer queues (thin wrappers around `rtrb`).

use rtrb::{Consumer, Producer, RingBuffer};

/// Producing side of a sample ring.
pub(crate) type FrameProducer = Producer<f32>;
/// Consuming side of a sample ring.
pub(crate) type FrameConsumer = Consumer<f32>;

/// A ring of `capacity` samples.
pub(crate) fn frame_ring(capacity: usize) -> (FrameProducer, FrameConsumer) {
    RingBuffer::new(capacity)
}

/// A queue of `capacity` messages.
pub(crate) fn queue<T>(capacity: usize) -> (Producer<T>, Consumer<T>) {
    RingBuffer::new(capacity)
}

/// Copies `n` readable samples into `out` and consumes them; returns how many were copied.
pub(crate) fn read_into(consumer: &mut FrameConsumer, out: &mut [f32]) -> usize {
    let n = out.len().min(consumer.slots());
    if n == 0 {
        return 0;
    }
    match consumer.read_chunk(n) {
        Ok(chunk) => {
            let (first, second) = chunk.as_slices();
            out[..first.len()].copy_from_slice(first);
            out[first.len()..first.len() + second.len()].copy_from_slice(second);
            chunk.commit_all();
            n
        }
        Err(_) => 0,
    }
}

/// Discards up to `n` readable samples; returns how many were discarded.
pub(crate) fn discard(consumer: &mut FrameConsumer, n: usize) -> usize {
    let n = n.min(consumer.slots());
    if n == 0 {
        return 0;
    }
    match consumer.read_chunk(n) {
        Ok(chunk) => {
            chunk.commit_all();
            n
        }
        Err(_) => 0,
    }
}
```

`src/prefetch.rs`:

```rust
//! Worker threads that keep one ring buffer per stem filled, and the consumer side of a stream.
//!
//! Seeking works with a generation counter: the consumer asks the reader to restart and then
//! discards exactly the samples that were pushed before the reader acknowledged the restart
//! (`boundary - popped`), so no stale audio can leak into the new position.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use infamous_application::SourceReader;
use infamous_units::FrameCount;
use rtrb::{Consumer, Producer};

use crate::input::{StemInput, run_length, wrap};
use crate::ring::{FrameConsumer, FrameProducer, discard, frame_ring, queue, read_into};

const READ_CHUNK_FRAMES: usize = 4_096;
const COMMAND_QUEUE: usize = 8;

enum ReaderCommand {
    Restart { generation: u32, start: u64, loop_region: Option<(u64, u64)> },
}

#[derive(Default)]
struct StreamShared {
    ack_generation: AtomicU32,
    boundary: AtomicU64,
    end_generation: AtomicU32,
    closed: AtomicBool,
}

struct ReaderJob {
    reader: Box<dyn SourceReader>,
    producer: FrameProducer,
    commands: Consumer<ReaderCommand>,
    shared: Arc<StreamShared>,
    channels: usize,
    position: u64,
    loop_region: Option<(u64, u64)>,
    generation: u32,
    pushed_total: u64,
    scratch: Vec<f32>,
    at_end: bool,
}

impl ReaderJob {
    fn handle_commands(&mut self) {
        while let Ok(command) = self.commands.pop() {
            let ReaderCommand::Restart { generation, start, loop_region } = command;
            self.position = start;
            self.loop_region = loop_region.filter(|(_, end)| start < *end);
            self.generation = generation;
            self.at_end = false;
            self.shared.boundary.store(self.pushed_total, Ordering::Release);
            self.shared.ack_generation.store(generation, Ordering::Release);
        }
    }

    /// Fills the ring as far as possible; returns whether anything was pushed.
    fn service(&mut self) -> bool {
        self.handle_commands();
        if self.at_end {
            return false;
        }
        let ch = self.channels;
        let want = (self.producer.slots() / ch).min(READ_CHUNK_FRAMES);
        if want == 0 {
            return false;
        }
        self.scratch.resize(want * ch, 0.0);
        let mut frames = 0;
        while frames < want {
            let limit = run_length(self.position, self.loop_region, want - frames);
            let slice = &mut self.scratch[frames * ch..(frames + limit) * ch];
            let read = self.reader.read(FrameCount(self.position), slice).unwrap_or(0);
            frames += read;
            self.position += read as u64;
            if read < limit {
                self.at_end = true;
                self.shared.end_generation.store(self.generation, Ordering::Release);
                break;
            }
            self.position = wrap(self.position, self.loop_region);
        }
        for sample in &self.scratch[..frames * ch] {
            if self.producer.push(*sample).is_err() {
                break;
            }
        }
        self.pushed_total += (frames * ch) as u64;
        frames > 0
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type JobList = Arc<Mutex<Vec<ReaderJob>>>;

/// A small pool of reader threads.
pub(crate) struct Prefetcher {
    workers: Vec<JobList>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Prefetcher {
    pub fn new(thread_count: usize) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let mut workers = Vec::new();
        let mut threads = Vec::new();
        for _ in 0..thread_count.max(1) {
            let jobs: JobList = Arc::default();
            let (list, flag) = (Arc::clone(&jobs), Arc::clone(&stop));
            threads.push(std::thread::spawn(move || worker(&list, &flag)));
            workers.push(jobs);
        }
        Self { workers, stop, threads }
    }

    fn add(&self, job: ReaderJob) {
        if let Some(least) = self.workers.iter().min_by_key(|w| locked(w).len()) {
            locked(least).push(job);
        }
    }
}

fn worker(jobs: &JobList, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        let mut did_work = false;
        {
            let mut list = locked(jobs);
            list.retain(|job| !job.shared.closed.load(Ordering::Relaxed));
            for job in list.iter_mut() {
                did_work |= job.service();
            }
        }
        if !did_work {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Prefetcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
    }
}

/// The consumer side of one stem's ring; implements [`StemInput`].
pub(crate) struct StreamInput {
    consumer: FrameConsumer,
    commands: Producer<ReaderCommand>,
    shared: Arc<StreamShared>,
    channels: usize,
    generation: u32,
    popped_total: u64,
    syncing: bool,
    unsent: Option<ReaderCommand>,
    skip_debt: u64,
    capacity_samples: usize,
}

/// Creates a stream over `reader`, positioned at frame 0, with a ring of `ring_frames`.
pub(crate) fn open_stream(prefetcher: &Prefetcher, reader: Box<dyn SourceReader>, ring_frames: usize) -> StreamInput {
    let channels = reader.info().channels.count();
    let capacity_samples = ring_frames.max(READ_CHUNK_FRAMES / 4) * channels;
    let (producer, consumer) = frame_ring(capacity_samples);
    let (command_producer, command_consumer) = queue::<ReaderCommand>(COMMAND_QUEUE);
    let shared = Arc::new(StreamShared::default());
    prefetcher.add(ReaderJob {
        reader,
        producer,
        commands: command_consumer,
        shared: Arc::clone(&shared),
        channels,
        position: 0,
        loop_region: None,
        generation: 0,
        pushed_total: 0,
        scratch: Vec::new(),
        at_end: false,
    });
    let mut stream = StreamInput {
        consumer,
        commands: command_producer,
        shared,
        channels,
        generation: 0,
        popped_total: 0,
        syncing: false,
        unsent: None,
        skip_debt: 0,
        capacity_samples,
    };
    stream.restart(0, None);
    stream
}

impl Drop for StreamInput {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
    }
}

impl StreamInput {
    fn flush_command(&mut self) {
        if let Some(command) = self.unsent.take() {
            if let Err(rtrb::PushError::Full(command)) = self.commands.push(command) {
                self.unsent = Some(command);
            }
        }
    }

    /// Completes a pending restart once the reader acknowledged it; true when streaming.
    fn sync(&mut self) -> bool {
        self.flush_command();
        if !self.syncing {
            return true;
        }
        if self.unsent.is_some() || self.shared.ack_generation.load(Ordering::Acquire) != self.generation {
            return false;
        }
        let boundary = self.shared.boundary.load(Ordering::Acquire);
        let stale = boundary.saturating_sub(self.popped_total) as usize;
        let dropped = discard(&mut self.consumer, stale);
        self.popped_total += dropped as u64;
        self.syncing = false;
        true
    }
}

impl StemInput for StreamInput {
    fn channels(&self) -> usize {
        self.channels
    }

    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        if !self.sync() {
            return 0;
        }
        if self.skip_debt > 0 {
            let dropped = discard(&mut self.consumer, self.skip_debt as usize);
            self.popped_total += dropped as u64;
            self.skip_debt -= dropped as u64;
            if self.skip_debt > 0 {
                self.skip_debt += (frames * self.channels) as u64;
                return 0;
            }
        }
        let ch = self.channels;
        let take = (frames * ch).min(self.consumer.slots()) / ch * ch;
        let read = read_into(&mut self.consumer, &mut out[..take]);
        self.popped_total += read as u64;
        let delivered = read / ch;
        if delivered < frames {
            // Stay aligned in time: frames that arrive late are dropped when they show up.
            self.skip_debt += ((frames - delivered) * ch) as u64;
        }
        delivered
    }

    fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>) {
        self.generation = self.generation.wrapping_add(1);
        self.skip_debt = 0;
        self.syncing = true;
        self.unsent = Some(ReaderCommand::Restart { generation: self.generation, start, loop_region });
        self.flush_command();
    }

    fn ready(&mut self, min_frames: usize) -> bool {
        if !self.sync() {
            return false;
        }
        let needed = (min_frames * self.channels).min(self.capacity_samples / 2);
        self.consumer.slots() >= needed
            || self.shared.end_generation.load(Ordering::Acquire) == self.generation
    }
}
```

`src/transport.rs` (above its tests):

```rust
//! Transport state on the audio thread: position, loop, fades and phases.

use crate::input::wrap;

/// Position after playing `frames` frames from `position`.
pub(crate) fn advance(position: u64, frames: u64, loop_region: Option<(u64, u64)>, length: u64) -> u64 {
    let mut position = position;
    let mut remaining = frames;
    while remaining > 0 {
        match loop_region {
            Some((_, end)) if position < end => {
                let step = (end - position).min(remaining);
                position += step;
                remaining -= step;
                position = wrap(position, loop_region);
            }
            _ => {
                position = position.saturating_add(remaining);
                remaining = 0;
            }
        }
    }
    if loop_region.is_none() { position.min(length) } else { position }
}

/// What the transport will do once its fade-out has finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum After {
    /// Stop producing sound.
    Pause,
    /// Reposition, then keep playing once the streams are ready.
    Seek(u64),
    /// Reposition and stay paused (a pause arrived during the fade).
    SeekPaused(u64),
}

/// Phase of the transport state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Silent; streams keep their data.
    Paused,
    /// Producing sound.
    Running,
    /// Fading out before `After`.
    FadeOut(After),
    /// Playing was requested but streams are not ready yet; silent.
    Syncing,
}
```

`src/live.rs` (above its tests):

```rust
//! The live core: messages, transport and telemetry around the mixing core.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use infamous_application::SourceOpener;
use infamous_dsp::Ramp;
use rtrb::{Consumer, Producer};

use crate::compile::{CompileContext, build_master, build_voices};
use crate::core::RealtimeCore;
use crate::prefetch::{Prefetcher, open_stream};
use crate::registry::EffectRegistry;
use crate::ring::queue;
use crate::transport::{After, Phase, advance};

/// Frames a stream must have buffered before playback (re)starts.
const MIN_FILL_FRAMES: usize = 2_048;
/// Largest block the mixing core accepts.
const MAX_BLOCK: usize = 512;

/// Control messages from the main thread to the audio thread.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Message {
    Play,
    Pause,
    Seek(u64),
    SetLoop(Option<(u64, u64)>),
}

pub(crate) type MessageProducer = Producer<Message>;
pub(crate) type MessageConsumer = Consumer<Message>;

/// A queue for control messages.
pub(crate) fn message_ring(capacity: usize) -> (MessageProducer, MessageConsumer) {
    queue(capacity)
}

/// Values the audio thread publishes for the rest of the program.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    pub position: AtomicU64,
    pub playing: AtomicBool,
    pub underruns: AtomicU64,
    pub xruns: AtomicU64,
    pub dsp_load_bits: AtomicU32,
}

/// Mixing core plus transport; `process` is the device callback body.
pub(crate) struct LiveCore {
    core: RealtimeCore,
    messages: MessageConsumer,
    shared: Arc<Shared>,
    length: u64,
    position: u64,
    loop_region: Option<(u64, u64)>,
    phase: Phase,
    gain: Ramp,
    fade_frames: u32,
}

impl LiveCore {
    pub fn new(
        core: RealtimeCore,
        messages: MessageConsumer,
        shared: Arc<Shared>,
        length: u64,
        fade_frames: u32,
    ) -> Self {
        Self {
            core,
            messages,
            shared,
            length,
            position: 0,
            loop_region: None,
            phase: Phase::Paused,
            gain: Ramp::new(0.0),
            fade_frames,
        }
    }

    fn publish(&self) {
        self.shared.position.store(self.position, Ordering::Relaxed);
        self.shared.playing.store(self.phase != Phase::Paused, Ordering::Relaxed);
    }

    fn restart_voices(&mut self, start: u64) {
        let region = self.loop_region.filter(|(_, end)| start < *end);
        for voice in &mut self.core.voices {
            voice.restart(start, region);
        }
    }

    fn all_ready(&mut self) -> bool {
        self.core.voices.iter_mut().all(|v| v.ready(MIN_FILL_FRAMES))
    }

    fn begin_playing(&mut self) {
        if self.all_ready() {
            self.phase = Phase::Running;
            self.gain.set_target(1.0, self.fade_frames);
        } else {
            self.phase = Phase::Syncing;
        }
    }

    fn apply(&mut self, message: Message) {
        match message {
            Message::Play => {
                if self.phase == Phase::Paused {
                    self.begin_playing();
                }
            }
            Message::Pause => match self.phase {
                Phase::Running => {
                    self.phase = Phase::FadeOut(After::Pause);
                    self.gain.set_target(0.0, self.fade_frames);
                }
                Phase::FadeOut(After::Seek(target)) => {
                    self.phase = Phase::FadeOut(After::SeekPaused(target));
                }
                Phase::Syncing => self.phase = Phase::Paused,
                _ => {}
            },
            Message::Seek(target) => {
                let target = target.min(self.length);
                match self.phase {
                    Phase::Running | Phase::FadeOut(_) => {
                        let after = if matches!(self.phase, Phase::FadeOut(After::Pause | After::SeekPaused(_))) {
                            After::SeekPaused(target)
                        } else {
                            After::Seek(target)
                        };
                        self.phase = Phase::FadeOut(after);
                        self.gain.set_target(0.0, self.fade_frames);
                    }
                    Phase::Paused | Phase::Syncing => {
                        self.position = target;
                        self.restart_voices(target);
                    }
                }
            }
            Message::SetLoop(region) => {
                self.loop_region = region;
                // Streams must wrap in the right place: restart at the current position.
                self.apply(Message::Seek(self.position));
            }
        }
    }

    /// Fills `out` (interleaved stereo, at least `frames * 2` samples).
    pub fn process(&mut self, out: &mut [f32], frames: usize) {
        while let Ok(message) = self.messages.pop() {
            self.apply(message);
        }
        let mut done = 0;
        while done < frames {
            let chunk = (frames - done).min(MAX_BLOCK);
            self.process_chunk(&mut out[done * 2..(done + chunk) * 2], chunk);
            done += chunk;
        }
        self.publish();
    }

    fn process_chunk(&mut self, out: &mut [f32], frames: usize) {
        match self.phase {
            Phase::Paused => out[..frames * 2].fill(0.0),
            Phase::Syncing => {
                out[..frames * 2].fill(0.0);
                if self.all_ready() {
                    self.phase = Phase::Running;
                    self.gain.set_target(1.0, self.fade_frames);
                }
            }
            Phase::Running | Phase::FadeOut(_) => {
                self.core.process_block(out, frames);
                let mut underrun = false;
                for voice in &self.core.voices {
                    if voice.last_delivered < frames && self.position < voice.length {
                        underrun = true;
                    }
                }
                if underrun {
                    self.shared.underruns.fetch_add(1, Ordering::Relaxed);
                }
                for i in 0..frames {
                    let g = self.gain.next();
                    out[2 * i] *= g;
                    out[2 * i + 1] *= g;
                }
                self.position = advance(self.position, frames as u64, self.loop_region, self.length);
                if self.loop_region.is_none() && self.position >= self.length {
                    self.phase = Phase::Paused;
                    self.position = self.length;
                    return;
                }
                if let Phase::FadeOut(after) = self.phase {
                    if self.gain.is_idle() {
                        match after {
                            After::Pause => self.phase = Phase::Paused,
                            After::Seek(target) => {
                                self.position = target;
                                self.restart_voices(target);
                                self.begin_playing();
                            }
                            After::SeekPaused(target) => {
                                self.position = target;
                                self.restart_voices(target);
                                self.phase = Phase::Paused;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Everything the live tests need to build a core from a graph and an opener.
pub(crate) fn build_live(
    spec: &infamous_domain::GraphSpec,
    registry: &EffectRegistry,
    opener: &Arc<dyn SourceOpener>,
    prefetcher: &Prefetcher,
    ring_frames: usize,
    messages: MessageConsumer,
    shared: Arc<Shared>,
) -> Result<LiveCore, crate::CompileError> {
    let ctx = CompileContext { registry, max_block: MAX_BLOCK, ramp_frames: 240 };
    let voices = build_voices(spec, &ctx, &mut |stem| {
        let reader = opener
            .open(&stem.source)
            .map_err(|e| crate::CompileError::Source { stem: stem.id, message: e.0 })?;
        if reader.info().channels != stem.channels {
            return Err(crate::CompileError::Source {
                stem: stem.id,
                message: "the source does not have the stem's channel layout".to_owned(),
            });
        }
        Ok(Box::new(open_stream(prefetcher, reader, ring_frames)))
    })?;
    let master = build_master(spec, &ctx, true)?;
    let core = RealtimeCore::new(voices, master, ctx.max_block);
    Ok(LiveCore::new(core, messages, shared, spec.length().0, 240))
}

/// Telemetry snapshot of the DSP load for a measured callback.
pub(crate) fn record_load(shared: &Shared, elapsed: Duration, budget: Duration) {
    let load = if budget.is_zero() { 0.0 } else { elapsed.as_secs_f32() / budget.as_secs_f32() };
    shared.dsp_load_bits.store(load.to_bits(), Ordering::Relaxed);
    if load > 1.0 {
        shared.xruns.fetch_add(1, Ordering::Relaxed);
    }
}
```

The `record_load` helper is wired by the device backend in Task 10.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS. These tests use real threads and a two-second wait budget; on a heavily loaded
machine re-run once before investigating. A failure of `the_loop_wraps_without_a_gap` that shows
an unexpected jump means the reader and the transport disagree on the wrap position (check
`run_length`/`wrap` use in `ReaderJob::service`).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/adapters/engine Cargo.lock
git commit -m "feat(engine): add stream prefetch and the live transport with gapless loop and seek"
```

---

### Task 9: Live changes — mix ramps, chain and source swaps, stems added and removed

**Files:**
- Create: `crates/adapters/engine/src/retire.rs`, `src/live_changes_tests.rs`
- Modify: `src/lib.rs`, `src/planar.rs`, `src/chain.rs`, `src/voice.rs`, `src/core.rs`,
  `src/render.rs` (retirer argument), `src/live.rs`

**Interfaces:**
- Consumes: Tasks 7–8.
- Produces (crate-internal):
  - `Retired::{Chain(Box<ChainRuntime>), Input(Box<dyn StemInput>), Voice(Box<Voice>)}`;
    `Retirer::new(Producer<Retired>)`, `Retirer::none()`, `retire(&mut self, Retired)`, field
    `leaked: u64`.
  - `ChainFade` (`new(old, frames)`, `blend(...)`, `is_done()`); `Planar::copy_from`.
  - `Voice`: `replace_chain(Box<ChainRuntime>, frames, &mut Retirer)`,
    `begin_source_swap(...)`, `replace_source_now(...)`, `swap_due()`, `swap_ready(min)`,
    `start_swap_fade(frames)`, `postpone_swap(...)`, `consume_swap_time(frames)`,
    `swap_countdown()`, `mark_removed()`, `is_removed()`, `is_removing()`, `set_compensation(bool)`;
    `Voice::process_block(frames, bus, &mut Retirer)`.
  - `RealtimeCore::process_block(out, frames, &mut Retirer)`; `MasterRuntime::replace_chain`,
    `set_safety_limiter(bool)`.
  - `Message` extended: `SetMix { stem, mix }`, `SetCompensation(bool)`, `SetSafetyLimiter(bool)`,
    `ReplaceChain { stem, chain }`, `ReplaceMaster(Box<ChainRuntime>)`,
    `ReplaceSource { stem, input, length }`, `AddStem { voice, mix }`, `RemoveStem(StemId)`
    (no longer `Copy`).
  - `LiveCore::with_mixes(Vec<(StemId, StemMix)>)`, `with_retirer(Retirer)`;
    `build_live(..., retirer)` now also passes the initial mixes.

- [ ] **Step 1: Write the failing tests**

Add `#[cfg(test)] mod live_changes_tests;` to `src/lib.rs`. `src/live_changes_tests.rs`:

```rust
//! Structural and parameter changes while the engine is playing.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use assert_no_alloc::assert_no_alloc;
use infamous_application::SourceOpener;
use infamous_domain::{Channels, EffectKind, EffectSlot, GraphSpec, SlotId, StemId, StemMix};
use infamous_units::Db;
use rtrb::Consumer;

use crate::chain::ChainRuntime;
use crate::input::DirectInput;
use crate::live::{LiveCore, Message, Shared, build_live, message_ring};
use crate::prefetch::Prefetcher;
use crate::registry::EffectRegistry;
use crate::retire::{Retired, Retirer};
use crate::ring::queue;
use crate::testing::*;

struct Rig {
    core: LiveCore,
    tx: rtrb::Producer<Message>,
    retired: Consumer<Retired>,
    shared: Arc<Shared>,
    registry: Arc<EffectRegistry>,
    spec: GraphSpec,
    prefetcher: Prefetcher,
}

fn gain_slot(id: u32, db: f32) -> EffectSlot {
    EffectSlot {
        id: SlotId(id),
        kind: EffectKind("gain".into()),
        bypassed: false,
        params: std::collections::BTreeMap::from([("db".to_owned(), db)]),
    }
}

fn rig(stems: Vec<(&str, Channels, Vec<f32>)>) -> Rig {
    let specs: Vec<_> = stems
        .iter()
        .enumerate()
        .map(|(i, (k, c, d))| stem(i as u32 + 1, k, *c, (d.len() / c.count()) as u64))
        .collect();
    let spec = graph(specs);
    let opener: Arc<dyn SourceOpener> = Arc::new(opener(stems));
    let prefetcher = Prefetcher::new(2);
    let registry = Arc::new(EffectRegistry::with_builtin());
    let (tx, rx) = message_ring(64);
    let (retire_tx, retired) = queue::<Retired>(64);
    let shared = Arc::new(Shared::default());
    let core = build_live(&spec, &registry, &opener, &prefetcher, 16_384, rx, Arc::clone(&shared), Retirer::new(retire_tx))
        .unwrap();
    Rig { core, tx, retired, shared, registry, spec, prefetcher }
}

impl Rig {
    fn send(&mut self, m: Message) {
        assert!(self.tx.push(m).is_ok());
    }

    fn run(&mut self, blocks: usize) -> Vec<f32> {
        let mut all = Vec::new();
        let mut out = vec![0.0_f32; 512];
        for _ in 0..blocks {
            self.core.process(&mut out, 256);
            all.extend(out.iter().step_by(2));
        }
        all
    }

    fn start(&mut self) {
        self.send(Message::Play);
        assert!(wait_until(|| self.run(4).iter().any(|v| *v != 0.0)));
        self.run(8); // finish the fade-in
    }

    fn mix(&self, id: u32) -> StemMix {
        self.spec.stem(StemId(id)).unwrap().mix
    }
}

fn max_step(samples: &[f32]) -> f32 {
    samples.windows(2).fold(0.0_f32, |m, w| m.max((w[1] - w[0]).abs()))
}

#[test]
fn a_fader_change_ramps_without_a_click() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.4; 200_000])]);
    r.start();
    let mut mix = r.mix(1);
    mix.fader = Db(-6.0206);
    r.send(Message::SetMix { stem: StemId(1), mix });
    let out = r.run(8);
    assert!(max_step(&out) < 0.002, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 0.2).abs() < 1e-3);
}

#[test]
fn soloing_one_stem_silences_the_others() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000]), ("b", Channels::Mono, vec![0.2; 200_000])]);
    r.start();
    let mut mix = r.mix(2);
    mix.solo = true;
    r.send(Message::SetMix { stem: StemId(2), mix });
    let out = r.run(8);
    assert!((out[out.len() - 1] - 0.2).abs() < 1e-4);
    let mut back = r.mix(2);
    back.solo = false;
    r.send(Message::SetMix { stem: StemId(2), mix: back });
    let out = r.run(8);
    assert!((out[out.len() - 1] - 0.3).abs() < 1e-4);
}

#[test]
fn replacing_a_chain_crossfades_and_retires_the_old_one() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.4; 200_000])]);
    r.start();
    let slots = [gain_slot(1, -6.0206)];
    let refs: Vec<&EffectSlot> = slots.iter().collect();
    let chain = ChainRuntime::build(&refs, 1, &r.registry, RATE).unwrap();
    r.send(Message::ReplaceChain { stem: StemId(1), chain: Box::new(chain) });
    let out = r.run(8);
    assert!(max_step(&out) < 0.002, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 0.2).abs() < 1e-3);
    assert!(matches!(r.retired.pop(), Ok(Retired::Chain(_))));
}

#[test]
fn replacing_a_source_switches_without_a_discontinuity() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 400_000])]);
    r.start();
    let replacement = opener(vec![("b", Channels::Mono, vec![0.3; 400_000])]);
    let reader = replacement.open(&infamous_domain::CacheKey("b".into())).unwrap();
    let input = crate::prefetch::open_stream(&r.prefetcher, reader, 16_384);
    r.send(Message::ReplaceSource { stem: StemId(1), input: Box::new(input), length: 400_000 });
    let out = r.run(60);
    assert!(max_step(&out) < 0.01, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 0.3).abs() < 1e-4);
    assert!(matches!(r.retired.pop(), Ok(Retired::Input(_))));
}

#[test]
fn a_removed_stem_fades_out_and_is_retired() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000]), ("b", Channels::Mono, vec![0.2; 200_000])]);
    r.start();
    r.send(Message::RemoveStem(StemId(2)));
    let out = r.run(8);
    assert!((out[out.len() - 1] - 0.1).abs() < 1e-4);
    assert!(max_step(&out) < 0.002);
    assert!(matches!(r.retired.pop(), Ok(Retired::Voice(_))));
}

#[test]
fn a_stem_added_while_playing_joins_the_mix() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000])]);
    r.start();
    let mut spec = stem(2, "b", Channels::Mono, 200_000);
    spec.mix = StemMix::default();
    let o = opener(vec![("b", Channels::Mono, vec![0.2; 200_000])]);
    let reader = o.open(&spec.source).unwrap();
    let chain = ChainRuntime::build(&[], 1, &r.registry, RATE).unwrap();
    let voice = crate::voice::Voice::new(&spec, true, Box::new(DirectInput::new(reader)), chain, true, 512, 240);
    r.send(Message::AddStem { voice: Box::new(voice), mix: spec.mix });
    let out = r.run(30);
    assert!((out[out.len() - 1] - 0.3).abs() < 1e-4, "{}", out[out.len() - 1]);
}

#[test]
fn the_safety_limiter_switch_ramps() {
    let mut r = rig(vec![("a", Channels::Mono, vec![1.5; 200_000])]);
    r.start();
    r.run(8);
    let limited = r.run(2);
    assert!(limited.iter().all(|v| *v <= 0.91), "{}", limited[0]);
    r.send(Message::SetSafetyLimiter(false));
    let out = r.run(8);
    assert!(max_step(&out) < 0.01, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 1.5).abs() < 1e-3);
}

#[test]
fn structural_changes_do_not_allocate_on_the_audio_thread() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000]), ("b", Channels::Mono, vec![0.2; 200_000])]);
    r.start();
    let slots = [gain_slot(1, -3.0)];
    let refs: Vec<&EffectSlot> = slots.iter().collect();
    let chain = ChainRuntime::build(&refs, 1, &r.registry, RATE).unwrap();
    let mut mix = r.mix(1);
    mix.pan = 0.5;
    r.send(Message::SetMix { stem: StemId(1), mix });
    r.send(Message::ReplaceChain { stem: StemId(1), chain: Box::new(chain) });
    r.send(Message::RemoveStem(StemId(2)));
    r.send(Message::SetSafetyLimiter(false));
    let mut out = vec![0.0_f32; 512];
    assert_no_alloc(|| {
        for _ in 0..20 {
            r.core.process(&mut out, 256);
        }
    });
    assert_eq!(r.shared.xruns.load(Ordering::Relaxed), 0);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine live_changes`
Expected: FAIL to compile (`Retirer`, new `Message` variants, `build_live` signature).

- [ ] **Step 3: Implement**

`src/retire.rs`:

```rust
//! Hands objects that were replaced on the audio thread back to the main thread to be dropped.

use rtrb::{Producer, PushError};

use crate::chain::ChainRuntime;
use crate::input::StemInput;
use crate::voice::Voice;

/// Something the audio thread no longer needs.
pub(crate) enum Retired {
    Chain(Box<ChainRuntime>),
    Input(Box<dyn StemInput>),
    Voice(Box<Voice>),
}

/// The audio thread's side of the retire queue.
pub(crate) struct Retirer {
    queue: Option<Producer<Retired>>,
    /// Items that did not fit the queue and were leaked instead of freed on the audio thread.
    pub leaked: u64,
}

impl Retirer {
    pub fn new(queue: Producer<Retired>) -> Self {
        Self { queue: Some(queue), leaked: 0 }
    }

    /// A retirer for offline use: items are simply dropped (allocation is fine there).
    pub fn none() -> Self {
        Self { queue: None, leaked: 0 }
    }

    pub fn retire(&mut self, item: Retired) {
        match self.queue.as_mut() {
            Some(queue) => {
                if let Err(PushError::Full(item)) = queue.push(item) {
                    // Freeing here would allocate/deallocate on the audio thread: leak instead.
                    self.leaked += 1;
                    std::mem::forget(item);
                }
            }
            None => drop(item),
        }
    }
}
```

`src/planar.rs`: re-add

```rust
    pub fn copy_from(&mut self, other: &Self, frames: usize) {
        self.data[0][..frames].copy_from_slice(&other.data[0][..frames]);
        self.data[1][..frames].copy_from_slice(&other.data[1][..frames]);
    }
```

`src/chain.rs`: append (needs `use infamous_dsp::{Crossfade, FadeShape};`):

```rust
/// An outgoing chain that is faded out while its replacement fades in.
pub(crate) struct ChainFade {
    pub old: Box<ChainRuntime>,
    fade: Crossfade,
}

impl ChainFade {
    pub fn new(old: Box<ChainRuntime>, frames: u32) -> Self {
        Self { old, fade: Crossfade::new(FadeShape::Linear, frames) }
    }

    /// Blends `old_out` (output of the outgoing chain) and `new_out` into `new_out`.
    pub fn blend(&mut self, old_out: &mut Planar, new_out: &mut Planar, new_channels: usize, frames: usize) {
        let old_channels = self.old.out_channels();
        let (ol, or) = old_out.pair(frames);
        let (nl, nr) = new_out.pair(frames);
        if old_channels == 1 {
            or.copy_from_slice(ol);
        }
        if new_channels == 1 {
            nr.copy_from_slice(nl);
        }
        for i in 0..frames {
            let (go, gn) = self.fade.next();
            nl[i] = ol[i] * go + nl[i] * gn;
            nr[i] = or[i] * go + nr[i] * gn;
        }
    }

    pub fn is_done(&self) -> bool {
        self.fade.is_done()
    }
}
```

`src/voice.rs` — modifications (the unchanged parts of Task 7 stay):

1. Imports: add `use infamous_dsp::{Crossfade, FadeShape};`, `use crate::chain::ChainFade;`,
   `use crate::retire::{Retired, Retirer};`.
2. Add types and fields:

```rust
struct SourceSwap {
    input: Box<dyn StemInput>,
    length: u64,
    countdown: u64,
    fade: Option<Crossfade>,
    region: Option<(u64, u64)>,
}
```

   Fields of `Voice`: `fading: Option<ChainFade>`, `fade_buf: Planar`, `swap: Option<SourceSwap>`,
   `interleaved_b: Vec<f32>`, `removing: bool`; initialise in `Voice::new` to `None`,
   `Planar::new(max_block)`, `None`, `vec![0.0; max_block * 2]`, `false`.
3. New methods:

```rust
    pub fn set_compensation(&mut self, on: bool) {
        self.compensate = on;
    }

    /// Replaces the chain; the outgoing one is faded out over `frames` and then retired.
    pub fn replace_chain(&mut self, chain: Box<ChainRuntime>, frames: u32, retire: &mut Retirer) {
        let old = std::mem::replace(&mut self.chain, chain);
        if let Some(previous) = self.fading.take() {
            retire.retire(Retired::Chain(previous.old));
        }
        self.fading = Some(ChainFade::new(old, frames));
    }

    /// Replaces the input immediately (nothing is playing, so there is no click to avoid).
    pub fn replace_source_now(
        &mut self,
        mut input: Box<dyn StemInput>,
        length: u64,
        position: u64,
        region: Option<(u64, u64)>,
        retire: &mut Retirer,
    ) {
        input.restart(position, region.filter(|(_, end)| position < *end));
        let old = std::mem::replace(&mut self.input, input);
        self.length = length;
        retire.retire(Retired::Input(old));
        if let Some(swap) = self.swap.take() {
            retire.retire(Retired::Input(swap.input));
        }
    }

    /// Prepares a swap that happens `horizon` frames from now, at project position `switch_pos`.
    pub fn begin_source_swap(
        &mut self,
        mut input: Box<dyn StemInput>,
        length: u64,
        switch_pos: u64,
        region: Option<(u64, u64)>,
        horizon: u64,
        retire: &mut Retirer,
    ) {
        input.restart(switch_pos, region.filter(|(_, end)| switch_pos < *end));
        if let Some(previous) = self.swap.take() {
            retire.retire(Retired::Input(previous.input));
        }
        self.swap = Some(SourceSwap { input, length, countdown: horizon, fade: None, region });
    }

    /// Frames until the pending swap is due (only while it has not started fading).
    pub fn swap_countdown(&self) -> Option<u64> {
        self.swap.as_ref().filter(|s| s.fade.is_none() && s.countdown > 0).map(|s| s.countdown)
    }

    /// True when the pending swap's moment has come and it has not started fading yet.
    pub fn swap_due(&self) -> bool {
        self.swap.as_ref().is_some_and(|s| s.fade.is_none() && s.countdown == 0)
    }

    pub fn swap_ready(&mut self, min_frames: usize) -> bool {
        self.swap.as_mut().is_some_and(|s| s.input.ready(min_frames))
    }

    pub fn start_swap_fade(&mut self, frames: u32) {
        if let Some(swap) = self.swap.as_mut() {
            swap.fade = Some(Crossfade::new(FadeShape::EqualPower, frames));
        }
    }

    /// The new input was not ready in time: try again `horizon` frames later at `switch_pos`.
    pub fn postpone_swap(&mut self, switch_pos: u64, horizon: u64) {
        if let Some(swap) = self.swap.as_mut() {
            let region = swap.region.filter(|(_, end)| switch_pos < *end);
            swap.input.restart(switch_pos, region);
            swap.countdown = horizon;
        }
    }

    /// Counts played frames down towards the swap.
    pub fn consume_swap_time(&mut self, frames: u64) {
        if let Some(swap) = self.swap.as_mut() {
            if swap.fade.is_none() {
                swap.countdown = swap.countdown.saturating_sub(frames);
            }
        }
    }

    /// Starts fading the stem out; it is removed once silent.
    pub fn mark_removed(&mut self) {
        self.removing = true;
        self.level.set_target(0.0, self.ramp_frames);
    }

    pub fn is_removed(&self) -> bool {
        self.removing && self.level.is_idle() && self.level.value() == 0.0
    }

    pub fn is_removing(&self) -> bool {
        self.removing
    }
```

4. In `process_block`: change the signature to
   `pub fn process_block(&mut self, frames: usize, bus: &mut Planar, retire: &mut Retirer)`;
   replace the line `let got = self.input.pull(&mut self.interleaved, frames);` with:

```rust
        let ch = self.in_channels;
        let mut swap_finished = false;
        let got = match self.swap.as_mut() {
            Some(swap) if swap.fade.is_some() => {
                let a = self.input.pull(&mut self.interleaved, frames);
                self.interleaved[a * ch..frames * ch].fill(0.0);
                let b = swap.input.pull(&mut self.interleaved_b, frames);
                self.interleaved_b[b * ch..frames * ch].fill(0.0);
                if let Some(fade) = swap.fade.as_mut() {
                    for i in 0..frames {
                        let (old, new) = fade.next();
                        for c in 0..ch {
                            let k = i * ch + c;
                            self.interleaved[k] = self.interleaved[k] * old + self.interleaved_b[k] * new;
                        }
                    }
                    swap_finished = fade.is_done();
                }
                a.max(b)
            }
            _ => self.input.pull(&mut self.interleaved, frames),
        };
        if swap_finished {
            if let Some(swap) = self.swap.take() {
                let old = std::mem::replace(&mut self.input, swap.input);
                self.length = swap.length;
                retire.retire(Retired::Input(old));
            }
        }
```

   (delete the earlier `let ch = self.in_channels;` line so it is declared once.) Replace
   `self.chain.process(&mut self.scratch, frames);` with:

```rust
        if let Some(fade) = self.fading.as_mut() {
            self.fade_buf.copy_from(&self.scratch, frames);
            fade.old.process(&mut self.fade_buf, frames);
            self.chain.process(&mut self.scratch, frames);
            fade.blend(&mut self.fade_buf, &mut self.scratch, self.chain.out_channels(), frames);
            if fade.is_done() {
                if let Some(done) = self.fading.take() {
                    retire.retire(Retired::Chain(done.old));
                }
            }
        } else {
            self.chain.process(&mut self.scratch, frames);
        }
```

`src/core.rs`:

```rust
impl MasterRuntime {
    /// Replaces the master chain; the outgoing one fades out and is then retired.
    pub fn replace_chain(&mut self, chain: Box<ChainRuntime>, frames: u32, retire: &mut Retirer) {
        let old = std::mem::replace(&mut self.chain, chain);
        if let Some(previous) = self.fading.take() {
            retire.retire(Retired::Chain(previous.old));
        }
        self.fading = Some(ChainFade::new(old, frames));
    }

    pub fn set_safety_limiter(&mut self, enabled: bool) {
        if let Some(limiter) = self.limiter.as_mut() {
            limiter.set_enabled(enabled);
        }
    }
}
```

   Add to `MasterRuntime` the fields `pub fading: Option<ChainFade>` and `pub fade_buf: Planar`
   (create in `build_master` with `None` and `Planar::new(ctx.max_block)`), change
   `RealtimeCore::process_block(&mut self, out, frames, retire: &mut Retirer)` to pass `retire` to
   `voice.process_block(frames, &mut self.bus, retire)`, and replace
   `self.master.chain.process(&mut self.bus, frames);` with:

```rust
        if let Some(fade) = self.master.fading.as_mut() {
            self.master.fade_buf.copy_from(&self.bus, frames);
            fade.old.process(&mut self.master.fade_buf, frames);
            self.master.chain.process(&mut self.bus, frames);
            fade.blend(&mut self.master.fade_buf, &mut self.bus, 2, frames);
            if fade.is_done() {
                if let Some(done) = self.master.fading.take() {
                    retire.retire(Retired::Chain(done.old));
                }
            }
        } else {
            self.master.chain.process(&mut self.bus, frames);
        }
```

   Imports: `ChainFade`, `Retired`, `Retirer`. Every caller of `process_block` gets a
   `&mut Retirer`: in `render.rs` create `let mut retirer = Retirer::none();` and pass it; in the
   Task 7 core test use `&mut Retirer::none()`.

`src/live.rs` modifications:

```rust
use infamous_domain::{StemId, StemMix};
use crate::chain::ChainRuntime;
use crate::retire::{Retired, Retirer};
use crate::input::StemInput;
use crate::voice::Voice;
use crate::transport::advance;

/// Frames between a source swap request and the crossfade (the new stream fills meanwhile).
const SWAP_HORIZON: u64 = 4_800;

/// Control messages from the main thread to the audio thread.
pub(crate) enum Message {
    Play,
    Pause,
    Seek(u64),
    SetLoop(Option<(u64, u64)>),
    SetMix { stem: StemId, mix: StemMix },
    SetCompensation(bool),
    SetSafetyLimiter(bool),
    ReplaceChain { stem: StemId, chain: Box<ChainRuntime> },
    ReplaceMaster(Box<ChainRuntime>),
    ReplaceSource { stem: StemId, input: Box<dyn StemInput>, length: u64 },
    AddStem { voice: Box<Voice>, mix: StemMix },
    RemoveStem(StemId),
}
```

(remove the `#[derive(Debug, Clone, Copy, PartialEq)]` of `Message`; Task 8 tests only construct
and push messages.) Add to `LiveCore` the fields `mixes: Vec<(StemId, StemMix)>` and
`retirer: Retirer` (initialised `Vec::with_capacity(MAX_STEMS)` and `Retirer::none()` in `new`,
and in `new` also `core.voices.reserve(MAX_STEMS)`; `MAX_STEMS` from `infamous_domain`), with:

```rust
    /// Initial mixer state of every stem (needed to resolve solo/mute for all stems).
    #[must_use]
    pub fn with_mixes(mut self, mixes: Vec<(StemId, StemMix)>) -> Self {
        self.mixes.extend(mixes);
        self
    }

    #[must_use]
    pub fn with_retirer(mut self, retirer: Retirer) -> Self {
        self.retirer = retirer;
        self
    }

    fn apply_mixes(&mut self) {
        let any_solo = self.mixes.iter().any(|(_, m)| m.solo);
        for voice in &mut self.core.voices {
            if voice.is_removing() {
                continue;
            }
            if let Some((_, mix)) = self.mixes.iter().find(|(id, _)| *id == voice.id) {
                voice.set_mix(mix, mix.audible(any_solo));
            }
        }
    }

    fn set_stem_mix(&mut self, stem: StemId, mix: StemMix) {
        match self.mixes.iter_mut().find(|(id, _)| *id == stem) {
            Some(entry) => entry.1 = mix,
            None => {
                if self.mixes.len() < self.mixes.capacity() {
                    self.mixes.push((stem, mix));
                }
            }
        }
        self.apply_mixes();
    }
```

In `apply` add the new arms:

```rust
            Message::SetMix { stem, mix } => self.set_stem_mix(stem, mix),
            Message::SetCompensation(on) => {
                for voice in &mut self.core.voices {
                    voice.set_compensation(on);
                }
            }
            Message::SetSafetyLimiter(enabled) => self.core.master.set_safety_limiter(enabled),
            Message::ReplaceChain { stem, chain } => {
                match self.core.voices.iter_mut().find(|v| v.id == stem) {
                    Some(voice) => voice.replace_chain(chain, self.fade_frames, &mut self.retirer),
                    None => self.retirer.retire(Retired::Chain(chain)),
                }
            }
            Message::ReplaceMaster(chain) => {
                self.core.master.replace_chain(chain, self.fade_frames, &mut self.retirer);
            }
            Message::ReplaceSource { stem, input, length } => {
                let playing = matches!(self.phase, Phase::Running | Phase::FadeOut(_));
                let position = self.position;
                let region = self.loop_region;
                let switch_pos = advance(position, SWAP_HORIZON, region, self.length);
                match self.core.voices.iter_mut().find(|v| v.id == stem) {
                    Some(voice) if playing => {
                        voice.begin_source_swap(input, length, switch_pos, region, SWAP_HORIZON, &mut self.retirer);
                    }
                    Some(voice) => voice.replace_source_now(input, length, position, region, &mut self.retirer),
                    None => self.retirer.retire(Retired::Input(input)),
                }
            }
            Message::AddStem { mut voice, mix } => {
                if self.core.voices.len() < self.core.voices.capacity() {
                    let region = self.loop_region.filter(|(_, e)| self.position < *e);
                    voice.restart(self.position, region);
                    let id = voice.id;
                    self.core.voices.push(voice);
                    self.set_stem_mix(id, mix);
                } else {
                    self.retirer.retire(Retired::Voice(voice));
                }
            }
            Message::RemoveStem(stem) => {
                if let Some(voice) = self.core.voices.iter_mut().find(|v| v.id == stem) {
                    voice.mark_removed();
                }
            }
```

   `mix_stem` is a no-op helper that only returns the id argument; simplify to
   `let id = voice.id;` before the push and call `self.set_stem_mix(id, mix)`.

   In `process_chunk`, in the `Phase::Running | Phase::FadeOut(_)` arm: before `self.core.process_block`
   run the swap activation, and replace the call with the retirer-passing version:

```rust
                for i in 0..self.core.voices.len() {
                    if self.core.voices[i].swap_due() {
                        if self.core.voices[i].swap_ready(MIN_FILL_FRAMES) {
                            self.core.voices[i].start_swap_fade(self.fade_frames);
                        } else {
                            let again = advance(self.position, SWAP_HORIZON, self.loop_region, self.length);
                            self.core.voices[i].postpone_swap(again, SWAP_HORIZON);
                        }
                    }
                }
                self.core.process_block(out, frames, &mut self.retirer);
                for voice in &mut self.core.voices {
                    voice.consume_swap_time(frames as u64);
                }
                let mut i = 0;
                while i < self.core.voices.len() {
                    if self.core.voices[i].is_removed() {
                        let voice = self.core.voices.swap_remove(i);
                        let id = voice.id;
                        self.retirer.retire(Retired::Voice(voice));
                        // A replacement voice with the same id may already be in the list.
                        if !self.core.voices.iter().any(|v| v.id == id) {
                            self.mixes.retain(|(m, _)| *m != id);
                        }
                        self.apply_mixes();
                    } else {
                        i += 1;
                    }
                }
```

   (Voices are boxed since Task 7, so retiring one moves a pointer and allocates nothing.)
   Also limit each chunk so a swap starts exactly on its frame: in `process`, compute
   `let chunk = (frames - done).min(MAX_BLOCK).min(self.next_swap_distance());` with

```rust
    /// Frames until the nearest pending source swap becomes due (at least 1).
    fn next_swap_distance(&self) -> usize {
        self.core
            .voices
            .iter()
            .filter_map(|v| v.swap_countdown())
            .min()
            .map_or(usize::MAX, |d| d.max(1) as usize)
    }
```

   `build_live` gains the parameter `retirer: Retirer` and ends with
   `Ok(LiveCore::new(core, messages, shared, spec.length().0, 240)
       .with_mixes(spec.stems.iter().map(|s| (s.id, s.mix)).collect())
       .with_retirer(retirer))`.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS (Task 7 and 8 tests included; `process_block` calls updated).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/adapters/engine
git commit -m "feat(engine): add live mix ramps, chain and source swaps and stem add/remove"
```

---

### Task 10: Device backend, output resampler, the `NativeEngine` and health

**Files:**
- Create: `crates/adapters/engine/src/backend/{mod.rs,fake.rs,cpal_backend.rs}`,
  `src/output_resampler.rs`, `src/engine.rs`, `tests/device_smoke.rs`
- Create: `crates/application/src/health.rs`
- Modify: `crates/adapters/engine/{Cargo.toml,src/lib.rs,src/live.rs}`,
  `crates/application/{src/lib.rs,src/fakes.rs}`,
  `crates/adapters/logging/src/metrics.rs`, `.github/workflows/ci.yml`, root `Cargo.toml`

**Interfaces:**
- Consumes: Tasks 5–9.
- Produces (`infamous_adapter_engine`):
  - `AudioBackend` (`supported_rates`, `default_rate`, `open`, `close`), `DeviceRequest`,
    `OpenedDevice`, `BackendError`, `negotiate(project, supported, default) -> u32`,
    `FakeBackend` (`new(rates, default)`, `drive(frames) -> Vec<f32>`, `lose_device()`,
    `opened_requests()`), `CpalBackend::new()`.
  - `EngineConfig { buffer_frames, ring_seconds, reader_threads, device }` (`Default`),
    `EngineEvent::{DeviceLost, DeviceRecovered { sample_rate, resampling }, RecoveryFailed(String), UnderrunsIncreased(u64), XrunsIncreased(u64)}`,
    `NativeEngine::new(config, Arc<EffectRegistry>, Arc<dyn SourceOpener>, backend)` implementing
    `AudioEngine`, with `poll(&mut self) -> Vec<EngineEvent>`.
  - `infamous_application::report_engine_health(&dyn AudioEngine, &dyn Metrics)`;
    `OtelMetrics::record_engine` (gauges `audio.dsp_load`, `audio.xruns`, `audio.underruns`,
    `audio.buffer_frames`, `audio.sample_rate`, `audio.resampling`).

- [ ] **Step 1: Dependencies and CI**

Root `Cargo.toml`: `cpal = "0.15"` (resolve to the newest release per the Global Constraints;
`cpal` on Linux needs the ALSA development headers). In
`crates/adapters/engine/Cargo.toml` add `cpal.workspace = true` and
`rubato.workspace = true` under `[dependencies]`.

In `.github/workflows/ci.yml`, in the `rust` job, directly after the `actions/checkout` step:

```yaml
      - name: Audio development headers (Linux)
        if: runner.os == 'Linux'
        run: sudo apt-get update && sudo apt-get install -y libasound2-dev
```

- [ ] **Step 2: Write the failing tests**

`src/backend/mod.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiation_prefers_the_project_rate_then_48k_then_44k_then_the_default() {
        assert_eq!(negotiate(96_000, &[44_100, 48_000, 96_000], 48_000), 96_000);
        assert_eq!(negotiate(88_200, &[44_100, 48_000], 44_100), 48_000);
        assert_eq!(negotiate(88_200, &[44_100], 22_050), 44_100);
        assert_eq!(negotiate(88_200, &[32_000], 32_000), 32_000);
        assert_eq!(negotiate(88_200, &[], 16_000), 16_000);
    }
}
```

`src/output_resampler.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_a_sine_between_rates_in_device_sized_blocks() {
        let mut r = OutputResampler::new(44_100, 48_000, 4_096).unwrap();
        let mut phase = 0.0_f32;
        let mut render = |buf: &mut [f32], frames: usize| {
            for i in 0..frames {
                let v = 0.5 * phase.sin();
                phase += 2.0 * std::f32::consts::PI * 1_000.0 / 44_100.0;
                buf[2 * i] = v;
                buf[2 * i + 1] = v;
            }
        };
        let mut all = Vec::new();
        let mut out = vec![0.0_f32; 2 * 480];
        for _ in 0..100 {
            r.fill(&mut out, &mut render);
            all.extend(out.iter().step_by(2));
        }
        assert_eq!(all.len(), 48_000);
        let crossings = all[4_800..].windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        // 43 200 frames at 48 kHz = 0.9 s of a 1 kHz tone.
        assert!((897..=903).contains(&crossings), "crossings {crossings}");
        let peak = all[4_800..].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.5).abs() < 0.02, "peak {peak}");
    }

    #[test]
    fn odd_device_block_sizes_are_fine() {
        let mut r = OutputResampler::new(48_000, 44_100, 4_096).unwrap();
        let mut render = |buf: &mut [f32], frames: usize| buf[..frames * 2].fill(0.25);
        let mut total = 0;
        for size in [1, 7, 333, 1_024, 5] {
            let mut out = vec![0.0_f32; size * 2];
            r.fill(&mut out, &mut render);
            total += size;
            assert!(out.iter().all(|v| v.is_finite()));
        }
        assert_eq!(total, 1_370);
    }
}
```

`src/engine.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::FakeBackend;
    use crate::testing::*;
    use infamous_application::{AudioEngine, SourceOpener};
    use infamous_domain::{Channels, EffectKind, EffectSlot, SlotId};
    use infamous_units::FrameCount;

    fn engine(
        sources: Vec<(&str, Channels, Vec<f32>)>,
        backend: FakeBackend,
    ) -> NativeEngine<FakeBackend> {
        let opener: Arc<dyn SourceOpener> = Arc::new(opener(sources));
        NativeEngine::new(EngineConfig::default(), Arc::new(EffectRegistry::with_builtin()), opener, backend)
    }

    fn drive_until_sound(backend: &FakeBackend, frames: usize) -> Vec<f32> {
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = backend.drive(frames);
            out.iter().any(|v| *v != 0.0)
        }));
        out
    }

    fn one_stem(frames: u64) -> infamous_domain::GraphSpec {
        graph(vec![stem(1, "a", Channels::Mono, frames)])
    }

    #[test]
    fn plays_through_the_device_callback_at_the_project_rate() {
        let backend = FakeBackend::new(vec![44_100, 48_000], 48_000);
        let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 200_000])], backend.clone());
        e.load(&one_stem(200_000)).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        let more = backend.drive(256);
        assert!((more[2 * 255] - 0.2).abs() < 1e-6);
        let h = e.health();
        assert!(h.playing && !h.resampling);
        assert_eq!(h.sample_rate, RATE);
        assert_eq!(h.buffer_frames, 256);
        assert!(h.position.0 > 0);
    }

    #[test]
    fn rate_fallback_uses_the_resampler() {
        let mut spec = graph(vec![stem(1, "a", Channels::Mono, 200_000)]);
        spec.sample_rate = SampleRate(44_100);
        let tone: Vec<f32> = (0..200_000)
            .map(|n| 0.5 * (2.0 * std::f32::consts::PI * 1_000.0 * n as f32 / 44_100.0).sin())
            .collect();
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let o: Arc<dyn SourceOpener> = {
            let mut m = MemorySourceOpener::new();
            m.insert(infamous_domain::CacheKey("a".into()), Channels::Mono, SampleRate(44_100), tone);
            Arc::new(m)
        };
        let mut e = NativeEngine::new(EngineConfig::default(), Arc::new(EffectRegistry::with_builtin()), o, backend.clone());
        e.load(&spec).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 480);
        backend.drive(4_800);
        let mut left = Vec::new();
        for _ in 0..100 {
            left.extend(backend.drive(480).iter().step_by(2));
        }
        let crossings = left.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((997..=1_003).contains(&crossings), "crossings {crossings}");
        assert!(e.health().resampling);
        assert_eq!(backend.opened_requests()[0].sample_rate, 48_000);
    }

    #[test]
    fn device_loss_emits_an_event_and_recovers_on_the_default_device() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 400_000])], backend.clone());
        e.load(&one_stem(400_000)).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        backend.drive(2_560);
        let before = e.health().position.0;
        backend.lose_device();
        let events = e.poll();
        assert!(events.contains(&EngineEvent::DeviceLost), "{events:?}");
        assert!(events.iter().any(|ev| matches!(ev, EngineEvent::DeviceRecovered { .. })), "{events:?}");
        assert_eq!(backend.opened_requests().len(), 2);
        drive_until_sound(&backend, 256);
        assert!(e.health().position.0 >= before.saturating_sub(1_000));
    }

    #[test]
    fn a_failed_recovery_is_reported_not_panicked() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 50_000])], backend.clone());
        e.load(&one_stem(50_000)).unwrap();
        backend.refuse_next_open();
        backend.lose_device();
        let events = e.poll();
        assert!(events.contains(&EngineEvent::DeviceLost));
        assert!(events.iter().any(|ev| matches!(ev, EngineEvent::RecoveryFailed(_))), "{events:?}");
    }

    #[test]
    fn a_second_load_changes_the_running_graph_live() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.1; 400_000]), ("b", Channels::Mono, vec![0.2; 400_000])],
            backend.clone(),
        );
        let mut a = one_stem(400_000);
        e.load(&a).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);

        a.stems[0].insert_slots = vec![EffectSlot {
            id: SlotId(1),
            kind: EffectKind("gain".into()),
            bypassed: false,
            params: std::collections::BTreeMap::from([("db".to_owned(), -6.0206)]),
        }];
        a.stems.push(stem(2, "b", Channels::Mono, 400_000));
        e.load(&a).unwrap();
        // The new stem's stream must fill first; then 0.1 * 0.5 + 0.2.
        assert!(wait_until(|| {
            let out = backend.drive(256);
            (out[2 * 255] - 0.25).abs() < 1e-3
        }));
        // Removing it again returns to the first stem alone.
        let mut only_a = a.clone();
        only_a.stems.truncate(1);
        e.load(&only_a).unwrap();
        assert!(wait_until(|| (backend.drive(256)[2 * 255] - 0.05).abs() < 1e-3));
    }

    #[test]
    fn an_invalid_graph_is_rejected_and_playback_continues() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 200_000])], backend.clone());
        e.load(&one_stem(200_000)).unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        let mut bad = one_stem(200_000);
        bad.stems[0].insert_slots = vec![EffectSlot {
            id: SlotId(9),
            kind: EffectKind("does-not-exist".into()),
            bypassed: false,
            params: std::collections::BTreeMap::new(),
        }];
        assert!(e.load(&bad).is_err());
        let out = backend.drive(256);
        assert!((out[2 * 255] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn transport_and_mix_commands_require_a_loaded_graph() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(vec![], backend);
        assert!(e.play().is_err());
        assert!(e.seek(FrameCount(10)).is_err());
        assert_eq!(e.health().position, FrameCount(0));
    }
}
```

`tests/device_smoke.rs`:

```rust
//! Opens the real default output device and plays a tone for a second. Ignored by default (CI
//! machines have no sound card): run with `cargo test -p infamous-adapter-engine -- --ignored`.

use std::sync::Arc;
use std::time::Duration;

use infamous_adapter_engine::{CpalBackend, EffectRegistry, EngineConfig, MemorySourceOpener, NativeEngine};
use infamous_application::{AudioEngine, SourceOpener};
use infamous_domain::{BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap};
use infamous_units::{FrameCount, SampleRate};

#[test]
#[ignore = "needs a sound card"]
fn plays_a_tone_on_the_default_device() {
    let rate = SampleRate(48_000);
    let tone: Vec<f32> = (0..96_000)
        .map(|n| 0.1 * (2.0 * std::f32::consts::PI * 440.0 * n as f32 / 48_000.0).sin())
        .collect();
    let mut opener = MemorySourceOpener::new();
    opener.insert(CacheKey("tone".into()), Channels::Mono, rate, tone);
    let opener: Arc<dyn SourceOpener> = Arc::new(opener);
    let mut spec = GraphSpec::new(rate);
    spec.stems.push(StemSpec {
        id: StemId(1),
        name: "tone".into(),
        source: CacheKey("tone".into()),
        channels: Channels::Mono,
        frames: FrameCount(96_000),
        output: BusId::Master,
        mix: StemMix::default(),
        input_slots: vec![],
        insert_slots: vec![],
        time_map: TimeMap::identity(),
    });
    let mut engine = NativeEngine::new(
        EngineConfig::default(),
        Arc::new(EffectRegistry::with_builtin()),
        opener,
        CpalBackend::new(),
    );
    engine.load(&spec).unwrap();
    engine.play().unwrap();
    std::thread::sleep(Duration::from_millis(1_200));
    let health = engine.health();
    eprintln!("{health:?}");
    assert!(health.position.0 > 40_000, "position {}", health.position.0);
    assert!(health.dsp_load < 0.5, "dsp load {}", health.dsp_load);
}
```

`crates/application/src/health.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeEngine, RecordingMetrics};

    #[test]
    fn the_engine_health_reaches_the_metrics_port() {
        let engine = FakeEngine::new();
        let metrics = RecordingMetrics::default();
        report_engine_health(&engine, &metrics);
        let records = metrics.engine_records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0], engine.health());
    }
}
```

In `crates/adapters/logging/src/metrics.rs` add this test to the existing tests module:

```rust
    #[test]
    fn engine_health_is_recorded_as_gauges() {
        use infamous_application::EngineHealth;
        use infamous_units::{FrameCount, SampleRate};
        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_reader(PeriodicReader::builder(exporter.clone()).build())
            .build();
        let metrics = OtelMetrics::new(provider.meter("test"));
        metrics.record_engine(&EngineHealth {
            dsp_load: 0.25,
            xruns: 2,
            underruns: 1,
            sample_rate: SampleRate(48_000),
            buffer_frames: 256,
            resampling: true,
            playing: true,
            position: FrameCount(10),
        });
        provider.force_flush().unwrap();
        let names: Vec<String> = exporter
            .get_finished_metrics()
            .unwrap()
            .iter()
            .flat_map(|rm| rm.scope_metrics())
            .flat_map(|sm| sm.metrics())
            .map(|m| m.name().to_owned())
            .collect();
        for expected in ["audio.dsp_load", "audio.xruns", "audio.underruns", "audio.resampling"] {
            assert!(names.contains(&expected.to_owned()), "{expected} missing in {names:?}");
        }
    }
```

(add `infamous-units.workspace = true` to `crates/adapters/logging/Cargo.toml`.)

- [ ] **Step 3: Run to verify failure**

Run: `cargo test --workspace --all-features`
Expected: FAIL to compile.

- [ ] **Step 4: Implement the application part**

`crates/application/src/health.rs` (above its test):

```rust
//! Samples the engine's health for the metrics port.

use crate::engine_ports::AudioEngine;
use crate::ports::Metrics;

/// Reports one health snapshot; composition roots call this periodically (about once a second).
pub fn report_engine_health(engine: &dyn AudioEngine, metrics: &dyn Metrics) {
    metrics.record_engine(&engine.health());
}
```

`lib.rs`: add `mod health;` and `pub use health::report_engine_health;`.

`fakes.rs`: change `RecordingMetrics` to also hold
`engine: Rc<RefCell<Vec<EngineHealth>>>` (derive `Default` still works), implement
`fn record_engine(&self, health: &EngineHealth) { self.engine.borrow_mut().push(*health); }` in its
`Metrics` impl, and add `pub fn engine_records(&self) -> Vec<EngineHealth>`.

`crates/adapters/logging/src/metrics.rs` (extend the existing implementation):

```rust
use opentelemetry::metrics::Gauge;
use infamous_application::EngineHealth;

pub struct OtelMetrics {
    count: Counter<u64>,
    duration: Histogram<f64>,
    dsp_load: Gauge<f64>,
    xruns: Gauge<u64>,
    underruns: Gauge<u64>,
    buffer_frames: Gauge<u64>,
    sample_rate: Gauge<u64>,
    resampling: Gauge<u64>,
}
```

In `OtelMetrics::new` build the extra instruments with `meter.f64_gauge("audio.dsp_load")`,
`meter.u64_gauge("audio.xruns")`, `"audio.underruns"`, `"audio.buffer_frames"`,
`"audio.sample_rate"`, `"audio.resampling"` (`.build()`), and implement

```rust
    fn record_engine(&self, health: &EngineHealth) {
        self.dsp_load.record(f64::from(health.dsp_load), &[]);
        self.xruns.record(health.xruns, &[]);
        self.underruns.record(health.underruns, &[]);
        self.buffer_frames.record(u64::from(health.buffer_frames), &[]);
        self.sample_rate.record(u64::from(health.sample_rate.0), &[]);
        self.resampling.record(u64::from(health.resampling), &[]);
    }
```

in the `Metrics` impl.

- [ ] **Step 5: Implement the backends**

`src/backend/mod.rs` (above its test):

```rust
//! The audio device behind a trait, so the engine is testable without a sound card.

use std::sync::Arc;

mod cpal_backend;
mod fake;

pub use cpal_backend::CpalBackend;
pub use fake::FakeBackend;

/// What the engine asks of the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRequest {
    /// Device name; `None` is the system default.
    pub device: Option<String>,
    /// Sample rate to open at.
    pub sample_rate: u32,
    /// Buffer size in frames.
    pub buffer_frames: u32,
}

/// The device as opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedDevice {
    /// Device name.
    pub name: String,
    /// Actual sample rate.
    pub sample_rate: u32,
    /// Actual buffer size in frames (the requested one when the device does not say).
    pub buffer_frames: u32,
}

/// Why the device could not be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackendError {
    /// There is no output device.
    #[error("no output device available")]
    NoDevice,
    /// The device refused or failed.
    #[error("{0}")]
    Failed(String),
}

/// Fills interleaved stereo `f32` output; runs on the device's real-time thread.
pub type AudioCallback = Box<dyn FnMut(&mut [f32]) + Send>;
/// Called (from any thread) when the stream fails, for example when the device disappears.
pub type ErrorCallback = Arc<dyn Fn(String) + Send + Sync>;

/// An audio output device.
pub trait AudioBackend: Send {
    /// Sample rates the device supports for stereo `f32` output.
    fn supported_rates(&self, device: Option<&str>) -> Result<Vec<u32>, BackendError>;
    /// The device's preferred sample rate.
    fn default_rate(&self, device: Option<&str>) -> Result<u32, BackendError>;
    /// Opens the device and starts calling `callback`.
    fn open(
        &mut self,
        request: &DeviceRequest,
        callback: AudioCallback,
        on_error: ErrorCallback,
    ) -> Result<OpenedDevice, BackendError>;
    /// Stops the stream.
    fn close(&mut self);
}

/// The rate to open at: the project rate, else 48 kHz, else 44.1 kHz, else the device default.
pub fn negotiate(project: u32, supported: &[u32], default: u32) -> u32 {
    [project, 48_000, 44_100].into_iter().find(|rate| supported.contains(rate)).unwrap_or(default)
}
```

`src/backend/fake.rs`:

```rust
//! A device that is driven by the test.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{AudioBackend, AudioCallback, BackendError, DeviceRequest, ErrorCallback, OpenedDevice};

struct State {
    rates: Vec<u32>,
    default_rate: u32,
    callback: Option<AudioCallback>,
    on_error: Option<ErrorCallback>,
    opened: Vec<DeviceRequest>,
    refuse_next: bool,
}

/// A fake output device; clones share state.
#[derive(Clone)]
pub struct FakeBackend {
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeBackend {
    /// A device supporting `rates`, preferring `default_rate`.
    pub fn new(rates: Vec<u32>, default_rate: u32) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                rates,
                default_rate,
                callback: None,
                on_error: None,
                opened: Vec::new(),
                refuse_next: false,
            })),
        }
    }

    /// Runs the audio callback once for `frames` frames and returns the interleaved output.
    pub fn drive(&self, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0_f32; frames * 2];
        // The callback is taken out so that the state lock is not held while it runs.
        let callback = lock(&self.state).callback.take();
        if let Some(mut callback) = callback {
            callback(&mut out);
            lock(&self.state).callback = Some(callback);
        }
        out
    }

    /// Simulates the device disappearing: the error callback fires and the stream stops.
    pub fn lose_device(&self) {
        let (callback, on_error) = {
            let mut state = lock(&self.state);
            (state.callback.take(), state.on_error.clone())
        };
        drop(callback);
        if let Some(on_error) = on_error {
            on_error("device disconnected".to_owned());
        }
    }

    /// The next `open` fails.
    pub fn refuse_next_open(&self) {
        lock(&self.state).refuse_next = true;
    }

    /// Every request the engine has opened the device with.
    pub fn opened_requests(&self) -> Vec<DeviceRequest> {
        lock(&self.state).opened.clone()
    }
}

impl AudioBackend for FakeBackend {
    fn supported_rates(&self, _device: Option<&str>) -> Result<Vec<u32>, BackendError> {
        Ok(lock(&self.state).rates.clone())
    }

    fn default_rate(&self, _device: Option<&str>) -> Result<u32, BackendError> {
        Ok(lock(&self.state).default_rate)
    }

    fn open(
        &mut self,
        request: &DeviceRequest,
        callback: AudioCallback,
        on_error: ErrorCallback,
    ) -> Result<OpenedDevice, BackendError> {
        let mut state = lock(&self.state);
        if state.refuse_next {
            state.refuse_next = false;
            return Err(BackendError::Failed("the device refused to open".into()));
        }
        state.opened.push(request.clone());
        state.callback = Some(callback);
        state.on_error = Some(on_error);
        Ok(OpenedDevice {
            name: "fake".into(),
            sample_rate: request.sample_rate,
            buffer_frames: request.buffer_frames,
        })
    }

    fn close(&mut self) {
        lock(&self.state).callback = None;
    }
}
```

`src/backend/cpal_backend.rs` (touches the `cpal` API; adjust names per the pinned version):

```rust
//! The real device through cpal: CoreAudio on macOS, ALSA (and PipeWire's ALSA layer) on Linux.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::{AudioBackend, AudioCallback, BackendError, DeviceRequest, ErrorCallback, OpenedDevice};

const CANDIDATE_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// The default audio host of the platform.
pub struct CpalBackend {
    stream: Option<cpal::Stream>,
}

impl CpalBackend {
    /// A backend with no open stream.
    pub fn new() -> Self {
        Self { stream: None }
    }
}

impl Default for CpalBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn failed(error: impl std::fmt::Display) -> BackendError {
    BackendError::Failed(error.to_string())
}

fn pick_device(name: Option<&str>) -> Result<cpal::Device, BackendError> {
    let host = cpal::default_host();
    match name {
        None => host.default_output_device().ok_or(BackendError::NoDevice),
        Some(wanted) => host
            .output_devices()
            .map_err(failed)?
            .find(|d| d.name().is_ok_and(|n| n == wanted))
            .ok_or(BackendError::NoDevice),
    }
}

impl AudioBackend for CpalBackend {
    fn supported_rates(&self, device: Option<&str>) -> Result<Vec<u32>, BackendError> {
        let device = pick_device(device)?;
        let mut rates = Vec::new();
        for config in device.supported_output_configs().map_err(failed)? {
            if config.channels() != 2 || config.sample_format() != cpal::SampleFormat::F32 {
                continue;
            }
            for rate in CANDIDATE_RATES {
                let in_range = config.min_sample_rate().0 <= rate && rate <= config.max_sample_rate().0;
                if in_range && !rates.contains(&rate) {
                    rates.push(rate);
                }
            }
        }
        Ok(rates)
    }

    fn default_rate(&self, device: Option<&str>) -> Result<u32, BackendError> {
        let device = pick_device(device)?;
        Ok(device.default_output_config().map_err(failed)?.sample_rate().0)
    }

    fn open(
        &mut self,
        request: &DeviceRequest,
        mut callback: AudioCallback,
        on_error: ErrorCallback,
    ) -> Result<OpenedDevice, BackendError> {
        let device = pick_device(request.device.as_deref())?;
        let name = device.name().unwrap_or_else(|_| "unknown".to_owned());
        let range = device
            .supported_output_configs()
            .map_err(failed)?
            .find(|c| {
                c.channels() == 2
                    && c.sample_format() == cpal::SampleFormat::F32
                    && (c.min_sample_rate().0..=c.max_sample_rate().0).contains(&request.sample_rate)
            })
            .ok_or_else(|| {
                BackendError::Failed(format!(
                    "the device does not support stereo f32 output at {} Hz",
                    request.sample_rate
                ))
            })?;
        // Use a fixed buffer size only where the device states a range for it.
        let (buffer_size, buffer_frames) = match range.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } => {
                let frames = request.buffer_frames.clamp(*min, *max);
                (cpal::BufferSize::Fixed(frames), frames)
            }
            cpal::SupportedBufferSize::Unknown => (cpal::BufferSize::Default, request.buffer_frames),
        };
        let config = cpal::StreamConfig {
            channels: 2,
            sample_rate: cpal::SampleRate(request.sample_rate),
            buffer_size,
        };
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _| callback(data),
                move |error| on_error(error.to_string()),
                None,
            )
            .map_err(failed)?;
        stream.play().map_err(failed)?;
        self.stream = Some(stream);
        Ok(OpenedDevice { name, sample_rate: request.sample_rate, buffer_frames })
    }

    fn close(&mut self) {
        self.stream = None;
    }
}
```

`src/output_resampler.rs` (above its tests; touches the `rubato` API):

```rust
//! Converts the project-rate mix to the device rate inside the device callback.

use std::collections::VecDeque;

use rubato::{FftFixedIn, Resampler};

const CHUNK_FRAMES: usize = 256;

/// A fixed-ratio stereo resampler with a FIFO that absorbs any device block size.
pub(crate) struct OutputResampler {
    inner: FftFixedIn<f32>,
    input: [Vec<f32>; 2],
    output: [Vec<f32>; 2],
    chunk: Vec<f32>,
    fifo: VecDeque<f32>,
}

impl OutputResampler {
    pub fn new(project_rate: u32, device_rate: u32, max_device_block: usize) -> Result<Self, String> {
        let inner = FftFixedIn::<f32>::new(project_rate as usize, device_rate as usize, CHUNK_FRAMES, 2, 2)
            .map_err(|e| e.to_string())?;
        let out_max = inner.output_frames_max();
        Ok(Self {
            inner,
            input: [vec![0.0; CHUNK_FRAMES], vec![0.0; CHUNK_FRAMES]],
            output: [vec![0.0; out_max], vec![0.0; out_max]],
            chunk: vec![0.0; CHUNK_FRAMES * 2],
            fifo: VecDeque::with_capacity((max_device_block + out_max) * 2 * 2),
        })
    }

    /// Fills `out` (interleaved stereo) pulling project-rate chunks from `render` as needed.
    pub fn fill(&mut self, out: &mut [f32], render: &mut dyn FnMut(&mut [f32], usize)) {
        while self.fifo.len() < out.len() {
            render(&mut self.chunk, CHUNK_FRAMES);
            for i in 0..CHUNK_FRAMES {
                self.input[0][i] = self.chunk[2 * i];
                self.input[1][i] = self.chunk[2 * i + 1];
            }
            let produced = match self.inner.process_into_buffer(&self.input, &mut self.output, None) {
                Ok((_, produced)) => produced,
                Err(_) => 0,
            };
            for i in 0..produced {
                self.fifo.push_back(self.output[0][i]);
                self.fifo.push_back(self.output[1][i]);
            }
            if produced == 0 {
                // Never spin: a failing resampler produces silence.
                out.fill(0.0);
                return;
            }
        }
        for slot in out.iter_mut() {
            *slot = self.fifo.pop_front().unwrap_or(0.0);
        }
    }
}
```

`src/engine.rs` (above its tests):

```rust
//! The engine facade: owns the device, the prefetcher and the running graph.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use infamous_application::{AudioEngine, EngineHealth, PortError, SourceOpener};
use infamous_domain::{GraphSpec, LoopRegion, StemId, StemMix, StemSpec};
use infamous_units::{FrameCount, SampleRate};
use rtrb::Consumer;

use crate::backend::{AudioBackend, AudioCallback, DeviceRequest, OpenedDevice, negotiate};
use crate::chain::ChainRuntime;
use crate::compile::{CompileContext, build_master, stem_chain};
use crate::input::StemInput;
use crate::live::{LiveCore, Message, MessageProducer, Shared, build_live, message_ring, record_load};
use crate::output_resampler::OutputResampler;
use crate::prefetch::{Prefetcher, open_stream};
use crate::registry::{CompileError, EffectRegistry};
use crate::retire::{Retired, Retirer};
use crate::ring::queue;
use crate::voice::Voice;

const MAX_BLOCK: usize = 512;
const RAMP_FRAMES: u32 = 240;
const MAX_DEVICE_BLOCK: usize = 8_192;

/// Engine settings.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineConfig {
    /// Device buffer size in frames.
    pub buffer_frames: u32,
    /// Seconds of audio each stem's ring holds.
    pub ring_seconds: f32,
    /// Reader threads.
    pub reader_threads: usize,
    /// Device name; `None` is the system default.
    pub device: Option<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self { buffer_frames: 256, ring_seconds: 2.0, reader_threads: 2, device: None }
    }
}

/// Things the composition root may want to log or show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
    /// The device failed or disappeared.
    DeviceLost,
    /// Playback continues on a (possibly different) device.
    DeviceRecovered {
        /// Rate of the new device stream.
        sample_rate: u32,
        /// Whether the output resampler is in use.
        resampling: bool,
    },
    /// No device could be opened again.
    RecoveryFailed(String),
    /// Reader underruns since the last poll.
    UnderrunsIncreased(u64),
    /// Callbacks over budget since the last poll.
    XrunsIncreased(u64),
}

struct Running {
    spec: GraphSpec,
    messages: MessageProducer,
    retired: Consumer<Retired>,
    shared: Arc<Shared>,
    device: OpenedDevice,
    resampling: bool,
    lost: Arc<AtomicBool>,
    pdc: HashMap<StemId, u32>,
    loop_region: Option<(u64, u64)>,
    seen_underruns: u64,
    seen_xruns: u64,
}

/// The real-time engine behind the `AudioEngine` port.
pub struct NativeEngine<B: AudioBackend> {
    config: EngineConfig,
    registry: Arc<EffectRegistry>,
    opener: Arc<dyn SourceOpener>,
    backend: B,
    prefetcher: Prefetcher,
    running: Option<Running>,
}

fn port(e: impl std::fmt::Display) -> PortError {
    PortError(e.to_string())
}

impl<B: AudioBackend> NativeEngine<B> {
    /// An engine with nothing loaded.
    pub fn new(
        config: EngineConfig,
        registry: Arc<EffectRegistry>,
        opener: Arc<dyn SourceOpener>,
        backend: B,
    ) -> Self {
        let prefetcher = Prefetcher::new(config.reader_threads);
        Self { config, registry, opener, backend, prefetcher, running: None }
    }

    fn ring_frames(&self, rate: SampleRate) -> usize {
        (f64::from(self.config.ring_seconds) * f64::from(rate.0)).round().max(4_096.0) as usize
    }

    fn running_mut(&mut self) -> Result<&mut Running, PortError> {
        self.running.as_mut().ok_or_else(|| PortError("no graph is loaded".into()))
    }

    fn send(&mut self, message: Message) -> Result<(), PortError> {
        self.running_mut()?
            .messages
            .push(message)
            .map_err(|_| PortError("the engine is busy; try again".into()))
    }

    fn callback(
        mut live: LiveCore,
        shared: Arc<Shared>,
        project_rate: u32,
        device_rate: u32,
    ) -> Result<AudioCallback, PortError> {
        let per_frame = Duration::from_secs_f64(1.0 / f64::from(device_rate));
        if project_rate == device_rate {
            return Ok(Box::new(move |out: &mut [f32]| {
                let frames = out.len() / 2;
                let started = Instant::now();
                live.process(out, frames);
                record_load(&shared, started.elapsed(), per_frame * frames as u32);
            }));
        }
        let mut resampler = OutputResampler::new(project_rate, device_rate, MAX_DEVICE_BLOCK).map_err(port)?;
        Ok(Box::new(move |out: &mut [f32]| {
            let frames = out.len() / 2;
            let started = Instant::now();
            resampler.fill(out, &mut |buf, n| live.process(buf, n));
            record_load(&shared, started.elapsed(), per_frame * frames as u32);
        }))
    }

    /// Builds the graph, opens the device and starts the callback.
    fn start(&mut self, spec: &GraphSpec, resume: Option<(u64, bool, Option<(u64, u64)>)>) -> Result<(), PortError> {
        spec.validate().map_err(port)?;
        self.backend.close();
        let device_name = self.config.device.clone();
        let rates = self.backend.supported_rates(device_name.as_deref()).map_err(port)?;
        let default = self.backend.default_rate(device_name.as_deref()).map_err(port)?;
        let device_rate = negotiate(spec.sample_rate.0, &rates, default);

        let (messages, message_rx) = message_ring(256);
        let (retire_tx, retired) = queue::<Retired>(256);
        let shared = Arc::new(Shared::default());
        let ring = self.ring_frames(spec.sample_rate);
        let live = build_live(
            spec,
            &self.registry,
            &self.opener,
            &self.prefetcher,
            ring,
            message_rx,
            Arc::clone(&shared),
            Retirer::new(retire_tx),
        )
        .map_err(port)?;
        let callback = Self::callback(live, Arc::clone(&shared), spec.sample_rate.0, device_rate)?;

        let lost = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&lost);
        let on_error: crate::backend::ErrorCallback = Arc::new(move |_| flag.store(true, Ordering::Relaxed));
        let request = DeviceRequest {
            device: device_name,
            sample_rate: device_rate,
            buffer_frames: self.config.buffer_frames,
        };
        let device = self.backend.open(&request, callback, on_error).map_err(port)?;

        let pdc = pdc_of(spec, &self.registry)?;
        let mut running = Running {
            spec: spec.clone(),
            messages,
            retired,
            shared,
            device: device.clone(),
            resampling: device_rate != spec.sample_rate.0,
            lost,
            pdc,
            loop_region: None,
            seen_underruns: 0,
            seen_xruns: 0,
        };
        if let Some((position, playing, region)) = resume {
            running.loop_region = region;
            let _ = running.messages.push(Message::SetLoop(region));
            let _ = running.messages.push(Message::Seek(position));
            if playing {
                let _ = running.messages.push(Message::Play);
            }
        }
        self.running = Some(running);
        Ok(())
    }

    fn open_input(&self, stem: &StemSpec, rate: SampleRate) -> Result<Box<dyn StemInput>, PortError> {
        let reader = self.opener.open(&stem.source).map_err(port)?;
        if reader.info().channels != stem.channels {
            return Err(PortError(format!("stem {:?}: the source does not have the stem's channel layout", stem.id)));
        }
        Ok(Box::new(open_stream(&self.prefetcher, reader, self.ring_frames(rate))))
    }

    /// Applies the difference between the running graph and `spec` live.
    fn apply_diff(&mut self, spec: &GraphSpec) -> Result<(), PortError> {
        let registry = Arc::clone(&self.registry);
        let ctx = CompileContext { registry: &registry, max_block: MAX_BLOCK, ramp_frames: RAMP_FRAMES };
        let rate = spec.sample_rate;
        let running = self.running.as_ref().ok_or_else(|| PortError("no graph is loaded".into()))?;
        let old = running.spec.clone();
        let old_pdc = running.pdc.clone();

        let mut chains = Vec::with_capacity(spec.stems.len());
        for stem in &spec.stems {
            chains.push(stem_chain(stem, &ctx, rate).map_err(port)?);
        }
        let longest = chains.iter().map(ChainRuntime::latency).max().unwrap_or(0);
        let any_solo = spec.any_solo();

        let mut messages: Vec<Message> = Vec::new();
        let mut new_pdc = HashMap::new();
        for (stem, mut chain) in spec.stems.iter().zip(chains) {
            let pdc = longest - chain.latency();
            new_pdc.insert(stem.id, pdc);
            match old.stem(stem.id) {
                None => {
                    chain.set_pdc(pdc);
                    let input = self.open_input(stem, rate)?;
                    let voice = Voice::new(stem, stem.mix.audible(any_solo), input, chain, spec.mono_pan_compensation, MAX_BLOCK, RAMP_FRAMES);
                    messages.push(Message::AddStem { voice: Box::new(voice), mix: stem.mix });
                }
                Some(previous) => {
                    let source_changed = previous.source != stem.source
                        || previous.frames != stem.frames
                        || previous.channels != stem.channels;
                    if source_changed && previous.channels != stem.channels {
                        // A different layout cannot be crossfaded: replace the whole stem.
                        chain.set_pdc(pdc);
                        let input = self.open_input(stem, rate)?;
                        messages.push(Message::RemoveStem(stem.id));
                        let voice = Voice::new(stem, stem.mix.audible(any_solo), input, chain, spec.mono_pan_compensation, MAX_BLOCK, RAMP_FRAMES);
                        messages.push(Message::AddStem { voice: Box::new(voice), mix: stem.mix });
                        continue;
                    }
                    if source_changed {
                        let input = self.open_input(stem, rate)?;
                        messages.push(Message::ReplaceSource { stem: stem.id, input, length: stem.frames.0 });
                    }
                    let slots_changed = previous.input_slots != stem.input_slots || previous.insert_slots != stem.insert_slots;
                    if slots_changed || old_pdc.get(&stem.id) != Some(&pdc) {
                        chain.set_pdc(pdc);
                        messages.push(Message::ReplaceChain { stem: stem.id, chain: Box::new(chain) });
                    }
                    if previous.mix != stem.mix || old.any_solo() != any_solo {
                        messages.push(Message::SetMix { stem: stem.id, mix: stem.mix });
                    }
                }
            }
        }
        for previous in &old.stems {
            if spec.stem(previous.id).is_none() {
                messages.push(Message::RemoveStem(previous.id));
            }
        }
        if old.master.slots != spec.master.slots {
            let slots: Vec<&infamous_domain::EffectSlot> = spec.master.slots.iter().collect();
            let chain = ChainRuntime::build(&slots, 2, &registry, rate).map_err(port)?;
            messages.push(Message::ReplaceMaster(Box::new(chain)));
        }
        if old.master.safety_limiter != spec.master.safety_limiter {
            messages.push(Message::SetSafetyLimiter(spec.master.safety_limiter));
        }
        if old.mono_pan_compensation != spec.mono_pan_compensation {
            messages.push(Message::SetCompensation(spec.mono_pan_compensation));
        }

        let running = self.running_mut()?;
        if running.messages.slots() < messages.len() {
            return Err(PortError("the engine is busy; try again".into()));
        }
        for message in messages {
            let _ = running.messages.push(message);
        }
        running.spec = spec.clone();
        running.pdc = new_pdc;
        Ok(())
    }

    /// Housekeeping: drops retired objects, reports counters and recovers from a lost device.
    pub fn poll(&mut self) -> Vec<EngineEvent> {
        let mut events = Vec::new();
        let mut recover = None;
        if let Some(running) = self.running.as_mut() {
            while running.retired.pop().is_ok() {}
            let underruns = running.shared.underruns.load(Ordering::Relaxed);
            if underruns > running.seen_underruns {
                events.push(EngineEvent::UnderrunsIncreased(underruns - running.seen_underruns));
                running.seen_underruns = underruns;
            }
            let xruns = running.shared.xruns.load(Ordering::Relaxed);
            if xruns > running.seen_xruns {
                events.push(EngineEvent::XrunsIncreased(xruns - running.seen_xruns));
                running.seen_xruns = xruns;
            }
            if running.lost.load(Ordering::Relaxed) {
                events.push(EngineEvent::DeviceLost);
                recover = Some((
                    running.shared.position.load(Ordering::Relaxed),
                    running.shared.playing.load(Ordering::Relaxed),
                    running.loop_region,
                    running.spec.clone(),
                ));
            }
        }
        for event in &events {
            match event {
                EngineEvent::UnderrunsIncreased(n) => tracing::warn!(count = *n, "audio underruns"),
                EngineEvent::XrunsIncreased(n) => tracing::warn!(count = *n, "audio callbacks over budget"),
                EngineEvent::DeviceLost => tracing::warn!("audio device lost"),
                _ => {}
            }
        }
        if let Some((position, playing, region, spec)) = recover {
            self.config.device = None;
            self.running = None;
            match self.start(&spec, Some((position, playing, region))) {
                Ok(()) => {
                    let (sample_rate, resampling) = self
                        .running
                        .as_ref()
                        .map_or((0, false), |r| (r.device.sample_rate, r.resampling));
                    tracing::info!(sample_rate, resampling, "audio device recovered");
                    events.push(EngineEvent::DeviceRecovered { sample_rate, resampling });
                }
                Err(e) => {
                    tracing::error!(error = %e, "audio device recovery failed");
                    events.push(EngineEvent::RecoveryFailed(e.0));
                }
            }
        }
        events
    }
}

fn pdc_of(spec: &GraphSpec, registry: &EffectRegistry) -> Result<HashMap<StemId, u32>, PortError> {
    let ctx = CompileContext { registry, max_block: MAX_BLOCK, ramp_frames: RAMP_FRAMES };
    let mut latencies = Vec::new();
    for stem in &spec.stems {
        let chain = stem_chain(stem, &ctx, spec.sample_rate).map_err(port)?;
        latencies.push((stem.id, chain.latency()));
    }
    let longest = latencies.iter().map(|(_, l)| *l).max().unwrap_or(0);
    Ok(latencies.into_iter().map(|(id, l)| (id, longest - l)).collect())
}

impl<B: AudioBackend> AudioEngine for NativeEngine<B> {
    fn load(&mut self, spec: &GraphSpec) -> Result<(), PortError> {
        spec.validate().map_err(port)?;
        match &self.running {
            Some(running) if running.spec.sample_rate == spec.sample_rate => self.apply_diff(spec),
            _ => {
                let resume = self.running.as_ref().map(|r| {
                    (
                        r.shared.position.load(Ordering::Relaxed),
                        r.shared.playing.load(Ordering::Relaxed),
                        r.loop_region,
                    )
                });
                self.start(spec, resume)
            }
        }
    }

    fn set_mix(&mut self, stem: StemId, mix: &StemMix) -> Result<(), PortError> {
        let running = self.running_mut()?;
        let entry = running
            .spec
            .stems
            .iter_mut()
            .find(|s| s.id == stem)
            .ok_or_else(|| PortError(format!("unknown stem {stem:?}")))?;
        entry.mix = *mix;
        self.send(Message::SetMix { stem, mix: *mix })
    }

    fn set_safety_limiter(&mut self, enabled: bool) -> Result<(), PortError> {
        self.running_mut()?.spec.master.safety_limiter = enabled;
        self.send(Message::SetSafetyLimiter(enabled))
    }

    fn play(&mut self) -> Result<(), PortError> {
        self.send(Message::Play)
    }

    fn pause(&mut self) -> Result<(), PortError> {
        self.send(Message::Pause)
    }

    fn seek(&mut self, position: FrameCount) -> Result<(), PortError> {
        self.send(Message::Seek(position.0))
    }

    fn set_loop(&mut self, region: Option<LoopRegion>) -> Result<(), PortError> {
        let pair = region.map(|r| (r.start().0, r.end().0));
        self.running_mut()?.loop_region = pair;
        self.send(Message::SetLoop(pair))
    }

    fn health(&self) -> EngineHealth {
        match &self.running {
            Some(r) => EngineHealth {
                dsp_load: f32::from_bits(r.shared.dsp_load_bits.load(Ordering::Relaxed)),
                xruns: r.shared.xruns.load(Ordering::Relaxed),
                underruns: r.shared.underruns.load(Ordering::Relaxed),
                sample_rate: r.spec.sample_rate,
                buffer_frames: r.device.buffer_frames,
                resampling: r.resampling,
                playing: r.shared.playing.load(Ordering::Relaxed),
                position: FrameCount(r.shared.position.load(Ordering::Relaxed)),
            },
            None => EngineHealth {
                dsp_load: 0.0,
                xruns: 0,
                underruns: 0,
                sample_rate: SampleRate(0),
                buffer_frames: self.config.buffer_frames,
                resampling: false,
                playing: false,
                position: FrameCount(0),
            },
        }
    }
}
```

In `live.rs`: add `pub leaked: AtomicU64` to `Shared`, publish
`self.shared.leaked.store(self.retirer.leaked, Ordering::Relaxed)` in `LiveCore::publish`, and in
`NativeEngine::poll` log `tracing::error!` when `shared.leaked` is non-zero (this is what reads
`Retirer::leaked`). Drop imports the compiler reports as unused (`CompileError`, `StemSpec` if
unused).

`src/lib.rs`: add `mod backend; mod engine; mod output_resampler;` and
`pub use backend::{AudioBackend, BackendError, CpalBackend, DeviceRequest, FakeBackend, OpenedDevice, negotiate};`
`pub use engine::{EngineConfig, EngineEvent, NativeEngine};`, and **delete** the
`#![allow(dead_code)]` line and its comment; fix every `dead_code` warning that appears by
deleting the unused item (do not re-add the allowance).

- [ ] **Step 6: Run to verify they pass**

Run: `cargo test --workspace --all-features`
Expected: PASS (the `device_smoke` test is `#[ignore]`d).

- [ ] **Step 7: Run the smoke test on this machine**

Run: `cargo test -p infamous-adapter-engine --test device_smoke -- --ignored --nocapture`
Expected: PASS, and a printed `EngineHealth` with `xruns: 0`. Report the output. Skip with a note
in the report when no sound device is present (the test reports `NoDevice`).

- [ ] **Step 8: Lint, licence check and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check && cargo deny check`
Expected: clean (stop and report a licence that is not allowed).

```bash
git add Cargo.toml Cargo.lock .github crates
git commit -m "feat(engine): add device backend, output resampler, NativeEngine and engine health"
```

---

### Task 11: Export with loudness finalising, WAV output, the stress benchmark and docs

**Files:**
- Create: `crates/application/src/render_mix.rs`, `crates/adapters/audio-files/src/wav.rs`,
  `crates/adapters/engine/benches/stress.rs`, `apps/cli/tests/export_golden.rs`
- Modify: `crates/application/src/{fakes.rs,lib.rs}`, `crates/adapters/audio-files/src/lib.rs`,
  `crates/adapters/engine/Cargo.toml`, `apps/cli/Cargo.toml`, `ARCHITECTURE.md`

**Interfaces:**
- Consumes: `OfflineRenderer`/`RenderSink` (Task 5), `OfflineEngine` (Task 7),
  `finalize_gain`, `LoudnessMeter`, `TruePeakMeter` (Task 3).
- Produces (`infamous_application`):
  - `OutputFormat::{Float32, Pcm24}`;
    `trait OutputFile: Send { fn write(&mut self, &[f32]) -> Result<(), PortError>; fn finish(self: Box<Self>) -> Result<(), PortError>; }`;
    `trait OutputFileFactory { fn create(&self, path: &Path, rate: SampleRate, format: OutputFormat) -> Result<Box<dyn OutputFile>, PortError>; }`.
  - `RenderMix::new(&dyn OfflineRenderer, &dyn OutputFileFactory)`,
    `run(&self, &RenderMixRequest<'_>, &CancelToken, &mut dyn FnMut(RenderPhase, FrameCount)) -> Result<RenderOutcome, RenderError>`;
    `RenderMixRequest { spec, start, end, path, format, mode: FinalizeMode, target_lufs: f64, ceiling_db: f64, block_frames: u32 }`;
    `RenderPhase::{Measure, Write}`;
    `RenderOutcome { frames, integrated_lufs: Option<f64>, true_peak_db: f64, gain_db: f64 }`;
    `RenderError::{Port(PortError), Cancelled}`.
  - Fakes: `FakeRenderer::new(interleaved_stereo)` (`renders()`), `FakeOutputFactory`
    (`samples()`, `finished()`, `format()`).
  - `infamous_adapter_audio_files::WavFileFactory`.

- [ ] **Step 1: Write the failing tests for the use case**

`crates/application/src/render_mix.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeOutputFactory, FakeRenderer};
    use infamous_units::{Db, SampleRate};
    use std::path::PathBuf;

    fn stereo_sine(amp: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|n| {
                let v = amp * (2.0 * std::f32::consts::PI * 997.0 * n as f32 / 48_000.0).sin();
                [v, v]
            })
            .collect()
    }

    fn request<'a>(spec: &'a GraphSpec, mode: FinalizeMode, target: f64, ceiling: f64) -> RenderMixRequest<'a> {
        RenderMixRequest {
            spec,
            start: FrameCount(0),
            end: FrameCount(96_000),
            path: Box::leak(Box::new(PathBuf::from("/out/mix.wav"))),
            format: OutputFormat::Float32,
            mode,
            target_lufs: target,
            ceiling_db: ceiling,
            block_frames: 4_096,
        }
    }

    fn run(samples: Vec<f32>, mode: FinalizeMode, target: f64, ceiling: f64) -> (RenderOutcome, Vec<f32>, FakeRenderer, FakeOutputFactory) {
        let spec = GraphSpec::new(SampleRate(48_000));
        let renderer = FakeRenderer::new(samples);
        let files = FakeOutputFactory::default();
        let outcome = RenderMix::new(&renderer, &files)
            .run(&request(&spec, mode, target, ceiling), &CancelToken::new(), &mut |_, _| {})
            .unwrap();
        let written = files.samples();
        (outcome, written, renderer, files)
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0_f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn loudness_mode_writes_the_mix_at_the_target() {
        // A -20 LUFS tone brought to -23 LUFS: about -3 dB.
        let (outcome, written, renderer, files) =
            run(stereo_sine(0.1, 96_000), FinalizeMode::Loudness, -23.0, -1.0);
        assert!((outcome.gain_db + 3.0).abs() < 0.2, "gain {}", outcome.gain_db);
        assert!((peak(&written) - 0.1 * Db(outcome.gain_db as f32).to_linear()).abs() < 1e-3);
        assert_eq!(renderer.renders(), 2);
        assert!(files.finished());
        assert!(outcome.integrated_lufs.is_some());
    }

    #[test]
    fn the_ceiling_limits_a_loudness_boost() {
        // A -6 LUFS tone asked for 0 LUFS would peak at 0 dBFS; the ceiling holds it at -1 dBFS.
        let (outcome, written, _, _) = run(stereo_sine(0.5, 96_000), FinalizeMode::Loudness, 0.0, -1.0);
        let peak_db = 20.0 * f64::from(peak(&written)).log10();
        assert!(peak_db <= -1.0 + 0.1, "peak {peak_db} dBFS, gain {}", outcome.gain_db);
        assert!(peak_db > -1.5, "peak {peak_db}");
    }

    #[test]
    fn peak_mode_only_attenuates() {
        let (outcome, written, _, _) = run(stereo_sine(1.5, 96_000), FinalizeMode::Peak, -23.0, -1.0);
        assert!(outcome.gain_db < 0.0);
        assert!((peak(&written) - 0.891).abs() < 0.02, "peak {}", peak(&written));
        let (quiet, written, _, _) = run(stereo_sine(0.05, 96_000), FinalizeMode::Peak, -23.0, -1.0);
        assert_eq!(quiet.gain_db, 0.0);
        assert!((peak(&written) - 0.05).abs() < 1e-6);
    }

    #[test]
    fn silent_mix_finalises_to_silence() {
        let (outcome, written, _, files) = run(vec![0.0; 2 * 48_000], FinalizeMode::Loudness, -23.0, -1.0);
        assert_eq!(outcome.integrated_lufs, None);
        assert_eq!(outcome.gain_db, 0.0);
        assert!(written.iter().all(|v| *v == 0.0 && !v.is_nan()));
        assert!(files.finished());
    }

    #[test]
    fn cancelling_leaves_an_unfinished_file() {
        let spec = GraphSpec::new(SampleRate(48_000));
        let renderer = FakeRenderer::new(stereo_sine(0.1, 96_000));
        let files = FakeOutputFactory::default();
        let cancel = CancelToken::new();
        let c2 = cancel.clone();
        let result = RenderMix::new(&renderer, &files).run(
            &request(&spec, FinalizeMode::Peak, -23.0, -1.0),
            &cancel,
            &mut |phase, _| {
                if phase == RenderPhase::Write {
                    c2.cancel();
                }
            },
        );
        assert_eq!(result, Err(RenderError::Cancelled));
        assert!(!files.finished());
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-application render_mix`
Expected: FAIL to compile.

- [ ] **Step 3: Implement the use case and the fakes**

`render_mix.rs` (above the tests):

```rust
//! Exports a mix: one measuring pass, then a writing pass with the finalise gain.
//!
//! Rendering is deterministic, so the two passes see identical audio; this avoids holding the
//! whole mix in memory. The gain is a single static factor, as in v0.11.0's `finalize_mix_bus`.

use std::path::Path;

use infamous_domain::GraphSpec;
use infamous_dsp::{FinalizeMode, LoudnessMeter, TruePeakMeter, finalize_gain};
use infamous_units::{FrameCount, SampleRate};

use crate::engine_ports::{OfflineRenderer, RenderRequest, RenderSink};
use crate::ports::PortError;
use crate::source_ports::CancelToken;

/// Sample format of the exported file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    /// 32-bit float WAV.
    Float32,
    /// 24-bit PCM WAV (no dither).
    Pcm24,
}

/// A file being written; dropping it without `finish` leaves no file behind.
pub trait OutputFile: Send {
    /// Appends interleaved stereo samples.
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError>;
    /// Completes the file atomically.
    fn finish(self: Box<Self>) -> Result<(), PortError>;
}

/// Creates output files.
pub trait OutputFileFactory {
    /// Starts a stereo file at `path`.
    fn create(
        &self,
        path: &Path,
        rate: SampleRate,
        format: OutputFormat,
    ) -> Result<Box<dyn OutputFile>, PortError>;
}

/// What to export.
#[derive(Debug, Clone, Copy)]
pub struct RenderMixRequest<'a> {
    /// The graph to render.
    pub spec: &'a GraphSpec,
    /// First frame (inclusive).
    pub start: FrameCount,
    /// End frame (exclusive).
    pub end: FrameCount,
    /// Destination file.
    pub path: &'a Path,
    /// File format.
    pub format: OutputFormat,
    /// `mix_render_mode`.
    pub mode: FinalizeMode,
    /// Loudness target in LUFS (loudness mode).
    pub target_lufs: f64,
    /// True-peak ceiling in dBFS.
    pub ceiling_db: f64,
    /// Processing block size.
    pub block_frames: u32,
}

/// Which pass is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderPhase {
    /// Measuring loudness and peak.
    Measure,
    /// Writing the file.
    Write,
}

/// What the export did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderOutcome {
    /// Frames written.
    pub frames: FrameCount,
    /// Integrated loudness of the un-gained mix, when measurable.
    pub integrated_lufs: Option<f64>,
    /// True peak of the un-gained mix in dBFS (−120 for silence).
    pub true_peak_db: f64,
    /// The applied static gain in dB.
    pub gain_db: f64,
}

/// Why an export failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RenderError {
    /// A port failed.
    #[error("{0}")]
    Port(#[from] PortError),
    /// The export was cancelled; no file was written.
    #[error("the export was cancelled")]
    Cancelled,
}

struct MeterSink {
    loudness: Option<LoudnessMeter>,
    peak: TruePeakMeter,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl RenderSink for MeterSink {
    fn write(&mut self, block: &[f32]) -> Result<(), PortError> {
        self.left.clear();
        self.right.clear();
        for frame in block.chunks_exact(2) {
            self.left.push(frame[0]);
            self.right.push(frame[1]);
        }
        if let Some(meter) = self.loudness.as_mut() {
            meter.push_planar(&[&self.left, &self.right]).map_err(PortError)?;
        }
        self.peak.push_planar(&[&self.left, &self.right]);
        Ok(())
    }
}

struct GainSink<'a> {
    file: &'a mut dyn OutputFile,
    gain: f32,
    scratch: Vec<f32>,
}

impl RenderSink for GainSink<'_> {
    fn write(&mut self, block: &[f32]) -> Result<(), PortError> {
        self.scratch.clear();
        self.scratch.extend(block.iter().map(|s| s * self.gain));
        self.file.write(&self.scratch)
    }
}

/// The export use case.
pub struct RenderMix<'a> {
    renderer: &'a dyn OfflineRenderer,
    files: &'a dyn OutputFileFactory,
}

impl<'a> RenderMix<'a> {
    /// A use case over the given ports.
    pub fn new(renderer: &'a dyn OfflineRenderer, files: &'a dyn OutputFileFactory) -> Self {
        Self { renderer, files }
    }

    /// Renders, finalises and writes the mix.
    pub fn run(
        &self,
        request: &RenderMixRequest<'_>,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(RenderPhase, FrameCount),
    ) -> Result<RenderOutcome, RenderError> {
        let rate = request.spec.sample_rate;
        let render = RenderRequest {
            spec: request.spec,
            start: request.start,
            end: request.end,
            block_frames: request.block_frames,
        };
        let map = |e: PortError| if cancel.is_cancelled() { RenderError::Cancelled } else { RenderError::Port(e) };

        let mut meters = MeterSink {
            loudness: match request.mode {
                FinalizeMode::Loudness => Some(LoudnessMeter::new(rate, 2).map_err(PortError)?),
                FinalizeMode::Peak => None,
            },
            peak: TruePeakMeter::new(2),
            left: Vec::new(),
            right: Vec::new(),
        };
        self.renderer
            .render(&render, &mut meters, cancel, &mut |done| progress(RenderPhase::Measure, done))
            .map_err(map)?;
        let lufs = meters.loudness.as_ref().and_then(LoudnessMeter::integrated);
        let peak = f64::from(meters.peak.finish());
        let gain = finalize_gain(request.mode, lufs, peak, request.target_lufs, request.ceiling_db);

        let mut file = self.files.create(request.path, rate, request.format)?;
        let mut sink = GainSink { file: file.as_mut(), gain: gain as f32, scratch: Vec::new() };
        let frames = self
            .renderer
            .render(&render, &mut sink, cancel, &mut |done| progress(RenderPhase::Write, done))
            .map_err(map)?;
        file.finish()?;
        Ok(RenderOutcome {
            frames,
            integrated_lufs: lufs,
            true_peak_db: if peak > 0.0 { 20.0 * peak.log10() } else { -120.0 },
            gain_db: 20.0 * gain.log10(),
        })
    }
}
```

`lib.rs`: `mod render_mix;` and
`pub use render_mix::{OutputFile, OutputFileFactory, OutputFormat, RenderError, RenderMix, RenderMixRequest, RenderOutcome, RenderPhase};`
`pub use infamous_dsp::FinalizeMode;` is not re-exported (callers use `infamous_dsp`).

Fakes appended to `fakes.rs`:

```rust
/// A renderer that "renders" a fixed interleaved stereo buffer; clones share the counter.
#[derive(Debug, Clone)]
pub struct FakeRenderer {
    samples: Arc<Vec<f32>>,
    renders: Arc<AtomicUsize>,
}

impl FakeRenderer {
    /// A renderer producing `interleaved_stereo`.
    pub fn new(interleaved_stereo: Vec<f32>) -> Self {
        Self { samples: Arc::new(interleaved_stereo), renders: Arc::new(AtomicUsize::new(0)) }
    }

    /// How many renders were started.
    pub fn renders(&self) -> usize {
        self.renders.load(Ordering::Relaxed)
    }
}

impl OfflineRenderer for FakeRenderer {
    fn render(
        &self,
        request: &RenderRequest<'_>,
        sink: &mut dyn RenderSink,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(FrameCount),
    ) -> Result<FrameCount, PortError> {
        self.renders.fetch_add(1, Ordering::Relaxed);
        let block = request.block_frames.max(1) as usize * 2;
        let mut written = 0_u64;
        for chunk in self.samples.chunks(block) {
            if cancel.is_cancelled() {
                return Err(PortError("render cancelled".into()));
            }
            sink.write(chunk)?;
            written += (chunk.len() / 2) as u64;
            progress(FrameCount(written));
        }
        Ok(FrameCount(written))
    }
}

#[derive(Debug, Default)]
struct Captured {
    samples: Vec<f32>,
    finished: bool,
    format: Option<OutputFormat>,
}

/// An output factory that captures what is written; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakeOutputFactory {
    captured: Arc<Mutex<Captured>>,
}

impl FakeOutputFactory {
    /// Everything written so far.
    pub fn samples(&self) -> Vec<f32> {
        locked(&self.captured).samples.clone()
    }

    /// Whether `finish` was called.
    pub fn finished(&self) -> bool {
        locked(&self.captured).finished
    }

    /// The requested format.
    pub fn format(&self) -> Option<OutputFormat> {
        locked(&self.captured).format
    }
}

struct FakeOutputFile {
    captured: Arc<Mutex<Captured>>,
}

impl OutputFile for FakeOutputFile {
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError> {
        locked(&self.captured).samples.extend_from_slice(interleaved_stereo);
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<(), PortError> {
        locked(&self.captured).finished = true;
        Ok(())
    }
}

impl OutputFileFactory for FakeOutputFactory {
    fn create(
        &self,
        _path: &Path,
        _rate: SampleRate,
        format: OutputFormat,
    ) -> Result<Box<dyn OutputFile>, PortError> {
        let mut captured = locked(&self.captured);
        captured.samples.clear();
        captured.finished = false;
        captured.format = Some(format);
        Ok(Box::new(FakeOutputFile { captured: Arc::clone(&self.captured) }))
    }
}
```

(imports for the fakes: `crate::engine_ports::{OfflineRenderer, RenderRequest, RenderSink}`,
`crate::render_mix::{OutputFile, OutputFileFactory, OutputFormat}`,
`crate::source_ports::CancelToken`.)

- [ ] **Step 4: Run to verify the use-case tests pass**

Run: `cargo test -p infamous-application`
Expected: PASS.

- [ ] **Step 5: WAV output — failing tests, then implementation**

`crates/adapters/audio-files/src/wav.rs` (tests first):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_files_round_trip_exactly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix.wav");
        let mut file = WavFileFactory.create(&path, SampleRate(48_000), OutputFormat::Float32).unwrap();
        let samples = [0.0_f32, 0.5, -0.25, 1.0, -1.0, 0.123];
        file.write(&samples).unwrap();
        file.finish().unwrap();
        let mut reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().channels, 2);
        assert_eq!(reader.spec().sample_rate, 48_000);
        let back: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
        assert_eq!(back, samples);
        assert!(!dir.path().join("mix.wav.part").exists());
    }

    #[test]
    fn pcm24_files_scale_and_clamp() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix24.wav");
        let mut file = WavFileFactory.create(&path, SampleRate(44_100), OutputFormat::Pcm24).unwrap();
        file.write(&[0.5, -0.5, 2.0, -2.0]).unwrap();
        file.finish().unwrap();
        let mut reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().bits_per_sample, 24);
        let back: Vec<i32> = reader.samples::<i32>().map(Result::unwrap).collect();
        assert_eq!(back, vec![4_194_304, -4_194_304, 8_388_607, -8_388_607]);
    }

    #[test]
    fn an_unfinished_file_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gone.wav");
        {
            let mut file = WavFileFactory.create(&path, SampleRate(48_000), OutputFormat::Float32).unwrap();
            file.write(&[0.1, 0.1]).unwrap();
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
```

Implementation above the tests:

```rust
//! WAV output through hound: 32-bit float or 24-bit PCM, written to a temporary name and renamed.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use hound::{SampleFormat, WavSpec, WavWriter};
use infamous_application::{OutputFile, OutputFileFactory, OutputFormat, PortError};
use infamous_units::SampleRate;

/// Creates stereo WAV files.
#[derive(Debug, Clone, Copy, Default)]
pub struct WavFileFactory;

struct WavFile {
    writer: Option<WavWriter<BufWriter<File>>>,
    temp: PathBuf,
    target: PathBuf,
    format: OutputFormat,
}

fn error(context: &str, e: impl std::fmt::Display) -> PortError {
    PortError(format!("{context}: {e}"))
}

impl OutputFileFactory for WavFileFactory {
    fn create(
        &self,
        path: &Path,
        rate: SampleRate,
        format: OutputFormat,
    ) -> Result<Box<dyn OutputFile>, PortError> {
        let temp = PathBuf::from(format!("{}.part", path.display()));
        let spec = match format {
            OutputFormat::Float32 => WavSpec {
                channels: 2,
                sample_rate: rate.0,
                bits_per_sample: 32,
                sample_format: SampleFormat::Float,
            },
            OutputFormat::Pcm24 => WavSpec {
                channels: 2,
                sample_rate: rate.0,
                bits_per_sample: 24,
                sample_format: SampleFormat::Int,
            },
        };
        let writer = WavWriter::create(&temp, spec).map_err(|e| error("cannot create the WAV file", e))?;
        Ok(Box::new(WavFile { writer: Some(writer), temp, target: path.to_path_buf(), format }))
    }
}

impl OutputFile for WavFile {
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError> {
        let writer = self.writer.as_mut().ok_or_else(|| PortError("the file is already finished".into()))?;
        for sample in interleaved_stereo {
            let result = match self.format {
                OutputFormat::Float32 => writer.write_sample(*sample),
                OutputFormat::Pcm24 => {
                    writer.write_sample((sample.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32)
                }
            };
            result.map_err(|e| error("cannot write the WAV file", e))?;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<(), PortError> {
        if let Some(writer) = self.writer.take() {
            writer.finalize().map_err(|e| error("cannot finish the WAV file", e))?;
            fs::rename(&self.temp, &self.target).map_err(|e| error("cannot publish the WAV file", e))?;
        }
        Ok(())
    }
}

impl Drop for WavFile {
    fn drop(&mut self) {
        if self.writer.is_some() {
            self.writer = None;
            let _ = fs::remove_file(&self.temp);
        }
    }
}
```

`lib.rs`: add `mod wav;` and `pub use wav::WavFileFactory;`. Add `hound.workspace = true` to
`[dependencies]` of `crates/adapters/audio-files/Cargo.toml` (it was a dev-dependency before; keep
one entry under `[dependencies]` and remove the dev-dependency line).

Run: `cargo test -p infamous-adapter-audio-files`
Expected: PASS.

- [ ] **Step 6: End-to-end golden test of the export**

`apps/cli/Cargo.toml`: add under `[dev-dependencies]`:
`infamous-adapter-engine.workspace = true`, `infamous-adapter-audio-files.workspace = true`,
`infamous-domain.workspace = true`, `infamous-dsp.workspace = true`,
`infamous-units.workspace = true`, `hound.workspace = true` (`infamous-application`,
`serde_json` and `tempfile` are already there). The CLI is a composition root, so these edges
are allowed.

`apps/cli/tests/export_golden.rs`:

```rust
//! Export finalising against the v0.11.0 references (`{case}_final.wav`).

use std::path::PathBuf;
use std::sync::Arc;

use infamous_adapter_audio_files::WavFileFactory;
use infamous_adapter_engine::{EffectRegistry, MemorySourceOpener, OfflineEngine};
use infamous_application::{CancelToken, OutputFormat, RenderMix, RenderMixRequest};
use infamous_domain::{BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap};
use infamous_dsp::{FinalizeMode, true_peak};
use infamous_units::{FrameCount, SampleRate};

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../crates/adapters/engine/tests/golden")
}

fn read_wav(path: &std::path::Path) -> (u16, Vec<f32>) {
    let mut reader = hound::WavReader::open(path).unwrap();
    let channels = reader.spec().channels;
    (channels, reader.samples::<f32>().map(Result::unwrap).collect())
}

fn export_case(case: &str) {
    let meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(golden_dir().join("cases.json")).unwrap()).unwrap();
    let case_meta = &meta[case];
    let rate = SampleRate(case_meta["rate"].as_u64().unwrap() as u32);
    let mut spec = GraphSpec::new(rate);
    spec.mono_pan_compensation = case_meta["compensate"].as_bool().unwrap();
    let mut opener = MemorySourceOpener::new();
    for (k, stem) in case_meta["stems"].as_array().unwrap().iter().enumerate() {
        let (channels, samples) = read_wav(&golden_dir().join(format!("{case}_stem{k}.wav")));
        let layout = Channels::from_count(usize::from(channels)).unwrap();
        let key = CacheKey(format!("{case}-{k}"));
        let frames = (samples.len() / layout.count()) as u64;
        opener.insert(key.clone(), layout, rate, samples);
        spec.stems.push(StemSpec {
            id: StemId(k as u32),
            name: format!("stem {k}"),
            source: key,
            channels: layout,
            frames: FrameCount(frames),
            output: BusId::Master,
            mix: StemMix { pan: stem["pan"].as_f64().unwrap() as f32, ..StemMix::default() },
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        });
    }
    let mode = match case_meta["mode"].as_str().unwrap() {
        "loudness" => FinalizeMode::Loudness,
        _ => FinalizeMode::Peak,
    };
    let ceiling = case_meta["ceiling_db"].as_f64().unwrap();
    let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(opener));
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("mix.wav");
    let request = RenderMixRequest {
        spec: &spec,
        start: FrameCount(0),
        end: spec.length(),
        path: &out,
        format: OutputFormat::Float32,
        mode,
        target_lufs: case_meta["target_lufs"].as_f64().unwrap(),
        ceiling_db: ceiling,
        block_frames: 512,
    };
    let outcome = RenderMix::new(&engine, &WavFileFactory)
        .run(&request, &CancelToken::new(), &mut |_, _| {})
        .unwrap();

    let (_, rendered) = read_wav(&out);
    let (_, expected) = read_wav(&golden_dir().join(format!("{case}_final.wav")));
    assert_eq!(rendered.len(), expected.len(), "{case}: length");
    let max_diff = rendered.iter().zip(&expected).fold(0.0_f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(max_diff < 3e-3, "{case}: max difference {max_diff} (gain {} dB)", outcome.gain_db);

    let (l, r): (Vec<f32>, Vec<f32>) = rendered.chunks_exact(2).map(|f| (f[0], f[1])).unzip();
    let peak_db = 20.0 * f64::from(true_peak(&[&l, &r])).log10();
    assert!(peak_db <= ceiling + 0.05, "{case}: true peak {peak_db} dBFS above {ceiling}");
}

#[test]
fn peak_mode_matches_v0_11_0() {
    export_case("mono_pan");
    export_case("stereo_balance");
}

#[test]
fn loudness_mode_matches_v0_11_0() {
    export_case("loudness");
    export_case("loudness_clamped");
}
```

Run: `cargo test -p infamous-cli --test export_golden`
Expected: PASS. A failure whose difference is a constant factor between rendered and expected
means the loudness measurement disagrees: print `outcome.integrated_lufs` and compare with the
Python value from the capture (`finalize_mix_bus` on `{case}_mix.wav`); report, do not widen the
tolerance.

- [ ] **Step 7: The stress benchmark**

`crates/adapters/engine/Cargo.toml`:

```toml
[[bench]]
name = "stress"
harness = false
```

`crates/adapters/engine/benches/stress.rs`:

```rust
//! Stress run (reports only): 24 stereo stems with three effects each, a master effect and the
//! safety limiter, played through the fake device with a 128-frame buffer at 48 kHz in real time.
//!
//! Target (engine spec section 6): p99 callback time at most 50 % of the 2.67 ms budget and no
//! xruns in 60 s. Set `STRESS_SECONDS` to shorten the run.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use infamous_adapter_engine::{EffectRegistry, EngineConfig, FakeBackend, MemorySourceOpener, NativeEngine};
use infamous_application::{AudioEngine, SourceOpener};
use infamous_domain::{
    BusId, CacheKey, Channels, EffectKind, EffectSlot, GraphSpec, LoopRegion, SlotId, StemId, StemMix,
    StemSpec, TimeMap,
};
use infamous_units::{FrameCount, SampleRate};

const RATE: u32 = 48_000;
const BUFFER: usize = 128;
const STEMS: u32 = 24;
const LOOP_FRAMES: u64 = 10 * RATE as u64;

fn slot(id: u32, kind: &str, params: &[(&str, f32)]) -> EffectSlot {
    EffectSlot {
        id: SlotId(id),
        kind: EffectKind(kind.to_owned()),
        bypassed: false,
        params: params.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect::<BTreeMap<_, _>>(),
    }
}

fn main() {
    let seconds: u64 = std::env::var("STRESS_SECONDS").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    let mut opener = MemorySourceOpener::new();
    let mut spec = GraphSpec::new(SampleRate(RATE));
    for i in 0..STEMS {
        let key = CacheKey(format!("stem-{i}"));
        let data: Vec<f32> = (0..LOOP_FRAMES as usize * 2)
            .map(|n| 0.05 * ((n as f32 * 0.001 * (1.0 + i as f32 * 0.05)).sin()))
            .collect();
        opener.insert(key.clone(), Channels::Stereo, SampleRate(RATE), data);
        spec.stems.push(StemSpec {
            id: StemId(i),
            name: format!("stem {i}"),
            source: key,
            channels: Channels::Stereo,
            frames: FrameCount(LOOP_FRAMES),
            output: BusId::Master,
            mix: StemMix { pan: (i as f32 / STEMS as f32) * 2.0 - 1.0, ..StemMix::default() },
            input_slots: vec![slot(i * 10, "gain", &[("db", -1.0)])],
            insert_slots: vec![
                slot(i * 10 + 1, "lowpass", &[("hz", 8_000.0), ("q", 0.7)]),
                slot(i * 10 + 2, "gain", &[("db", -2.0)]),
            ],
            time_map: TimeMap::identity(),
        });
    }
    spec.master.slots = vec![slot(10_000, "lowpass", &[("hz", 16_000.0), ("q", 0.7)])];

    let backend = FakeBackend::new(vec![RATE], RATE);
    let opener: Arc<dyn SourceOpener> = Arc::new(opener);
    let config = EngineConfig { buffer_frames: BUFFER as u32, ..EngineConfig::default() };
    let mut engine = NativeEngine::new(config, Arc::new(EffectRegistry::with_builtin()), opener, backend.clone());
    engine.load(&spec).expect("load");
    engine.set_loop(LoopRegion::new(FrameCount(0), FrameCount(LOOP_FRAMES)).ok()).expect("loop");
    engine.play().expect("play");

    let warmup = Instant::now();
    while backend.drive(BUFFER).iter().all(|v| *v == 0.0) {
        assert!(warmup.elapsed() < Duration::from_secs(10), "the engine never produced sound");
        std::thread::sleep(Duration::from_millis(5));
    }

    let budget = Duration::from_secs_f64(BUFFER as f64 / f64::from(RATE));
    let callbacks = seconds * u64::from(RATE) / BUFFER as u64;
    let mut times = Vec::with_capacity(callbacks as usize);
    let mut deadline = Instant::now();
    for _ in 0..callbacks {
        let started = Instant::now();
        let out = backend.drive(BUFFER);
        times.push(started.elapsed());
        assert_eq!(out.len(), BUFFER * 2);
        deadline += budget;
        if let Some(wait) = deadline.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
    times.sort();
    let at = |q: f64| times[((times.len() as f64 * q) as usize).min(times.len() - 1)];
    let health = engine.health();
    println!("stems: {STEMS}, effects per stem: 3, buffer: {BUFFER} frames at {RATE} Hz, duration: {seconds} s");
    println!("budget: {:?}", budget);
    println!("callback p50: {:?}  p99: {:?}  max: {:?}", at(0.5), at(0.99), times[times.len() - 1]);
    println!("p99 load: {:.1} % of the budget (target <= 50 %)", at(0.99).as_secs_f64() / budget.as_secs_f64() * 100.0);
    println!("xruns: {}  underruns: {}", health.xruns, health.underruns);
}
```

Run: `STRESS_SECONDS=5 cargo bench -p infamous-adapter-engine`
Expected: prints the report (no assertion on the numbers). Run it with the default 60 s once on
this machine and put the output in the task report.

- [ ] **Step 8: Documentation**

Append to `ARCHITECTURE.md`:

````markdown
## Audio engine

```
source → warp → trim → input slots (≤3) → insert slots (≤8) → fader → pan → master bus
master bus → master chain (≤8) → safety limiter (switchable) → output resampler (if needed) → device
```

| Crate | Content |
|---|---|
| `units` | `Db`, `Hz`, `Seconds`, `FrameCount`, `SampleRate` |
| `dsp` | ramps, pan law, crossfade, delay, `AudioEffect`, true-peak limiter, loudness |
| `domain` | `GraphSpec`, `StemSpec`, `StemMix`, `EffectSlot`, `LoopRegion`, `TimeMap` |
| `application` | `AudioEngine` and source ports, engine commands, `PrepareSource`, `RenderMix` |
| `adapters/audio-files` | symphonia decode, rubato resample, f32 cache, WAV output |
| `adapters/engine` | real-time core, prefetch readers, transport, device backend, `NativeEngine` |

Real-time rules: nothing in the audio callback allocates, locks, logs or does I/O; control data
moves through lock-free queues, retired objects are freed on the main thread. Playback and export
share one graph; output is identical for every block size (property-tested). Export finalises with
one static gain (`mix_render_mode`), as v0.11.0 did, and runs without the safety limiter.

Checks: `mise run rs-check`; stress run: `mise run rs-bench`; real device:
`cargo test -p infamous-adapter-engine --test device_smoke -- --ignored`.
````

- [ ] **Step 9: Full verification and commit**

Run: `mise run rs-check`
Expected: exit 0 (fmt, clippy, tests, audiofx tests, arch-check, deny).

```bash
git add -A
git commit -m "feat(export): add RenderMix with loudness finalising, WAV output, golden export test and stress benchmark"
```

---

## Not in this plan (by design)

- CLAP hosting and the first plugin: sub-project 2 (`AudioEffect` is the seam).
- The stretcher and tempo maps behind the reserved warp stage: sub-project 6.
- Group buses (`BusId` only has `Master`), recording, MIDI, sidechains.
- Project persistence, undo and `SettingsRepository`: sub-project 4. The job runner that wraps
  `PrepareSource` and `RenderMix`: sub-project 4.
- A `play` or `render` CLI command: the engine is verified by tests, the smoke test and the stress
  run only (engine spec E1).
- Exporting an all-mono centre-panned mix as a mono file (v0.11.0 did; the engine master is always
  stereo and the export writes stereo; see the golden fixtures README).
- Runtime changes of the limiter ceiling (set at build), 16-bit export and dither, automatic load
  shedding, Windows.
- Audio-thread events: counters in `Shared` are polled by `NativeEngine::poll` and logged there
  (the engine spec's "event queue drained by a logger thread" is realised as polled counters; the
  audio thread still never logs).
