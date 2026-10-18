# Plugin SDK + CLAP Host — Shared Constraints

Every task in this plan assumes the constraints below. Read this file once, then work through
`README.md` (the index) task by task.

## Global Constraints

- Rust `1.99.0`, edition `2024`; workspace lints from the root `Cargo.toml` apply to every crate
  (`unwrap`, `expect`, `panic`, `todo`, `dbg_macro`, `print_stdout` denied outside tests;
  `unsafe_code` forbidden; every public item documented).
- Layer rules (enforced by `cargo xtask arch-check`, extended by Task 1): `units` → nothing;
  `domain` → `units`; `dsp` → `units`; `mir` → `units`, `dsp`; `application` → `units`, `domain`,
  `dsp`, `mir`; `plugin-sdk` → `units`, `dsp` (and nothing else, see below); `adapters/*` →
  `units`, `application`, `domain`, `dsp`, `mir` (never another adapter, and **never**
  `plugin-sdk`); `apps/*` → everything; `plugins/*` → `units`, `dsp`, `ui-kit`, `plugin-sdk`.
- **The SDK is one-way.** The host never depends on `plugin-sdk`: it reaches plugins only through
  CLAP. That is what keeps a first-party plugin and a third-party plugin indistinguishable to the
  engine, and it is enforced by an arch test rather than by convention.
- Real-time rules: nothing in the audio callback (the `RealtimeCore::process` path and everything
  it calls, including `ClapEffect::process`) may allocate, lock, do I/O, log or call into
  OpenTelemetry. Cross-thread data moves only through `rtrb` queues and atomics. Every buffer a
  plugin touches is allocated in its constructor.
- **The plugin main thread is the process main thread.** CLAP requires all lifecycle calls
  (`PluginInstance::new`, activate, deactivate, destroy, `on_main_thread`) on one thread, and
  `ClapControl` is deliberately `!Send` to make that visible. `NativeEngine` must therefore be
  owned by the process main thread, and sub-project 4 (app shell) must not move it onto a worker.
  No test can catch a violation, so this is a hard rule instead.
- Drop order: a plugin's `PluginAudioProcessor` must be deactivated before its `PluginInstance` is
  destroyed. The audio half holds an `Arc<()>` and the main half a `Weak<()>`; the engine keeps
  replaced controls in a `graveyard` and only drops them once the audio half is gone
  (`SlotControls::in_use`). Never "tidy up" that mechanism.
- Channel model and block size are unchanged from sub-project 1. `MAX_FRAMES` is 4096 (the
  engine's maximum block), `MAX_CHANNELS` is 2, the parameter queue holds 256 changes and the
  event buffer 256 events per block.
- Licences: only MIT/Apache/BSD/ISC/Zlib/CC0/Unicode and MPL-2.0 (unmodified);
  `cargo deny check` must pass after every dependency change. New dependencies and the API lines
  they pin:
  - `clack-host = "0.2"` and `clack-extensions = { version = "0.2", features = ["clack-host",
    "audio-ports", "audio-ports-config", "latency", "params", "state"] }` — MIT/Apache-2.0.
  - `nice-plug = { version = "0.4", default-features = false }` — ISC. `default-features
    = false` is deliberate: it keeps the GUI stack out of a headless build.
  - `sha2 = "0.10"`, `serde = { version = "1", features = ["derive"] }`.
  Do **not** add `nih-plug`: it is GPL-3.0-or-later with an exception, which overview decision D5
  rules out (first-party plugins must be usable in DAWs without relicensing the app).
- Clippy in edition 2024: `clippy::all` includes `collapsible_if`, which also fires on an `if let`
  nested in an `if`/`if let`; write such code as a let chain. `clippy.toml` exempts `#[test]`
  functions and `#[cfg(test)]` modules from `unwrap_used`, `expect_used` and `panic`, but not
  helper functions of integration tests (`tests/*.rs`) or benches: such files start with an inner
  `#![allow(…)]` for exactly the lints they need.
- Unsafe code is confined to `crates/adapters/engine/src/clap/entry.rs`, which carries
  `#![allow(unsafe_code)]`. Loading a shared library runs its initialisers and no safe API can
  vouch for that. Nothing else in this plan may use `unsafe`.
- Commits: Conventional Commits; the commitizen hook runs; never `--no-verify`; never commit to
  `main` or `design/rust-rewrite`; work on `feat/plugin-sdk`.

## Design decisions

These were taken in a prototype and are recorded here because the dedicated spec document does not
exist yet. Each is a candidate for "Decisions needing the user" if you disagree.

| # | Decision | Reasoning |
|---|----------|-----------|
| D1 | **`nice-plug` for plugins, `clack-host` for hosting.** | Overview D5 left the choice open. `nice-plug` is ISC with no GPL or MPL, exports CLAP through one macro, and `default-features = false` keeps GUI out. `nih-plug` is GPL-3.0+ and would force the app to be relicensed to link it. |
| D2 | **Plugins are `cdylib` crates under `plugins/`, built on `plugin-sdk`, never on `domain`.** | A plugin must be loadable by a foreign DAW, so it cannot depend on our domain types. `plugin-sdk` exposes ids and parameter helpers only. Enforced by an arch test. |
| D3 | **Hosted plugins and built-in effects share `AudioEffect`.** | The seam sub-project 1 left open. The engine cannot tell them apart, so chains, PDC, retirement and the offline renderer all work unchanged. |
| D4 | **A plugin that cannot load becomes a pass-through that keeps its state.** | A missing or broken plugin must not lose the user's project or stop playback. The placeholder preserves `EffectSlot.state` verbatim so a later load can restore it. |
| D5 | **Scanning happens in a helper process.** | Third-party bundles execute arbitrary code. `infamous-plugin-scan` loads one bundle, prints JSON and exits; the parent enforces a 10 s timeout and drains the pipes so a chatty helper cannot block. The app survives a crash. |
| D6 | **Third-party plugins are gated behind an experimental setting.** | Only first-party plugins (verified by hash) are usable by default. System folders are scanned and listed but not loadable until the user opts in. |
| D7 | **Parameter changes go through a lock-free queue, applied at the next block.** | Keeps `process` allocation-free and gives sample-accurate-enough automation without locks. A full queue is an error to the caller, never a silent drop. |
| D8 | **The host owns latency, the plugin reports it.** | `PluginLatency` is read at activation, exposed through `AudioEffect::latency()`, and folded into the existing PDC computation, so a plugin with lookahead stays aligned with the other stems. |

## Review Focus

Test names were corrected on 2026-10-18 (conformance review M16); the renamed-or-missing ones are listed in the follow-ups plan's Task 23.

1. **A hostile, broken or hung `.clap` bundle** → scanning returns a typed error, the helper is
   killed at the timeout, and the application keeps running. Nothing panics, nothing blocks
   indefinitely. Tests: catalog `a_bundle_that_cannot_be_scanned_is_listed_as_broken`;
   `ProcessScanner` (`process_scanner.rs`) `a_hanging_helper_is_killed_after_the_timeout`,
   `a_crashing_helper_is_an_error_not_a_crash`.
2. **A plugin that fails during `process`** → the block passes through unchanged, the failure is
   counted, and the failure surfaces in health rather than as silence nobody notices. Tests: engine
   `a_failing_plugin_passes_audio_through_and_reports_the_failure_once` (`clap_lifecycle.rs`),
   `repeated_process_failures_are_counted_and_reported_once_per_batch` (`clap_engine.rs`); in health:
   `a_plugin_process_failure_reaches_engine_health` (follow-ups Task 5).
3. **Nothing allocates, locks or logs on the audio thread** → `assert_no_alloc` around a real
   process call, including the path where the parameter queue is full. Tests (`clap_realtime.rs`,
   host wrapper only): `processing_with_parameter_changes_never_allocates`,
   `a_failing_plugin_does_not_allocate_either`, `a_plugin_flooding_output_events_does_not_allocate`,
   `flushing_changes_while_not_processing_never_allocates`; full queue:
   `a_change_that_does_not_fit_is_left_in_the_queue` (`clap/effect.rs`); the plugin's own code:
   `processing_a_block_allocates_nothing` in `plugins/compressor/src/plugin.rs` (follow-ups Task 17).
4. **The plugin's own view of a parameter wins** → a value set by the plugin's editor, by a preset
   load or by `state_dirty` is what the host reports, never a stale optimistic value. Test:
   `the_plugin_owns_the_value_after_it_is_applied` (`clap_params.rs`).
5. **A latency change is never silently wrong** → a plugin that raises `request_restart` is
   rebuilt with its state carried over and the PDC recomputed. Tests:
   `a_restart_request_rebuilds_the_slot_and_keeps_its_state` (`clap_engine.rs`),
   `a_rebuild_that_cannot_snapshot_carries_the_current_parameters` (`engine.rs`).
6. **First-party verification actually verifies** → a manifest whose hash does not match the file
   on disk is rejected, not warned about. Tests (catalog):
   `a_bundle_that_does_not_match_the_manifest_is_broken_and_cannot_be_installed`,
   `an_installed_copy_that_changed_is_broken`, `a_bundle_that_changes_after_the_scan_is_refused_by_locate`.
7. **State round-trips through a real plugin** → save, drop the instance, reload, and the audible
   result is the same. Test: `a_saved_state_restores_the_parameters_in_a_new_instance`
   (`clap_state.rs`).

## File Structure

```
Cargo.toml                                       workspace members and deps         (Task 5)
xtask/src/arch.rs                                PluginSdk layer + rules            (Task 1)
xtask/src/main.rs  xtask/src/package.rs          package-plugins command           (Task 20)
crates/dsp/src/
  lib.rs                                          module wiring                      (Task 2)
  compressor/{mod.rs,preset.rs,settings.rs}       the compressor DSP                 (Tasks 2,4)
crates/dsp/tests/
  golden/{capture_compressor_v0_11_0.sh,*.f32}    references from v0.11.0            (Task 3)
  golden_compressor.rs                            golden comparison                  (Task 3)
crates/mir/src/preset_suggestion.rs               preset from an excerpt             (Task 4)
crates/plugin-sdk/{Cargo.toml,src/}
  lib.rs  ids.rs  params.rs                       SDK surface                        (Task 6)
crates/domain/src/plugin.rs                       PluginId, EffectState              (Task 11)
crates/application/src/
  plugin_ports.rs                                 PluginCatalog, PluginLocator       (Task 11)
  engine_ports.rs                                 effect param and state API         (Task 16)
  fakes.rs                                        catalog fakes                      (Task 16)
  command.rs  router.rs  plugin_handler.rs        plugin commands                    (Task 18)
crates/adapters/engine/src/
  clap/{mod.rs,entry.rs,host.rs,effect.rs}        loading and the audio half         (Tasks 9,13)
  clap/{control.rs,factory.rs,layout.rs}          the main half and the resolver     (Tasks 13,14)
  clap/placeholder.rs                             pass-through for a dead plugin     (Task 17)
  effect_control.rs                               EffectControl, SlotControls        (Task 13)
  bin/infamous-plugin-scan.rs                     scan helper process                (Task 9)
  registry.rs chain.rs compile.rs live.rs         hosting wired into the engine      (Task 17)
  engine.rs                                       effect API, graveyard, events      (Tasks 16,18)
  tests/clap_{scan,effect,params,state,           integration tests per area         (Tasks 9,13,14,16,18)
              lifecycle,realtime,engine}.rs
  tests/support/mod.rs  tests/fixtures/           shared helpers, saved state        (Task 14)
crates/adapters/plugins/src/
  lib.rs  layout.rs  manifest.rs                  scan folders and manifests         (Task 10)
  scanner.rs                                    descriptors and report parsing     (Task 10)
  catalog.rs  state.rs                          catalog, install, enabled set     (Task 11)
  process_scanner.rs                              crash-isolated scanning            (Task 12)
  tests/{catalog.rs,real_helper.rs}                                               (Tasks 10,11)
plugins/compressor/{Cargo.toml,src/}              the first-party compressor         (Task 7)
plugins/test-fixture/{Cargo.toml,src/}            fixture plugin for host tests      (Task 8)
.github/workflows/ci.yml  mise.toml               plugin CI and packaging            (Tasks 5,19,20)
ARCHITECTURE.md                                   the layer and main-thread rules   (Tasks 1,18)
```

## Known follow-ups (not part of this plan)

- **The dedicated spec document** — written: `docs/superpowers/specs/2026-10-18-plugin-sdk-design.md`.
- **Plugin GUIs.** No editor is hosted. `nice-plug`'s editor support and sub-project 3's `ui-kit`
  meet later; a plugin's parameters are driven through the app's own controls.
- **`audio-port-config`, MIDI, note and state-extension negotiation beyond what Tasks 13 and 14
  use.** The host registers `audio-ports`, `audio-ports-config`, `latency`, `params` and `state`
  only.
- **Plugin distribution** (remote install, updates): sub-project 10.
- **Presets and factory-state files** for first-party plugins beyond the compressor's built-ins.
- **Parameter undo/redo.** `PluginHistory` (`push_preset`, `push_tweak`, `revert_to`) from the
  removed `rust/audiofx` is deliberately dropped with the crate, not ported. It was dead even
  there: neither bridge exposed it and no undo subsystem existed to attach it to. If undo/redo
  of preset applications and manual tweaks is ever revived, it belongs in the application layer,
  alongside the app shell's undo in sub-project 4.
