# Plugin SDK Follow-ups — API inventory

Facts the task snippets rely on. **Section 1** was read from the source at `8e67782` while the plan was
written (file and approximate line; lines drift, names do not). **Section 2** could not be established
without running code; Task 0 resolves each row and writes the answer into section 3. Where a row's
answer differs from the assumption, fix the dependent task file in the same commit (the "plan is wrong"
rule) and note it in the ledger.

## 1. Read from source (not compiled)

| Fact | Where | Used by |
|---|---|---|
| `Running { spec, messages, retired, shared, device, resampling, lost, latencies, loop_region, seen_*, logged_leaked, last_warn, controls, graveyard, restart_budget }`; `controls: HashMap<SlotId, SlotControls>` | `engine/src/engine.rs` ~160–187 | 1, 4, 5 |
| `rebuild_restarted(running, registry, restarts, events)`; its per-slot snapshot loop (`controls.primary().save_state()` → `EffectState::new`, on `Err` the primary's `params()` keyed by `p.slot_key()` as `f32`) | `engine.rs` ~310–362 | 1, 4 |
| `poll()` sets `recover = Some((position, playing, loop_region, running.spec.clone()))` when `running.lost`; recovery does `self.config.device = None; self.running = None; self.start(&spec, Some(..))` | `engine.rs` ~914–977 | 1 |
| `start()` stores `spec: spec.clone()` in the new `Running` and returns `PortError` | `engine.rs` ~564–647 | 1 |
| `apply_diff` ends with `running.spec = spec.clone()`; `same_effects(a,b)` compares `channels`, `input_slots`, `insert_slots` with `==` | `engine.rs` ~842, ~1007 | 1 |
| `stem_chain(stem_spec, &ctx, rate) -> Result<ChainRuntime, CompileError>`; `CompileError::{UnknownEffect, EffectFailed{kind,message}, Source{..}}` all `Display` | `engine/src/compile.rs`, `registry.rs` | 4 |
| `EngineEvent` variants `DeviceLost, DeviceRecovered{sample_rate,resampling}, RecoveryFailed(String), UnderrunsIncreased, SourceReadErrors, XrunsIncreased, PluginStateChanged{slot}, PluginRestarted{slot}, PluginProcessFailures{slot,count}`; derives `Debug, Clone, PartialEq, Eq` | `engine.rs` ~97–134 | 4 |
| `EngineHealth` is `Copy`; struct literals exist in `engine.rs` (`health()`, two arms), `application/src/fakes.rs:~229`, `logging/src/metrics.rs:~109` (test) | those files | 5 |
| `OtelMetrics` gauges `audio.dsp_load, xruns, underruns, read_errors, buffer_frames, sample_rate, resampling`; `record_engine(&EngineHealth)` | `logging/src/metrics.rs` | 5 |
| `Flags { restart, callback, state_dirty: AtomicBool; failures, dropped_changes: AtomicU64 }` (`#[derive(Default)]`, `pub(super)`) | `engine/src/clap/host.rs` | 6, 7 |
| `HostParamsImplShared::request_flush(&self)` is an empty fn on `HostShared { flags: Arc<Flags> }` | `host.rs` ~49 | 6 |
| `ClapEffect::{take_changes, drain, run, flush_params}`; `flush_params` returns early when the params extension is absent or `take_changes` is false | `clap/effect.rs` | 6 |
| `ClapEffect::process`: `debug_assert!`s then `return` for `frames == 0 || frames > MAX_FRAMES` and `channels.len() != self.channels`; failure path copies input back and bumps `flags.failures` | `effect.rs` ~200–235 | 7 |
| `LiveCore::process_chunk` calls `self.core.flush_params()` while `Phase::Paused \| Phase::Syncing` | `engine/src/live.rs` ~458 | 6 |
| `EffectControl` trait: `available, name, latency, params, set_param, save_state, poll, in_use(default false)`; `SlotControls { copies: Vec<Box<dyn EffectControl>> }` with `primary()`, `set_param` (primary applies first, then the rest), `poll`, `in_use` | `engine/src/effect_control.rs` | 9 |
| `ClapControl::set_param` validates through `find`, clamps to `[min,max]`, rounds when `stepped`, pushes `ParamChange{id,value}` on the `rtrb::Producer`, records `pending` | `clap/control.rs` | 8, 9 |
| `PlaceholderControl::set_param` always returns `Err("<id> is unavailable: <reason>")` | `clap/placeholder.rs` | 9 |
| Fixture plugin params: `Gain` (dB in the plugin, −60..24; the host lists it normalized 0..1), `Latency` (`IntParam` 0..=4096), `Fail` (`BoolParam`), `Emit` (`IntParam` 0..=8192) | `plugins/test-fixture/src/lib.rs` | 8, 18, 19 |
| Test support: `plugin_library`, `compressor()`, `fixture()`, `PathLocator::with_test_plugins()`, `COMPRESSOR_ID`, `FIXTURE_ID`, `engine(sources,&backend)`, `mono_stem`, `graph`, `plugin_slot`, `drive_until_sound`, `RATE`; the file carries an inner `#![allow(dead_code, …)]` | `engine/tests/support/mod.rs` | 1, 8, 18, 19 |
| `FakeBackend::{new(rates, default), clone, drive(frames), lose_device(), refuse_next_open(), opened_requests()}` | `engine/src/lib.rs` re-export, `testing`/backend module | 1, 4 |
| Unit-test fakes `restart_fakes::{FakePlugin{latency,save_state,params,request_restart,restart_once,drops,created}, FakeResolver, effect_param, effect_param_in}`, `fake_engine(plugin)`, `fake_engine_with_backend(plugin)`; resolver registered under `"fake:"`, slot kind `"fake:thing"`, slot id 1 | `engine.rs` tests ~1214–1404 | 1, 4 |
| `CatalogState { enabled, active, suspects: BTreeSet<String>; unverified: bool }` with `load(path) -> Self` (fails closed), `save(&self, path) -> io::Result<()>` (temp `json.tmp.<pid>` + rename), `recover_from_crash(&mut self)` | `plugins/src/state.rs` | 2, 3 |
| `FolderCatalog { config, scanner: Box<dyn BundleScanner>, read_only, scans, inner: Mutex<Inner{entries,state}> }`; constructors `open`, `open_read_only`, `open_read_only_scanning`; `shutdown()`; `locate` records `state.active` for a third-party plugin and saves | `plugins/src/catalog.rs` | 3, 13, 14, 16, 21 |
| `CatalogConfig { bundled_dir, dirs: PluginDirs, allow_third_party }` built by literal in `apps/cli/src/main.rs:~278`, `plugins/tests/catalog.rs:~84`, `plugins/tests/real_helper.rs:~84,~205` | those files | 10, 14 |
| `PluginDirs { managed, state_file, third_party }`, `for_os(os, home, xdg_data, xdg_config) -> Self` (falls through to Linux paths for any `os` other than `"macos"`) | `plugins/src/layout.rs` | 10 |
| `PluginInfo` literals: `catalog.rs` (`info_from`, `broken`), `application/src/plugin_handler.rs` test `info()`, `application/src/fakes.rs` test `info()` | those files | 13 |
| `hash_bundle`, private `hash_directory`, private `copy_tree`/`remove_tree`; install = `remove_tree(target)` then `rename(partial, target)` | `plugins/src/manifest.rs`, `catalog.rs` | 13, 16 |
| `refresh` merges `installed` (managed dir), `available` (bundled dir), `third_party`; first entry with an id wins | `catalog.rs` ~311 | 13 |
| `ProcessScanner::scan` spawns with `process_group(0)`, `child.try_wait()` loop (reaps), `kill_group(pgid)` after reaping, `stop(child, pgid)` | `plugins/src/process_scanner.rs` | 15 |
| CLI: `exe_dir/infamous-plugin-scan` and `exe_dir/plugins` are the defaults; `run()` requires `HOME` for every command; `PluginCommand::{List,Scan,Install,Uninstall,Enable,Disable}`; `manages_catalog()` | `apps/cli/src/main.rs` | 3, 10–13 |
| `xtask`: `arch::{Layer, Crate{name,dir,path_deps}, Workspace, check, parse_metadata}`; `package::package_plugins(profile, out, include_test_fixtures)`; builds libraries with `cargo build --quiet --message-format=json --profile <p> -p …` | `xtask/src/{arch,package,main}.rs` | 11, 20 |
| Engine `Cargo.toml` restates the workspace lint table with `unsafe_code = "deny"` | `engine/Cargo.toml` | 20 |
| `EffectKind::clap(&PluginId)` formats `clap:<id>`; `plugin_id()` strips it | `domain/src/plugin.rs` | 21 |
| Engine `ScanReport`/`ScannedPlugin` (`clap/entry.rs`, serde) and plugins `ScanReport`/`ScannedPlugin`/`parse_report` (`scanner.rs`) are field-identical | both | 22 |
| Compressor plugin: `InfamousCompressor { params: Arc<CompressorParams>, compressor: Option<Compressor>, applied }`; `process` reads `self.params.settings().clamped()`, `set_settings` on change, `compressor.process(buffer.as_slice())` (trait `AudioEffect::process(&mut self, &mut [&mut [f32]])`) | `plugins/compressor/src/plugin.rs` | 17 |
| LEDGER of the old plan: validator results say `param-fuzz-bounds` is the test that crashed the validator itself; `mise.toml` comment says `param-fuzz-basic` | old `LEDGER.md` ~583–590, `mise.toml` ~56 | 23 |


### 1b. Read from source in the second pass (not compiled)

| Fact | Where | Used by |
|---|---|---|
| `CatalogState::recover_from_crash(&mut self)` moves all of `active` into `suspects`; `save` is temp-file + rename with no lock; `load` fails closed (`unverified`) | `plugins/src/state.rs` | 2, 3 |
| Four catalog tests model a crash with `std::mem::forget(catalog)` (`a_third_party_plugin_active_during_a_crash_needs_confirmation`, `a_corrupt_state_file_fails_closed_on_crash_suspects`, `first_party_plugins_never_enter_the_crash_list`, `a_read_only_catalog_touches_neither_the_state_file_nor_the_folders`) and one writes a raw ownerless ledger `{"active": ["tp"], "enabled": ["tp"]}` (`a_read_only_scanning_catalog_lists_without_touching_the_ledger`) | `plugins/tests/catalog.rs` | 3 |
| `FolderCatalog` holds its `CatalogState` in memory and writes the whole file from it on every `set_enabled`/`locate`/`shutdown`; nothing re-reads the file after `open`. So a long-running app and a CLI invocation overwrite each other's `enabled` changes as well as `active` | `plugins/src/catalog.rs` | 3 |
| `ClapEffectResolver::create` calls `self.locator.locate(&id)` then `start(&location.path, …)`; the engine registers it under the prefix `"clap:"` (`registry.register_resolver("clap:", …)`) | `engine/src/clap/factory.rs` ~225, `engine/tests/support/mod.rs` | 21 |
| The CLI's `run()` requires `HOME` for every command (also `logs`, even with `--log-dir`), builds `ProcessScanner::new(exe_dir.join("infamous-plugin-scan"))`, defaults the bundled folder to `exe_dir.join("plugins")` | `apps/cli/src/main.rs` ~230–275 | 10, 11 |
| `package_plugins(profile, out, include_test_fixtures)` writes the bundles and `manifest.json` next to the built library (`target/<profile>/`) when `out` is `None`; `mise.toml` and `real_helper.rs` rely on that location; `cargo build -p infamous-cli` does not build `infamous-plugin-scan` | `xtask/src/package.rs`, `mise.toml` | 11 |
| `xtask::arch::Crate` carries `path_deps` only; `parse_metadata` filters `dependencies` to the entries with a `path` | `xtask/src/arch.rs` | 20 |
| Lint tables: root `[workspace.lints.rust]` (`unsafe_code = "forbid"`, `missing_docs = "warn"`) and `[workspace.lints.clippy]` (8 lines); the engine restates both under `[lints.rust]`/`[lints.clippy]` with `unsafe_code = "deny"` | `Cargo.toml` 72–83, `engine/Cargo.toml` | 20 |
| `benches/stress.rs` builds 24 stems with built-in `gain`/`lowpass` slots through `EffectRegistry::with_builtin()`; no resolver is registered | `engine/benches/stress.rs` | 19 |
| `tests/support/mod.rs` can be shared with a bench by `#[path = "../tests/support/mod.rs"] mod support;`; it uses only workspace crates plus `serde_json` (a normal dependency of the engine) | `engine/tests/support/mod.rs` | 19 |
| `nice-plug` `Buffer::as_slice(&mut self) -> &mut [&mut [f32]]` is what the compressor passes to `AudioEffect::process`; `InfamousCompressor::process` is the only caller of `Compressor::process` | `plugins/compressor/src/plugin.rs` | 17 |
| `EffectParam` docs mention "CLAP `min_value`" and "the CLAP module"; its fields are generic | `application/src/engine_ports.rs` ~32 | 21 |
| `FakeBackend` has `new, drive, lose_device, refuse_next_open, opened_requests` | `engine/src/backend/fake.rs` | 1, 4 |
| `impl EffectControl for` exists in: `chain.rs:513` (`NoControl`), `effect_control.rs` tests (`Counting`, `SecondOnly`), `engine.rs` tests (`FakeControl`), `clap/placeholder.rs`, `clap/control.rs` | grep | 9 |
| `EngineEvent` is used outside `engine.rs` only by `engine/tests/clap_engine.rs` and the `lib.rs` re-export; the app-shell plan (Tasks 13, 15) maps every variant exhaustively | grep, app-shell plan | 4 |

## 2. To verify in Task 0 (cannot be known without running code)

| # | Question | How | Assumption the plan makes | Used by |
|---|---|---|---|---|
| V1 | `std::fs::File::{lock, try_lock, unlock}` and `std::fs::TryLockError::{WouldBlock, Error}` exist on 1.99 and two *separate opens* of one file conflict inside one process | 15-line program in the scratchpad | yes (flock semantics) | 2 |
| V2 | `rtrb::Producer::slots()` returns the free slots | read `rtrb-0.3` source | yes | 9 |
| V3 | The fixture's `Latency` parameter is reported `stepped` and what unit its `min`/`max`/`value` use | print `control.params()` in a throwaway test | stepped, plain integers (confirmed) | 8 |
| V4 | Exact names in `rustix::process` for a non-reaping exit probe: `waitid`, `WaitId::Pid`, `WaitIdOptions::{EXITED, NOHANG, NOWAIT}`, and whether the `process` feature suffices | `rustix-1.1.5/src/process/wait.rs` | those names | 15 |
| V5 | Can any plugin in this repo make the host see `request_flush`? | grep `request_flush` in `nice-plug-0.4.2` | only through `queue_parameter_event` (a GUI-context parameter change); neither plugin has an editor, so Task 6 is unit-tested at the host-flag level | 6 |
| V6 | Feeding `NaN`/`inf`/huge samples to the compressor through the host does not panic, and whether the output recovers afterwards | run Task 18's test | no panic; recovers | 18 |
| V7 | Does `cargo build --profile dev -p infamous-adapter-engine -p infamous-cli --bin infamous-plugin-scan --bin infamous-audio` accept that combination and put both binaries in `target/debug/`? | run it | yes (and `cargo build -p infamous-cli` alone does not build the helper) | 11 |
| V8 | `File::lock` on a path whose parent is a symlink or on a network home directory | out of scope; documented limit | – | 2 |
| V9 | Does a free-slot count read by `check_param` stay true until `set_param`? | reasoning: the control is the only producer and is `!Send`; the consumer only frees slots | yes | 9 |
| V10 | Baseline `mise run rs-check` is green on the starting commit | run it | green | all |

## 3. Answers (filled in by Task 0)

Answered while the plan was revised (second pass); Task 0 re-runs V1/V2/V4/V5/V6 only to confirm on the
machine that executes the plan, and answers V7, V10 for the first time (V3 was probed in the second pass).

- V1: `File::lock`, `File::try_lock`, `std::fs::TryLockError::{WouldBlock, Error(_)}` compile; two separate
  `OpenOptions::open` of one path conflict inside one process (`WouldBlock`), the lock is released when the
  first handle is dropped. Evidence: the probe in Task 0 Step 2, run on rustc 1.95 (the repo pins 1.99; the
  API is stable since 1.89).
- V2: `rtrb-0.3.5` `Producer::slots()` (lib.rs:367) is the **free** slot count; `Consumer::slots()`
  (lib.rs:646) is the readable count.
- V4: `rustix-1.1.5` `src/process/wait.rs` has `pub fn waitid<'a, Id: Into<WaitId<'a>>>(id, WaitIdOptions)
  -> io::Result<Option<WaitIdStatus>>`, `WaitId::Pid(Pid)`, `WaitIdOptions::{EXITED, NOHANG, NOWAIT}`; the
  function is compiled out only on cygwin, horizon, openbsd, redox, wasi (not Linux, not macOS). The
  workspace already enables rustix's `process` feature.
- V5: `nice-plug-0.4.2` `wrapper/clap/wrapper.rs:883` calls the host's `request_flush` from
  `queue_parameter_event` only. Our plugins have no editor, so no test plugin can trigger it; Task 6
  tests the flag and the flush decision without a plugin.
- V9: holds by construction (single producer); Task 9 documents it on `check_param`.
- V6: the compressor does not panic and **recovers** from a block of `NaN`, `±inf` and `f32::MAX` (Task 18's plugin-level test is green on a scratch copy of the tree; its conditional fix is not needed today). Likewise `InfamousCompressor::run` allocates nothing (Task 17's test is green, and aborts under a deliberate `vec!` mutation).
- V3: the fixture's `Latency` is reported as `EffectParam { id: 2100907262, name: "Latency", module: "", min: 0.0, max: 4096.0, default: 0.0, value: 0.0, text: "0", stepped: true }` — plain integer units (Task 8's test passes; with the rounding removed from `ClapControl::set_param` it fails at `0.6 of a step must round up`).
- V7, V10: open until Task 0 runs (V7 was exercised by hand on the scratch copy: `cargo xtask dist --profile dev` leaves the CLI, the helper, the bundle and `manifest.json` in `target/debug/`, and `plugin list` then shows the compressor).

### Task 0 run (branch `fix/plugin-sdk-followups`, one line per V-row)

- V1: confirmed — `File::lock`/`try_lock`/`TryLockError::{WouldBlock, Error}` compile on rustc 1.99.0 (mise); two separate opens of one path give `WouldBlock`, released when the first handle drops — `lock_probe.rs` in the scratchpad, run under the repo's pinned toolchain.
- V2: confirmed — `rtrb-0.3.5` `Producer::slots()` (lib.rs:367) = `capacity - distance(head, cached_tail)`, i.e. the free count — read from source.
- V3: confirmed — `Latency`: `stepped: true, min: 0.0, max: 4096.0, value: 0.0, text "0"` (plain integers) — fixture probe printed on this branch.
- V4: confirmed — `rustix-1.1.5` `src/process/wait.rs`: `pub fn waitid` (line 488), `WaitId::Pid(Pid)` (line 390), `WaitIdOptions::{EXITED, NOHANG, NOWAIT}` (lines 54–67); the workspace enables rustix's `process` feature (`Cargo.toml:54`).
- V5: confirmed — `nice-plug-0.4.2` `wrapper/clap/wrapper.rs:883` is the only `request_flush` call, reached from `queue_parameter_event` (line 877) — read from source.
- V6: not re-run here (it needs Task 18's plugin-level test, which does not exist yet); the second-pass answer stands, unverified on this branch.
- V7: confirmed — `cargo build --profile dev -p infamous-adapter-engine -p infamous-cli --bin infamous-plugin-scan --bin infamous-audio` succeeds and leaves both binaries in `target/debug/`; `cargo build -p infamous-cli` alone, with the helper deleted first, does not recreate `infamous-plugin-scan`.
- V8: out of scope (documented limit; not probed).
- V9: holds by construction (single producer, `!Send` control, consumer only frees slots) — reasoning only, as the plan states.
- V10: confirmed — baseline `mise run rs-check` is green on `b20ee65` (exit 0; advisories, bans, licenses, sources ok).

### Plan corrections made

- Section 1, row "Fixture plugin params": the row said `Gain` is float dB. The plugin does define it in dB, but the host listing reports it normalized to `min: 0.0, max: 1.0` (default `0.714…`) with dB text (`"0.0 dB"`), `stepped: false`. Task 8 works on `min`/`max` and is unaffected; the row now says both.
