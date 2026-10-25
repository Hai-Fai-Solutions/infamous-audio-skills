# Task 7 report: Logging adapter (JSON Lines schema, file rotation, runtime settings)

Status: DONE_WITH_CONCERNS (all gates green; minor concerns listed below)

Branch: feat/rust-workspace-foundation (not switched, not pushed)
Commit: 10f5bbc feat(logging): add JSON Lines logging adapter with runtime settings and file rotation

## What was implemented

New crate `infamous-adapter-logging` at `crates/adapters/logging`, per the brief:

- `filter.rs`: `directives(&LogSettings) -> String` (`off` when disabled, otherwise global level plus `module=level` pairs).
- `json_layer.rs`: `JsonLinesLayer`, a `tracing` layer writing one JSON object per event. Adds schema fields (`log.schema_version`, `service.name`, `service.version`, `session.id`, `os.type`), `timestamp` (RFC 3339), `level`, `target`, `message`, span fields and event fields. Generates `trace_id` (32 hex, shared by a root span's descendants) and `span_id` (16 hex) per span. `SCHEMA_VERSION = 1`.
- `writer.rs`: `SwitchableWriter` (`Arc<Mutex<Target>>`), daily rotation via `tracing-appender` with `max_log_files(retention_days)`, files `infamous.YYYY-MM-DD.jsonl`. Falls back to stderr and reports `LoggingStatus::Degraded` when the directory is unusable. `LoggingStatus { Writing(PathBuf), Degraded { reason } }`.
- `lib.rs`: `StaticFields`, `LoggingConfig`, `LoggingError { InvalidSettings(SettingsError), Filter(String) }`, `build(&LoggingConfig) -> Result<(tracing::Dispatch, LoggingRuntime), LoggingError>`, and `LoggingRuntime` (`Clone`) implementing `LogControl` (`current`, `apply`), plus `status()` and `shutdown()`. Level changes go through `reload::Handle<EnvFilter>`; directory or retention changes switch the file writer.

Workspace: `crates/adapters/logging` added to `members`; `infamous-adapter-logging`, `tracing-appender = "0.2"`, `time`, `uuid` and `tempfile` added to `[workspace.dependencies]`, exactly as the brief lists.

## TDD evidence

RED (`cargo test -p infamous-adapter-logging`, before implementation; tests written from the brief, implementation files empty):

```
error[E0425]: cannot find function `build` in this scope
   --> crates/adapters/logging/src/lib.rs:65:35
...
error[E0433]: cannot find type `LoggingStatus` in this scope
...
error: could not compile `infamous-adapter-logging` (lib test) due to 15 previous errors; 2 warnings emitted
exit=101
```

GREEN (after implementing the brief's code; no logic changes):

```
running 9 tests
test filter::tests::disabled_means_off ... ok
test filter::tests::global_level_and_module_levels_become_directives ... ok
test tests::invalid_settings_are_rejected_at_build ... ok
test tests::unwritable_directory_degrades_to_stderr ... ok
test tests::writes_one_json_line_per_event_with_the_schema_fields ... ok
test tests::level_changes_apply_at_runtime ... ok
test tests::disabled_logging_writes_nothing ... ok
test tests::events_in_one_root_span_share_a_trace_id ... ok
test tests::directory_changes_apply_at_runtime ... ok

test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
exit=0
```

Note: the unwritable-directory test emits one line to stderr (expected; the degraded path writes there).

## Verification

- `cargo fmt --all` then `cargo fmt --all --check`: exit 0. No source changes were needed beyond the brief's code (rustfmt ran on the new files).
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: exit 0, no diagnostics.
- `cargo xtask arch-check`: `arch-check: ok`, exit 0.
- `mise exec -- cargo deny check`: `advisories ok, bans ok, licenses ok, sources ok`, exit 0. No new licence needed; deny.toml untouched.
- Raw outputs saved at `/tmp/claude-1000/-home-chris-develop-hai-fa-solutions-infamous-audio-skills/a10c5d7b-135d-4293-b00a-feb349d20013/scratchpad/task7-{red,green,clippy,arch,deny}.txt`.

## API adjustments

None. The brief's code compiled and passed against the installed `tracing-appender 0.2.5`, `tracing-subscriber` (workspace features) and `time 0.3.55` without signature changes.

## Files changed

- `Cargo.toml` (member + workspace deps)
- `Cargo.lock` (new packages)
- `crates/adapters/logging/Cargo.toml` (new)
- `crates/adapters/logging/src/lib.rs` (new)
- `crates/adapters/logging/src/filter.rs` (new)
- `crates/adapters/logging/src/writer.rs` (new)
- `crates/adapters/logging/src/json_layer.rs` (new)

## Self-review

- Adapter depends only on `infamous-application` among workspace crates, as arch-check confirmed.
- No `unwrap`/`expect`/`panic` outside tests; poisoned mutexes are recovered via `PoisonError::into_inner`.
- Lock ordering: `apply` takes `settings` then `writer.target` (via `switch_to`). `on_event` takes only `writer.target`, so there is no cycle.
- Writer-failure behaviour: a failed `write_all` is dropped silently, per the brief's comment.

## Concerns (minor, not blocking)

1. `LoggingConfig::new` doc comment says "Configuration with OTLP export disabled.", copied from the brief. There is no OTLP field in this task, so the wording is misleading. Left as written because the brief says to use its code verbatim. Worth fixing in the OTLP task or a follow-up.
2. `LogControl::apply` in this adapter does not call `settings.validate()`. Validation currently relies on the application layer (`DiagnosticsHandler` validates before calling `apply`). Direct callers of the port could pass invalid settings, e.g. a relative directory or retention 0. The brief specifies this behaviour, so I did not add a check.
3. `apply` updates the stored settings even when the directory switch degrades to stderr. The status reports `Degraded`, which is the brief's intent, but a caller that expects `apply` to fail on an unwritable directory will not get an error.
4. `LoggingRuntime` is not yet wired to `TracingMiddleware` or any composition root. That is expected for this task.
