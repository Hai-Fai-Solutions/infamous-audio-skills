# Task 8 report: FileLogStore answers log queries from the files

Status: DONE

## What was implemented

- `crates/adapters/logging/src/store.rs` (new): `FileLogStore` (unit struct, `Debug`, `Clone`, `Copy`, `Default`) implementing `LogStore::query`.
  - Lists `infamous.*.jsonl` files in `directory`, sorted by name (date order).
  - Missing directory yields an empty `LogQueryResult` (not an error).
  - Each line is parsed into a `LogRecord`: `timestamp` (RFC 3339, converted to Unix ms), `level` (`LogLevel::parse`), `target`, `message`, `command.id` (u64). All other keys go into `fields`, rendered as text. Unparsable lines (bad JSON, bad timestamp, unknown level, truncated line, invalid UTF-8) are counted in `skipped_lines`. Blank lines are ignored.
  - Filters with `LogQuery::matches`. Keeps the newest `limit` matches in a bounded `VecDeque`. `truncated` is `matched > limit`.
- `crates/adapters/logging/src/lib.rs`: `mod store;` and `pub use store::FileLogStore;`.
- `crates/adapters/logging/tests/roundtrip.rs` (new): integration test. It writes two command spans through `build`, shuts down, and queries by `command_id` through `FileLogStore`.

Implementation matches the brief verbatim, with only `cargo fmt` whitespace changes. No compiler-forced API changes were needed.

## TDD evidence

### RED

Tests were written first (`store.rs` tests module, `tests/roundtrip.rs`, and the `mod store;` / `pub use` lines). Command: `cargo test -p infamous-adapter-logging`. Relevant output:

```
error[E0432]: unresolved import `store::FileLogStore` ... (lib build, from lib.rs re-export)
error[E0425]: cannot find value `FileLogStore` in this scope
  --> crates/adapters/logging/src/store.rs:46:22
error[E0425]: cannot find value `FileLogStore` in this scope
  --> crates/adapters/logging/src/store.rs:61:22
error[E0425]: cannot find value `FileLogStore` in this scope
  --> crates/adapters/logging/src/store.rs:74:22
error[E0425]: cannot find value `FileLogStore` in this scope
  --> crates/adapters/logging/src/store.rs:82:22
error: could not compile `infamous-adapter-logging` (lib test) due to 6 previous errors
```

### GREEN

Implementation added above the tests module. Command: `cargo test -p infamous-adapter-logging` (run after `cargo fmt`):

```
running 15 tests
test store::tests::missing_directory_is_an_empty_result ... ok
test store::tests::applies_the_query_filters ... ok
test store::tests::skips_and_counts_malformed_lines ... ok
test store::tests::reads_files_in_date_order_and_parses_records ... ok
test store::tests::limit_keeps_newest_and_reports_truncation ... ok
... (10 pre-existing lib/filter tests, all ok)
test result: ok. 15 passed; 0 failed; 0 ignored

Running tests/roundtrip.rs
test written_lines_are_queryable_by_command_id ... ok
test result: ok. 1 passed; 0 failed; 0 ignored
```

Test count note: the brief says "14 unit tests + 1 integration test". The actual count is 15 unit tests (10 pre-existing plus 5 new in `store::tests`) plus 1 integration test. The brief's count is off by one; no test was added or removed to make this true.

## Verification

- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: exit 0, no warnings (`Checking infamous-adapter-logging ... Finished`).
- `cargo fmt --all --check`: clean after `cargo fmt --all`.
- `cargo xtask arch-check`: `arch-check: ok` (exit 0).

## Files changed

- `crates/adapters/logging/src/store.rs` (new, 189 lines including tests)
- `crates/adapters/logging/src/lib.rs` (+2 lines)
- `crates/adapters/logging/tests/roundtrip.rs` (new)

Commit: `d62e8dc feat(logging): add FileLogStore answering log queries from the JSON Lines files` (3 files, 281 insertions). Commit hook passed. Branch `feat/rust-workspace-foundation`; nothing pushed.

## Self-review

- No `unwrap`, `expect`, or `panic!` in non-test code. Parse failures go through `Option` and `skipped`. The only fallible call that bubbles up is a real I/O error (`PortError`), not a parse failure.
- `missing_docs` is satisfied: `FileLogStore` and the module have doc comments.
- Dependency rule holds (`arch-check` ok): the adapter uses only `infamous-application` plus external crates (`serde_json`, `time`).
- Memory is bounded by `limit` for records, although each file is still streamed line by line in full.
- Within `query`, `window.len() == query.limit` with `limit == 0` would keep one record. Callers are expected to call `LogQuery::validate()` first (limit must be 1..=10 000), so this is not reachable through the application path, but the store does not enforce it itself.
- Malformed-line test covers four cases (bad JSON, bad timestamp, unknown level, truncated line) and asserts `skipped_lines == 4`.

## Concerns

- Brief's "14 unit tests" count is wrong; actual is 15 (see above). Informational only.
- Store does not validate `limit` itself; relies on the caller (`LogQuery::validate`). Worth a note for whoever wires `DiagnosticsHandler` to a real store, though the handler already validates in the query path.
- Stray scratch file: an early attempt created `/tmp/claude-1000-store-impl.rs` (outside the repo, removed). No repo files besides the three listed above were touched.
