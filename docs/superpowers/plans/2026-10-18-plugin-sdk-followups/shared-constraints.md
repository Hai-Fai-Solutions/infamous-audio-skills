# Plugin SDK Follow-ups — Shared Constraints

Every task in this plan assumes the constraints below. Read this file once, then your single task file.
Nothing else is needed; if it is not enough, STOP and report that instead of guessing.

**Spec:** [`../../specs/2026-10-18-plugin-sdk-design.md`](../../specs/2026-10-18-plugin-sdk-design.md)
(decisions D1–D17, "Known gaps"). **Review being closed:**
[`../../reviews/2026-10-18-subproject-2-plugin-sdk-conformance-review.md`](../../reviews/2026-10-18-subproject-2-plugin-sdk-conformance-review.md)
(finding ids I1–I4, M1–M17 are used throughout). Original constraints this plan inherits:
[`../2026-10-16-plugin-sdk/shared-constraints.md`](../2026-10-16-plugin-sdk/shared-constraints.md).

## Global Constraints

- Rust `1.99.0`, edition `2024`; workspace lints from the root `Cargo.toml` apply to every crate
  (`unwrap`, `expect`, `panic`, `todo`, `dbg_macro`, `print_stdout` denied outside tests; `unsafe_code`
  forbidden; every public item documented). The engine crate relaxes only `unsafe_code` to `deny`; the
  single `#[allow(unsafe_code)]` is in `crates/adapters/engine/src/clap/entry.rs`. **No task here adds
  `unsafe`.** `clippy.toml` exempts `#[test]` functions and `#[cfg(test)]` modules, not helpers in
  `tests/*.rs` or benches: such files start with an inner `#![allow(…)]` for exactly the lints they need.
- Layer rules (enforced by `cargo xtask arch-check`): `units` → nothing; `domain` → `units`; `dsp` →
  `units`; `mir` → `units`, `dsp`; `application` → `units`, `domain`, `dsp`, `mir`; `plugin-sdk` →
  `units`, `dsp`; `adapters/*` → `units`, `application`, `domain`, `dsp`, `mir` and external crates, never
  another adapter and never `plugin-sdk`; `apps/*` → everything; `plugins/*` → `units`, `dsp`, `ui-kit`,
  `plugin-sdk`. Task 20 adds the rule "no `clack-*` / `nice-plug` below the adapters".
- **Real time.** Nothing in the audio callback (`RealtimeCore::process`, `ClapEffect::process`,
  `ClapEffect::flush_params`) allocates, locks, does I/O or logs. Cross-thread data moves only through
  `rtrb` queues and atomics. Tasks 6 and 7 touch this path: their new code is atomics and branches only.
- **The plugin main thread is the process main thread** (`ClapControl` is `!Send`). Nothing here moves
  `NativeEngine` or a control to another thread. Task 14's parallel scan runs the *helper processes* in
  parallel from scoped threads; it never loads a plugin in the app process.
- **Drop order** (audio half before main half, controls wait in `graveyard`) is never "tidied up". Tasks 1
  and 4 edit `rebuild_restarted` and the recovery path: they keep the existing local-declaration order
  (controls before chains) and the explicit `drop(messages)` before `collected` on the bail path.
- **Crash ledger (D12) fails closed.** Anything unreadable, unowned or ambiguous makes a third-party plugin
  a suspect (needs confirmation), never silently trusted. Tasks 2–3 change who *owns* a ledger entry, not
  this rule.
- Errors: library crates use `thiserror`; only `apps/*` use `anyhow`. Ports return
  `PortError(pub String)`.
- Licences: only MIT/Apache/BSD/ISC/Zlib/CC0/Unicode and MPL-2.0 (unmodified). **This plan adds no
  new crate.** (File locking uses `std::fs::File::lock`/`try_lock`, stable since Rust 1.89; the plan's second
  pass compiled a probe showing that two separate opens of one file conflict inside one process, see
  `api-inventory.md` V1. Task 17 lists the workspace's existing `assert_no_alloc` as a dev-dependency of
  `plugins/compressor`.) `cargo deny check` stays green.
- Edition-2024 clippy: `collapsible_if` fires on an `if let` nested in an `if`/`if let`; write let chains.
  `assertions_on_constants` fires on `debug_assert!(false, …)`: assert on a computed bool instead.
- **Tests.** Test-first: write the failing test, run it, watch it fail *for the reason the task states*,
  implement, run it green. A task whose test is green before the implementation is a defective task:
  stop and report. Characterization tasks (Tasks 8, 21, 22 and the smoke test of 19) say so and use a mutation check instead of red.
  Wall-clock tests are forbidden; use counters, barriers and injected clocks. A *deadline guard* on a blocking
  wait (a condvar with a 3 s timeout that turns a hang into a failure) is allowed; asserting on elapsed time is not.
- **Commits.** Conventional Commits; one commit per task with the message the task gives; the
  commitizen hook runs; never `--no-verify`; never commit to `main` or `design/rust-rewrite`; work on
  `fix/plugin-sdk-followups` (or its per-task branch, see the README); never push. `mise run rs-check`
  is green before every commit.
- **Where plan and code differ the plan is wrong.** The plan was written by reading the code at
  `8e67782`; the code of Tasks 1–22 was then compiled, linted and tested on a scratch copy (see the README,
  "Provenance"), but not on your branch after other tasks merged. Fix small differences (names, lints,
  formatting) in the same commit and note them in the ledger. Where a task says "Step 1 is an inventory step", do not skip it.
- Run `cargo fmt --all` before the gate: the snippets in this plan are not rustfmt-formatted.
- Fish shell: quote globs (`'*.rs'`), no `$(…)`/heredocs in commands you paste.

## Review Focus

Inputs most likely to bite a person using the app after these fixes, with the behaviour they expect. The
spec says what the SDK must do; it is silent on these. Each line names the task that owns its test.

1. **Unplugging the audio device (USB, sleep/resume) after editing a plugin's parameters** → playback
   resumes on the new device with the edited values, not the values the project had when it was loaded.
   Tests: Task 1 `device_recovery_keeps_the_edited_plugin_values` (real compressor),
   `device_recovery_restarts_plugins_from_their_current_state`,
   `a_load_of_the_unchanged_spec_after_recovery_does_not_rebuild_plugins`.
2. **Running `infamous-audio plugin enable/disable/install` while the desktop app is open with a
   third-party plugin loaded** → the app's plugin does not become a crash suspect and its ledger entry
   survives. Tests: Task 2 `a_live_owner_is_not_recovered`; Task 3
   `a_second_catalog_does_not_suspect_a_plugin_the_first_one_has_loaded`, CLI
   `a_plugin_command_leaves_a_running_apps_ledger_entry_alone`.
3. **Crash while another process holds the ledger / two writers at once** → the dead owner's plugin is a
   suspect, the live owner's is not, and neither process loses the other's write. Tests: Task 2
   `a_dead_owner_is_recovered`, `concurrent_updates_do_not_lose_writes`.
4. **A plugin that never returns from scan, or many hung bundles** → startup is bounded: the worst case is
   ⌈hung ÷ parallelism⌉ × scan timeout, and a killed helper never leaves a stray process. Tests: Task 14
   `scans_run_in_parallel_up_to_the_limit`; Task 15 `the_group_is_killed_while_the_leader_is_still_unreaped`.
5. **Enabling a crash suspect from the command line by accident** → refused with an explanation until the
   user passes `--yes`. Test: Task 12 `enabling_a_crash_suspect_needs_confirmation`.

Also covered, lower in the list: a plugin whose rebuild fails is reported, not silent (Task 4); plugin
failures show up in `EngineHealth` (Task 5); a multi-copy parameter edit applies to all copies or none
(Task 9); an interrupted install never leaves the old plugin deleted (Task 13); a symlink cycle in a
bundle cannot hang or overflow the stack (Task 16); `logs` works without `HOME` (Task 10).

## File Structure

```
crates/adapters/engine/src/engine.rs          recovery snapshot, rebuild-failed event, health counter   (Tasks 1,4,5)
crates/adapters/engine/src/clap/{host,effect}.rs   request_flush, contract-violation counter           (Tasks 6,7)
crates/adapters/engine/src/{effect_control,clap/control,clap/placeholder}.rs  all-or-none set_param     (Task 9)
crates/adapters/engine/tests/{clap_params,clap_engine,clap_effect,clap_scan,clap_realtime}.rs (Tasks 1,5,7,8,9,17,22); new: clap_fuzz.rs (18), clap_stress_smoke.rs (19)
crates/adapters/engine/benches/stress.rs      plugin case                                               (Task 19)
plugins/compressor/{Cargo.toml,src/plugin.rs}  start/run split, allocation + recovery tests              (Tasks 17,18)
crates/domain/src/plugin.rs  crates/application/src/plugin_ports.rs   prefix constant, locate docs        (Task 21)
crates/application/src/{engine_ports,fakes,plugin_ports}.rs  EngineHealth.plugin_failures, PluginInfo.update_available (Tasks 5,13)
crates/adapters/logging/src/metrics.rs        audio.plugin_failures gauge                               (Task 5)
crates/adapters/plugins/src/{ledger,state,catalog,layout,manifest,process_scanner,lib}.rs              (Tasks 2,3,10,13–16,21)
apps/cli/src/main.rs  apps/cli/tests/cli.rs   layout, confirm flag, no-HOME logs                        (Tasks 3,10,11,12)
xtask/src/{arch,lints,main,package}.rs  mise.toml   external-dep rule, lint drift, `dist`, comment fix      (Tasks 11,20,23)
plugins/compressor/src/plugin.rs              plugin-side allocation test                               (Task 17)
contracts/scan-report-v1.json                 shared scan-report fixture                                (Task 22)
docs/superpowers/{specs,reviews,plans}/…      doc drift, final-review record, overview wording          (Tasks 21,23,24)
```

## Decisions already taken (do not reopen)

D13 plugins stay in-process; D10 block-granular automation stays (only wording changes, Task 24);
D15/P4/M11 compressor dB knee and retired golden fixtures (merged on `fix/compressor-db-knee`);
G7/G8 spec and `ARCHITECTURE.md` main-thread rule (written). Decisions that still need the user are listed in
the README; each task states the default it implements.
