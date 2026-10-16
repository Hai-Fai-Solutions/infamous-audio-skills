# Sub-project 2 (plugin SDK + compressor + CLAP host) — implementation review

**Sub-project:** 2 — Plugin SDK + compressor + CLAP host
**Spec:** none yet — it was the first deliverable of the stopped agent, and was never written
**Plan:** none yet — it was the second deliverable, and was never written
**Reviewed:** the *recovered prototype* under
`/home/chris/develop/hai-fa-solutions/_recovered/subproject-2-plugin-sdk-2026-10-16/work`,
a mirror of `design/rust-rewrite` at `7b11d6e`, on 2026-10-16
**Method:** recovery of the stopped planner's transcripts and scratchpad, then a manual review of
its 81-file diff against the repo. No plan existed to review, so this document doubles as the
review of the prototype and the gap list for the spec and plan that still have to be written.

## Provenance — read this first

At 2026-10-16 11:57 a Claude sub-agent (`af29a15d59b0e01dd`, sonnet, background) was asked to
*write the spec and the implementation plan* for sub-project 2, with the explicit constraint
**"Documentation only: do not write product code."** At 12:36 it was killed by Claude's five-hour
usage limit (`apiError: usage_limit_reached`, "You've hit your session limit · resets 4:10pm").
Its sibling, planning sub-project 3, died four seconds later.

In its 39 minutes and 164 tool calls it wrote **no document at all**. Instead it prototyped the
whole sub-project in a copy of the repository. The three deliverables — spec, plan directory,
`docs(plan):` commit — are **0 of 3** present: `git status` is clean, `docs/superpowers/` has
nothing for sub-project 2, and `~/.claude/file-history/` holds no `docs/superpowers/*` snapshot.

Everything it produced lived under `/tmp/claude-1000/…/scratchpad/`, and **`/tmp` is tmpfs**. The
artifacts were copied to disk before they could be lost:

- `work/` — the prototype, all gates green
- `snaps/00`…`snaps/21` — 22 snapshots, each a green tree after one slice; consecutive diffs
  reconstruct the 21-step task sequence the agent never wrote down
- `final/`, `probe/`, `snap.sh`

Transcripts:
`~/.claude/projects/-home-chris-develop-hai-fa-solutions-infamous-audio-skills/`
`a10c5d7b-135d-4293-b00a-feb349d20013/subagents/agent-af29a15d59b0e01dd.jsonl`.

Sub-project 3's leftover build (`scratchpad/kit`, 3.6 GB) is **still in tmpfs** and is not covered
by this recovery.

## Verdict

The prototype is better than its provenance suggests: 51 new and 30 modified files, **81 in
total**, 389 tests, and every automated gate green. The architecture is sound, and the hard parts
— real-time safety, the plugin main-thread contract, crash-isolated scanning, latency
compensation — are solved correctly.

But it is **not shippable as sub-project 2**. It has no spec, no plan, no commit, and no review
surface other than this document. Four of the brief's requirements are entirely absent (plugin
commands and CLI, `clap-validator` in CI, `.clap` packaging, and every design decision record),
one change silently disables `rust/audiofx` CI coverage, and the plugin notification path is
written but never wired into the engine.

## What was verified clean

Re-run on the recovered `work/` tree, 2026-10-16:

```
cargo check --workspace --all-targets    ok
cargo test --workspace                   ok   389 tests, 0 failed, no #[ignore]
cargo clippy --workspace --all-targets --all-features -- -D warnings   ok
cargo fmt --all --check                  ok
cargo xtask arch-check                   ok
cargo deny check                         ok   advisories, bans, licenses, sources
mise run rs-check                        ok   exit 0
```

No `TODO`, `FIXME`, `todo!`, `unimplemented!` or `dbg!` anywhere in the new code.

Design points that are right and should survive into the spec unchanged:

- **Two halves per plugin.** `ClapEffect` runs on the audio thread with preallocated buffers and
  an `rtrb` queue; `ClapControl` is `!Send` and stays on the plugin's main thread. An
  `alive: Arc<()>` / `Weak<()>` handshake plus the `graveyard` in `engine.rs` guarantee the
  `PluginAudioProcessor` is deactivated before the `PluginInstance` is destroyed, and both happen
  on the main thread.
- **Crash-isolated scanning.** `infamous-plugin-scan` (a `#[bin]`) plus `ProcessScanner` with a
  10 s timeout and a dedicated pipe-draining thread, so a bundle that crashes or hangs while
  loading cannot take the app down.
- **Latency end to end.** `PluginLatency` → `AudioEffect::latency()` →
  `chain.set_pdc(longest - chain.latency())` → `core.latency()` → export alignment.
  `HostLatency::changed` raises the restart flag.
- **Honest golden fixtures.** `capture_compressor_v0_11_0.sh` exports `rust/audiofx` from tag
  `v0.11.0` with `git archive` and runs a capture example against it — the reference comes from
  the v0.11.0 code, not from the new implementation.
- **Layer rules extended.** A `PluginSdk` layer between `dsp` and `plugins`, with three tests
  asserting that adapters, application and `dsp` may *not* depend on the SDK — the host reaches
  plugins only through CLAP.
- **Catalog semantics.** Linux (XDG data dirs plus `~/.clap`) and macOS
  (`~/Library/Audio/Plug-Ins/CLAP`, `/Library/Audio/Plug-Ins/CLAP`) scan paths, first-party
  versus third-party with an experimental gate, install / uninstall / enable / rescan, and a
  pass-through placeholder that keeps the slot's saved state when a plugin cannot load.

Line numbers below come from the reviewer and may have drifted; re-find the symbol before editing.

## Findings

| ID | Severity | Where | Brief item | Summary |
|----|----------|-------|------------|---------|
| P1 | High | `effect_control.rs:102` | Phase D | `ControlEvent` never consumed by the engine |
| P2 | High | `clap/control.rs:31` | Phase D | `pending` masks what the plugin reports |
| P3 | High | `application/command.rs` | Phase E | Catalog port has no commands and no CLI |
| P4 | High | `.github/workflows/ci.yml` | Phase F | No `clap-validator`, no plugin CI job |
| P5 | Medium | `plugins/compressor` | Phase F | No `.clap` packaging, no manifest writer |
| P6 | Medium | `ci.yml`, `mise.toml` | Task 0 | `rust/audiofx` dropped from CI, still present |
| P7 | Medium | — | deliverable 1 | `nice-plug` decision never recorded |
| P8 | Medium | `clap/control.rs:21` | deliverable 1 | Main-thread contract implicit and unstated |
| P9 | Low | `clap/effect.rs:118` | Phase D | Blocks above `MAX_FRAMES` silently truncated |
| P10 | Low | `effect_control.rs:92` | Phase D | `set_param` can leave copies inconsistent |
| P11 | Low | `clap/factory.rs:120` | Phase E | Placeholder warning not rate-limited |

### P1 — plugin notifications are never drained

`SlotControls::poll` exists and collects `ControlEvent::RestartRequested`, `StateChanged` and
`ProcessFailed`, but no production code calls it; the only callers are the module's own test and
`effect_control.rs:198`.

*Failure:* a plugin that raises `request_restart` because its latency changed is never rebuilt, so
the chain keeps compensating for the old value and the PDC goes permanently wrong. A state change
made from the plugin's own editor is never persisted, so it is lost on the next save. Repeated
`process` failures — which `ClapEffect` already counts into `Flags.failures` — never reach
`EngineHealth` or an `EngineEvent`, so a silently passing-through plugin is invisible to the user
and to diagnostics.

### P2 — `pending` masks the plugin's real value

`ClapControl::pending` records every value handed to the ring buffer, and `describe()` prefers it
over `params.get_value()`. Entries are never removed.

*Failure:* after one `set_param`, the host reports its own optimistic value for that parameter
forever. A value changed by the plugin's own editor, by a plugin-side preset load, or by
`state_dirty` is never shown. For a stepped parameter the divergence is worse: `set_param`
clamps to `min`/`max` but not to the plugin's step grid, so `pending` can hold `0.5` while the
plugin stores `0.0`.

### P3 — the catalog cannot be reached

`PluginCatalog`, `PluginLocator`, `PluginStatus` and their fakes are defined and exported from
`crates/application`, but `Command`, `RouterHandler` and `Application` have no plugin variants,
and `apps/cli` has no plugin subcommand.

*Failure:* install, uninstall, enable, disable and rescan are reachable only from tests. The
brief's Phase E ("engine integration + commands + CLI") is unfinished, and the commands were
meant to be shaped for the later MCP interface.

### P4 — `clap-validator` and plugin CI are missing

The brief requires "clap-validator in CI". There is no dependency on it, no invocation, and no CI
job that builds the plugin `cdylib`s or loads them. The hosted-plugin tests exercise only the two
fixtures this repo builds itself, so conformance with the CLAP spec is unchecked.

### P5 — plugins are built but never packaged

`plugins/compressor` produces `crate-type = ["cdylib", "rlib"]`, but nothing renames or copies it
to `infamous-compressor.clap`, and although `crates/adapters/plugins/src/manifest.rs` reads and
hash-verifies a first-party manifest, nothing writes one. First-party verification therefore has
no input.

### P6 — `rust/audiofx` is now untested

The `cargo test --manifest-path rust/audiofx/Cargo.toml` step was removed from both
`.github/workflows/ci.yml` and `mise.toml` (`rs-check`), and `rust/*/target/` was removed from
`.gitignore` — but `rust/audiofx` still exists in the repository. The compressor port in
`crates/dsp/src/compressor` is good, yet the crate the golden fixtures were captured from no
longer runs in CI. Sub-project 2 is the sub-project that is supposed to absorb it; either finish
that or restore the test line.

### P7 — the framework decision is unwritten

Overview decision D5 leaves the plugin framework to sub-project 2. The prototype chooses
`nice-plug 0.4` over `nih-plug` (MIT/Apache, no GPL and no MPL) and adds
`clack-host`/`clack-extensions` 0.2. This is exactly the kind of decision the spec exists to
record, and it is currently recoverable only by reading `Cargo.toml`. The crash-isolation stance,
the experimental third-party setting and the "one effect interface for built-in and hosted
effects" contract are undocumented in the same way.

### P8 — the main-thread contract is implicit

`ClapControl` is deliberately `!Send` and its doc comment says the instance belongs to its
creating thread. CLAP requires all lifecycle calls on the process main thread, so the whole design
holds only if the application owns `NativeEngine` on that thread. Nothing states this in
`ARCHITECTURE.md`, nothing documents it at the composition root, and no test would catch a
violation. Sub-project 4 (app shell) needs this as an explicit constraint.

### P9 — blocks above `MAX_FRAMES` are truncated

`ClapEffect::process` takes `frames = min(len, MAX_FRAMES)` and hands only that many frames to the
plugin. The engine guarantees 4096 today, so this is latent; the contract should be an assertion
rather than silent truncation.

### P10 — copies can diverge

`SlotControls::set_param` applies the change to each copy with `?`. If copy 1 succeeds and copy 2
fails, the slot's copies hold different values, and the caller gets an error while half the copies
moved.

### P11 — repeated warning for a missing plugin

`factory::placeholder` logs `tracing::warn!` each time a graph containing an unloadable plugin is
compiled. Sub-project 1 established rate-limited warnings for exactly this case.

## Fix tasks

> **For agentic workers:** use superpowers:subagent-driven-development. Steps use checkbox
> syntax. Follow `docs/superpowers/plans/2026-10-15-audio-engine/shared-constraints.md`. Each task
> is test first: write the failing test, watch it fail, fix, watch it pass, run `mise run
> rs-check`, commit. Work in the recovered tree, not in `/tmp`: copy
> `_recovered/subproject-2-plugin-sdk-2026-10-16/work` somewhere durable first, or the work dies
> with the next reboot.

Test names are suggestions; keep them in the style of the neighbouring modules
(`crates/adapters/engine/tests/clap_*.rs`).

### Task G1: Drain plugin control events (P1)
**Files:** modify `crates/adapters/engine/src/engine.rs`; tests in `tests/clap_engine.rs`.
- [ ] Failing tests: `a_plugin_that_requests_a_restart_is_rebuilt_with_its_state`,
      `a_process_failure_reaches_engine_health`, `a_state_change_from_the_plugin_is_reported`.
- [ ] Call `SlotControls::poll` from `NativeEngine::poll` for every slot; map `RestartRequested`
      to a rebuild of that slot carrying its state over, `StateChanged` to `EngineEvent`, and
      `ProcessFailed` to a counter plus a rate-limited warning.
- [ ] Commit `fix(engine): act on plugin control events instead of dropping them`.

### Task G2: Expire `pending` parameter values (P2)
**Files:** modify `crates/adapters/engine/src/clap/control.rs`; tests in `tests/clap_params.rs`.
- [ ] Failing tests: `a_value_set_by_the_plugin_replaces_the_pending_one`,
      `a_stepped_parameter_reports_the_plugins_own_value`.
- [ ] Drop a `pending` entry once the audio thread has consumed it (or on `state_dirty`), so
      `describe` falls back to `params.get_value`. Clamp to the plugin's step grid if
      `IS_STEPPED` is set.
- [ ] Commit `fix(engine): stop masking plugin parameter values with stale pending values`.

### Task G3: Plugin commands and CLI (P3)
**Files:** modify `crates/application/src/command.rs`, `router.rs`, a new `plugin_handler.rs`,
`apps/cli/src/main.rs`; fakes already exist.
- [ ] Add `ListPlugins`, `RescanPlugins`, `InstallPlugin`, `UninstallPlugin`,
      `SetPluginEnabled` commands and route them to `PluginCatalog`.
- [ ] Add matching `infamous-audio plugin list|scan|install|uninstall|enable|disable`
      subcommands.
- [ ] Keep the command shapes MCP-friendly (ids and plain data across the boundary).
- [ ] Commit `feat(application): add plugin catalog commands and CLI subcommands`.

### Task G4: `clap-validator` in CI (P4)
**Files:** modify `.github/workflows/ci.yml`, `mise.toml`, `plugins/compressor/Cargo.toml`.
- [ ] Add a CI job that builds the compressor and fixture as `.clap` bundles and runs
      `clap-validator` against both (`plugin-impl`, `params`, `state`).
- [ ] Add the same as a `mise` task so it runs locally with `rs-check`.
- [ ] Commit `test(plugins): validate the bundled plugins with clap-validator in CI`.

### Task G5: Package the first-party plugins (P5)
**Files:** new `xtask` command, plus a manifest writer in `crates/adapters/plugins`.
- [ ] An `xtask package-plugins` command that copies each `cdylib` to
      `target/release/infamous-compressor.clap` and writes the first-party manifest with a
      BLAKE3 hash, which `manifest.rs` already verifies.
- [ ] Test: the catalog installs the packaged plugin, verifies its hash and loads it.
- [ ] Commit `feat(plugins): package first-party plugins as verified .clap bundles`.

### Task G6: Decide the fate of `rust/audiofx` (P6)
**Files:** `rust/audiofx/**`, `.github/workflows/ci.yml`, `mise.toml`, `.gitignore`.
- [ ] Confirm `crates/dsp/src/compressor` and `crates/mir/src/preset_suggestion.rs` cover
      `rust/audiofx`'s behaviour (the golden tests already cover the compressor).
- [ ] Delete `rust/audiofx` and keep it out of CI, or restore the CI step and the `.gitignore`
      entry. Do not leave it in the middle.
- [ ] Commit `chore(plugins): retire rust/audiofx now that its behaviour lives in crates/dsp`.

### Task G7: Record the framework decision (P7)
**Files:** new `docs/superpowers/specs/<date>-plugin-sdk-design.md`.
- [ ] Write the spec: `nice-plug` over `nih-plug` with the licence reasoning (overview D5), the
      `plugin-sdk` crate boundary and its layer rules, the compressor plugin, the CLAP host, the
      shared `AudioEffect` contract, packaging, testing and the diagnostics fields.
- [ ] Include a "Decisions needing the user" section for anything genuinely open.
- [ ] Commit `docs(spec): add the plugin SDK and CLAP host design`.

### Task G8: State the main-thread constraint (P8)
**Files:** `ARCHITECTURE.md`, the spec from G7, `crates/adapters/engine/src/clap/mod.rs`.
- [ ] Document that `NativeEngine` must be owned by the process main thread because CLAP plugin
      instances belong to it, and that sub-project 4 must not move it to a worker.
- [ ] Commit `docs(architecture): state the CLAP main-thread requirement`.

### Task G9: Assert the block and channel contracts (P9)
**Files:** modify `crates/adapters/engine/src/clap/effect.rs`; test in `tests/clap_realtime.rs`.
- [ ] Failing test: a block longer than `MAX_FRAMES` panics in debug rather than truncating; a
      channel-count mismatch is rejected with a typed path, not a silent return.
- [ ] Commit `fix(engine): assert the block-size and channel contract of hosted plugins`.

### Task G10: Keep slot copies consistent (P10)
**Files:** modify `crates/adapters/engine/src/effect_control.rs`; tests in the same module.
- [ ] Failing test: when one copy fails, the others are not left changed (best-effort rollback,
      or apply to all and report the first failure after).
- [ ] Commit `fix(engine): apply parameter changes to every copy or to none`.

### Task G11: Rate-limit the placeholder warning (P11)
**Files:** modify `crates/adapters/engine/src/clap/factory.rs`.
- [ ] Reuse the sub-project 1 rate-limited warning helper; test that a second compile for the
      same plugin does not log again within the window.
- [ ] Commit `fix(engine): rate-limit the warning for an unavailable plugin`.

### Task G12: Turn the snapshots into the plan
**Files:** new `docs/superpowers/plans/<date>-plugin-sdk/` (`README.md`,
`shared-constraints.md`, `task-*.md`).
- [ ] Derive the task sequence from `diff snaps/NN snaps/NN+1`: 21 slices covering arch rules,
      the DSP port, golden fixtures, presets, workspace and CI, the SDK crate, the compressor
      plugin, the test fixture, scanning and entry loading, engine integration, the catalog, the
      crash-isolated scanner, `effect_control`, the CLAP control/effect/host, port layout,
      parameters, state, lifecycle and real-time tests, and the placeholder.
- [ ] Fold G1–G11 into those tasks or append them as a final phase; nothing may be a placeholder.
- [ ] Add the "Starting the work" section with a harness-agnostic orchestrator prompt and a
      progress ledger, as the brief requires.
- [ ] Commit `docs(plan): add the sub-project 2 plugin SDK implementation plan`.

## Open decisions for the user

1. **Adopt the prototype, or re-plan from scratch?** The prototype is verified and green; adopting
   it means the plan documents work already done rather than work still to do. The brief asked for
   the spec and plan *first*.
2. **`nice-plug` confirmed?** It is the choice the prototype made and the reason D5 is still open.
3. **Plugin UI in sub-project 3 or later?** The compressor plugin ships without a GUI; the brief
   defers it unless the overview says otherwise.
4. **Keep the 22 snapshots?** They are the only record of the task ordering. They cost 138 MB.
5. **Sub-project 3's leftover** (`scratchpad/kit`, 3.6 GB) is still in tmpfs. Recover it the same
   way, or let it go.

## Suggested order

G7 and G8 (the decisions, so the rest is not guessing) → G1 → G2 → G3 → G5 → G4 → G6 → G9 →
G10 → G11 → G12. G1, G2 and G10 all touch the control path and should not run in parallel.
