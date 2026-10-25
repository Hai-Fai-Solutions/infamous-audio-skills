# Task 5 Report: Command pipeline, Application::execute and diagnostics handler

**Status:** DONE
**Commit:** `211d414` feat(application): add command pipeline, Application::execute and diagnostics handler
**Branch:** feat/rust-workspace-foundation (worktree, not pushed)

## What was implemented

- `crates/application/src/pipeline.rs`: `CommandHandler`, `Middleware` traits, `Next<'a>` (with `run`), and `Pipeline` (`new`, `with` first-added-outermost, `dispatch`). Test module added with the brief's three tests.
- `crates/application/src/app.rs`: `Application` (`new`, `execute`); command ids start at 1 and increase by 1. Application-level numbering test lives in `pipeline.rs` tests, as the brief specifies.
- `crates/application/src/diagnostics_handler.rs`: `DiagnosticsHandler<C: LogControl, S: LogStore>` implementing `CommandHandler` for `GetLogSettings`, `SetLogSettings` (validate, then apply, port errors mapped to `AppError::Port { port: "LogControl" }`), and `QueryLogs` (validate, then query the active directory; port errors mapped to `"LogStore"`). Six tests as specified.
- `crates/application/src/lib.rs`: `mod app`, `mod diagnostics_handler`, `mod pipeline` plus the exports from the brief.

Code is verbatim from the brief, with `cargo fmt` rewrapping only. No logic changes.

## TDD evidence

**RED:** `cargo test -p infamous-application` (before implementation, tests-only files and lib.rs wiring)
- Exit 101. Compile failure, 13 errors in the lib-test target, 3 in the lib target. Summary:
  - `unresolved import pipeline::{CommandHandler, Middleware, Next, Pipeline}`
  - `unresolved import app::Application`
  - `unresolved import diagnostics_handler::DiagnosticsHandler`
  - `cannot find type Pipeline / Next / Middleware / CommandHandler / DiagnosticsHandler in this scope`
- Expected: the types under test do not exist yet, so the test modules cannot compile.

**GREEN:** `cargo test -p infamous-application` (after implementation and fmt)
```
test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
Exit 0. Ten tests from Task 4 plus the six handler tests and three pipeline tests.

## Verification

- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: exit 0, no warnings.
- `cargo fmt --all --check`: exit 0 (after `cargo fmt --all` rewrapped the brief's code).
- `cargo xtask arch-check`: `arch-check: ok`.
- Commit hooks (commitizen, etc.) passed without bypass.

## Files changed

- `crates/application/src/lib.rs` (modified: 3 mod declarations, 4 pub use lines)
- `crates/application/src/app.rs` (new)
- `crates/application/src/diagnostics_handler.rs` (new)
- `crates/application/src/pipeline.rs` (new)

Commit stat: 4 files, 364 insertions.

## Self-review

- Dependency rules hold: `application` uses only its own modules plus `thiserror`/`tracing` already in the crate. arch-check passes.
- No `unwrap`/`expect`/`panic!` outside tests.
- `Pipeline::dispatch` on error: the handler is responsible for leaving state unchanged. `DiagnosticsHandler` validates before calling `apply`/`query`, and `FakeLogControl::apply` only mutates on success, so the "invalid settings not applied" and "adapter failure" tests cover this.
- `Next::run` recursion splits the middleware slice, so each middleware gets exactly one `Next` and the handler is reached only after the last middleware. Ordering test confirms outermost-first.
- `Application::execute` increments the id even when the command fails. This matches the brief's "ids start at 1, increase by 1" and does not conflict with "nothing changed", since the id counter is not domain state. Flagging it in case a later task expects ids to be reused on failure.

## Concerns

- None blocking. Id-advances-on-failure behaviour is noted above as a judgement call the brief does not spell out.
- Scratch outputs were written to the session scratchpad. Two early RED/GREEN scratch files were briefly written under `/tmp` before I switched to the scratchpad; I removed them.
