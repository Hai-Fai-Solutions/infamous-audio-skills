# Sub-project 5 (waveform editor) — review

**Date:** 2026-10-23 · **Branch:** `feat/waveform-editor` (this review ran on the task branch
`feat/waveform-editor-task-22`) · **Scope:** `design/rust-rewrite..feat/waveform-editor`,
scoped to the merge base `97626b9`
**Reviewers:** three fresh sub-agent reviewers spawned for this review (not the workers):
A correctness & data safety, B UI, C layering · **Plan:** `plans/2026-10-20-waveform-editor/` · **Spec:** `specs/2026-10-20-waveform-editor-design.md`

## How this review was run

- Three independent reviewers were spawned on 2026-10-23 16:46 (their prompts are kept in
  `/tmp/opencode/reviewer-{a,b,c}-prompt.md`), each given only the branch diff
  (`git diff 97626b9`, 841 KB), `shared-constraints.md` and the spec — none of them wrote
  the code. **The server restart of 2026-10-23 (~17:05) interrupted all three before any
  delivered a report**; their transcripts survive in `/tmp/opencode/reviewer-{a,b,c}.out`
  and each ends `reviewer-{a,b,c}-exit=1` on a dropped connection. The findings below were
  compiled from those transcripts by the session that resumed Task 22, and every open
  question a reviewer left was re-run by that session — each finding says who verified it.
  - **Reviewer A (correctness & data safety)** read the data-safety code end to end
    (domain regions, `FilePeakStore`, the peaks job, region commands, export, storage
    convert/format/repository, legacy regions) and prepared its damaged corpus in
    `/tmp/opencode/review-a/scratch`: a truncated `.peaks`, garbage magic, a
    self-consistent header lying about 4 billion frames, and `project.json` variants with
    end ≤ start, duplicate region ids, a counter below the ids and `u64::MAX` spans. It
    was cut off while chasing its one open lead — render-path overflow reachability — and
    never got a binary to run: the prebuilt `target/debug/infamous-audio-desktop` was a
    **no-gui build** (`error: … has no window`).
  - **Reviewer B (UI)** prepared a scratch project and the live niri Wayland session, but
    hit the same no-gui binary for every app run; its screenshot folder is empty. **No
    window was looked at during this review** — see "What was verified visually" below.
  - **Reviewer C (layering)** ran `cargo xtask arch-check` (its transcript records
    `arch-check: ok`) and the mechanical greps for domain types in ui-kit, I/O in
    application and audio-thread changes; it was interrupted before writing the report.
- **Honesty about interaction:** the environment has **no pointer-injection tool** (no
  xdotool/youdotool; `wtype` is keyboard-only and the window ignores injected keys —
  verified in Task 20), so neither the reviewers nor this session could manually click or
  drag the window. Everything a gesture would do rests on the `gui-tests` harness suites
  and the headless walk.
- **What was verified visually, and by whom:** the window walkthroughs are the recorded
  ones from the implementation rounds — Tasks 19, 20 and 21 each ran the app on the live
  Wayland/niri session with `--fake-audio`, took dark- and light-theme screenshots and
  wrote the observations into their task files (2026-10-22). This Task 22 pass re-ran the
  window once more on the live Wayland session: `--smoke-test` exited 0 with empty
  stderr, and one fresh dark-theme screenshot of the Fixture project shows the **Editor
  tab as the default**, the ruler's second labels, both regions ("Verse", "Chorus") with
  their labels in the region bar, and real waveforms in both lanes (`bass` continuous,
  `kick` transients) from the peaks cache.
- The end-to-end walk `a_region_is_marked_looped_exported_and_survives_a_reopen`
  (`apps/desktop/tests/headless.rs`) drives import → peaks file in `cache/` →
  add/rename/move-in-one-gesture/loop a region → export ×4 repetitions (48 000 frames) →
  save/close/reopen through the real adapters. The deliberate break of
  `FilePeakStore::peaks` was re-run by the resuming session: changing the one line that
  picks the peak path (`crates/adapters/audio-files/src/peaks.rs:185`) to write
  `broken-<key>.peaks` made the walk fail at exactly the `cache/<key>.peaks` assertion
  (`apps/desktop/tests/headless.rs:190`, `BREAK1_EXIT=101`), and reverting made
  `mise run desktop-headless` green again — the test really exercises the adapter.

## Divergence from `design/rust-rewrite`

This branch was cut from `design/rust-rewrite` at `97626b9`; the target branch has since
advanced to `419fb70` (sub-project 4's review follow-ups: read-only open keeps the lock,
import errors name the file, a settings section of the wrong type warns, the debug audio
path stays allocation-free, MCP answers broken lines — plus the sub-project 6a/6b specs
and plans, docs only). The review above is therefore scoped to the **merge base**, not to
the tip. Divergence, verified 2026-10-23: 67 files advanced on the target branch, of
which **16 are not docs**; **two overlap** with this branch —
`apps/desktop/tests/headless.rs` (both sides append tests) and
`crates/adapters/storage/src/repository.rs` (both sides edit the repository). A trial
merge (`git merge-tree --write-tree HEAD design/rust-rewrite`) is **conflict-free**, so a
rebase needs no manual conflict resolution — the two overlapping files merge cleanly and
the rebase should be a straight replay. No conceptual conflict: none of the follow-ups
touch peaks, regions, the timeline or the editor.

## Findings

No **blocking** finding was raised: the attack vectors that reached a verdict all came
back clean, each carried by a named test. The items below are what the three reviewers
and the re-verification pass produced; every one is either a verification result (note)
or deliberately deferred with the decision recorded (see the follow-up table).

### W-A1 · note · peaks loader · a damaged `.peaks` file is missing, never an error

- **Where:** `crates/adapters/audio-files/src/peaks.rs` (`decode_stored`, `load`).
- **Trigger (reviewer A's corpus):** a truncated file, garbage magic, a header lying
  about its length (self-consistent, claiming 4 billion frames), a self-consistent
  pyramid over the 64 MiB cap, a file written for another channel count.
- **What happens:** every variant is treated as *missing* and rebuilt in the background;
  never an error dialog, never a large allocation — each count is checked with checked
  arithmetic and held against the cap *before* anything is allocated
  (`peaks.rs:100-117`).
- **Verified by:** the resuming session (reviewer A was interrupted before its verdict),
  against the adapter's own tests: `a_truncated_file_is_missing`,
  `a_header_that_lies_about_its_length_is_missing`,
  `a_self_consistent_file_over_the_cap_is_missing`, `a_file_over_the_cap_is_missing`,
  `a_file_for_other_channels_is_rebuilt`, `a_damaged_file_is_rebuilt_on_the_next_request`.
- **Fix:** none needed.

### W-A2 · note · region export · huge spans and repetitions cannot overflow

- **Where:** `crates/application/src/session/export.rs:145-172`.
- **Trigger:** the overflow reachability reviewer A was chasing when interrupted — a
  hand-edited `project.json` region near `u64::MAX` frames exported with 16 repetitions
  (a `.peaks` file that big is refused by the loader, so the concern reaches the export
  path through project data, not through peaks).
- **What happens:** repetitions are validated `1..=MAX_REPETITIONS` (16) and the total
  length is computed with `saturating_add`/`saturating_mul`; in debug builds overflow
  checks are on workspace-wide. No panic, no wrap, no huge allocation.
- **Verified by:** the resuming session (code read; reviewer A's lead, resolved after
  the restart).
- **Fix:** none needed.

### W-A3 · note · storage · damaged regions and a symlinked `exports/` are refused

- **Where:** `crates/adapters/storage/src/convert.rs`, `crates/adapters/storage/src/repository.rs`.
- **Trigger (the rest of reviewer A's corpus):** a `project.json` whose region has
  end ≤ start, duplicate region ids, a `next_region_id` not above the ids, or `u64::MAX`
  spans; an `exports/` folder that is a symlink out of the project.
- **What happens:** each is a typed "damaged"/"refused" error that names the file or the
  path — not a panic, and nothing outside the folder is written.
- **Verified by:** the resuming session, against
  `damaged_regions_are_invalid_not_a_panic` (convert.rs:864),
  `damaged_content_is_invalid_not_a_panic` (convert.rs:552) and
  `an_exports_symlink_out_of_the_folder_is_refused` (repository.rs:1603).
- **Fix:** none needed.

### W-A4 · should fix · audio-files · a `.wav.part` can be left behind when `finalize()` fails

- **Where:** `crates/adapters/audio-files/src/wav.rs` (round 7, pre-existing).
- **Trigger:** a failing `finalize()` — the writer is already `take()`n, so the error
  path cannot drop it and cannot remove the `…wav.part` beside the target.
- **What happens:** an orphaned `.part` file stays in `exports/`. `export_mix` is
  affected exactly as much as region export; the bug predates this sub-project.
- **Fix:** keep the writer until the rename has succeeded, or remove the `.part` on the
  error path. **Deferred as follow-up G9** (needs its own fix and its own test).

### W-B1 · note · editor · the wheel scrolls the timeline area, not literally "anywhere"

- **Where:** `apps/desktop/src/editor.rs` (`LaneArea` is the only `MouseScroll` handler);
  spec §6's input table (round 12).
- **Trigger:** a wheel over the ruler, the region bar, the editor header or the blank
  space below a short lane list.
- **What happens:** nothing — only the lanes area consumes wheels. The spec's old
  "anywhere" rows were amended to "timeline area" in this pass (spec §6, with the
  reconciliation note), and README's guide says the wheel scrolls the timeline.
- **Fix/decision:** the implemented behaviour is the decision; a panel-level fallback is
  **follow-up G10** and needs a target allow-list so a wheel over the region strip's own
  controls never becomes a timeline scroll.

### W-B2 · should fix · shortcuts · Space plays with a modal screen open

- **Where:** `apps/desktop/src/shortcuts.rs:93` (`action_for` consults only
  `model.text_focus`); round 13.
- **Trigger:** any modal screen up (settings, the export dialog, a confirm panel) with
  no field focused; press Space.
- **What happens:** `WindowEvent::KeyDown` still reaches `action_for` → Play — the scrim
  swallows the shell's *clicks* but not its chords.
- **Fix/decision:** deferred by round 13's decision as **follow-up G11**: a window-level
  guard (the Root's key arm asking `signals.screen == Screen::None` before mapping a
  chord) plus a test through `rooted()`. Not done in this pass.

### W-C1 · note · layering · the branch respects the layer rules

- **Where:** the whole diff.
- **Trigger:** reviewer C's check — `cargo xtask arch-check` plus the mechanical greps
  (no domain type in ui-kit, no I/O in application, no audio-thread change).
- **What happens:** clean. Reviewer C's transcript records `arch-check: ok`, and the
  gate re-ran it green in this pass (`rs-check`, 2026-10-23, `arch-check: ok`).
- **Fix:** none needed.

### W-D1 · should fix · docs · task-19's Step 4 command skipped the gui-tests modules *(fixed)*

- **Where:** `docs/superpowers/plans/2026-10-20-waveform-editor/task-19-bottom-tabs.md:181`
  (round 11, Finding 4, recorded there for Task 22 to fix).
- **Trigger:** running the Step 4 command as written —
  `cargo test -p infamous-desktop --no-default-features` — skips `gui-tests`-gated
  modules, so the `ui/bottom.rs` and `ui/mixer.rs` gui tests never run.
- **What happens:** a green Step 4 that did not test the gated modules.
- **Fix:** done in this pass — Step 4 now says `cargo test -p infamous-desktop
  --all-features`, the same gate `mise run rs-check` uses (commit 774fd51).

### W-D2 · should fix · test harness · the CSS contract scanner read gated test modules *(fixed)*

- **Where:** `apps/desktop/tests/css_contract.rs:39` (round 11, Finding 5, recorded for
  Task 22 to fix).
- **Trigger:** a probe class inside a module gated `#[cfg(all(test, feature =
  "gui-tests"))]` — the stripper cut only at the literal `#[cfg(test)]`, so the gated
  module was still scanned and a future probe class there would spuriously demand a CSS
  rule.
- **What happens:** (would-have-been) a false "every class the views set has a rule"
  failure.
- **Fix:** done in this pass, test-first — `strip_test_code` now cuts at both gates and
  `the_scanner_cuts_test_code_behind_every_gate` pins the behaviour (commit 774fd51;
  `mise run rs-check` green with it).

## Follow-ups

Carried over from the spec (G1–G6) and from earlier review rounds (G7, G8), plus what this
review's reviewers added. **Existing entries are never deleted.**

| # | Follow-up | Why not now |
|---|---|---|
| G1 | Beat grid and snapping | sub-project 6 |
| G2 | Cue markers in exported WAVs | most useful with G1 |
| G3 | Sample-level zoom | reads decoded audio, not peaks |
| G4 | Region control over MCP | overview D9 |
| G5 | Vertical meter | nothing needs it yet (ui-kit D1) |
| G6 | Input-slot UI, polarity switch | rest of app-shell F7 |
| G7 | A splitter between the top and bottom areas | fixed 45 % in v1 (Task 19) |
| G8 | Hatched rendering past the end | Vizia CSS has no pattern fill; dimmed in v1 (Task 16) |
| G9 | A `.wav.part` can be left behind when `finalize()` fails (round 7, pre-existing: `crates/adapters/audio-files/src/wav.rs` takes the writer before the rename, so the error path cannot remove it; `export_mix` is affected as much as region export) | **Fixed** in the G9/G10/G11 follow-up: the error path now removes the `.part` file, pinned by `a_failed_publish_removes_the_part_file` |
| G10 | A panel-level wheel fallback for unconsumed scrolls (round 12: the wheel works over the lanes area only, not literally "anywhere") | **Fixed** in the G9/G10/G11 follow-up: `EditorPanel` catches bubbled wheels over the ruler/region bar/header/blank space and emits the same `EditorMsg::Wheel`; `RegionStrip` swallows its own unconsumed wheels so the region strip's controls never scroll the timeline; pinned by two harness tests |
| G11 | Space plays with a modal screen open (round 13: `action_for` only consults `model.text_focus`, not `Signals.screen`, so the scrim swallows clicks but not chords) | **Fixed** in the G9/G10/G11 follow-up: the Root's key arm now asks `signals.screen == Screen::None` before mapping any chord, and `chords_are_suspended_while_a_modal_screen_is_open` pins it |

The reviewers appended no follow-ups of their own — the restart interrupted them before
their reports — and the re-verification pass (findings W-A1…W-D2 above) added none: G9–G11
carry the open items, each with the decision recorded.
