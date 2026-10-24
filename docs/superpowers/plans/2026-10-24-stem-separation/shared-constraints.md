# Stem Separation (sub-project 8) — Shared Constraints

Read this file once, then your single task file. If it is not enough, STOP and report that.

**Spec:** [`../../specs/2026-10-24-stem-separation-design.md`](../../specs/2026-10-24-stem-separation-design.md)
(decisions S1–S11). The spec is the authority for *what*; the task file for *how*. Where a task file
and the real code disagree, **the task file is wrong**: fix it in the same commit and say so.

**API inventory:** [`api-inventory.md`](api-inventory.md), written by Task 0 — the real names of the
seams this plan borrows, the `demucs-core` API at its pinned commit, and the toolchain the machine
has. Tasks 2, 8, 10–16 refer to it.

## Global Constraints

- Everything of sub-project 5's "Global Constraints" applies: Rust 1.99, edition 2024, workspace
  lints, the layer rules, `thiserror` for library errors / `anyhow` at the edges, the main-thread
  rule, **test first**, one Conventional Commit per task, never `--no-verify`, never push,
  `mise run rs-check` green at the end of the task.
- **Layer rules.** `crates/application` owns both new ports and does **no I/O**. `crates/adapters/separation`
  implements them and may use `application` and external crates, never another adapter.
  `apps/separate` is a **binary**: it may use `application` (for `HELPER_PROTOCOL`,
  `MAX_SEPARATION_SECONDS`, `StemKind`) and external crates, and must not use our adapters or the
  desktop. The desktop constructs both adapters at the composition root (`bootstrap.rs`) — the one
  place where adapters meet.
- **`domain` is unchanged** (S7). A separated stem is an ordinary stem made by `Project::add_stem`.
- **The helper is not in `default-members`** (S9), and `rs-check`'s two `--workspace` commands carry
  `--exclude infamous-separate` (Task 2 changes `mise.toml` in the same commit that adds the crate):
  the everyday gate must never compile Burn or wgpu. The helper is built explicitly (`cargo build -p
  infamous-separate --release`) and checked by its own `mise run helper-check` (`--features cpu`).
- **No third-party download at runtime** (S3): the weights come from our own release URL, are
  sha256-verified, and are never fetched without `allow_model_download: true`. Never call
  `demucs-core`'s own `download` path.
- **Nothing is imported until all four stems are in hand** and their kinds are exactly
  `{drums, bass, vocals, other}` (S7/§3): a partial failure deletes what it imported.
- **One undo step** for the four stems; **one separation at a time** (S11); **600 s** cap
  (`MAX_SEPARATION_SECONDS`), enforced by the command and by the helper.
- **No `unsafe` in our crates.** The foreign code (`demucs-core`, Burn, wgpu) lives inside the helper
  binary and is used through safe APIs; `unsafe_code = "forbid"` stays as it is.
- **Staffing:** `crates/adapters/separation` joins `default-members`; `apps/separate` does not.
  `cargo xtask arch-check` needs **no** edit: a crate's layer comes from its folder (`xtask/src/
  arch.rs`). `deny.toml` gains `demucs-rs` under `allow-git` (Task 6) and the helper's licences must
  pass `cargo deny check` (Task 10/17).
- **Fixtures are generated, never committed**: a test writes its WAVs into a `tempfile::tempdir()`
  (a 30 s synthetic mix: two sines + filtered noise) and drops it with the test.
- **Docs touched:** `README.md` (the user section, Task 17), `ARCHITECTURE.md`'s crate tree and the
  stem-separation section (Tasks 6/10/17), `THIRD_PARTY.md`'s weights row (Task 1).
- **Test modules and the lints.** `unwrap_used`, `expect_used` and `panic` are denied workspace-wide;
  a unit test module starts with `#![allow(clippy::expect_used, clippy::panic,
  clippy::unwrap_used)]` (the house pattern, `process_scanner.rs:253`) and an integration test file
  with the same inner attribute. Production code never unwraps.
- **Where plan and code differ the plan is wrong** (provenance: written from the spec and
  `design/rust-rewrite` at `9388790`, nothing compiled).

## Review Focus

1. **The app survives a GPU crash** → the ML code is a child process; a `SIGSEGV` in the helper is a
   failed job with a message, and the app keeps playing. Tests: Task 9
   `a_crashing_helper_is_a_failed_job`, Task 13 `a_crashed_separation_leaves_the_project_intact`.
2. **Nothing half-imported** → all four or none, with the `audio/` files of a partial import
   discarded. Tests: Task 12 `a_short_result_is_refused_with_nothing_imported`,
   `a_full_project_discards_the_four_files`; Task 13 `a_failing_fourth_import_discards_the_three`.
3. **No silent download** → `allow_model_download: false` never touches the network; a corrupt cache
   is quarantined, never trusted. Tests: Task 7 `without_consent_nothing_is_downloaded`,
   `a_corrupt_file_is_quarantined_and_reported`; Task 13
   `the_command_refuses_a_second_separation`.
4. **One undo step, four stems, and the source untouched** → four `StemAdded`, one `ProjectChanged`,
   one `HistoryChanged`, no `StemUnavailable` for the source. Tests: Task 12
   `four_stems_are_one_undo_step`, `a_failed_separation_does_not_mark_the_source`.
5. **A frozen bar is impossible** → download, verify and warmup all reach `JobStatus`; the watchdog
   kills a really stuck helper. Tests: Task 4 `a_status_reaches_the_desktop`, Task 9
   `a_silent_helper_is_killed`, Task 15 `the_view_shows_the_phase`.
6. **The cap holds before the GPU burns an hour** → the command refuses an over-cap prepared stem and
   the helper re-checks the decoded length. Tests: Task 10 `an_over_cap_source_is_refused_before_decoding`,
   Task 13 `an_over_cap_stem_never_reaches_the_pool`.
7. **No 84 MB surprise** → the consent screen has the real size, URL and licence, and only its
   Download button can start a transfer. Tests: Task 16 `the_consent_screen_shows_the_model_facts`,
   `declining_sends_no_command`.

## File Structure

```
crates/application/src/separation_ports.rs                     ports, kinds, errors, messages   (Task 3)
crates/application/src/session/separation.rs                   the command, the job, apply      (Tasks 12, 13)
crates/application/src/session/{mod,lifecycle,import}.rs       wiring, cleanup, the finish arm  (Tasks 4, 5, 12–13)
crates/application/src/{job_ports,event,command,error,fakes}.rs the shared seams                 (Tasks 3–5, 12–13)
crates/application/src/lib.rs                                  re-exports                      (Tasks 3, 12)
crates/adapters/jobs/src/runner.rs                             the status channel              (Task 4)
crates/adapters/audio-files/src/importer.rs                    discard                         (Task 5)
crates/adapters/separation/{Cargo.toml,src/{lib,models,store,helper,protocol}.rs,tests/*}
                                                               the two adapters                (Tasks 6–9)
apps/separate/{Cargo.toml,src/{main,args,probe,protocol,separate,wav}.rs,tests/*}
                                                               the helper                      (Tasks 2, 10, 11)
apps/desktop/src/paths.rs                                      cache, models dir, helper path  (Task 14)
apps/desktop/src/{bootstrap,lib,options}.rs                    the composition root            (Task 14)
apps/desktop/src/model/{mod,project}.rs                        the view model                  (Task 15)
apps/desktop/src/{pump,flows}.rs                               seeding, the decision           (Task 15)
apps/desktop/src/{shortcuts}.rs, ui/{mod,state,mixer,separation_consent}.rs   the UI             (Task 16)
docs/superpowers/spikes/2026-10-24-{htdemucs-weights,demucs}.md weights manifest, spike report (Tasks 1, 2)
README.md, ARCHITECTURE.md                                     the user section, the crate tree (Task 17)
```

**Hot spots:** **A** = `crates/application/src/{command,event,error,fakes,lib}.rs`, `job_ports.rs`,
`session/{mod,import,lifecycle}.rs`; **D** = the desktop hot spots of sub-project 5
(`bootstrap.rs`, `paths.rs`, `model/mod.rs`, `ui/mod.rs`, `ui/state.rs`, `shortcuts.rs`).
Keep edits there small and land them last; the two new crates are conflict-free.

## Commands

| What | Command |
|---|---|
| Everything but the helper | `mise run rs-check` (excludes `infamous-separate`) |
| Application tests | `cargo test -p infamous-application` |
| Jobs tests | `cargo test -p infamous-adapter-jobs` |
| Audio-files tests | `cargo test -p infamous-adapter-audio-files` |
| Separation adapter | `cargo test -p infamous-adapter-separation` |
| Helper without weights | `cargo test -p infamous-separate` |
| Helper with the CPU backend | `cargo test -p infamous-separate --features cpu` (or `mise run helper-check`) |
| Layers | `cargo xtask arch-check` |
| Licences | `cargo deny check` |
| The helper build (not part of `rs-check`) | `cargo build -p infamous-separate --release` |
