# Task 21 — `clap-validator` in CI and in `mise`

> **Deviations recorded while executing this task** (details in the report and the ledger log):
> 
> 1. **Tool distribution.** `clap-validator` is *not* published on crates.io (the `cargo:`
>    crates.io backend 404s for `cl-ap/clap-validator`), so the Step-1 fallback "declared with
>    its crates.io version" is impossible. The pinned mise entry is
>    `"cargo:free-audio/clap-validator" = { version = "tag:0.4.1", crate = "clap-validator",
>    install_env = { CARGO_NET_GIT_FETCH_WITH_CLI = "true" } }` — the reference repository's own
>    tag, built through mise's cargo backend, so local and CI versions still match by
>    construction (`clap-validator 0.4.1`). The GitHub-release binaries were tried first and
>    rejected: the 0.4.1 ubuntu asset is a zip that only wraps a nested `.tar.gz`, which mise's
>    single-pass extraction leaves unexpanded, and the deprecated `ubi` backend cannot match the
>    asset names at all. `CARGO_NET_GIT_FETCH_WITH_CLI` works around cargo's libgit2 failing on
>    machines with a `!command` git credential helper.
> 2. **Real CLI shape.** 0.4.1's `validate` takes plugin paths plus `--include`/`--exclude`
>    regexes — there is no positional suite argument (`plugin-impl`/`params`/`state`), and the
>    suites are `Plugin Library` (7 tests) and `Plugin` (37 tests). Step 2's snippet was
>    corrected to the real commands and to Task 20's real output paths
>    (`target/release/infamous-compressor.clap`, `target/release/infamous-test-fixture.clap`).
> 3. **The fixture bundle** runs the full suite minus six parameter-randomisation tests that
>    cannot pass for a plugin whose `fail` knob returns `CLAP_PROCESS_ERROR` and whose `latency`
>    knob re-announces latency from `process()` (Task 8's contract, which the host tests rely
>    on). The compressor runs the full suite unmodified and passes.
> 4. **Step 4's duplicated packaging step** was dropped: the `mise` task owns the bundles, as
>    the step text instructs. The job keeps `install_args: rust`; `mise run` installs the
>    remaining configured tools itself (verified).

> This is Task 21 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

Until now nothing has checked that our plugins actually conform to the CLAP specification. The
host tests only exercise the two fixtures this repository builds itself, so host and plugin could
agree with each other and both be wrong. This task adds `clap-validator` — the reference CLAP
conformance tool — and runs it against both first-party plugins.

This fixes review finding **P4** in
[`../../reviews/2026-10-16-subproject-2-plugin-sdk-review.md`](../../../reviews/2026-10-16-subproject-2-plugin-sdk-review.md):
*"the brief requires clap-validator in CI; there is no dependency on it, no invocation, and no CI
job that builds the plugin `cdylib`s or loads them."*

**Files:**
- Modify: `mise.toml`
- Modify: `.github/workflows/ci.yml`

**Interfaces:**
- Consumes: the packaged bundles from Task 20 (`cargo xtask package-plugins`, which produces
  `<name>.clap` plus a verified `manifest.json`); the workspace members `plugins/compressor` and
  `plugins/test-fixture` from Tasks 7 and 8.
- Produces: the `mise` task `plugin-validate`, and the CI job `plugin-validate`.
- Tooling: `clap-validator`, a Rust binary published on crates.io. This repository installs Rust
  tooling through `mise` (`[tools]` already carries `"cargo:cargo-deny" = "0.20.2"`), so
  `clap-validator` is added the same way rather than with a bare `cargo install` in CI. That keeps
  the local and CI versions identical by construction.

### Why this is not part of `rs-check`

`mise run rs-check` is the gate every task runs before every commit. Adding `clap-validator` there
would make every small edit require the validator binary and two packaged plugins — a slow,
multi-minute step for a check that does not depend on the change being made. Conformance is a
property of the plugin crates, so it gets its own `mise` task, run by CI and runnable by hand. Say
so in the task's `description` so nobody wires it into `rs-check` later by accident.

### Why this job is Linux-only

`clap-validator`'s conformance suites are platform-independent: they exercise the plugin's exported
CLAP entry points, parameter and state behaviour, none of which differ between Linux and macOS.
The genuinely platform-specific surface — the `.clap` bundle layout, which is a plain file on
Linux and a bundle directory on macOS — is covered by Task 20's packaging round trip, which runs
under the existing `rust` job's `ubuntu-latest` **and** `macos-latest` matrix. Duplicating the
validator across both would double the cost of a check that cannot differ.

- [x] **Step 1: Add the tool to `mise.toml`**

In the `[tools]` table, alongside `cargo-deny`:

```toml
[tools]
uv = "latest"
"aqua:gitleaks/gitleaks" = "8.30.1"
rust = "1.99.0"
"cargo:cargo-deny" = "0.20.2"
"cargo:clap-validator" = "latest"
```

Then resolve and pin the version, so CI and local runs cannot drift:

Run: `mise install && clap-validator --version`
Expected: the installed version, for example `clap-validator 0.1.0`.

Replace `latest` with exactly that version string in `mise.toml`. Do not leave `latest`: the
repository pins every other binary tool (`gitleaks` 8.30.1, `cargo-deny` 0.20.2) for this reason.
If `mise` has no `cargo:clap-validator` entry available, fall back to
`"cargo:clap-validator"` declared with its crates.io version, or document the deviation at the top
of the task and in the report.

- [x] **Step 2: Add the `mise` task**

In `mise.toml`, after the `rs-bench` task:

```toml
[tasks.plugin-validate]
description = "CLAP conformance of the first-party plugins (not part of rs-check: needs clap-validator and packaged bundles)"
run = [
    "cargo xtask package-plugins",
    "clap-validator validate target/release/infamous-compressor.clap",
    "clap-validator validate target/release/infamous-test-fixture.clap --exclude '^param-fuzz-' --exclude '^param-set-(events|no-cookies)$'",
]
```

Check the bundle paths against what Task 20's `package-plugins` actually writes — read
`xtask/src/package.rs` and use its real output directory and file names. If Task 20 emits a
different path or file name, **correct this task**, do not edit Task 20.

*Corrected during execution:* Task 20 writes `target/<profile>/<name>.clap` with the default
profile `release` and the fixture bundle named `infamous-test-fixture.clap` — not
`target/bundled/…` or `infamous-plugin-fixture.clap` as the snippet above originally said. The
original three-suite shape (`plugin-impl`, `params`, `state` as positional arguments) also does
not exist in clap-validator 0.4.1; tests are selected with `--include`/`--exclude` regexes, so
the executed task runs the full suite for the compressor and excludes exactly the six
parameter-randomisation tests the fixture cannot pass by design (see the deviations block).

- [x] **Step 3: Run it locally to find out what is wrong**

Run: `mise run plugin-validate`
Expected: this is the first run, so expect failures. Read them carefully and record what they say.

Two outcomes are possible and both are legitimate findings:

- **A conformance failure in our plugin code.** That is the point of this task. Fix the plugin in
  the crate that owns the behaviour (`plugins/compressor`, or the host side in
  `crates/adapters/engine/src/clap/` if the defect is in how we present ourselves to the
  validator). Do not weaken the validator's expectations.
- **A suite that does not apply.** Some suites assume features this plan deliberately does not
  implement (see "Known follow-ups" in `shared-constraints.md`: no MIDI, no note events, no
  `audio-port-config` negotiation beyond what Tasks 14 and 15 register). If a suite fails purely
  because we do not implement an optional extension, drop that suite for that bundle rather than
  the whole task, and say which and why in the commit message and the report.

Do not mark this step as passing on the strength of "it probably works". Run it.

- [x] **Step 4: Add the CI job**

In `.github/workflows/ci.yml`, after the `rust` job and before `rust-deny`. Follow the existing
conventions exactly — `actions/checkout@v4`, `jdx/mise-action@v2`, `Swatinem/rust-cache@v2`, and
the same `timeout-minutes` / `permissions` shape the neighbouring jobs use:

```yaml
  plugin-validate:
    if: github.event_name == 'pull_request'
    runs-on: ubuntu-latest
    timeout-minutes: 20
    permissions:
      contents: read

    steps:
      - uses: actions/checkout@v4

      - name: Audio development headers
        run: sudo apt-get update && sudo apt-get install -y libasound2-dev

      - uses: jdx/mise-action@v2
        with:
          install_args: rust

      - uses: Swatinem/rust-cache@v2

      - name: Package the first-party plugins
        run: cargo xtask package-plugins

      - name: CLAP conformance
        run: mise run plugin-validate
```

`libasound2-dev` is required for the same reason the `rust` job needs it: the plugins link the
workspace, which links `cpal`. If `package-plugins` already runs inside `plugin-validate`, drop
the duplicated packaging step here and let the `mise` task own it — one place that knows how to
build the bundles.

- [x] **Step 5: Verify the whole gate**

Run: `mise run rs-check`
Expected: PASS, and **unchanged** by this task — nothing here belongs in that gate.

Run: `mise run plugin-validate`
Expected: PASS after the Step 3 fixes.

Confirm the CI wiring without pushing:

Run: `python3 -c "import yaml,sys; yaml.safe_load(open('.github/workflows/ci.yml')); print('ok')"`
Expected: `ok`. A malformed workflow file fails silently until someone opens a pull request, so
validate it here.

- [x] **Step 6: Commit**

```bash
git add mise.toml .github/workflows/ci.yml
git commit -m "test(plugins): validate the bundled plugins with clap-validator in CI"
```

### If the tool cannot be installed

If `clap-validator` is unavailable in this environment, **stop and report** rather than deleting
the job to make the gate green. The finding it would have caught is real, and an absent check that
looks present is worse than an absent check that is documented. Record the blocker in the ledger
and leave the task `blocked`.
