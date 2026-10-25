# Final-review fix wave — requirements

Branch feat/rust-workspace-foundation, worktree /home/chris/develop/hai-fa-solutions/infamous-audio-skills-foundation.
Spec: docs/superpowers/specs/2026-10-15-rust-architecture-overview-design.md. Global constraints: global-constraints.md in this directory.
Follow TDD for every behavioural fix: write/adjust the test, show it failing (RED), fix, show it passing (GREEN).
One commit per item (Conventional Commits). Never --no-verify. Do not push.

## F1 — Bounded shutdown with a silent collector (Important)
Files: crates/adapters/logging/src/telemetry.rs (+ its tests).
- Every OTLP exporter builder (span, metric, log) sets `.with_timeout(Duration::from_secs(2))`.
- `Providers::shutdown` keeps ignoring errors; if the 0.33 SDK offers `shutdown_with_timeout(Duration)` on the providers, use it with 2 s each; otherwise plain `shutdown`.
- Replace the endpoint in `unreachable_collector_does_not_block_shutdown` with a local `std::net::TcpListener` bound to 127.0.0.1:0 that is kept alive for the test and never accepts/answers (just hold the listener; connections queue in the backlog and never get a response). Endpoint = `http://127.0.0.1:<port>`. Assert total elapsed < 10 s. Show RED (before the timeout change it exceeds 10 s or must be shown slow — record the measured time) and GREEN with the measured time.
- Commit: `fix(logging): bound OTLP export and shutdown time when the collector does not answer`

## F2 — Command ids are per process: add a session filter (Important; controller ruling)
Ruling: command ids stay per-process counters; log queries gain a session filter, and output shows the session.
- crates/application/src/diagnostics.rs: `LogRecord` gains `pub session_id: Option<String>` (doc: "Process run that wrote the record (`session.id`)"); `LogQuery` gains `pub session_id: Option<String>` (doc: "Only records of this process run"), `recent()` sets it to None, `matches` adds `&& self.session_id.as_deref().is_none_or(|s| record.session_id.as_deref() == Some(s))`. Add a test case for the session filter to `query_matches_combine_all_filters` (or a new test). Update every `LogRecord { .. }` / `LogQuery { .. }` literal in the workspace (fakes, tests, store, CLI).
- crates/adapters/logging/src/store.rs: `parse_record` sets `session_id` from the `session.id` string field and adds `"session.id"` to `KNOWN_FIELDS`; extend a store test to assert it.
- apps/cli/src/main.rs: `logs query` gains `--session <ID>` ("Only records of this process run (see the session shown in the output)"), passed into `LogQuery.session_id`.
- apps/cli/src/render.rs: json output adds `"session_id"`; human output appends ` [session <first 8 chars>]` when present (keep the existing tests passing; add assertions).
- apps/cli/tests/cli.rs: new e2e test `command_id_with_session_selects_one_run`: run `logs query --json` twice in the same log dir, then a third run `logs query --json --command-id 1`, assert ≥2 distinct `session_id`s among its results; take the first run's session id from those results and run `logs query --json --command-id 1 --session <that id>` and assert every returned record has that session id and at least one is "command finished".
- Commit: `feat(diagnostics): filter log queries by session so command ids are unambiguous`

## F3 — SetLogSettings with an unusable directory must fail and change nothing (Important)
Files: crates/adapters/logging/src/writer.rs, crates/adapters/logging/src/lib.rs, crates/application/src/diagnostics_handler.rs (test only).
- writer.rs: add `pub fn try_switch_to(&self, directory: &Path, retention_days: u32) -> Result<(), String>` that opens the new files FIRST (`open_files`) and only on success replaces the target; the old target must be moved out of the mutex and dropped AFTER the lock is released (so the old WorkerGuard flush does not stall other logging threads). Keep `switch_to` for build (degrade-on-failure at startup is still wanted) but implement the same "drop old target outside the lock" there and in `close`.
- lib.rs `LogControl::apply` order: (1) build the new EnvFilter (error → PortError, nothing changed); (2) if directory or retention changed, OR current status is `Degraded`, call `try_switch_to` (error → `PortError(reason)`, nothing changed — filter not reloaded, settings and status unchanged); on success set status `Writing(dir)`; (3) reload the filter; (4) store settings.
- Tests in lib.rs: `apply_with_unusable_directory_fails_and_keeps_logging` (start in dir A, apply a settings value whose directory is a regular file path → Err; `current()` unchanged; `status()` still Writing(A); a later event is written to A). `apply_retries_a_degraded_directory` (build with an unusable dir → Degraded; make the same path usable (delete the blocking file, it becomes creatable) and apply the same settings → Ok, status Writing, event lands there).
- crates/application/src/diagnostics_handler.rs: in `adapter_failure_becomes_port_error` also assert `control.current() == settings()` and `control.applied().is_empty()`.
- Commit: `fix(logging): reject unusable log directories in SetLogSettings and retry degraded ones`

## F4 — Tell the user when logging is degraded (Important)
File: apps/cli/src/main.rs (+ tests/cli.rs).
- After installing the logger, if `runtime.status()` is `LoggingStatus::Degraded { reason }`, print to stderr: `note: cannot write log files ({reason}); logging to stderr`.
- `logs settings` prints an extra line `status: writing to <dir>` or `status: degraded (<reason>)` (needs `LoggingRuntime` status — pass it in or print it in `run`; keep the application layer unaware of adapter types).
- e2e test `unwritable_log_dir_reports_degraded_status`: create a regular file in a tempdir, pass it as --log-dir, run `logs settings`, assert exit 0, stderr contains "cannot write log files", stdout contains "status: degraded".
- Commit: `feat(cli): report degraded logging on stderr and in logs settings`

## F5 — TracingMiddleware records duration (Important, spec §3.1)
Files: crates/application/src/middleware.rs, apps/cli/src/main.rs, tests that construct TracingMiddleware.
- `TracingMiddleware` becomes `pub struct TracingMiddleware<C> { clock: C }` with `pub fn new(clock: C) -> Self` (C: Clock). Measure with the clock around `next.run` and add `duration_ms = <u64 milliseconds>` to both the ok (info) and error (warn) events (use `u64::try_from(d.as_millis()).unwrap_or(u64::MAX)`).
- Update the application middleware tests (use FakeClock; assert `fields.duration_ms` equals the advanced amount, e.g. a handler that advances 5 ms → 5), the logging adapter test `warn_lines_keep_command_context_at_warn_level` (construct with a clock; assert `duration_ms` present), and the CLI wiring (`TracingMiddleware::new(SystemClock)`; SystemClock may need `Clone` or a second instance).
- Commit: `feat(application): record command duration in the tracing middleware`

## F6 — Small fixes (Minor, one commit)
- Doubled error messages: in crates/application/src/error.rs change `#[error("invalid log settings: {0}")]` → `#[error("invalid log settings")]` and `#[error("invalid log query: {0}")]` → `#[error("invalid log query")]`; in crates/adapters/logging/src/lib.rs `LoggingError::InvalidSettings` likewise `#[error("invalid log settings")]`. Keep `#[from]` (source chain prints the detail once via anyhow `{:#}`). Fix any test asserting the old text; CLI e2e assertions on "invalid log query" and "absolute" must still pass. Add/adjust an e2e assertion that the limit message appears exactly once in stderr.
- Human output noise: render::human skips the per-process/correlation fields `log.schema_version`, `service.name`, `service.version`, `session.id`, `os.type`, `trace_id`, `span_id` (json output keeps everything). Add a test.
- JSON schema protection: in json_layer.rs insert the core keys (`timestamp`, `level`, `target`) AFTER merging span and event fields so events cannot overwrite them; add a test with an event field named `level`.
- FileLogStore: return an empty result immediately when `query.limit == 0` (defensive; validated path rejects 0).
- SystemClock doc in apps/cli/src/main.rs: "Monotonic clock for durations."
- Commit: `fix: tidy error messages, human log output, schema key protection and small guards`

## F7 — Allow MPL-2.0 for unmodified dependencies (user decision)
- deny.toml: add `"MPL-2.0",` to `[licenses] allow` with a comment line above it: `# MPL-2.0 (file-level copyleft) is allowed for unmodified dependencies; modified MPL files must be published under MPL.`
- Spec docs/superpowers/specs/2026-10-15-rust-architecture-overview-design.md: in the D11 row's decision text append `; MPL-2.0 allowed for unmodified dependencies` and in section 10's table add a row `| MPL-2.0 dependencies (e.g. option-ext) | file-level copyleft | allowed when unmodified (user decision 2026-10-15) |`.
- `mise exec -- cargo deny check` passes.
- Commit: `build(rust): allow MPL-2.0 for unmodified dependencies`

## Final verification (after all commits)
`mise run rs-check` (fmt, clippy all targets/features -D warnings, workspace tests, arch-check, cargo deny) → exit 0. Record output.
