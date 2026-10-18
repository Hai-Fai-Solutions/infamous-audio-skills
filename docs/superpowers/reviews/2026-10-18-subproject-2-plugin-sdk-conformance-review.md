# Sub-project 2 (plugin SDK + compressor + CLAP host) — conformance review of the merged result

**Sub-project:** 2 — Plugin SDK + compressor + CLAP host
**Spec:** [`../specs/2026-10-18-plugin-sdk-design.md`](../specs/2026-10-18-plugin-sdk-design.md) (written after this review; closes G7)
**Plan:** [`../plans/2026-10-16-plugin-sdk/`](../plans/2026-10-16-plugin-sdk/README.md)
**Reviewed:** merge `8025568` (feature tip `4984781`, base `ea1f0c2`, 127 files), 2026-10-18
**Earlier review:** [`2026-10-16-subproject-2-plugin-sdk-review.md`](2026-10-16-subproject-2-plugin-sdk-review.md) (of the recovered prototype; findings G1–G12)
**Method:** an independent reviewer subagent read the plan, the ledger and the diff, and re-ran
`cargo test --workspace` (43 blocks, **444 passed, 0 failed, 2 ignored**) and `cargo xtask arch-check`
(ok) in a throwaway worktree. Not re-run: clippy, fmt, `cargo deny`, `mise run rs-check`,
`clap-validator` (its counts below are the ledger's, unverified). The findings were not individually
re-verified by a second pass; treat line numbers as pointers.

## Verdict

No critical issues. The implementation is substantial, layered correctly and real-time safe at the
host level. It is merged. **Four things should be settled before sub-project 4 builds on it:** G7
(spec), G8 (main-thread rule in `ARCHITECTURE.md`), I1 (plugin state lost on device recovery) and I2
(crash ledger shared without ownership).

## Strengths

- Two-halves host: `ClapEffect` (audio thread) and `ClapControl` (main thread, `!Send`) linked by
  `Arc<()>`/`Weak<()>` and the engine graveyard; drop order is tested on the bail paths.
- `ClapEffect::process` allocates nothing at the host level (preallocated in `new`, capacity-checked
  drain, failure falls back to pass-through plus a counter).
- Restart/PDC logic: state carried into rebuilt chains, PDC recomputed, refused restarts stay pending
  (bounded 3 per 10 s), rebuild budget refunded on bail.
- Scanner isolation: own process group, 8 MB pipe cap, 10 s deadline, real-helper tests.
- Catalog fails closed (foreign manifest schema, corrupt state file, re-hash before load).
- Golden compressor fixtures captured from the v0.11.0 tag, SHA-256-pinned, worst-case difference 0 (retired 2026-10-18; see the follow-up table).
- Layering holds: SDK is one-way; no `clack-*`/`nice-plug` in domain/application/dsp/mir/units; the
  only `unsafe` is in `clap/entry.rs`.

## Important

**I1. Plugin edits and carried state are lost on device recovery.**
`crates/adapters/engine/src/engine.rs` (~925–950): recovery restarts from `running.spec`, the
load-time spec. `set_effect_param` edits and restart-rebuild state are never written back, so a
USB unplug or sleep/resume reverts every plugin. The `same_effects` doc (~994–1006) admits the same
residual only for `apply_diff`; device recovery is not mentioned. *Fix:* snapshot each slot via
`save_state` (as `rebuild_restarted` does) into the recovery spec; add a test; list it in sub-project
4's prerequisites.

**I2. The crash ledger has no ownership, lock or lease.**
`crates/adapters/plugins/src/catalog.rs` (`open`, `shutdown`), `state.rs` (`save`). Mutating CLI
commands run `recover_from_crash` and rewrite the whole state file while the app may be running with a
third-party plugin loaded: the plugin becomes a suspect and `active` is cleared. Concurrent writers
overwrite each other (the manifest race is documented; the state-file race is not). The CLI test
`only_mutating_plugin_commands_recover_the_crash_ledger` encodes this as intended. *Fix:* record the
owner pid (or take a lock file) and recover only when the owner is dead; read-modify-write under
`flock`.

**I3. Plugin-initiated changes while paused are dropped; automation is block-granular.**
`clap/host.rs:49–52` ignores `request_flush`; `effect.rs:245–266` flushes only host-queued changes.
All changes land at time 0 of the next block, whereas the architecture overview says
"sample-accurate CLAP events" (plan D7 says "sample-accurate-enough"). *Fix:* honour `request_flush`;
record block-granular automation as a decision (done in the spec).

**I4. Realtime tests do not cover the plugin's own audio code.**
`crates/adapters/engine/tests/clap_realtime.rs` installs `assert_no_alloc` as the test binary's
allocator; the plugins are separate `cdylib`s with their own allocator. The tests prove the host
wrapper is allocation-free, not the plugin. *Fix:* say so in the test doc; add a plugin-side
`assert_no_alloc` unit test in `plugins/compressor`.

## Not delivered from the earlier review (G1–G12)

| G | Status |
|---|---|
| G1, G3, G4, G5, G6, G11, G12 | Done (G5 uses SHA-256 in place of the review's BLAKE3 — matches the overview). |
| G2 | Done; the stepped-value test is missing (M9). |
| **G7** | **Not done** — spec was never written. Closed by the spec written alongside this review. |
| **G8** | **Not done** — the main-thread rule is in `shared-constraints.md` but `ARCHITECTURE.md` never got it; no task performed it. Closed alongside this review. |
| G9 | Mostly: `debug_assert!` plus a release early return, no typed error or counter (M2). |
| G10 | Partial: `SlotControls::set_param` validates on the primary then applies to the rest; a failure on a later copy leaves copies divergent (M10). |

## Minor

- **M1.** `ProcessFailed` reaches `EngineEvent::PluginProcessFailures` and a once-per-second warn, but
  not `EngineHealth` (`engine.rs:1143`); Review Focus 2 says "surfaces in health".
- **M2.** Release-side contract violations (block over `MAX_FRAMES`, channel mismatch) are silent
  (`effect.rs:204–223`); count them in `flags.failures`.
- **M3.** A failed rebuild build is silently dropped (`engine.rs:~366–378`) after the restart budget
  was charged.
- **M4.** PID-reuse window: `kill_group(pgid)` after the child was reaped (`process_scanner.rs`).
- **M5.** `FolderCatalog::open` scans bundles serially, up to 10 s each; N hung bundles stall startup.
- **M6.** TOCTOU between `locate`'s re-hash and the later load; the manifest lives in the same
  user-writable directory as the bundle, so the hash defends against corruption, not an attacker with
  write access (signing is sub-project 10); `copy_tree`/`hash_directory` follow symlinks (a cycle
  would recurse forever).
- **M7.** `install` does `remove_tree` then `rename` (not atomic); an installed id shadows the bundled
  one, so a newer bundled version is never offered.
- **M8.** CLI wiring: the CLI looks for `infamous-plugin-scan` next to its own executable and bundled
  plugins in `exe_dir/plugins`, but nothing builds or ships the helper there (it is a bin of the engine
  crate, a dev-dependency of the CLI) and `package-plugins` writes to `target/release`. Also: `logs`
  now fails when `HOME` is unset; `plugin enable` on a `NeedsConfirmation` plugin confirms with no
  prompt.
- **M9.** No test for the `stepped` rounding branch of `ClapControl::set_param`
  (`a_stepped_parameter_reports_the_plugins_own_value` was asked for by G2).
- **M10.** See G10.
- **M11.** `golden_compressor.rs` shells out to `git` and needs the v0.11.0 tag; a shallow or tarball
  checkout fails `cargo test` (forced `fetch-depth: 0` on the rust job). Gate with `#[ignore]`/an env
  var, keeping the SHA-256 pin in the default run.
- **M12.** The engine crate restates the workspace lint table by hand to relax `forbid`→`deny` and
  will drift; `arch-check` is crate-level, so "no `clack-*` in domain/application" is true but not
  enforced.
- **M13.** Small layering leaks: `domain::plugin` hard-codes the `clap:` prefix and `EffectKind::clap`;
  `application::EffectParam` carries CLAP-isms; `PluginLocator::locate` looks like a query but writes
  the state file and hashes under a mutex on the engine-create path.
- **M14.** `ScanReport`/`ScannedPlugin` are duplicated between `engine/src/clap/entry.rs` and
  `plugins/src/scanner.rs` (forced by the no-adapter-to-adapter rule); only the `real_helper` test ties
  them together.
- **M15.** `PluginDirs::for_os` falls through to Linux paths on Windows without saying so.
- **M16.** Doc drift: the Review Focus test names in `shared-constraints.md` do not match the code
  (`processing_a_block_allocates_nothing`, `a_full_parameter_queue_does_not_allocate`,
  `a_first_party_plugin_whose_hash_does_not_match_is_rejected`, `saved_state_restores_the_plugin`);
  LEDGER Task 20/21 rows say the fixture is packaged by default (changed by `d8c72bf`); the LEDGER
  omits the later "final review" fixes (Fix 1–3, L-1..L-6, M-1..M6), which live only in commit
  messages and code comments; the mise comment and the LEDGER disagree on which fuzz test "crashed".
- **M17.** The overview's testing section wants a stress test with 24 stems and several plugins and a
  `process()` fuzz test; `benches/stress.rs` has no plugin case. The overview's optional link into
  `~/.clap` does not exist.

## Task conformance (0–21)

All 22 tasks have their deliverables and ticked checkboxes. Deviations: Task 19 (some plan snippets
were unsatisfiable; P9/P10 goals only partly met), Task 21 (`clap-validator` built from its git tag, six
fixture-only tests excluded, runs only on PRs and outside `rs-check`), Task 20 (fixture packaging
opt-in, SHA-256 not BLAKE3). Recorded validator results (ledger, unverified): compressor 34 passed /
0 failed / 10 skipped; fixture 28 / 0 / 10 after the exclusions. Task 5 took branch A (`rust/audiofx`
deleted); only `CHANGELOG.md` and the capture script still mention `audiofx`.

## Plan and spec problems

- **P1.** The spec was never written; the overview still says "signed manifest", "sample-accurate
  events" and puts the editor in the plugin.
- **P2.** G8 was dropped silently.
- **P3.** Several plan snippets had to be corrected by the executor (wrong crate for `EngineEvent`,
  non-borrow-checking P10 snippet, unpassable P2/P9/P10 tests, wrong `clap-validator` CLI shape): the
  recovered-code provenance left plan text under-reviewed.
- **P4.** The compressor ports v0.11.0's curve verbatim: `KNEE_WIDTH = 3.0` in linear amplitude against
  a normalised envelope, so normal-level audio sits in the knee and rarely reaches full ratio. Documented
  as intentional; no versioned corrected curve is scheduled.
- **P5.** The post-plan fixes have no tracked document.
- **P6.** The CLI integration story (helper location, bundled dir, packaging output) is not planned
  end to end.
- **P7.** Enabled and first-party plugins run in the app process; a crash in `process` takes the app
  down. The experimental gate and crash ledger mitigate this for third-party plugins only.

## Declined to judge

Compressor audio quality beyond bit-identity with v0.11.0; `clap-validator` counts (not re-run);
clippy/fmt/`cargo deny`/`rs-check`; real-device behaviour (`device_smoke`, ignored); macOS bundle and
dylib paths; GUI/editor hosting and `nice-plug` internals; licence status of added crates; `ui-kit`.

## Follow-up status

| Item | Where handled |
|---|---|
| G7 spec | Written: `specs/2026-10-18-plugin-sdk-design.md` |
| G8 main-thread rule | Added to `ARCHITECTURE.md` |
| I1, I2 | Closed by plan `2026-10-18-plugin-sdk-followups`: I1 by Task 1 (`f99b776`), I2 by Tasks 2-3 (`1f3eb98`, `9d2318f`) |
| I3 | Closed by Task 6 (`fe36ed3`); the manual third-party-editor check was not exercised (see below) |
| I4 | Closed by Task 17 (`45689a0`) |
| M1 | Closed by Task 5 (`db43860`) |
| M2 | Closed by Task 7 (`de49afc`); the release-profile tests are not in the gate (see below) |
| M3 | Closed by Task 4 (`d69bd47`); a restart that turns a plugin into a placeholder is now reported as `PluginRestartFailed` (decision 8, this commit) |
| M4 | Closed by Task 15 (`bfd1bd0`) |
| M5 | Closed by Task 14 (`826c338`); parallelism is a constant of 4 |
| M6 | Closed by Task 16 (`6d7ad48`); the TOCTOU window and the unsigned manifest remain, documented in `manifest.rs` |
| M7 | Closed by Task 13 (`f6deb89`) |
| M8, P6 | Closed by Tasks 10-12 (`3990b23`, `f141341`, `9ea09a4`) |
| M9 | Closed by Task 8 (`9e81b92`); a characterization test, checked by mutation |
| M10 | Closed by Task 9 (`550cd0f`) |
| M12 | Closed by Task 20 (`7cf90a4`) |
| M13 | Accepted and documented, not fixed: Task 21 (`85b674f`) pins the three leaks with tests |
| M14 | Closed by Task 22 (`4e3e657`); the write-side assertion was not exercised by the mutation check |
| M15 | Closed by Task 10 (`3990b23`) |
| M16 | Closed by Task 23 (`3c9f855`) and Task 24: the post-plan fixes are written down in `2026-10-18-subproject-2-post-plan-fixes.md`, the overview is corrected |
| M17 | Closed by Tasks 18-19 (`8c2a2c6`, `cbf4290`); bench numbers were taken under load |
| P1, P5 | Closed by Task 24 (this record) |
| P4 | Resolved by plan `2026-10-18-compressor-db-knee` (dB-domain soft knee; D15 rewritten in the spec) |
| M11 | Resolved by plan `2026-10-18-compressor-db-knee` (golden fixtures and git-tag dependency retired) |

### Not verified / accepted

Recorded so that "closed" above is not read as "proven everywhere". Taken from the follow-ups plan's
`LEDGER.md` and re-checked against the code where a name or test could be grepped.

**Accepted and documented, not fixed**

- M13: the three small layering leaks (Task 21).
- M5: the scan parallelism is a constant of 4 (`SCAN_PARALLELISM`), not a setting.
- Shutdown from `Drop` can wait up to `LOCK_PATIENCE` (5 s) for the ledger lock.
- `ClapEffect::flush_params` stores `flags.flush = false` after a successful run, which could drop a
  request that raced in between (Task 6).
- The lease needs `flock` support (network-mounted home directories are out of scope, V8).
- A clean CLI shutdown clears the state file's `unverified` flag.
- Fixed (decision 8, this commit): a restart that turns a plugin into a placeholder is reported as `PluginRestartFailed`; the placeholder chain keeps running.

**Could not be verified**

- Task 6: the manual check with a third-party plugin that has its own editor was not run (no such plugin
  available).
- Task 7: the release-profile twins of the two `should_panic` tests were run by hand but are not part of
  `mise run rs-check` (decision 7 of the plan).
- `clap-validator` was not installed for Tasks 18 and 23: the fuzz attribution in `mise.toml` follows the
  2026-10-17 ledger entry and was not re-run; the validator counts in this review are still the ledger's.
- Task 19: the stress-bench numbers were taken while other workers were building, so they are not a baseline.
- Task 22: the write-side assertion of the scan-report contract was not exercised by the mutation check.
- Task 16: the canonicalize step of `install` is untested; the plan's "2^40 paths" claim about the old
  symlink walk was wrong (ELOOP aborts the walk).
- Task 10: `logs_do_not_need_a_home_directory` failed once on a first run and was not reproduced; a few
  load-related flakes (`live::tests::a_starved_reader_is_exactly_one_underrun`, two CLI ledger tests)
  passed on rerun.
- macOS and Windows: not built or run. `PluginDirs::for_os` now returns an error for anything but Linux
  and macOS rather than guessing.
- Real-device behaviour (`device_smoke`, ignored) was not exercised.
