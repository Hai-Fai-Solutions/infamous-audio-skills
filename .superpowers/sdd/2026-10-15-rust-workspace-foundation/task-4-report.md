# Task 4 report: Application vocabulary (diagnostics, commands, events, errors, ports, fakes)

Status: DONE

Commit: `94ca433 feat(application): add diagnostics vocabulary, commands, events, errors, ports and fakes`
Branch: `feat/rust-workspace-foundation` (not pushed, no branch switch)

## What was implemented

New crate `crates/application` (`infamous-application`), following the brief:

- `diagnostics.rs`: `LogLevel` (ordered, `as_str`, `parse` case-insensitive, lowercase `Display` via `f.pad`), `LogSettings` (+ `with_directory`, `validate`, `DEFAULT_RETENTION_DAYS = 7`, `MAX_RETENTION_DAYS = 365`), `SettingsError` (absolute directory, retention 1..=365, filter-safe module names), `LogQuery` (`recent`, `validate`, `matches`, `DEFAULT_LIMIT = 100`, `MAX_LIMIT = 10_000`), `QueryError`, `LogRecord`, `LogQueryResult`.
- `command.rs`: `CommandId(pub u64)`, `Command { GetLogSettings, SetLogSettings, QueryLogs }`, `Command::kind`.
- `event.rs`: `Event { LogSettingsReported, LogSettingsChanged, LogsQueried }`.
- `error.rs`: `AppError { InvalidSettings, InvalidQuery, Port { port, message } }` with `#[from]` for the two validation errors.
- `ports.rs`: `PortError`, `LogControl`, `LogStore`, `Outcome` (+ `as_str`), `Metrics`, `Clock`.
- `fakes.rs` (feature `fakes`, also compiled under `cfg(test)`): `FakeLogControl` (with `fail_with`, `applied`), `FakeLogStore` (newest-N truncation, records queried directories), `RecordingMetrics`, `FakeClock` (`advance`, `Default`). All share state through `Rc<RefCell<_>>` / `Rc<Cell<_>>`.
- `lib.rs`: module declarations and re-exports exactly as the brief lists them.
- Workspace: `crates/application` added to `members`; `infamous-application`, `thiserror = "2"`, `tracing = "0.1"` added to `[workspace.dependencies]`. `Cargo.lock` updated.

## TDD evidence

RED: Step 3 (tests written first, implementation absent), `cargo test -p infamous-application`:

```
error[E0433]: cannot find type `LogQuery` in this scope
  --> crates/application/src/diagnostics.rs:86:59
   ...
error: could not compile `infamous-application` (lib test) due to 57 previous errors; 1 warning emitted
```

Expected: the vocabulary types (`LogSettings`, `LogLevel`, `LogQuery`, `LogRecord`, `SettingsError`, `QueryError`) do not exist yet, so the test module fails to compile. The errors are E0422, E0425 and E0433 (unresolved names).

GREEN (Step 5, diagnostics only, `lib.rs` declares only `mod diagnostics;`):

```
running 7 tests
test diagnostics::tests::defaults_match_the_spec ... ok
test diagnostics::tests::levels_order_from_trace_to_error_and_round_trip_as_text ... ok
test diagnostics::tests::module_names_must_be_filter_safe ... ok
test diagnostics::tests::query_limit_must_be_between_1_and_max ... ok
test diagnostics::tests::query_matches_combine_all_filters ... ok
test diagnostics::tests::relative_directory_is_rejected ... ok
test diagnostics::tests::retention_must_be_between_1_and_365 ... ok
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Dead-code warnings were printed at this step (expected, as the brief states); they are gone in Step 8.

GREEN (Step 8, full crate, after the fakes test was added):

```
running 8 tests
test diagnostics::tests::defaults_match_the_spec ... ok
test diagnostics::tests::levels_order_from_trace_to_error_and_round_trip_as_text ... ok
test diagnostics::tests::query_matches_combine_all_filters ... ok
test diagnostics::tests::query_limit_must_be_between_1_and_max ... ok
test diagnostics::tests::module_names_must_be_filter_safe ... ok
test diagnostics::tests::retention_must_be_between_1_and_365 ... ok
test fakes::tests::fake_store_returns_newest_matches_up_to_limit ... ok
test diagnostics::tests::relative_directory_is_rejected ... ok
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Re-run after `cargo fmt` (formatting only): `test result: ok. 8 passed; 0 failed`.

## Verification

- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: exit 0, no warnings.
- `cargo xtask arch-check`: `arch-check: ok`.
- `cargo deny check` (binary from `~/.local/share/mise/installs/cargo-cargo-deny/latest/bin/cargo-deny`, since `cargo-deny` is not on PATH): `advisories ok, bans ok, licenses ok, sources ok`, exit 0. Warnings only: a `syn` duplicate (2.0.119 via `tracing-attributes`, 3.0.9 via `thiserror-impl`), which is the `multiple-versions = "warn"` policy, and pre-existing `license-not-encountered` / unmatched allowance notices for licences the workspace does not use.
- `cargo fmt -p infamous-application -- --check`: passes after formatting.
- `cargo doc -p infamous-application --no-deps`: no warnings.
- Commit hooks ran on `git commit` and passed; commit message is the brief's.

## Files changed

- `Cargo.toml` (members, workspace deps)
- `Cargo.lock`
- `crates/application/Cargo.toml` (new)
- `crates/application/src/lib.rs`, `diagnostics.rs`, `command.rs`, `event.rs`, `error.rs`, `ports.rs`, `fakes.rs` (new)

## Self-review

- Every item in the brief's "Produces" list is present with the specified names, signatures and constants. Re-exports in `lib.rs` match the brief's list.
- Deviation: `diagnostics.rs` was run through `cargo fmt` after GREEN (line wrapping of the `matches` method and a few long lines). No logic or names changed. Without it the repo's standard rustfmt check fails for this crate.
- No `unwrap`/`expect`/`panic` in non-test code. The `unwrap` in the fakes test is allowed by `clippy.toml`.
- Every public item has a doc comment (clippy with `-D warnings` and `missing_docs` clean).
- `lib.rs` doc comment links to `crate::Application` and `Application::execute`, which do not exist yet (the brief's text, verbatim). `cargo doc` did not report it as broken, but the link has no target until a later task adds `Application`. Flagging for the task that adds the use-case layer.
- A pre-existing `Cargo.lock` change is only the new crate and the `syn` entries it pulls in.
- The `fakes` module is public under `cfg(any(test, feature = "fakes"))`. The `fakes` feature is declared but nothing enables it yet, which is expected at this stage.

## Concerns

1. `cargo-deny` is not on PATH in this environment; I ran the mise-installed binary directly. The `syn` duplicate warning will persist as long as `thiserror` 2 and `tracing` pull different `syn` majors. It is a warning under the current policy, not an error.
2. The `crate::Application` doc link noted above.
3. The `fakes` feature has no consumer yet; downstream tasks should enable it in `dev-dependencies` as needed.
