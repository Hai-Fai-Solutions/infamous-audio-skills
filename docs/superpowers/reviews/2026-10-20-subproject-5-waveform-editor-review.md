# Sub-project 5 (waveform editor) — review

**Date:** 2026-10-23 · **Branch:** `feat/waveform-editor` (this review ran on the task branch
`feat/waveform-editor-task-22`) · **Scope:** `design/rust-rewrite..feat/waveform-editor`,
scoped to the merge base `97626b9`
**Reviewers:** three fresh sub-agent reviewers spawned for this review (not the workers):
A correctness & data safety, B UI, C layering · **Plan:** `plans/2026-10-20-waveform-editor/` · **Spec:** `specs/2026-10-20-waveform-editor-design.md`

## How this review was run

- Three independent reviewers, each given only the branch diff
  (`git diff 97626b9`, 841 KB), `shared-constraints.md` and the spec — none of them wrote
  the code. Reviewer A attacked Review Focus 1–6 and 8 with scratch experiments in
  `/tmp/opencode` (truncated `.peaks`, symlinked `exports/`, hand-edited `project.json`,
  …); reviewer B ran the app on the live Wayland session and walked the Task 19–21
  checklists, screenshots in both themes; reviewer C ran `cargo xtask arch-check` and read
  the diff against the layer rules.
- **Honesty about interaction:** the environment has **no pointer-injection tool** (no
  xdotool/youdotool; `wtype` is keyboard-only and the window ignores injected keys), so
  no reviewer could manually click or drag the window. Everything a gesture would do is
  verified through the `gui-tests` harness suites and the headless walk instead; reviewer
  B's checklist says per item whether it was verified visually, by gui test, or not at
  all. The window itself (both themes, Editor tab default, lanes, ruler, regions,
  region strip) was verified **visually** with screenshots.
- The end-to-end walk `a_region_is_marked_looped_exported_and_survives_a_reopen`
  (`apps/desktop/tests/headless.rs`) drives import → peaks file in `cache/` →
  add/rename/move-in-one-gesture/loop a region → export ×4 repetitions (48 000 frames) →
  save/close/reopen through the real adapters. It passed at once; a deliberate one-line
  break of `FilePeakStore::peaks` (writing the peak file under another key) made it fail
  exactly at the `cache/<key>.peaks` assertion, and the revert made it pass again — the
  test really exercises the adapter.

## Divergence from `design/rust-rewrite`

This branch was cut from `design/rust-rewrite` at `97626b9`; the target branch has since
advanced to `419fb70` (sub-project 4's review follow-ups: read-only open keeps the lock,
import errors name the file, a settings section of the wrong type warns, the debug audio
path stays allocation-free, MCP answers broken lines — plus the sub-project 6a/6b specs
and plans, docs only). The review above is therefore scoped to the **merge base**, not to
the tip. Rebase cost: 16 non-docs files advanced; **two overlap** with this branch —
`apps/desktop/tests/headless.rs` (both sides append tests: trivial) and
`crates/adapters/storage/src/repository.rs` (both sides edit the repository: expect one
small conflict, resolve by keeping both behaviours). No conceptual conflict: none of the
follow-ups touch peaks, regions, the timeline or the editor.

## Findings

<filled in below>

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
| G9 | A `.wav.part` can be left behind when `finalize()` fails (round 7, pre-existing: `crates/adapters/audio-files/src/wav.rs` takes the writer before the rename, so the error path cannot remove it; `export_mix` is affected as much as region export) | predates this sub-project; needs the writer kept until the rename succeeds |
| G10 | A panel-level wheel fallback for unconsumed scrolls (round 12: the wheel works over the lanes area only, not literally "anywhere") | needs a target allow-list so a wheel over the region strip's controls never scrolls the timeline |
| G11 | Space plays with a modal screen open (round 13: `action_for` only consults `model.text_focus`, not `Signals.screen`, so the scrim swallows clicks but not chords) | needs a window-level guard (e.g. the Root's key arm asking `signals.screen == Screen::None`) plus a test through `rooted()` |

<reviewer follow-ups appended after the findings>
