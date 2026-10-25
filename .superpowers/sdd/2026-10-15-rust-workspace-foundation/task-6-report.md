# Task 6 report: Tracing and metrics middleware

Status: DONE
Commit: c053401 feat(application): add tracing and metrics middleware
Branch: feat/rust-workspace-foundation (not pushed, not switched)

## What was implemented

- `crates/application/src/middleware.rs` (new):
  - `TracingMiddleware` (unit struct): opens span `command` with `command.id` and
    `command.kind`, logs `outcome = "ok"` at INFO on success, `outcome = "error"` at WARN
    on failure, and passes the result through unchanged.
  - `MetricsMiddleware<M: Metrics, C: Clock>` with `new(metrics, clock)`: times the rest of
    the pipeline with the clock and calls `record_command(kind, outcome, duration)`.
  - Tests exactly as in the brief (4 tests).
- `crates/application/src/lib.rs`: `mod middleware;` and
  `pub use middleware::{MetricsMiddleware, TracingMiddleware};`.
- `Cargo.toml` (workspace): `tracing-subscriber = { version = "0.3", features = ["env-filter", "json", "registry"] }`.
- `crates/application/Cargo.toml`: `[dev-dependencies]` with `serde_json.workspace = true`
  and `tracing-subscriber.workspace = true`.
- `Cargo.lock`: updated by cargo (new entries for tracing-subscriber and its deps, serde_json
  as a dev-dep of application).

No JSON paths in the tests were changed. The middleware was not changed to fit a test.

## TDD evidence

RED (`mise exec -- cargo test -p infamous-application middleware`), before the implementation
was added, with only the test module in `middleware.rs`:

```
error[E0425]: cannot find value `TracingMiddleware` in this scope
  --> crates/application/src/middleware.rs:56:41
error[E0425]: cannot find value `TracingMiddleware` in this scope
  --> crates/application/src/middleware.rs:69:52
error[E0433]: cannot find type `MetricsMiddleware` in this scope
  --> crates/application/src/middleware.rs:82:68
error[E0433]: cannot find type `MetricsMiddleware` in this scope
  --> crates/application/src/middleware.rs:90:53
error: could not compile `infamous-application` (lib test) due to 5 previous errors; 1 warning emitted
```

GREEN (`mise exec -- cargo test -p infamous-application`), after the implementation was added:

```
running 21 tests
test middleware::tests::metrics_middleware_records_failures ... ok
test middleware::tests::metrics_middleware_records_kind_outcome_and_duration ... ok
test middleware::tests::tracing_middleware_logs_failures_as_warnings_and_passes_the_error_on ... ok
test middleware::tests::tracing_middleware_logs_inside_a_command_span ... ok
(... 17 other tests from earlier tasks, all ok ...)
test result: ok. 21 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Test count is 21, matching the brief's expectation.

## Verification

- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: exit 0, no warnings.
- `cargo fmt --all --check`: exit 0 after `cargo fmt --all` (see concerns; the brief's code was
  not rustfmt-formatted before this step, so this was a whitespace-only change).
- `cargo xtask arch-check`: `arch-check: ok`.
- `mise exec -- cargo deny check`: `advisories ok, bans ok, licenses ok, sources ok`.
- Commit hooks ran on `git commit` and passed (no bypass).

## Files changed

- `Cargo.toml`
- `Cargo.lock`
- `crates/application/Cargo.toml`
- `crates/application/src/lib.rs`
- `crates/application/src/middleware.rs` (new)

## Self-review

- Diff is limited to the files listed in the brief.
- No `unwrap`, `expect` or `panic` in non-test code; the tests' `unwrap` calls are allowed
  by the test-only scope.
- The middleware matches the brief's code. Only rustfmt line breaks were added.
- `MetricsMiddleware` and `TracingMiddleware` are both exported from `lib.rs`.

## Concerns

1. The brief's code is not rustfmt-clean, but the brief's own verification step requires
   `cargo fmt --all --check` to pass. I ran `cargo fmt --all`, which rewrote 4 signatures and
   a few long lines in `middleware.rs` to rustfmt style. No logic changed, and the tests
   still pass (21/21). Later tasks written from the brief's verbatim code will hit the same
   issue.
2. The doc comment on `MetricsMiddleware` says it records `command.count` and
   `command.duration`. The middleware itself only calls `record_command(kind, outcome,
   duration)`; those metric names are presumably the metrics adapter's concern. The brief's
   wording was kept as written. This may need a wording fix later.
3. `tracing-subscriber` is pulled in with the `env-filter` and `registry` features as the
   brief specifies, but only `json` and the default `fmt` layer are used by the tests so far.
   This is per the brief and does not affect cargo-deny.
