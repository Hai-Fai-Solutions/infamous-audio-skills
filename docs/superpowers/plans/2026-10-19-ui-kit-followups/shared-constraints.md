# Shared constraints — ui-kit follow-ups

Read this first, then your task file. Anything here binds every task.

## Project facts

- Workspace root: `/home/chris/develop/hai-fa-solutions/infamous-audio-skills`. Crate under work:
  `crates/ui-kit` (package `infamous-ui-kit`); the gallery is `apps/gallery` (`infamous-gallery`).
- Layers: `src/{value,binding,input,model,theme}` are the **headless core** (no Vizia, no Skia); `src/gui` is
  behind feature `gui` (default). Views stay thin: all decisions that can be made without a window live in
  the headless layer and are unit-tested there. A task that adds logic to a view without a headless seam is
  wrong.
- `ui-kit` depends on nothing of ours (arch-check); `vizia_core` only (spec U6), never `vizia`. It never logs
  and never touches an audio thread (U14). Everything runs on the GUI thread.
- Gates: `cargo fmt --all --check`; `cargo clippy -p infamous-ui-kit --all-targets -- -D warnings`;
  `cargo test -p infamous-ui-kit`; `cargo test -p infamous-ui-kit --no-default-features` (headless — 96+6 tests
  at the start); `cargo xtask arch-check`; `cargo deny check`. The whole workspace: `mise run rs-check`
  (compiles Skia; slow; run it only when told to).
- Lints are workspace-wide: no `unwrap`/`expect`/`panic!`/`todo!`/indexing-panics in non-test code, no
  `unsafe`. Public items carry doc comments (`cargo doc -p infamous-ui-kit -D warnings` stays clean with and
  without `gui`).

## Working rules

- **Shared target dir.** Every Bash call starts with `cd <your worktree> && export
  CARGO_TARGET_DIR=/home/chris/develop/hai-fa-solutions/infamous-audio-skills-wt/target` (each call is a fresh
  shell). Never create a `target/` inside a worktree. The first gui build compiles Skia for minutes: use long
  timeouts or run in the background.
- **Test-first with an observed red step.** Write the test, run it, see it fail *for the reason the task
  states*, then implement. "Expected FAIL with …" in a task is a prediction from reading the code; if the
  failure differs, understand why before continuing and note it. A task that is green without a red step is
  not done (characterization tasks use the stated mutation check instead).
- **Mutation checks.** Copy the file to your scratchpad first, edit the real file, run the named test, see it
  fail, restore **from the copy** (`cp`), run it green again. Never restore with `git checkout` — it discards
  your other edits to that file. `git diff` must show only intended changes afterwards.
- **API changes compile everywhere.** If your task changes a public signature, you change every call site in
  the same commit (the compiler lists them), including doc examples and the gallery — *but only if your task
  lists the gallery*. A task that is not allowed to touch a file keeps its public signatures stable instead.
- **Harness changes belong to Task 1.** If a widget test needs a harness capability that does not exist, add a
  test-local helper in your own test module; if that is impossible, STOP and report.
- **Class names are an interface.** Views set CSS classes; `assets/themes/widgets.css` styles them. Task 8's
  cross-check test fails when they drift. Rename in both places in one commit or not at all.
- **No unrelated edits.** Do not reformat, rename or "tidy" outside the task. Findings you notice that the plan
  does not cover go into your one-line report, not into the diff.
- **Commits.** One commit per task, conventional-commit message as the task gives it (commitizen hook), body
  mentions the review ids closed and, for behavioural tasks, that the red step and any mutation check were
  observed. Update only the files the task lists plus its tests. If the plan file is wrong, fix it in the same
  commit and say so in your report.
- **Report** to the orchestrator: commit hash, one-line note, anything unexpected (a flake, a differing red
  output, a deviation). Do not write `LEDGER.md`.

## Verified facts the tasks rely on

Source-read means "read in the Vizia 0.4.0 registry source, not run"; Task 0 re-probes them with a test or a
reduced reproduction and records the answer in the ledger.

| # | Fact | Where |
|---|---|---|
| V1 | On a second `MouseDown` within `double_click_interval` (500 ms) at the same pixel, the event manager emits `MouseDoubleClick` and consumes the `MouseDown`; consumed events are skipped. `Press` is emitted from the mouse-up path. *(source-read)* | `vizia_core event_manager.rs:343–359, 113–116` |
| V2 | `cx.mouse().cursor_x/y` and `WindowEvent::MouseMove(x, y)` are physical pixels; `cx.scale_factor()` converts to logical. *(source-read)* | `vizia_winit application.rs:671–675` |
| V3 | `Context::modify_timer` loops `while let Some(next) = peek()` without popping when the head is another timer: a second running timer busy-loops. *(source-read)* | `vizia_core context/mod.rs:743–754` |
| V4 | Vizia handles F5 (CSS reload) in all builds, not only debug. *(source-read)* | `event_manager.rs:553` |
| V5 | Scroll events bubble unless consumed; inside a `ScrollView` with overflow the wheel scrolls the page. *(source-read)* | `scrollview.rs:416–437` |
| V6 | `Harness::send` uses `emit_to`: no capture, no hover, no cursor position, no bounds, no `internal_state_updates`. | `gui/testing.rs` |
| V7 | `ThemeId::class()` scopes each token file; `widgets.css` styles only `.ui-*` classes; the contract test strips comments with three copies of `strip_comments`. | `theme/mod.rs`, `tests/theme_contract.rs` |

## Review Focus

Failure modes the review found that the original plan's tests did not exercise. Each is pinned by a test in
the task that owns the code.

1. **Fast repeated click on a toggle** flips it twice (Task 11).
2. **A drag on a 2× display** moves the value by the same *logical* distance as on a 1× display (Task 9).
3. **Disabling a control mid-drag, losing the release, or never starting the sync timer** never leaves the
   host with an open gesture (Tasks 9, 10, 11).
4. **A binding that lags the widget** does not make the dial snap back and forth after release (Task 6).
5. **A binding that fails during a drag** produces one report per gesture, not one per mouse move (Task 5).
6. **NaN/inf from a pointer, scroll, range or ballistics constructor** never panics and never moves a value
   (Tasks 2, 9, 10, 12, 13).
7. **Starting a second timer** cannot hang the window (Task 7).
8. **A screen reader** can read range and operate dial, slider, toggle and selector (Tasks 14–16).
9. **A theme edit** that introduces a literal colour, renames a scope class or breaks a selector fails a test
   (Task 8).
