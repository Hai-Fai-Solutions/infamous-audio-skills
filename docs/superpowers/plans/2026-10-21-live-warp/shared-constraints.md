# Live Warp (sub-project 6b) — Shared Constraints

Read this file once, then your single task file. If it is not enough, STOP and report that.

**Spec:** [`../../specs/2026-10-21-live-warp-design.md`](../../specs/2026-10-21-live-warp-design.md)
(decisions L1–L12). The spec is the authority for *what*; the task file for *how*. Where a task
file and the real code disagree, **the task file is wrong**: fix it in the same commit and say so.

**API inventory:** [`api-inventory.md`](api-inventory.md), written by Task 0 — the real names of
sub-projects 5 and 6a, the stretcher libraries' APIs and versions, the C++ toolchain, the
`splinefit` and `lowess` APIs and licences. Tasks 1–8, 15–20 refer to it.

## Global Constraints

- Everything of sub-project 5's and 6a's "Global Constraints" applies (Rust 1.99, edition 2024,
  workspace lints, layer rules, `thiserror`/`anyhow`, main-thread rule, test-first, one
  Conventional Commit per task, never `--no-verify`, never push, `mise run rs-check` green).
- **New crates and their layer:** `crates/beat-smoothing` is pure and depends on **no crate of
  ours** (like `units`); `application` and `mir` may use it. `crates/adapters/stretch` is an
  adapter: it implements the `StretcherFactory` port of `application` and never uses another
  adapter; the engine receives the factory at the composition root. `cargo xtask arch-check` must
  learn both crates (Task 3 and Task 15 add them to its tables).
- **Real time (this sub-project touches the audio thread):** the warp stage's `process` path must
  not allocate, lock, block or log. Stretchers, maps and buffers are built on the control thread,
  sent in a message, and retired through the existing `Retirer`. Every audio-thread test runs under
  `assert_no_alloc`. A stretcher error silences that block and bumps a health counter; nothing else.
- **Neutral settings bypass the warp** (L9): speed 1, steady off, transpose 0 → bit-identical output
  to sub-project 5, no latency. A test pins it (Task 17).
- **One map, one position** (L8): every voice gets the same source-frame count per block from the
  core; no voice decides its own consumption.
- **Listening settings** (L2): never an undo step, never dirty; saved with the next save/autosave
  and on close.
- **Dependencies** (Task 0 verifies licences; `cargo deny check` must pass):
  `splinefit` (MIT OR Apache-2.0, pinned `=` exact), `lowess` (licence checked in Task 0; if not
  permissive, Task 6 writes Cleveland's LOWESS itself), `ssstretch` (the safe wrapper of Signalsmith
  Stretch, MIT, over `cxx`), `bungee-rs` (MPL-2.0 unmodified — allowed by overview D11; needs C++17
  and CMake). `unsafe_code` stays forbidden in our crates: all FFI lives inside those wrappers.
- **Build tools:** a C++17 compiler and CMake are now required to build the workspace; CI images
  and `mise.toml` gain them (Task 15/16).
- **Theme:** no literal colours outside the token files.
- **Where plan and code differ the plan is wrong** (provenance: written from the **plans** of
  sub-projects 5 and 6a, neither executed, and `feat/app-shell` at `7068374`; nothing compiled).

## Review Focus

1. **Stems drift apart under a changing map** (a speed glide while two stems play; a re-plan
   mid-song) → never: the core hands every voice the same source count. Tests: Task 17
   `two_stems_stay_aligned_while_the_map_changes`, `a_new_plan_keeps_the_source_position`.
2. **Neutral settings must sound exactly like before** (no latency, no colouring) → bypass. Test:
   Task 17 `neutral_settings_are_bit_identical`.
3. **Seeks, loops and region jumps while stretched** → no gap, no click, the right source
   position; the displayed playhead accounts for latency. Tests: Task 17
   `a_seek_while_stretched_starts_on_time`, `a_loop_wraps_without_a_gap_while_stretched`,
   `the_playhead_is_compensated_for_latency`.
4. **A slip in the beats bends the steady tempo** → robust methods ignore it; the spline matches
   v0.11.0. Tests: Tasks 5–8 `a_slip_does_not_bend_the_curve`, Task 4 `the_spline_matches_v0_11_0`.
5. **Extreme combinations** (50 % speed + a target 30 % away + −12 st, a 3-hour grid) → rates
   clamped, a note, no NaN, no overflow, planning stays fast. Tests: Task 12
   `extreme_settings_are_clamped_and_noted`, `a_long_grid_plans_quickly`; Task 9
   `time_map_integrals_never_overflow`.
6. **Bungee missing or failing at runtime** → Signalsmith for the session, a status, playback goes
   on. Test: Task 19 `a_failing_stretcher_kind_falls_back`.
7. **"As heard" exports that do not match what was heard** (length, suffix, settings) → the same
   map, pitch and kind offline; the suffix lists only active settings. Tests: Task 14
   `the_suffix_names_only_active_settings`, Task 18 `an_as_heard_export_has_the_planned_length`.

## File Structure

```
crates/beat-smoothing/{Cargo.toml,src/{lib,calibrate,every_beat,moving_line,spline,whittaker,lowess,savgol,kalman}.rs,tests/*}   (Tasks 2–8)
crates/domain/src/{practice,transport}.rs project.rs lib.rs                       PracticeSettings, WarpMap   (Tasks 9, 10)
crates/adapters/storage/src/{format,convert}.rs                                   format 4                    (Task 11)
crates/application/src/{warp_plan,stretch_ports}.rs session/{practice,export}.rs  plan, commands, port, exports, verify (Tasks 12–15)
crates/adapters/stretch/{Cargo.toml,src/*,tests/*}                                 Signalsmith, Bungee         (Tasks 15, 16)
crates/adapters/engine/src/{warp,core,live,render}.rs                              warp stage, offline warp    (Tasks 17, 18)
apps/desktop/src/{bootstrap,export,editor}.rs model/practice.rs ui/{transport,warp_panel,…}.rs   wiring and UI (Tasks 18–20)
docs/superpowers/spikes/2026-10-21-stretcher-listening.md                          the spike's verdict         (Task 1)
```

**Hot spots:** **A** = `crates/application/src/{command,event,error,fakes,lib}.rs`, `session/mod.rs`;
**E** = `crates/adapters/engine/src/{live,core,lib}.rs`; **B** = `crates/beat-smoothing/src/lib.rs`;
**D** = the desktop hot spots of sub-project 5.
