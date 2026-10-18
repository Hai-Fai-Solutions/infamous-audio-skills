# Plugin SDK + CLAP Host — Design (Sub-project 2)

**Status:** written after implementation (merge `8025568`), from the plan's decisions and the
[conformance review](../reviews/2026-10-18-subproject-2-plugin-sdk-conformance-review.md). It records
what was built and decided; it is not a proposal.
**Plan:** [`../plans/2026-10-16-plugin-sdk/`](../plans/2026-10-16-plugin-sdk/README.md) (constraints and
task detail live there).
**Parent:** [`2026-10-15-rust-architecture-overview-design.md`](2026-10-15-rust-architecture-overview-design.md)

## Goal

Turn the engine's `AudioEffect` seam into a plugin system. Our effects ship as first-party CLAP
plugins built on a small SDK; the engine hosts any CLAP plugin through `clack-host` with parameter
automation, state save/load and latency reporting into the PDC, and no allocation on the audio thread.

## Architecture

- `crates/plugin-sdk` (depends on `units`, `dsp` only) holds ids and parameter helpers shared by
  first-party plugins. It is **one-way**: only `plugins/*` and `apps/*` may depend on it; the host
  reaches plugins through CLAP alone (arch-tested).
- `plugins/compressor` and `plugins/test-fixture` are `cdylib`s exporting CLAP through `nice-plug`.
  The compressor DSP lives in `crates/dsp` and is level-compatible with v0.11.0's detector and presets; the gain curve is the standard dB-knee.
- The host lives in `crates/adapters/engine/src/clap/`: a main-thread half (`ClapControl`, `!Send`) and
  an audio-thread half (`ClapEffect`), linked by `Arc<()>`/`Weak<()>` plus the engine's graveyard.
  `unsafe` is confined to `clap/entry.rs` (library loading).
- Hosted plugins and built-in effects share `AudioEffect`, so chains, PDC, retirement and offline
  rendering are unchanged. A plugin that cannot load becomes a pass-through placeholder that keeps its
  saved state.
- `crates/adapters/plugins` owns the catalog: scan folders, SHA-256 manifests, install / enable /
  disable / uninstall, and a crash ledger. Scanning runs in the `infamous-plugin-scan` helper process
  with a 10 s timeout and a process-group kill.
- `application` gets the ports (`PluginCatalog`, `PluginLocator`, effect param/state API) and five
  plugin commands; the CLI exposes them.

## Decisions

D1–D8 are recorded in the plan's `shared-constraints.md` and stand: `nice-plug` + `clack-host`; plugins
never depend on `domain`; shared `AudioEffect`; placeholder on load failure; helper-process scanning;
third-party plugins behind an experimental setting; lock-free parameter queue applied at the next
block; the host owns latency and folds it into the PDC. Further decisions taken during execution:

| # | Decision |
|---|----------|
| D9 | Manifest hashing is **SHA-256**, not BLAKE3, matching the overview. |
| D10 | Parameter automation is **block-granular**: every change is injected at time 0 of the next block. The overview's "sample-accurate events" is relaxed until a feature needs it. |
| D11 | The manifest is **unsigned**. The hash guards against corruption and swapped files, not against an attacker with write access to the plugin folder. Signing is sub-project 10. |
| D12 | The **crash ledger** (`active` / `suspects` in the state file) marks a third-party plugin as a suspect if the process died while it was loaded. It fails closed. |
| D13 | **Plugins run in the app process.** Scanning is isolated; hosting is not. A crash in a plugin's `process` takes the app down. Out-of-process hosting is not planned. |
| D14 | Plugin GUIs are not hosted; parameters are driven through the app's own controls. |
| D15 | The compressor's soft knee is measured in **dB** (6 dB centred on the threshold, the standard curve). The ported v0.11.0 curve measured it in linear amplitude and never reached the set ratio; it was replaced outright on 2026-10-18 (plan `2026-10-18-compressor-db-knee`). The v0.11.0 golden fixtures were retired. Existing projects sound more compressed at the same settings; saved plugin state is unaffected. |
| D16 | `rust/audiofx` was deleted; its undo/redo history (`PluginHistory`) was not ported. |
| D17 | The `clap-validator` CI job runs against the compressor with the full suite and against the fixture with six tests excluded (the fixture violates CLAP's latency-changed rule on purpose, via `nice-plug`). |

## Threading rule

The plugin main thread is the process main thread. `NativeEngine` must be created, polled and dropped
there; the app shell must not move it to a worker (see `ARCHITECTURE.md`).

## Real-time rules

Nothing in `ClapEffect::process` allocates, locks, logs or does I/O. Parameter changes cross threads
through a 256-entry `rtrb` queue; a full queue is an error to the caller. Output events are counted by
a storage-free `OutputEventCounter`. A failing `process` passes the input through and increments a
failure counter. The tests cover the host wrapper only; the plugin's own `process` is checked by
`clap-validator`, not by the allocator test.

## Known gaps

Closed by the plan [`../plans/2026-10-18-plugin-sdk-followups/`](../plans/2026-10-18-plugin-sdk-followups/README.md)
(Tasks 0-23 merged on `fix/plugin-sdk-followups`, see its `LEDGER.md`; Task 24 is this record):
I1, I2, I3, I4, M1-M10, M12, M14-M17, P1, P5 and P6. M11 and P4 were closed earlier by the compressor
dB-knee plan. The per-finding outcome, including what could not be verified, is in the review's
"Follow-up status" table.

Accepted and documented rather than fixed:

- **M13**, three small layering leaks (the `clap:` prefix is now the single constant
  `CLAP_KIND_PREFIX`; `EffectParam` stays as it is; `PluginLocator::locate` still writes the ledger
  before the library loads, now failing closed with `LocateError::Unusable`). Pinned by tests, Task 21.
- **M5**'s parallelism is a constant of 4 (`SCAN_PARALLELISM`), not a setting.
- Shutdown run from `Drop` can wait up to the ledger lock patience (`LOCK_PATIENCE`).
- A `flags.flush` request that races the clear after a successful flush can be dropped (Task 6).
- The lease needs `flock` support; network-mounted home directories are out of scope.
- A clean CLI shutdown clears the `unverified` flag of the state file.

Residual by design: block-granular automation (D10), in-process hosting (D13), an unsigned manifest and
the TOCTOU window before `dlopen` (trust notes in `manifest.rs`), a parameter edit made within the last
audio block before a device loss (Task 1). (A restart that turns a plugin into a pass-through placeholder
was reported as a restart; since decision 8 / M3, in this commit, it is reported as `PluginRestartFailed`
and the placeholder chain keeps running.)

## Out of scope

Plugin GUIs, MIDI and note ports, `audio-port-config` beyond what the host registers (`audio-ports`,
`audio-ports-config`, `latency`, `params`, `state`), remote distribution and updates (sub-project 10),
presets beyond the compressor's built-ins, parameter undo/redo.

## Decisions needing the user

1. ~~**D13**~~ — **accepted 2026-10-18**: in-process hosting stays; out-of-process hosting is not scheduled.
   The `AudioEffect` seam leaves room to add it later.
2. ~~**D10**~~ — **accepted 2026-10-18**: block-granular automation. Revisit when automation lanes or
   tempo-synced effects arrive; the overview's "sample-accurate events" wording is to be relaxed.
3. ~~**D15** — keep the v0.11.0 compressor curve, or schedule a corrected versioned option?~~ — **decided: replace outright, 2026-10-18** (plan `2026-10-18-compressor-db-knee`).
