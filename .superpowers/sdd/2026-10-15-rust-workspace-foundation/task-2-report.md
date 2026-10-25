# Task 2 report: `cargo xtask arch-check` enforces the layer rules

Status: DONE
Commit: 5c7f92d build(rust): add cargo xtask arch-check enforcing the layer rules
Branch: feat/rust-workspace-foundation (not pushed, not switched)

## What was implemented

- `xtask` workspace member (`xtask/Cargo.toml`, `[lints] workspace = true`, `serde_json` workspace dep).
- `.cargo/config.toml` alias `xtask = "run --quiet --package xtask --"`.
- `Cargo.toml`: added `"xtask"` to members and `serde_json = "1"` to `[workspace.dependencies]`.
- `xtask/src/arch.rs`:
  - `Layer` enum (Domain, Dsp, Mir, Application, Adapter, UiKit, App, Plugin, Tool) with `Layer::of(&Path)` and `may_depend_on`.
  - `Crate`, `Workspace`, `Violation` (Unclassified, ForbiddenEdge, UnknownPathDependency) with `Display`.
  - `check(&Workspace) -> Vec<Violation>`.
  - `load_workspace()` runs `cargo metadata --format-version 1 --no-deps` (via `$CARGO`).
  - `parse_metadata(&[u8]) -> Result<Workspace, String>` keeps only path dependencies, relative dirs from `workspace_root`.
  - 8 unit tests exactly as in the brief.
- `xtask/src/main.rs`: `arch-check` subcommand. Exit 0 = ok, 1 = violations (printed to stderr), 2 = tool error or usage. `#![allow(clippy::print_stdout)]` for the CLI output.

Brief code was used verbatim except for `cargo fmt` line wrapping in `arch.rs`.

## TDD evidence

RED: `cargo test -p xtask` run after writing only the test module (plus the Step 1 manifests and a stub `main.rs` with `mod arch;`).
Output (tail):

```
error[E0425]: cannot find function `check` in this scope
error[E0433]: cannot find type `Violation` in this scope
error[E0433]: cannot find type `Layer` in this scope
...
error: could not compile `xtask` (bin "xtask" test) due to 34 previous errors; 1 warning emitted
```

Expected: the tests reference `Crate`, `Layer`, `Workspace`, `Violation`, `check` and `parse_metadata`, none of which exist yet, so the test target does not compile.

GREEN: `cargo test -p xtask` after implementing `arch.rs` and `main.rs`:

```
running 8 tests
test arch::tests::adapter_depending_on_adapter_is_a_violation ... ok
test arch::tests::classifies_crates_by_directory ... ok
test arch::tests::path_dependency_outside_the_workspace_is_a_violation ... ok
test arch::tests::parses_cargo_metadata_keeping_only_path_dependencies ... ok
test arch::tests::plugin_depending_on_application_is_a_violation ... ok
test arch::tests::allowed_edges_produce_no_violations ... ok
test arch::tests::inner_layer_depending_outward_is_a_violation ... ok
test arch::tests::unclassified_crate_is_a_violation ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

## arch-check runs

1. Real workspace: `cargo xtask arch-check` gave `arch-check: ok`, exit 0.
2. Brief's violation (`infamous-mir` added to `crates/dsp`): cargo rejected it before the check ran.
   `error: cyclic package dependency: package infamous-dsp ... depends on itself` (exit 101). The brief accepts this.
3. Non-cyclic violation (`infamous-domain` added to `crates/dsp`), which exercises the layer rule itself:
   `arch-check: infamous-dsp (Dsp) must not depend on infamous-domain (Domain)`, exit 1.
4. Reverted with `git checkout crates/dsp/Cargo.toml`; `git status` showed only the expected files. `cargo xtask arch-check` gave `arch-check: ok`, exit 0.

## Verification (run once before commit, plus fmt re-check)

- `cargo fmt --all --check`: exit 0 (after one `cargo fmt --all` that wrapped long lines in `arch.rs`).
- `cargo clippy --workspace --all-targets -- -D warnings`: exit 0.
- `cargo test --workspace`: xtask 8 passed; other crates 0 tests, all ok.
- `cargo xtask arch-check`: `arch-check: ok`, exit 0.

## Files changed (commit 5c7f92d, 6 files, +551)

- `Cargo.toml` (members, `serde_json` workspace dep)
- `Cargo.lock` (xtask and serde_json entries)
- `.cargo/config.toml` (new)
- `xtask/Cargo.toml` (new)
- `xtask/src/main.rs` (new)
- `xtask/src/arch.rs` (new)

The Step 7 revert left `crates/dsp/Cargo.toml` unchanged (verified via `git status`).

## Self-review findings

- `parse_metadata` keeps every path dependency, including `dev` and `build` kinds. A test-only path dependency from a lower layer on a higher one would be flagged. The brief specifies this behavior and it is not wrong for current crates, but it may need a rule later.
- `check` silently skips path dependencies on unclassified crates, because the unclassified crate is already reported. This is intended.
- `Layer::Dsp` and `Layer::Mir` are separate variants, as the brief specifies. `Layer::of` and the rule table match the global constraints.
- Dependency cycles are reported by cargo (exit 101), not by arch-check. The arch-check exit code only covers layer violations and tool errors.
- No `unwrap`/`expect`/`panic` in non-test code. `main.rs` uses `ExitCode` only.

## Concerns

- Scratch files: I wrote a `/tmp/dummy` file (removed) and used `mktemp` in a first command that stalled. An empty temp directory may remain under `/tmp`. It is outside the repo and does not affect the commit.
- No other concerns; commit hook passed without `--no-verify`.
