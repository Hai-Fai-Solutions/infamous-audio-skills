# Task 11 report: CI on Linux and macOS, hooks, mise tasks, dev observability stack, docs

Status: DONE (Steps 1-6 and the local commit of Step 7). Not pushed, no PR opened (per ruling).

Branch: `feat/rust-workspace-foundation` (worktree `/home/chris/develop/hai-fa-solutions/infamous-audio-skills-foundation`)
Commit: `0aaed19 ci(rust): run Rust checks on Linux and macOS and add hooks, tasks and docs`
Base: `5a98346 feat(cli): add infamous-audio CLI as first composition root with logs query and settings`

## Changes per file

1. `.github/workflows/ci.yml`: appended jobs `rust` (matrix ubuntu-latest, macos-latest; fmt, clippy, test, arch-check) and `rust-deny` (cargo-deny-action), verbatim from the brief. Validated with actionlint 1.7.12 (exit 0) and YAML parse. Not exercised on GitHub.
2. `.pre-commit-config.yaml`: appended local hooks `cargo-fmt`, `cargo-arch-check` (pre-commit) and `cargo-clippy` (pre-push), verbatim from the brief.
3. `mise.toml`:
   - RULING applied: `"cargo:cargo-deny" = "0.20.2"` (was `"latest"`). `mise install` run; `mise exec -- cargo deny --version` prints `cargo-deny 0.20.2`.
   - Appended tasks `rs-check`, `rs-test`, `observability-up`, `observability-down`, verbatim from the brief. `rs-check` runs `cargo deny check` directly. It resolved on PATH inside `mise run` (exit 0), so no task fix was needed.
4. `pyproject.toml`: added `version_files = ["Cargo.toml:^version ="]` under `[tool.commitizen]`.
5. `ARCHITECTURE.md`: appended the "Rust workspace (rewrite in progress)" section verbatim. Every CLI flag and default path it cites was checked against the built binary (`logs query --level/--command-id/--json`, `logs settings`, global `--otel-endpoint`) and against `crates/adapters/logging` and `apps/cli/src/main.rs`.
6. `dev/observability/compose.yaml` (new): `grafana/otel-lgtm:latest` with ports 3000, 4317, 4318, verbatim from the brief.

Not committed: `uv.lock`. `uv run` rewrote one line (`infamous-audio` version `0.10.0` to `0.11.0`). The lock was already stale against pyproject before this task. I restored it with `git checkout` and left it out of the commit, because it is not in the brief's file list.

## Verification outputs

### `mise run rs-check` (exit 0, full log in scratchpad `rs-check.log`)
- `cargo fmt --all --check`: clean.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: clean.
- `cargo test --workspace --all-features`: all suites ok (adapter-logging 19+1, application 21, cli 6+4, xtask 8; the other crates 0).
- `cargo xtask arch-check`: ok.
- `cargo deny check`: `advisories ok, bans ok, licenses ok, sources ok`. Warnings only: `license-not-encountered` for BSD-3-Clause, CC0-1.0, ISC, Zlib allowances in `deny.toml`. Non-fatal, `deny.toml` not in scope.

### `uv run pre-commit run --all-files` (exit 0, log in scratchpad `precommit-all.log`)
```
trim trailing whitespace.................................................Passed
fix end of files.........................................................Passed
check for merge conflicts................................................Passed
don't commit to branch...................................................Passed
check for added large files..............................................Passed
Detect hardcoded secrets.................................................Passed
ruff format..............................................................Passed
ruff (legacy alias)......................................................Passed
mypy --strict............................................................Passed
cargo fmt --check........................................................Passed
cargo xtask arch-check...................................................Passed
```
No Python hook failed, so nothing was left unfixed.

### Rust hooks by name (exit 0 each, log in scratchpad `precommit-rust.log`)
- `uv run pre-commit run cargo-fmt --all-files`: Passed
- `uv run pre-commit run cargo-arch-check --all-files`: Passed
- `uv run pre-commit run cargo-clippy --all-files --hook-stage pre-push`: Passed (the pre-push hook is not run by `run --all-files`, so it was run explicitly)

The commit itself also ran the commit-msg (commitizen) and pre-commit hooks; they passed.

### `uv run cz bump --dry-run --yes` (exit 0)
```
bump: version 0.11.0 → 0.12.0
tag to create: v0.12.0
increment detected: MINOR
```
No commit or tag created (tag count still 13, HEAD unchanged).
Note: the dry run exits before `version_files` is applied (`commands/bump.py`, `DryRunExit` before `update_version_in_files`), so it cannot list `Cargo.toml`. As the brief allowed, I checked the config by calling commitizen's `bump.update_version_in_files('0.11.0','0.12.0',['Cargo.toml:^version ='], ...)` on a scratch copy of `Cargo.toml`. It returned `['Cargo.toml']` and changed exactly one line: `version = "0.11.0"` to `version = "0.12.0"` (line 16, `[workspace.package]`).

### Other checks
- `mise exec -- cargo deny --version`: `cargo-deny 0.20.2`.
- `docker compose -f dev/observability/compose.yaml config -q`: exit 0 (config validated; the stack was not started).
- `actionlint` 1.7.12 on `ci.yml`: exit 0.

## Files changed (commit 0aaed19)
`.github/workflows/ci.yml`, `.pre-commit-config.yaml`, `ARCHITECTURE.md`, `mise.toml`, `pyproject.toml`, `dev/observability/compose.yaml` (new). 6 files, 138 insertions, 1 deletion.

## Self-review
- All appended blocks match the brief text. The only deliberate deviation is the cargo-deny pin (ruling).
- `rs-check` needed no task-level fix: `cargo deny` is on PATH inside `mise run`.
- `files:` regex on `cargo-arch-check` is `(^|/)Cargo\.toml$`, as in the brief. Verified by running the hook with `--all-files`; in the commit path it fires only when a Cargo.toml is staged.
- No scope creep: no Python code touched; `uv.lock` excluded.

## Concerns
1. The CI `rust` and `rust-deny` jobs have not run on GitHub; they need the push and PR (deferred per ruling). The `rust` job's `jdx/mise-action` with `install_args: rust` is unverified in CI.
2. The cz dry run does not print `Cargo.toml`, so the brief's expectation can only be verified indirectly (done above).
3. `uv.lock` is stale against pyproject (0.10.0 vs 0.11.0), and every `uv run` rewrites it. Pre-existing; should be fixed in its own commit.
4. `grafana/otel-lgtm:latest` is unpinned (as the brief specifies). Consider pinning for reproducibility.
5. `docker compose up` was not run, so the observability stack has not been started end to end.
6. `deny.toml` has four unused license allowances (BSD-3-Clause, CC0-1.0, ISC, Zlib) that produce warnings; cosmetic, out of scope.
7. Not done (per ruling): `git push`, `gh pr create`.
