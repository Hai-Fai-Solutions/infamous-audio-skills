# Sub-project 2 — progress ledger

One row per task. **Append only** — never rewrite or delete a row; this file is what survives a
crash, an interruption or a context loss. Read it first to find where to resume.

**Plan:** `docs/superpowers/plans/2026-10-16-plugin-sdk/`
**Branch:** `feat/plugin-sdk`
**Worktree:** `/home/chris/develop/hai-fa-solutions/infamous-audio-skills-plugin-sdk`
**Started:** 2026-10-16

Statuses: `pending` · `in-progress` · `done` · `blocked`

| Task | Status | Commit | Note |
|---|---|---|---|
| 0 | done | 95fd5ae | Inventory written to `api-inventory.md`; all signatures matched, four deviations (see the inventory). |
| 1 | done | 167ac69 | `PluginSdk` layer plus its edges (`Plugin`/`App` → `PluginSdk`, `PluginSdk` → `units`,`dsp`) and the one-way rule in `ARCHITECTURE.md`; 12 `xtask` tests, `arch-check` and `rs-check` green. |
| 2 | done | dbe802e | v0.11.0 compressor ported into `crates/dsp/src/compressor` (settings + DSP, curve V1 with the linear-envelope knee) and `Milliseconds` added to `crates/units`; red step failed as predicted, bit-identity test against the verbatim v0.11.0 copy green, clippy/fmt/arch-check/`rs-check` clean. |
| 3 | done | 6406690 | Four `.f32` fixtures captured from the `v0.11.0` tag by `capture_compressor_v0_11_0.sh` and committed; the four golden tests pass with a worst-case difference of exactly 0 (< 1e-5), clippy/fmt/arch-check/`rs-check` green. |
| 4 | done | 4701273 | Five v0.11.0 factory presets in `crates/dsp/src/compressor/preset.rs` and the `analysis.rs` port (`SignalFeatures`, `analyse`, `choose_preset`, `suggest_compressor_preset`) in `crates/mir/src/preset_suggestion.rs`; red step failed as predicted; clippy/fmt/arch-check/`rs-check` green. |
| 5 | done | a2ad1bb | Branch A taken: `rust/audiofx` deleted (tracked files + untracked `target/`), the five wiring files edited as a unit, `nice-plug` workspace dep added; branch check OK and `rs-check` green. |
| 6 | done | 29c6c56 | `crates/plugin-sdk` added (ids + typed param helpers over `units` + `nice-plug`); red step failed as predicted (`E0432` on the lib re-exports), 6 tests green (5 unit + `clap_id!` doctest); clippy/fmt/arch-check (real workspace)/`deny check`/`rs-check` green; `Cargo.lock` gained `nice-plug` as the plan expected. |
| 7 | done | a83bd16 | `plugins/compressor` added (cdylib+rlib on `infamous-dsp`/`plugin-sdk`/`infamous-units`/`nice-plug` only); six params with explicit `#[id]`, five defaults from `CompressorSettings::default()` and `wet` at 100 %; red step failed as predicted; clippy/fmt/arch-check/`rs-check` green; one plan defect fixed (the given `lib.rs` lacked the crate docs `missing_docs` demands under `-D warnings`). |
| 8 | done | 4c0ab5b | `plugins/test-fixture` added (cdylib+rlib `infamous_fixture` on `plugin-sdk`/`units`/`nice-plug` only); three knobs (`gain` dB, `latency` frames = both delay and reported latency, `fail` error switch); red step failed as predicted; clippy/fmt/arch-check/`rs-check` green; the given `lib.rs` already had the crate docs Task 7 lacked. |
| 9 | done | 545f3a4 | `clap/{mod,entry}.rs`, `bin/infamous-plugin-scan.rs`, `tests/clap_scan.rs` + `tests/support/mod.rs`; `scan_bundle`/`ScanReport`(+`SCHEMA`)/`ScannedPlugin`/`ClapError`, the `#[allow(dead_code)]` queue constants and `ParamChange`; `clack-host`/`clack-extensions`/`serde` workspace deps; red step failed as predicted (lib `E0432` on the re-exports, test bodies `E0422`/`E0425`/`E0433`); 6 new tests pass; clippy/fmt/arch-check/`deny check`/`rs-check` green; `unsafe` confined to `entry.rs`. |
| 10 | done | b320da3 | `crates/adapters/plugins` added (`layout.rs` scan folders, `manifest.rs` SHA-256 manifest, `scanner.rs` `BundleScanner`/`parse_report`); red step failed as predicted (`E0432` on the three `pub use` lines); 9 unit tests green; clippy/fmt/arch-check/`deny check`/`rs-check` green; `sha2` workspace dep pre-existing so no root `Cargo.toml` change for it. |
| 11 | done | 1220f60 | Plugin vocabulary (`domain/plugin.rs`: `PluginId`, `EffectState`, `EffectKind::clap`/`plugin_id`), catalog ports (`application/plugin_ports.rs`) and `FolderCatalog` + `CatalogState` (install/enable/crash-suspect semantics); red failed as predicted; 3 domain + 46 application + 12 lib + 13 catalog tests green; scoped gates clean, workspace gate red only on `real_helper.rs`'s `ProcessScanner` until Task 12. |
| 12 | done | 89dd8ce | `ProcessScanner` (`process_scanner.rs`) runs the scan helper as a child process: stdin null, stdout/stderr piped and drained on their own threads, 5 ms `try_wait` poll, kill+reap at the timeout (10 s default), non-zero exit reported as `ScanError` with the last non-empty stderr line; red step failed as predicted; 7 unit + live `real_helper` tests green; workspace gate green again for the first time since Task 11. |
| 13 | done | 7c7b0fc | `effect_control.rs` (`ControlError`, `ControlEvent`, `EffectControl`, `SlotControls` multi-copy, `pub(crate) ControlSink`) with its unit test; red step failed as predicted; **workspace deliberately red on `EffectParam` until Task 16** (the task file's Step-4 design, rs-check green again at Task 17); fmt/arch-check clean. |
| 14 | done | 4d1ca5f | `clap/{host,layout,effect}.rs` (`Flags`/`HostShared`/`HostMain`/`Host`, port-layout selection, `ClapEffect` preallocating everything in `new`), the two integration test files and the Step-3 support extension (`PathLocator`, `COMPRESSOR_ID`, `FIXTURE_ID`); red steps failed for the (corrected) predicted reasons; `fmt --all --check` + `arch-check` clean, engine clippy red only on the declared `EffectParam`; `unsafe` still confined to `entry.rs`; no `unsafe` added. |
| 15 | done | f745441 | `clap/control.rs` (`ClapControl`: `describe`/`find` over `ParamInfoBuffer`, `set_param` → `rtrb` queue + `pending` map, `save_state`, `poll` translating `Flags`, `in_use` = `alive.strong_count() > 0`), `tests/clap_params.rs` + `tests/clap_state.rs` and the 183-byte committed `compressor-state-0.11.0.bin` fixture; red step failed on the declared `EffectParam` alone (lib aborts before the test targets compile, so their Task-16/17 reds stay unobservable until then); `fmt --all --check` + `arch-check` clean, engine clippy red only on the declared `EffectParam` per the task file (full gate green again at Task 17); `unsafe` still confined to `entry.rs`; the P2 `pending`-never-cleared defect kept verbatim, fixed in Task 19. |
| 16 | done | d193a4b | `EffectSlot.state` (fifth field, 16 literals updated), `EffectParam`/`LoadedEffect` + four effect methods on `AudioEngine`, `FakeEngine` effect fakes and `FakePluginCatalog`/`CatalogCall`; red failed as predicted; 49 application + 13 domain tests green; scoped clippy/fmt/arch-check clean; workspace red is now exactly the declared Task-17 `NativeEngine` methods. |
| 17 | done | 8d26798 | `clap/{factory,placeholder}.rs` (`ClapEffectResolver` + the D4 pass-through placeholder; the un-rate-limited `warn!` is P11, left for Task 19), `GraphSpec::slots`, resolver-aware `EffectRegistry::create` (+`channels`, `CreatedEffect`), `build_collecting`/`build_live_with_controls`, engine `controls`/`graveyard` + the four effect methods; red failed as predicted; **the workspace is green again** (`mise run rs-check` exit 0, 395 tests / 43 blocks); one plan omission filled (`clap/mod.rs` module wiring). |
| 18 | done | 89fd621 | Five plugin commands (+`CommandTarget::Plugins`), five plugin events, `PluginHandler` and the router's third arm, plus `infamous-audio plugin list\|scan\|install\|uninstall\|enable\|disable` (+`--bundled-plugins`, `--allow-third-party`); red failed as predicted (three deviations, four plan defects fixed — including the fixed-tmp `CatalogState::save` race the always-open CLI catalog exposed, fixed in `state.rs`); `rs-check` green (exit 0, 409 tests / 43 blocks). |
| 19 | done | a256e70 | Six control-path defects closed: P1's drain rebuilds a restarted slot with every plugin slot's state carried over, controls swapped through a real `ControlSink` (old ones to the graveyard) and the PDC recomputed + the activation-time restart absorbed so a rebuild cannot loop; P2's `pending` expires on every `poll`; P9's `debug_assert!` block contract with a release-side early return (never a plain `assert!`); P10 validates on the primary before any copy moves and names the residual divergence; P11 rate-limits the placeholder warning per plugin id; H-1 flushes queued changes through CLAP's `flush_active` on the audio thread while paused/syncing and declines changes while the device is lost. Tests first: P2/P9/P10/P11 red at runtime, P1 + both H-1 engine tests red at runtime once the event names landed; `rs-check` green (exit 0, 43 blocks, 421 tests). Plan defects/deviations logged below. |
| 20 | done | 6a3953a | `cargo xtask package-plugins` added (`xtask/src/package.rs`, `main.rs` arm): builds both first-party cdylibs, copies them as flat `.clap` bundles and (re)writes `manifest.json` with the SHA-256 manifest schema mirrored from `manifest.rs`; round-trip test packages → catalog verifies → installs → helper loads; `rs-check` exit 0 (433 tests / 43 blocks). |
| 21 | done | efaaffc | `clap-validator 0.4.1` added through mise (cargo backend, built from the reference repo's tag — it is **not** on crates.io); `plugin-validate` mise task + Linux CI job, packaging once inside the task; compressor passes the full suite (34 passed / 10 skipped), fixture passes with the six by-design `param-fuzz-*`/`param-set-*` tests dropped; `rs-check` green (433 tests / 43 blocks, exit 0). **The plan is complete.** |

## Log

- 2026-10-16 — worktree created at `ea1f0c2`, branch `feat/plugin-sdk`.
- 2026-10-16 — Task 0 done at `95fd5ae`: every recorded signature matched the code; the compile
  path gained a sixth production caller (`render.rs`) and the `create` rewrite was corrected from
  Task 16 to Task 17; `mise run rs-check` green, no Rust files touched.
- 2026-10-16 — Task 1 done at `167ac69`: `Layer::PluginSdk` added with its `of`/`may_depend_on`
  rules and the `ARCHITECTURE.md` row + one-way paragraph; red step failed to compile exactly as
  predicted, and test 3 (`an_adapter_depending_on_the_sdk_is_a_violation`) was already green
  beforehand as the plan noted; `cargo test -p xtask` (12), `arch-check`, clippy, fmt and
  `mise run rs-check` all green.
- 2026-10-16 — Task 2 done at `dbe802e`: `Milliseconds` added to `crates/units`; `crates/dsp` now
  exports the compressor (mod.rs + settings.rs, no preset yet — Task 4). Both red steps failed to
  compile exactly as predicted (`cannot find type 'Milliseconds'`, unresolved
  `settings::{…}`/`compressor::{…}` imports); all 13 new tests (1 units, 3 settings, 9 compressor)
  pass, `mono_output_is_bit_identical_to_v0_11_0` included; clippy, `fmt --all --check`,
  `arch-check` and `mise run rs-check` green; `rust/audiofx` untouched.
- 2026-10-16 — Task 3 done at `6406690`: `crates/dsp/tests/golden/` holds the capture script plus
  four 96 000-byte `.f32` fixtures produced by a `cargo run --release` of the tag's
  `rust/audiofx` exported via `git archive v0.11.0` (tag verified at `70a7441`; the script's
  build warning came from the temp copy's `src/analysis.rs`); red step failed as predicted
  (`cannot read …/input.f32`); all 4 golden tests pass with a worst-case difference of exactly 0
  against the 1e-5 tolerance; clippy, `fmt --all --check`, `arch-check` and `mise run rs-check`
  green.
- 2026-10-16 — Task 4 done at `4701273`: `compressor/preset.rs` (enum `CompressorPreset`, `ALL`,
  `name`, `settings`) and `mir/preset_suggestion.rs` (`SignalFeatures`, `analyse`, `choose_preset`,
  `suggest_compressor_preset`, the 10·log10 "RMS" and the fixed-order rules copied verbatim from
  `rust/audiofx/src/analysis.rs`, which is unmodified); red step failed to compile as predicted
  (`cannot find type 'CompressorPreset'`/`Db`/`Milliseconds` in `dsp`, and `mir` failed as a
  consequence on the unresolved `preset::CompressorPreset`); all 9 new tests pass (3 `preset`, 6
  `preset_suggestion`); clippy, `fmt --all --check`, `arch-check` and `mise run rs-check` green.
- 2026-10-16 — Task 5 done at `a2ad1bb`: **Branch A (delete `rust/audiofx`)** — preconditions held
  first (`cargo test --manifest-path rust/audiofx/Cargo.toml` 16 pass, `cargo test -p infamous-dsp`
  47 + 4 golden pass, `cargo test -p infamous-mir` 6 pass; both Step-2 red checks failed exactly as
  predicted), then the six edits applied as a unit: `git rm -r rust` + `rm -rf rust` (untracked
  `target/` taken), `exclude` removed from `Cargo.toml`, the `Test audiofx` step from `ci.yml`, the
  `rs-check` entry from `mise.toml`, `rust/*/target/` from `.gitignore`, the split-promise sentence
  from `ARCHITECTURE.md`, plus this task's `nice-plug` workspace dependency; `Cargo.lock` unchanged;
  branch A check OK, no `rust/` dir, `mise run rs-check` green. One plan-internal discrepancy: the
  Step-3 grep allow-list omits `crates/dsp/tests/golden/capture_compressor_v0_11_0.sh` (tag-based
  `git archive v0.11.0 rust/audiofx` references), which Branch-A prose already declares non-blocking
  — proceeded on the prose, no working-tree dependency exists.
- 2026-10-16 — Task 6 done at `29c6c56`: `crates/plugin-sdk` created (member + workspace dep
  after `infamous-mir`), `lib.rs` final at Step 1, `ids.rs`/`params.rs` tests written first and
  the implementation copied verbatim from the plan; red step failed for exactly the predicted
  reason (`E0432` unresolved `ids::{CLAP_ID_PREFIX, EMAIL, URL, VENDOR}` and
  `params::{db_param, milliseconds_param, percent_param, ratio_param}` — the test-body errors never
  surfaced because the lib fails to compile first); all 6 tests pass (5 unit + the `clap_id!`
  doctest); clippy `-D warnings`, `fmt --all --check`, `cargo xtask arch-check` (first run on the
  real workspace — `arch-check: ok`), `cargo deny check` (advisories/bans/licenses/sources ok) and
  `mise run rs-check` (exit 0) all green; `Cargo.lock` gained `nice-plug` (+390 lines) as the plan
  expected. No deviations, no plan changes.
- 2026-10-16 — Task 7 done at `a83bd16`: `plugins/compressor` created (member after `apps/cli`,
  workspace dep right after `infamous-plugin-sdk`), tests written first and the implementation
  copied verbatim from the plan; red step failed for exactly the predicted reason (lib `E0432` on
  `params::CompressorParams`/`plugin::InfamousCompressor`, plus test-body `E0422`/`E0425`/`E0433`
  on `CompressorParams`, `CompressorSettings`, `LAYOUTS`, `InfamousCompressor`); all 6 tests pass
  and `cargo build -p infamous-plugin-compressor` produces `target/debug/libinfamous_compressor.so`
  next to the `.rlib`; clippy `-D warnings`, `fmt --all --check`, `cargo xtask arch-check` and
  `mise run rs-check` (exit 0, 29 test-result blocks green) all pass; `Cargo.lock` gained only the
  new member entry, no new external dependency. One plan defect, one deviation: the plan's
  `lib.rs` snippet has no `//!` crate docs, so Step 5's first run failed with `missing
  documentation for the crate` under `-D warnings` (a reason the plan did not predict); fixed by
  adding a three-line crate doc comment to `plugins/compressor/src/lib.rs` — the only change to the
  plan's code. Confirmations for review: all six parameter ids use explicit `#[id = "..."]`, and
  the defaults seed five parameters from `CompressorSettings::default()` with `wet` overridden to
  100 % as the task text specifies (so the shipped default state is audible, unlike the fully dry
  `CompressorSettings::default()` — recorded, not changed).
- 2026-10-16 — Task 8 done at `4c0ab5b`: `plugins/test-fixture` created (member after
  `plugins/compressor`, workspace dep right after `infamous-plugin-compressor`), tests written
  first and the implementation copied verbatim from the plan; red step failed for exactly the
  predicted reason (lib `E0433` on `Fixture` and `FixtureParams`, plus an `unused import:
  super::*` warning); both tests pass and `cargo build -p infamous-plugin-fixture` produces
  `target/debug/libinfamous_fixture.so` next to the `.rlib`; clippy `-D warnings`, `fmt
  --all --check`, `cargo xtask arch-check` (`arch-check: ok`) and `mise run rs-check`
  (advisories/bans/licenses/sources ok) all green. Unlike Task 7, the given `lib.rs` snippet
  already carried the `//!` crate docs, so no `missing_docs` fix was needed and the
  `nice_export_clap!` expansion again compiled clean under `forbid(unsafe_code)`. Knobs for the
  later host tests: `gain` (dB, default 0, −60…+24), `latency` (frames, default 0, 0…4096 — the
  delay applied AND the latency reported; it is latched into `active_delay` only in `activate`,
  while a change while running makes `process` call `set_latency_samples` again so the host
  restarts it), `fail` (bool, default false — `process` returns
  `ProcessStatus::Error("fixture failure requested")` before any DSP); stereo and mono layouts;
  `activate` allocates one `MAX_LATENCY + 1`-sample ring per channel; `reset` zeroes the rings.
  No deviations, no plan changes.
- 2026-10-16 — Task 9 done at `545f3a4`: `crates/adapters/engine/src/clap/` created
  (`mod.rs` with the `#[allow(dead_code)]` `MAX_FRAMES`/`MAX_CHANNELS`/`CHANGE_QUEUE`/
  `EVENT_CAPACITY` and `ParamChange`; `entry.rs` with `#![allow(unsafe_code)]`, the documented
  `ClapError::{Load,NoFactory}`, `ScannedPlugin`, `ScanReport` (+ `SCHEMA = 1`) and `scan_bundle`
  over `clack_host::prelude::PluginEntry`), plus `src/bin/infamous-plugin-scan.rs` (JSON on
  stdout/0, reason on stderr/1, usage/2), `tests/clap_scan.rs` and the shared
  `tests/support/mod.rs` (`plugin_library` builds each cdylib once per test binary via cargo's
  JSON output). Contrary to the orchestrator's warning, `clack-host`/`clack-extensions` were
  **not** yet workspace dependencies — added here together with `serde` (the root `Cargo.toml`
  gained `clack-extensions`, `clack-host` and `serde`; `serde_json` moved from the engine's
  `[dev-dependencies]` to `[dependencies]`, and the engine now repeats the workspace lints with
  `unsafe_code = "deny"` so `entry.rs` can allow it). Red step failed for exactly the predicted
  reason: the lib fails with `E0432` on the not-yet-existing re-exports, and the entry test bodies
  with `E0422`/`E0425`/`E0433` (`ScannedPlugin`/`ScanReport`/`scan_bundle`/`ClapError`/`Path`) —
  `clap_scan.rs`'s `CARGO_BIN_EXE_infamous-plugin-scan` error never surfaced because the lib
  aborts the build first (same pattern as Task 6). All 6 new tests pass (3 unit + 3 integration;
  lib total 100 → 103), and clippy `-D warnings`, `fmt --all --check`, `cargo xtask arch-check`,
  `cargo deny check` and `mise run rs-check` (exit 0, 33 test-result blocks) are green — the task
  file's Step 5 demanded a clean gate before the commit and it was, so the workspace was **not**
  left red. One plan quirk, followed literally: the `clack-*` lines were inserted between `anyhow`
  and `assert_no_alloc` as the snippet shows, which contradicts the same step's parenthetical that
  the dependency list "keeps its dependencies alphabetical" (true alphabetical position would be
  between `blake3` and `clap`). `grep -rn unsafe --include='*.rs'` over `crates plugins apps
  xtask` returns only the three expected lines of `clap/entry.rs` (doc comment, allow attribute,
  the single `unsafe { PluginEntry::load }`).
- 2026-10-16 — Task 10 done at `b320da3`: `crates/adapters/plugins` created (member after
  `crates/adapters/engine`, workspace dep right after `infamous-adapter-engine`) with `layout.rs`
  (`PluginDirs::for_os`: Linux XDG data → managed, XDG config → state file (absolute values only,
  else `~/.local/share` / `~/.config`), third party `~/.clap`, `/usr/lib/clap`,
  `/usr/local/lib/clap`; macOS both files under `~/Library/Application Support/infamous-audio`,
  third party `~/Library/Audio/Plug-Ins/CLAP`, `/Library/Audio/Plug-Ins/CLAP`), `manifest.rs`
  (`MANIFEST_FILE = "manifest.json"`, `Manifest{schema, plugins}` with `SCHEMA = 1`,
  `ManifestEntry{file, sha256, id, version}`, `Manifest::read` → `Ok(None)` when absent /
  `InvalidData` when corrupt, `entry_for_file`/`entry_for_id`, `hash_bundle` = lower-case hex
  SHA-256 of file bytes, or of a directory walked in sorted order with each file's relative path
  prefixed), and `scanner.rs` (`BundleScanner: Send + Sync`, `ScanError(String)`,
  `ScannedPlugin{id,name,vendor,version,description,features}`, `ScanReport{schema, plugins}` with
  `SCHEMA = 1`, `parse_report` rejecting garbage and foreign schemas with "schema N"); tests
  written first; red step failed for exactly the predicted reason (lib `E0432` on the three
  `pub use` lines — the test-body errors never surfaced because the lib aborts the build first,
  same pattern as Tasks 6 and 9); all 9 unit tests pass (3 layout, 4 manifest, 2 scanner);
  clippy `-D warnings`, `fmt --all --check`, `cargo xtask arch-check` (`arch-check: ok` with the
  new adapter depending only on `infamous-application`/`infamous-domain`, which the `Adapter`
  layer allows), `cargo deny check` (only pre-existing duplicate warnings; advisories/bans/
  licenses/sources ok) and `mise run rs-check` (exit 0) all green. One deviation: the task's
  Step-1 instruction to add `sha2 = "0.10"` between `rtrb` and `serde` was a no-op — the workspace
  dependency already existed (added earlier, sitting after `serde_json`), so no root-`Cargo.toml`
  change was made for it and no `Cargo.lock` dependency change occurred beyond the new member
  entry. No `catalog.rs`/`state.rs` declared (Task 11).
- 2026-10-16 — Task 11 **blocked** before Step 1, on the task file's own ordering precondition:
  `git grep -q 'trait PluginCatalog' crates/application` fails. Repo-wide, `PluginCatalog`,
  `PluginLocator`, `PluginInfo`, `PluginLocation`, `PluginOrigin`, `PluginStatus`, `LocateError`,
  `PluginId` and `EffectState` appear **nowhere**; only `PortError` exists (in
  `crates/application/src/ports.rs`, as the task file notes). The task file assigns all of them to
  Task 16, which the plan runs *after* Task 11, so this task's entire consumable surface
  (`catalog.rs`, both test files, every `PluginCatalog`/`PluginLocator` impl) cannot be written
  without inventing the ports — which the task file explicitly forbids ("do not create the ports
  here, and do not weaken the traits to fit"). Per its instruction, stopped and reported to the
  orchestrator rather than improvising; nothing in Rust was written or committed for this task.
  Baseline re-verified while stopping: `mise run rs-check` exit 0 (35 green test-result blocks,
  `advisories/bans/licenses/sources ok`) on the untouched tree. The two deferred questions
  (`Manifest::read` not validating `schema == 1`, linear-scan lookups) were not reached.
- 2026-10-16 — Task 11 done at `1220f60` on retry: the plan defect was fixed first — the plugin
  vocabulary (`crates/domain/src/plugin.rs`, `crates/application/src/plugin_ports.rs`) moved from
  Task 16 into this task, so the ports it consumes are no longer scheduled after it. Tests written
  first; red step failed for exactly the predicted reason (domain `E0432` on
  `plugin::{EffectState, PluginId}` + `EffectKind::clap` not found; the adapter command failed at
  the domain dependency before its own errors surfaced — the task file predicted the adapter's own
  errors, which never appeared because domain aborts the build first, same pattern as Tasks 6/9/10).
  All green after implementation: 3 `plugin.rs` tests, 46 application tests, 12 adapter unit tests
  (3 layout, 4 manifest, 2 scanner, 3 state) and 13 `tests/catalog.rs` tests; clippy `-D warnings`
  (scoped targets), `fmt --all --check`, `cargo xtask arch-check` (`arch-check: ok`) and
  `cargo deny check` (advisories/bans/licenses/sources ok) all clean. Workspace-wide
  `cargo clippy --workspace --all-targets --all-features` fails **only** on
  `tests/real_helper.rs`'s `unresolved import ProcessScanner`, which is Task 12's deliverable, so
  the workspace gate is expectedly red until then (`real_helper` written here, compiled from Task 12
  as the task file's ordering note specifies). One slip, self-corrected before the green step: a
  hand-typo extra `]` in `tests/catalog.rs` (the plan's text was correct); fixed to match the plan
  verbatim. Deferred questions from Task 10, both left as-is because this task file does not ask
  otherwise: `Manifest::read` still does not validate `schema == 1` (the catalog relies on hash
  verification, not schema, so no behavioural gap in this task), and the manifest lookups remain
  first-match linear scans (fine for the handful of entries a plugin folder holds).
- 2026-10-16 — Task 12 done at `89dd8ce`: `crates/adapters/plugins/src/process_scanner.rs` created
  (`DEFAULT_SCAN_TIMEOUT` = 10 s, `ProcessScanner::{new, with_leading_args, with_timeout}`, the
  `BundleScanner` impl) plus `mod process_scanner;` + re-export in `lib.rs`; tests written first,
  and the inherited workspace red was confirmed beforehand to be exactly the one predicted error
  (`unresolved import …::ProcessScanner` in `tests/real_helper.rs:11`, nothing else). Red step
  failed for exactly the predicted reason (lib `E0432` on the two not-yet-defined re-exports; the
  test-body and `real_helper` errors never surfaced because the lib aborts the build first, same
  pattern as Tasks 6/9/10/11). After implementation all crate tests pass: 19 lib (7 new
  `sh`-driven: good report, bundle path last argument, last stderr line, crash → error, hang killed
  at the timeout, missing program, 300 kB stderr drain), 13 `catalog.rs` and the live
  `the_real_compressor_goes_from_available_to_locatable` (~4 s, drives `FolderCatalog` + real
  `ProcessScanner` + real `infamous-plugin-scan` + real compressor through
  `Available`→`install`→`set_enabled`→`locate`). Gate mechanics: the child is spawned with stdin
  null and stdout/stderr piped; both pipes are moved to dedicated `drain` threads doing
  `read_to_end` from the moment of the spawn; the parent polls `try_wait` every 5 ms and on
  timeout calls `kill` **and** `wait` (kill+reap, no zombie), which closes the pipes and lets the
  drain threads finish — a hung helper costs the timeout, a chatty one cannot fill a pipe and
  block; every failure mode (spawn, wait, non-zero exit, kill) is a typed `ScanError`, nothing
  panics. Clippy `-D warnings`, `fmt --all --check`, `cargo xtask arch-check` (`arch-check: ok`)
  and `mise run rs-check` (exit 0, 37 green test-result blocks) all clean — **the workspace gate is
  green again**. No deviations; the task file's code was used verbatim.
- 2026-10-16 — Task 13 done at `7c7b0fc`: `crates/adapters/engine/src/effect_control.rs` created
  (`ControlError(pub String)`, `ControlEvent::{RestartRequested,StateChanged,ProcessFailed{count}}`,
  the `EffectControl` trait with the defaulted `in_use`, multi-copy `SlotControls`
  (`new`/`push`/`primary`/`set_param`/`poll`/`in_use`) and the `pub(crate)` `ControlSink`
  (`push`/`take`, grouped by `SlotId`)), plus `mod effect_control;` and the four-name re-export
  line in `lib.rs`; tests written first, implementation copied verbatim from the plan. Red step
  (Step 2) failed for the predicted reason: `ControlError`/`ControlEvent`/`EffectControl`/
  `SlotControls`/`ControlSink`/`SlotId` unresolved in the tests-only module, `EffectParam`
  unresolved via `super::*`, and `lib.rs`'s `pub use effect_control::{…}` failing with `E0432`.
  Step 4's red is exactly as the task file predicts and **by design**: the only unresolved item
  left is `infamous_application::EffectParam` (`E0432`, no `EffectParam` in the root — Task 16
  adds it), so the crate's test binary cannot build and **`mise run rs-check` is deliberately red
  at this commit**; the task file states the full gate goes green again in Task 17 (Tasks 16+17
  complete the workspace). Consequently the task file's Step-5 expectation of clippy being
  "clean apart from one declared item — `ControlSink` `dead_code`" is unobservable for now: the
  unresolved-import error aborts before lints run, so the dead_code declaration can only be
  verified after Task 16. `cargo fmt --all --check` and `cargo xtask arch-check` clean; scoped
  clippy shows nothing beyond the `EffectParam` error. One note for Tasks 15–17: `in_use` keeps
  its default `false` (the audio-half handshake `ClapControl` will implement arrives in Task 15),
  and the drop-order contract (audio half `Arc<()>`, control `Weak<()>`, graveyard drops only
  when `in_use` is false) is implemented at the trait level exactly as `shared-constraints.md`
  requires — no simplification. No deviations; the task file's code was used verbatim.
- 2026-10-16 — Task 14 **blocked** before Step 1, on a missing consumable. Baseline first: the
  inherited workspace red is exactly the one declared item — `E0432` unresolved import
  `infamous_application::EffectParam` in `effect_control.rs:11`, everything else compiles — so
  nothing unexpected was inherited. Step 1 then turned out to be un-writable without improvising:
  both given test files open with `use support::{COMPRESSOR_ID, FIXTURE_ID, PathLocator}` (and
  `PathLocator::with_test_plugins()`), which the task file declares as Task 9's, but a repo-wide
  `grep -rn 'PathLocator\|COMPRESSOR_ID\|FIXTURE_ID' --include='*.rs'` over `crates plugins apps
  xtask` returns **nothing**, and no task file in the plan ever *defines* them — task-09's
  `tests/support/mod.rs` block says "write exactly this and let the later tasks extend it" and
  lists only `plugin_library`/`compressor`/`fixture` (verified against task-09's source block, a
  past task, no later task read), while tasks 14/15/17 only *use* the three names and task 17
  asserts they "already exist". `shared-constraints.md`'s File Structure table does attribute
  `tests/support/mod.rs` ("shared helpers, saved state") to Task 14, but neither given file
  supplies the source and task-14's own Files list omits the file. Creating the helpers would mean
  inventing `PathLocator`'s `PluginLocator`/`PluginLocation` semantics (unknown-id behaviour,
  what path/hash a freshly built test cdylib reports) that Tasks 15 and 17 both consume —
  improvising, which the task prompt forbids, so per its STOP rule nothing in Rust was written or
  committed and no box was ticked (same handling as Task 11's first attempt). Two further findings
  for the plan fix: Step 2's predicted reds are stale in one direction — `EffectKind::clap`,
  `PluginId` and `EffectState` *do* resolve (Task 11 delivered them), so those three errors will
  not appear — while the `support::{…}` import failure would appear **undeclared**, making Step 4's
  "exactly the declared cross-task reds and nothing else" unmeasurable until the helper is
  specified (declared reds otherwise: `EffectParam` for Task 16, `ClapEffectResolver`/
  `CreateRequest`/`CreatedEffect`/`EffectResolver` for Task 17 — none exist yet, confirmed by
  grep — plus `EffectSlot.state`, Task 16). Secondary: the same File Structure row assigns
  `tests/fixtures/` ("saved state") to Task 14, which this task file also never defines.
  Positive checks while stopping: `assert_no_alloc` is already an engine dev-dependency
  (`Cargo.toml:26`), and the plan-dir grep for a `PathLocator` definition finds only usages
  (tasks 14/15/17), never one.
- 2026-10-16 — Task 14 done at `4d1ca5f` on retry: the plan was fixed first — this task now OWNS
  the test support surface its Step-1 tests import (`tests/support/mod.rs` extension moved into a
  new Step 3: `PathLocator` (unknown id → `LocateError::NotInstalled`, path from the existing
  `compressor()`/`fixture()` helpers, `version = env!("CARGO_PKG_VERSION")`), `COMPRESSOR_ID`,
  `FIXTURE_ID` with `FIXTURE_ID` last for Task 17), the red-step predictions were corrected, and
  `tests/fixtures/` is named as directory-only (Task 15's fixture arrives with it; the empty dir is
  not tracked). Baseline re-verified: the inherited red is exactly the one declared item
  (`E0432` unresolved `infamous_application::EffectParam`), workspace-wide nothing else. Red step
  failed for the predicted reasons: layout.rs (test-module-only in Step 1) reports `Layout`,
  `ChannelSupport` and `usable` not found (13 errors) plus the `EffectParam` red, and — same
  "lib aborts the build first" pattern as Tasks 6/9/10/11/12 — the two integration test files are
  never compiled by cargo while the lib is red, so their predicted errors (`support::{…}`,
  `EffectSlot.state`, the four Task-17 resolver names) are real but unobservable (proved in a
  disposable copy, below). After Step 4 the real repo's red is exactly the declared `EffectParam`
  alone. Because resolution errors abort before type-checking, the new files' clack API usage was
  additionally verified in a throwaway copy of the workspace under `/tmp/opencode` (scratch
  `EffectParam` + `EffectSlot.state` stubs in the COPY only, none of it touching the repo): the
  engine lib compiles fully there, layout's 2 unit tests pass (lib suite 106 green), and
  `clap_realtime.rs`/`clap_effect.rs` show exactly the declared Task-17 reds (`ClapEffectResolver`,
  `CreateRequest`, `CreatedEffect`, `EffectResolver`) and nothing else; copy-clippy shows only
  dead-code warnings (nothing until Task 17 wires them; `CHANGE_QUEUE` until Task 15's control).
  Step-6 gate per the task file: `cargo fmt --all --check` and `cargo xtask arch-check` clean,
  engine clippy `-D warnings` fails only on the `EffectParam` red (the task file states the full
  `mise run rs-check` goes green again at Task 17, so it was NOT run as a gate this task).
  Deviations: none in the given code (host.rs/layout.rs/effect.rs and both test files verbatim);
  the constants block in `clap/mod.rs` was replaced by the task file's own version, which drops
  Task 9's `#[allow(dead_code)]` attributes and its now-stale comment (predicted dead-code
  warnings only surface from Task 16, when the crate compiles again, and clear by Task 17).
  Follow-ups for later tasks: `ClapEffect::new` is `dead_code` until Task 17's resolver
  constructs it, as the task file predicts.
- 2026-10-17 — Task 15 done at `f745441`: baseline re-verified first — the inherited workspace
  red is exactly the one declared item (`E0432` unresolved `infamous_application::EffectParam`,
  workspace-wide nothing else). Tests written first (`tests/clap_params.rs`, `tests/clap_state.rs`
  verbatim from the task file, including the `#[ignore]`d `regenerate_the_reference_state`);
  red step (Step 2) failed on the declared `EffectParam` alone — the task file's prediction is
  stale in one direction (it lists `EffectState`/`EffectKind::clap`/`PluginId` as future reds, but
  Task 11 already delivered them), and its test-body reds (`ClapEffectResolver`/`CreateRequest`/
  `CreatedEffect`/`EffectResolver`, `EffectSlot.state`) stay unobservable while the lib is red
  (same "lib aborts the build first" pattern as Tasks 6–14). After Step 3 (`mod control;` +
  `clap/control.rs` verbatim, including the deliberately-never-cleared `pending` map — review
  finding **P2**, fixed in Task 19 as the task file specifies) the repo's red is exactly the
  declared `EffectParam`, now in `control.rs` as well. Because resolution errors abort before
  type-checking, the clack API usage and the fixture were additionally verified in a throwaway
  copy under `/tmp/opencode` (scratch `EffectParam` stub in the COPY's application root, none of
  it touching the repo): the engine lib compiles fully there, its 106 lib tests stay green, and
  the only integration-test errors are the declared Task-16/17 items (`EffectSlot.state`, the four
  resolver names); copy clippy shows only dead-code warnings, as the task file predicts. **The
  fixture** `tests/fixtures/compressor-state-0.11.0.bin` (183 bytes, as the task file says) was
  produced by a scratch in-crate harness in that copy that drives the real compressor through the
  real `ClapControl`/`ClapEffect` exactly as `make_reference_state` will (threshold −40 dB =
  normalised ⅓, wet 80 %, makeup 6 dB = 0.25, one 64-frame settle block, `save_state`); it
  contains nice-plug's length-prefixed JSON state (`version "0.11.0"`, six params, defaults
  attack 10.0 ms / ratio 2.0 / release 100.0 ms) and a scratch round-trip test confirmed it loads
  back with exactly the texts `the_state_saved_by_an_earlier_release_still_loads` asserts
  (`-40.0 dB`, `80 %`, `6.0 dB`). The generator test itself cannot run before Tasks 16+17 (it
  needs `EffectParam`, `EffectSlot.state` and the resolver), so the fixture is generated-by-
  equivalent now and the ignored test will confirm/reproduce it from Task 17 on. Step-5 gate per
  the task file: `cargo fmt --all --check` and `cargo xtask arch-check` clean; engine clippy
  `-D warnings` red only on the declared `EffectParam`; the task file states the full
  `mise run rs-check` goes green again in Task 17, so it was NOT run as a gate this task (same
  handling as Tasks 13/14). `unsafe` still confined to `clap/entry.rs` (grep over
  `crates plugins apps xtask` finds real `unsafe` only there; `process_scanner.rs` mentions the
  word in a comment). No deviations in the task file's code; the P2 "Known follow-up" paragraph
  was already present in the task file, so nothing was added.
- 2026-10-17 — Task 16 done at `d193a4b`: baseline re-verified first — the inherited workspace red
  is exactly the declared item (`E0432` unresolved `infamous_application::EffectParam` in
  `clap/control.rs:10` and `effect_control.rs:11`, workspace-wide nothing else). Tests written
  first (`plugin_catalog_tests` appended verbatim); red step (Step 2) failed for the predicted
  reason — `FakePluginCatalog`/`CatalogCall`-side and `PluginStatus`/`PluginInfo`/`LocateError`
  (plus `PluginId`, which the prediction did not name but which is part of the same unwidened
  import) unresolved in `application`; `domain` passed unchanged (13 tests). Implementation
  verbatim: `EffectSlot.state` (`Option<EffectState>`, fifth field; the task file's struct snippet
  also refreshes the `params` doc to "of a built-in effect", applied as written), `EffectParam` +
  `LoadedEffect` + the four `AudioEngine` methods in `engine_ports.rs`, widened re-export in
  `lib.rs`, `FakeEngine`'s three new fields/builders/methods + `EngineCall::SetEffectParam`, and
  `FakePluginCatalog`/`CatalogCall`. Green after implementation: 49 application tests (46 + 3 new)
  and 13 domain tests. EffectSlot sweep: the compiler listed **15** `E0063` literals (chain, core,
  engine ×3, live, registry, live_changes_tests, render ×6, voice); the `graph.rs` helper was
  fixed per Step 3, and one more literal (`benches/stress.rs`) is invisible to the repo compiler
  because the lib's declared E0046 aborts downstream targets — enumerated in a throwaway copy
  under `/tmp/opencode` with a scratch `NativeEngine` stub (copy-only, nothing of it committed),
  where it was the **only** additional error; the four `clap_{effect,params,state,realtime}.rs`
  test files already carry `state` in their literals (written with the field in Tasks 14/15).
  Total literals given `state: None`: **17**. After the sweep the repo's red is exactly the
  declared Task-17 item — `NativeEngine` missing `effect_params`/`set_effect_param`/`effect_state`
  /`loaded_effects` (`E0046`) — and the copy proves nothing else remains behind it (only the
  four resolver `E0432`s, Task 17's). Step-5 gate per the task file: scoped clippy `-D warnings`
  (domain+application) clean, `fmt --all --check` and `cargo xtask arch-check` clean; the task
  file states the full `mise run rs-check` goes green again in Task 17, so it was NOT run as a
  gate (same handling as Tasks 13/14/15). Deviations: none in the given code; one ordering note —
  the task file's Step-3 instruction puts the catalog fake "before the `plugin_catalog_tests`
  module of Step 1", which required inserting it between the existing `tests` module and the
  Step-1 module at the end of `fakes.rs`.
- 2026-10-17 — Task 17 done at `8d26798`: baseline re-verified first — the inherited workspace red
  is exactly the declared item (`E0046` `NativeEngine` missing `effect_params`/`set_effect_param`/
  `effect_state`/`loaded_effects` at `engine.rs:559`, workspace-wide nothing else; the four
  `clap_{effect,params,state,realtime}.rs` `E0432`s stay unobservable behind the red lib, same
  "lib aborts the build first" pattern as Tasks 6–16). Tests written first; red step failed for
  the predicted reasons (domain `E0599` `GraphSpec::slots` missing; engine lib `E0046` carried
  over plus `E0405`/`E0422`/`E0425`/`E0433` on `EffectResolver`/`CreateRequest`/`CreatedEffect`/
  `ControlSink`/`PassThrough`/`PlaceholderControl` in the new test modules — the
  `build_collecting`/`build_live_with_controls`/`ClapEffectResolver` reds never surfaced as such
  because the call sites that would name them were themselves already red). Implementation
  verbatim from the task file: `GraphSpec::slots`, the registry's `CreateRequest`/
  `CreatedEffect`/`EffectResolver`/`register_resolver`/`resolvers` + new `create` (builders win
  over resolvers, catch-all `""` prefix supported), `CompileContext.controls` +
  `ControlSink`, `ChainRuntime::build` demoted to a `#[cfg(test)]` wrapper around
  `build_collecting` (latency summed from `AudioEffect::latency()`, D8 — no new plumbing),
  `build_live`/`build_live_with_controls`, engine `controls: HashMap<SlotId, SlotControls>` +
  `graveyard: Vec<SlotControls>` as the **last** fields of `Running` with the drop-order comment,
  `controls_of`, the graveyard sweep `running.graveyard.retain(SlotControls::in_use)` in `poll`,
  the graveyard dance in `apply_diff`, the four `AudioEngine` methods, `lib.rs` re-exports, and
  `clap/{factory,placeholder}.rs` (D4: every load failure becomes `PassThrough` +
  `PlaceholderControl` keeping `slot.state` verbatim; the un-rate-limited `tracing::warn!` in
  `factory::placeholder` written as specified and left as review finding **P11** for Task 19).
  Verified while wiring: clack 0.2 shares `PluginInstanceInner` via `Arc` between the control and
  the audio processor, so whichever half drops last performs deactivate+destroy — the engine's
  graveyard/field-order discipline guarantees that half is a main-thread control. Ripple of the
  `create` signature + `CompileContext` field, all 9 files: `registry.rs`, `chain.rs`,
  `compile.rs`, `live.rs`, `engine.rs`, `render.rs` (the Task-0 sixth caller — included),
  `core.rs` (two test literals), `tests/support/mod.rs`. Green after implementation: engine crate
  **142** tests + 2 ignored (lib 112 = 106 + 3 registry + 1 chain + 2 placeholder;
  `clap_engine` 4; `clap_lifecycle` 3; the two `assert_no_alloc` real-time tests in
  `clap_realtime.rs` and core.rs's `process_block_never_allocates` now **execute and pass** —
  they could not run while the lib was red), domain **14** (+1 `slots` test); workspace
  `cargo test --workspace` exit 0. Gates: clippy `-D warnings` exit 0 (forced a full re-lint of
  the touched crates), `cargo fmt --all --check` exit 0, `cargo xtask arch-check` ok,
  `cargo deny check` exit 0 (only the pre-existing duplicate warnings), and **`mise run rs-check`
  GREEN, exit 0** (43 green test-result blocks, 395 passing tests) — the workspace red Task 13
  left behind is gone. `grep -rn unsafe` over `crates plugins apps xtask` still returns only
  `clap/entry.rs` (doc comment, allow attribute, the single `unsafe { PluginEntry::load }`).
  Plan defects/ambiguities: (1) the Files list omits `clap/mod.rs`, yet `factory.rs` addresses
  `super::control`/`super::effect`/etc. and `lib.rs` re-exports `clap::ClapEffectResolver`, so
  `mod factory;`, `mod placeholder;` (Step 1 already needed the latter for the test-only file) and
  `pub use factory::ClapEffectResolver;` had to be added there — the only non-snippet change;
  (2) the two pre-existing registry tests needed the new `channels` argument (the task says "let
  the compiler list the call sites" — there were exactly 4, all inside `registry.rs`'s own tests);
  (3) the live.rs test rig's `CompileContext` literal also needed `controls` (covered by the
  task's "the compiler lists them" instruction). No other deviations; the given code was used
  verbatim.
- 2026-10-17 — Task 18 done at `89fd621`: baseline re-verified first — the first `mise run rs-check`
  run hit a **pre-existing flaky** test (`live_changes_tests::
  set_loop_within_a_pending_swap_updates_its_region`, "drift 1999", none of my files); it passes in
  isolation and the second full run was green (exit 0, 402 tests / 43 blocks), so no inherited red.
  Tests written first; red step (Step 2) failed for the predicted reasons — `E0599` on
  `ListPlugins`/`RescanPlugins`/`InstallPlugin`/`UninstallPlugin`/`SetPluginEnabled` and
  `CommandTarget::Plugins`, `E0432` unresolved `crate::PluginHandler`, CLI `E0599` `TopLevel::Plugin`
  — with three prediction deviations: (1) the router arity error is the **reverse** of what the task
  file says (`this function takes 2 arguments but 3 were supplied`, not "3 … but 2", because at red
  time `RouterHandler::new` still takes 2 while the appended test passes 3); (2) `no method
  to_command found` never appeared (suppressed behind the unresolved `TopLevel::Plugin` match); (3)
  `plugin_handler.rs`'s own red was unobservable — Step 1 creates the file but Step 3 declares
  `mod plugin_handler;`, so it is not compiled at red time (plus an undeclared error: `PluginId`
  unresolved in the CLI tests until Step 3's import). Implementation verbatim except four fixes:
  the plan's `plugin_handler.rs` snippet imports `PluginId` it never names (dropped — the
  unused-import warning would fail `-D warnings`); `PluginCommand::to_command(self)` trips
  `clippy::wrong_self_convention` (non-Copy `to_*` by value; changed to `&self` + `id.clone()`); the
  given `run()` snippet uses `Path::to_path_buf`/`Path::new` while Step 3's import list never adds
  `Path` (import extended to `use std::path::{Path, PathBuf}`); and `cargo fmt --all` reformatted
  five spots of the given code (import order, two `var_os` chains, two assertions). **One real
  defect found by the tests:** the given `run()` opens `FolderCatalog` on *every* invocation and
  `CatalogState::save` renamed a fixed `plugins-state.json.tmp`, so concurrent CLI processes stole
  each other's temp file — `apps/cli/tests/cli.rs` failed 1–2 tests per run with `cannot save the
  plugin state: No such file or directory (os error 2)` (proven: sequential `--test-threads=1` 6/6
  pass; 120 concurrent `logs settings` runs → 34 failures, 31 with exactly that error). Fixed at the
  root in `crates/adapters/plugins/src/state.rs` (temp name gains `std::process::id()`), outside
  this task's Files list — reported; after the fix 0/120 concurrent failures. Latent sibling left
  alone but reported: `FolderCatalog::write_installed_manifest` has the same fixed
  `manifest.json.tmp` pattern. Green after implementation: application **55** (49 + 6 new), CLI
  **17** (9 bin + 6 `cli` + 2 doc), plugins adapter **38** (22 lib + 15 + 1 live). Gates: clippy
  `-D warnings` exit 0, `fmt --all --check` exit 0, `xtask arch-check` ok (accepts `apps/*` →
  `infamous-adapter-plugins`, as the task file says), and **`mise run rs-check` GREEN, exit 0**
  (43 blocks, **409** tests = 402 + 7). MCP constraint verified by grep: `command.rs`/`event.rs`
  import only `infamous_domain`, `infamous_units` and application-internal types — no
  `infamous_adapter_*` anywhere in the payloads. CLI smoke: `plugin list`/`scan` exit 0;
  `plugin install|enable|… com.example.a` → `error: PluginCatalog failed: unknown plugin
  com.example.a`, exit 1 (existing reporting path). `git add` extended beyond the task file's
  `crates/application apps/cli` with `crates/adapters/plugins/src/state.rs` and `Cargo.lock` (the
  lock gained the `infamous-cli` → `infamous-adapter-plugins` edge) so the commit contains the race
  fix and stays consistent.
- 2026-10-17 — Task 19 done at `a256e70`: baseline first — `mise run rs-check` exit 0, 43 blocks,
  **409** tests. Tests written first; red verified per finding, twice where the API shape forced
  it: at Step 2 the task's predicted compile reds appeared exactly (`EngineEvent` missing the
  three variants, `AudioEffect` missing `flush_params`), and after adding only the three variants
  the five new `clap_engine` tests went **red at runtime** (P1 ×3: no drain; H-1 ×2: no flush, no
  lost-device decline — exactly the task's "the two H-1 tests still fail until 3f" note), while
  P2 (`left: 0.8, right: 0.800000011920929` — the host's optimistic value masking the plugin's
  `f32`), P9 (both `should_panic` tests silent-failing: truncation and channel no-op), P10-b
  (`the caller was not told the copies may disagree: copy rejected 99 at 0.5`) and P11 (`left: 2,
  right: 1` — the second compile warned inside the window) were runtime-red from the start.
  Implementation per 3a–3f; green afterwards: engine lib 120, `clap_effect` 8, `clap_engine` 9
  (incl. both H-1), `clap_lifecycle` 3, `clap_params` 7, `clap_realtime` 4 — the new
  `flushing_changes_while_not_processing_never_allocates` **executes** (Review Focus 3) — and
  application 55; gates clippy `-D warnings` exit 0, `fmt --all --check` exit 0, `arch-check` ok,
  **`mise run rs-check` GREEN, exit 0, 43 blocks, 421 tests** (409 + 12 new). Plan defects and
  deviations, all reported: (1) **wrong crate in Step 1** — no `EngineEvent` exists in
  `crates/application` (the enum lives in the adapter's `engine.rs` and 3a pushes into it), so the
  three variants went there and `engine_ports.rs` is untouched; (2) **P1's given test bodies name
  the wrong plugin** — state-dirty, restart and failure knobs exist only on the fixture
  (`Emit`/`Latency`/`Fail`; nice-plug never calls CLAP `mark_dirty`), so all three use a fixture
  graph, and the helpers the bodies reference were written (`plugin_engine`, `param_id`,
  `fixture_marks_its_state_dirty`, `wait_until_failures_are_reported` — the latter two need the
  backend the bodies omit: a `FakeBackend` never runs a callback unless a test drives it);
  `compressor_engine` was written in `clap_params.rs` where P2's body puts it; (3) **the P1
  rebuild machinery had to go beyond the given snippet**, which builds with a temporary
  `ControlSink` (the new controls would be dropped and `running.controls` would keep answering a
  replaced instance — its own restart test would pass only by reading that zombie), builds once
  per *restarted slot* (twice for two slots of one chain), carries no state and never recomputes
  the PDC; wrote `rebuild_restarted` instead: one build per chain, the current state of **every**
  plugin slot of the rebuilt chains saved from the live controls into a spec clone, a real
  `ControlSink` swapped in with the old controls pushed to the graveyard (drop-order contract),
  `latencies` updated and the PDC recomputed (rebuilt chain `set_pdc`, `SetPdc` for every other
  stem whose compensation moved), a message-ring capacity check before anything is handed over,
  and `PluginRestarted` reported only for slots whose chain actually rebuilt; (4) **a rebuild
  loop the new test exposed** — a restored plugin re-announces its latency from `activate`,
  arming `restart` on the instance the rebuild just created, so every poll rebuilt again (test
  red: the "next poll is quiet" assertion); fixed in `factory::start` by clearing `flags.restart`
  after activation + the host's own latency read — safe because `start` has just read the latency
  itself; (5) **`Running::seen_plugin_failures`/`last_plugin_warn` were not added** — the task's
  own snippet never reads them (edge-trigger comes from `ClapControl`'s delta counters,
  rate-limiting from the existing `warn_now`/`last_warn`) and never-read fields fail `-D
  warnings`; (6) **P11's literal snippet suppresses the first warning** (it seeds the map with a
  *second* `Instant::now()` read, making `duration_since` just short of the interval — the new
  test caught it), seeded with the single `now - PLACEHOLDER_WARN_INTERVAL` instead, and the
  denied `.expect("poisoned")` replaced by the repo's `unwrap_or_else(PoisonError::into_inner)`;
  (7) **P9's literal snippet still truncates in release** (`.min(MAX_FRAMES)` processes 4096 of a
  larger block, contradicting its own "safe early return" prose) — dropped the `.min()`, kept
  `debug_assert!` (never a plain `assert!`) plus a release-side early return, and added the two
  contract tests in `tests/clap_effect.rs` the task file lacks (both red first); (8) **P2's given
  body cannot pass** — the compressor's CLAP range is normalised 0..1, so `-12.0` clamps to 0.0,
  there is no fixture dB quantisation, and no backend drives the queue; rewrote it as: set the
  normalised value of -12.0 dB (0.8, not `f32`-representable), drive blocks, poll, assert the
  plugin's own `f32` round-trip; (9) **P10's given test is unsatisfiable for its own
  implementation** — its primary (`Counting`) accepts every id, so validation never rejects and
  the second copy holding `moved` is always reached; split into the task-named test with a
  rejecting primary (green before *and* after — the old loop was already primary-first, so this
  one could **not** be made red; reported honestly) and a new test that is red-first on the
  missing "copies may disagree" message; (10) **P10's literal snippet** double-applies to the
  primary (validate call + apply loop — breaks Task 13's existing `sets == 2` assertion) and
  doesn't borrow-check (`self.copies.len()` inside `iter_mut()`); written as
  validate-once-on-primary then apply to the remaining copies, `total` computed before the loop;
  (11) **H-1's `take_changes(&mut self)`** collides with `run`'s borrow of the processor and its
  pop-then-check loop regresses M-1's capacity-before-pop ordering — kept `drain`'s ordering and
  made the helper take the three fields like `drain`; (12) `ControlEvent::DroppedChanges` (from
  `3d65580`) is missing from the task's match — armed with a `tracing::warn!` inside the drain
  (unreachable in production: `set_param` validates ids); (13) the P11 unit test lives in
  `src/clap/factory.rs` and the P9 tests in `tests/clap_effect.rs` (the task file specifies no
  test for either finding). One flake observed once under full-suite load:
  `live::tests::a_starved_reader_is_exactly_one_underrun` — passes in isolation ×3 and in every
  later full run; pre-existing timing flake, none of this task's files. Commit command and
  message exactly as the task file gives them (no `--no-verify`; commitizen + gitleaks ran).
- 2026-10-17 — Task 20 done at `6a3953a`: `cargo xtask package-plugins [--profile <name>]
  [--out <dir>]` added — `xtask/src/package.rs` (private mirror of `manifest.rs`: `MANIFEST_FILE`,
  `SCHEMA = 1`, `Manifest`/`ManifestEntry`, `sha256_hex`/`file_sha256`/`copy_bundle`/
  `write_manifest`/`build_libraries` over cargo's `--message-format=json` stream, `FIRST_PARTY` =
  compressor + fixture) plus the `main.rs` arm, `package_options()` and `run_package_plugins()`;
  `manifest.rs`'s module doc now names the real command (replaced the stale `cargo xtask bundle`
  paragraph, keeping the title line). Tests written first: red (Step 2) — `cargo test -p xtask`
  failed to compile exactly as predicted (`E0425`/`E0422` on `MANIFEST_FILE`/`write_manifest`/
  `copy_bundle`/`ManifestEntry`/`Manifest`/`SCHEMA`), and `real_helper` failed on
  `assert!(status.success())` after xtask printed its usage and exited 2 (the existing test stayed
  green) — **but only after one plan fix**: the given round-trip snippet calls `.scan(...)` while
  the file's imports lack `BundleScanner`, so the file first failed to compile (`E0599 … trait
  BundleScanner … not in scope`) and the predicted runtime red was unreachable; added
  `BundleScanner` to the `infamous_adapter_plugins` import list. Green (Step 4):
  `cargo test -p xtask` 14 (12 arch + 2 new), `real_helper` 2/2 — the round trip proves the
  SHA-256 `xtask` writes is the hash `Manifest::read` + `verify` + `install`'s re-hash recompute,
  then the real helper loads the installed copy and reports the recorded id/version; a manual
  `package-plugins --out /tmp/opencode/t20-out` run cross-checked against `sha256sum` matches
  entry for entry. Deviations: (1) the `BundleScanner` import above (plan defect); (2) Step 3's
  "replace the first three doc lines" of `manifest.rs` would duplicate the sentence tail (lines
  4–5 are its continuation) — replaced the actual stale paragraph instead; (3) `cargo fmt --all`
  reflowed six spots of the given snippets (three struct literals incl. one in the Step-1 test,
  `sha256_hex`'s chain, the `command.args([...])` array, `real_helper`'s `.scan().unwrap()`
  chain) — `fmt --all --check` then clean; (4) `git add` extended with `Cargo.lock` (the `xtask`
  entry gained `serde`/`sha2`/`tempfile` edges — `sha2` was **not** an xtask dependency before,
  only `serde_json`, so the task file's dependency adds were needed); the ticked task file goes in
  this ledger commit, per instruction. Gates before the feature commit: clippy `-D warnings`
  exit 0, `fmt --all --check` exit 0, `cargo xtask arch-check` ok, and **`mise run rs-check`
  GREEN, exit 0** (43 blocks, **433** tests = 430 + 2 xtask + 1 round trip). Output:
  `<out>/infamous-compressor.clap`, `<out>/infamous-test-fixture.clap`, `<out>/manifest.json`;
  default `--out` is the folder cargo built into (`target/<profile>`).
- 2026-10-17 — Task 21 done at `efaaffc`: **the plan is complete.** Baseline re-verified first
  (`mise run rs-check` exit 0, 43 blocks / 433 tests). `mise.toml` gained the pinned tool and
  the `plugin-validate` task, `.github/workflows/ci.yml` the `plugin-validate` job (after
  `rust`, before `rust-deny`). **Tool-install deviation (the task file's premise was wrong):**
  `clap-validator` is *not* published on crates.io — the `cargo:` crates.io backend 404s for
  it, so the task file's "fall back to its crates.io version" is impossible. The GitHub
  releases were tried first: the deprecated `ubi` backend cannot match the asset names, and the
  `github:` backend "succeeds" while installing nothing usable — the 0.4.1 ubuntu asset is a
  zip that only wraps `clap-validator-0.3.2-127-g152b982-ubuntu-22.04.tar.gz` (which holds the
  binary), and mise extracts one level, leaving the nested tarball unexpanded. Final pinned
  entry: `"cargo:free-audio/clap-validator" = { version = "tag:0.4.1", crate = "clap-validator",
  install_env = { CARGO_NET_GIT_FETCH_WITH_CLI = "true" } }` — `cargo install --git` from the
  reference repo's tag (commit `152b9823`, the release commit) through mise, so local and CI run
  `clap-validator 0.4.1` by construction; `CARGO_NET_GIT_FETCH_WITH_CLI` is needed because
  cargo's libgit2 fails against a `!command` git credential helper ("no authentication methods
  succeeded") while the git CLI clone works (verified). **CLI-shape deviation:** 0.4.1 has no
  positional suite arguments (`plugin-impl`/`params`/`state` do not exist); `validate` takes
  paths plus `--include`/`--exclude` regexes over two suites (Plugin Library 7 + Plugin 37 =
  44 tests), and Task 20's real paths are `target/release/infamous-{compressor,test-fixture}.clap`
  (the task file's `target/bundled/` + `infamous-plugin-fixture.clap` were corrected in the
  task file per its own instruction). **Real validator runs (Step 3, not assumed):**
  compressor — 44 run, **34 passed / 0 failed / 10 skipped** (all ten skipped *by the validator*
  for optional extensions this plan does not implement: 3 preset-discovery factory, 2 f64
  audio, 3 input note-ports, 1 audio-ports-activation, 1 configurable-audio-ports); fixture —
  44 run, 28 passed / 5 failed / 1 crashed, every one traced to Task 8's deliberate knobs:
  `fail` returns `CLAP_PROCESS_ERROR` (param-fuzz-basic dies at permutation 9,
  param-fuzz-sample-accurate likewise; param-fuzz-bounds then crashes on the validator's own
  bug — bounds reuses basic's diagnostic file, its message: "This is a bug in the validator"),
  and the `latency` knob's process-time announcement queues nice-plug's `LatencyChanged`
  main-thread task, which drains after `deactivate` and makes nice-plug call
  `clap_host_latency::changed` outside `activate` — rightly rejected by the validator per
  CLAP's `[main-thread & being-activated]` (param-set-events, param-set-no-cookies,
  param-fuzz-modulation). The validator's PRNG is fixed-seed (`0x1337_6767`), so the results
  are deterministic (each run reproduced the same sets). Resolution: those **six tests are
  dropped for the fixture bundle only** (`--exclude '^param-fuzz-'` and
  `'^param-set-(events|no-cookies)$'`); fixing them instead would mean redesigning the
  fixture's Task-8 announcement contract and re-validating Task 19's restart machinery — the
  direct violator is nice-plug's (ISC, upstream) out-of-activate `changed()` call, not the
  shipped compressor. **The two deliberate decisions:** (a) `fetch-depth: 0` is **not** needed
  for this job and the shallow default is kept with a YAML comment — `package-plugins` runs
  plain `cargo build -p infamous-plugin-compressor -p infamous-plugin-fixture` (no
  `--all-targets`), the sole git-tag consumer is the test target
  `crates/dsp/tests/golden_compressor.rs` which `cargo build` never compiles, the workspace has
  no `build.rs`, and none of the 19 build-script-bearing packages in the 97-package
  plugin/xtask dependency closure touches git (checked via `cargo metadata`); `clap-validator`
  only loads the packaged bundles. (b) Packaging runs **once**, inside the `mise` task — the
  task file's YAML "Package the first-party plugins" step was dropped per that step's own
  instruction ("let the `mise` task own it"). CI `install_args: rust` kept as the neighbouring
  jobs use; `mise run` installs the remaining configured tools itself before running the task
  (verified with a scratch `MISE_DATA_DIR`). Gates before the feature commit:
  `mise run plugin-validate` green (exit 0; compressor 34/0/10, fixture 28/0/10 of 38),
  `mise run rs-check` **GREEN, exit 0** (43 blocks, **433** tests, unchanged), workflow YAML
  `yaml.safe_load` → `ok`. Feature commit exactly as the task file gives it (commitizen +
  gitleaks ran, no `--no-verify`).
- 2026-10-18 — Superseded by [`../2026-10-18-compressor-db-knee.md`](../2026-10-18-compressor-db-knee.md):
  the bit-identical v0.11.0 curve and its golden fixtures (Tasks 2 and 3 above) were replaced by a
  dB-domain soft knee. Kept as the historical record of how the port was verified.
- 2026-10-18 — Erratum (conformance review M16; follow-ups plan Task 23). (a) The Task 20 row and the
  2026-10-17 Task 20/21 entries say `package-plugins` packages the compressor **and the test fixture** by
  default and that the output folder holds both. Since `d8c72bf` the default packages the shippable set
  only; the fixture needs `--include-test-fixtures`, which the `plugin-validate` mise task passes. (b) The
  Task 21 entry's six dropped fixture tests are `param-fuzz-basic` and `param-fuzz-sample-accurate`
  (fail knob), `param-set-events`, `param-set-no-cookies` and `param-fuzz-modulation` (latency knob), and
  `param-fuzz-bounds` (crashes the validator itself); `mise.toml`'s comment is corrected to match.
  (c) The fixes after Task 21 ("final review": Fix 1–3, L-1…L-6) and the earlier per-task review fixes
  (M1…M6 in code comments — not the numbering of the conformance review) are recorded only in commit
  messages and code comments, not in a separate document (conformance review M16).
