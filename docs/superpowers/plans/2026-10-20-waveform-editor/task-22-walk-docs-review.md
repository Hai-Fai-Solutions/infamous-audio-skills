# Task 22 — Headless walk, smoke test, docs and the sub-project 5 review

> Task 22 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
> Runs last, after every other task is `done` in the ledger and `mise run rs-check` plus
> `mise run desktop-headless` are green.
>
> **Depends on:** all other tasks · **Can run in parallel with:** none · **Shared files:** none

Four deliverables: one headless test that drives the whole feature through the real adapters, the
window smoke test opening the Editor tab, the documentation, and an independent review written into
a file whose name **and** header name sub-project 5 (project rule).

- **Review note (round 6):** spec §4 says "`PeakStore::load` returns `Arc<PeakPyramid>`", but the
  implemented port is named `peaks` and returns an owned `PeakPyramid` that the peaks job wraps in
  `Arc` (`crates/application/src/session/peaks.rs:39-41`). The UI still receives an
  `Arc<PeakPyramid>` in `Event::PeaksReady`, so the spec's intent — no locks and no copies
  downstream — holds; Task 22's spec reconciliation must correct that sentence.
- **Review note (round 7):** pre-existing known follow-up, out of round-7 scope:
  `crates/adapters/audio-files/src/wav.rs:77-96` leaves a `…wav.part` behind when `finalize()`
  (and with it the rename) fails, because the `writer` was already `take()`n and cannot be
  dropped/removed on the error path. `export_mix` is affected exactly as much as region export;
  it was not introduced this round and needs its own fix (keep the writer until the rename
  succeeded, or remove the `.part` on the error path).
- **Review note (round 11):** two findings for Task 22's walk of the docs:
  - **Finding 4:** `task-19-bottom-tabs.md:181` says Step 4 runs
    `cargo test -p infamous-desktop --no-default-features`, but that SKIPS the `gui-tests`-gated
    modules (the `ui/bottom.rs` and `ui/mixer.rs` gui tests only run under
    `--all-features`); only `cargo test --workspace --all-features` (the gate) runs them. The
    Step 4 text should say `--all-features`. *(Recorded rather than fixed in task-19: the fix
    belongs to Task 22's docs pass.)*
  - **Finding 5:** `css_contract`'s stripper (`apps/desktop/tests/css_contract.rs:39`) cuts at
    the literal `#[cfg(test)]`, so feature-gated test modules like
    `#[cfg(all(test, feature = "gui-tests"))]` in `bottom.rs` are still scanned. Harmless today
    (no `.class("…")` literals there), but a future probe class in a gated module would
    spuriously demand a CSS rule. The scanner fix belongs in Task 22.

**Files:**
- Modify: `apps/desktop/tests/headless.rs` (new test)
- Modify: `scripts/desktop-smoke.sh` (or the smoke test it runs) — the Editor tab is shown
- Modify: `ARCHITECTURE.md`, `README.md`
- Modify: `docs/superpowers/specs/2026-10-20-waveform-editor-design.md` (status → "implemented; see the review"; amend what the review changed)
- Create: `docs/superpowers/reviews/2026-10-20-subproject-5-waveform-editor-review.md`
- Possibly modify: any file a blocking finding touches (each in its own `fix(...)` commit)

- [x] **Step 1: Write the headless walk (it must fail before Tasks 1–21 — it cannot: write it, run it, and if it passes at once, break one line of `FilePeakStore::peaks` locally to see it fail, then revert)**

Add to `apps/desktop/tests/headless.rs` (it has `tone`, `runtime` and `until`):

```rust
#[test]
fn a_region_is_marked_looped_exported_and_survives_a_reopen() {
    use infamous_application::{RegionExportKind, RegionExportRequest};
    use infamous_domain::RegionId;
    use infamous_units::FrameCount;

    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("in")).unwrap();
    let wav = root.path().join("in/kick.wav");
    tone(&wav, 48_000, 48_000 * 2);
    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    rt.execute(Command::NewProject {
        name: ProjectName::new("Song").unwrap(),
        parent: parent.clone(),
        sample_rate: SampleRate(48_000),
    })
    .unwrap();
    rt.execute(Command::ImportStems(vec![wav])).unwrap();

    // The waveform arrives after the stem, from a peak file in cache/.
    let events = until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::PeaksReady { .. })));
    let key = events.iter().find_map(|e| match e {
        Event::PeaksReady { key, peaks } => {
            assert_eq!(peaks.frames(), 96_000);
            Some(key.clone())
        }
        _ => None,
    }).unwrap();
    let project_dir = parent.join("Song.infamous");
    assert!(project_dir.join(format!("cache/{}.peaks", key.0)).is_file());

    // A region, renamed, dragged in one gesture, looped.
    rt.execute(Command::AddRegion { start: FrameCount(12_000), end: FrameCount(24_000) }).unwrap();
    rt.execute(Command::RenameRegion { region: RegionId(1), name: "Hit".into() }).unwrap();
    rt.execute(Command::BeginGesture).unwrap();
    for start in [13_000, 14_000, 15_000] {
        rt.execute(Command::MoveRegion { region: RegionId(1), start: FrameCount(start) }).unwrap();
    }
    rt.execute(Command::EndGesture).unwrap();
    rt.execute(Command::SetLoop(Some(infamous_domain::LoopRegion::new(FrameCount(15_000), FrameCount(27_000)).unwrap()))).unwrap();

    // Export it four times as a mixdown: one file, four region lengths long.
    rt.execute(Command::ExportRegion(Box::new(RegionExportRequest {
        region: RegionId(1),
        kind: RegionExportKind::Mixdown,
        repetitions: 4,
        format: ExportFormat::Float32,
        mode: ExportMode::Peak,
        target_lufs: -23.0,
        ceiling_db: -1.0,
    })))
    .unwrap();
    let events = until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::RegionExported { .. })));
    let path = events.iter().find_map(|e| match e {
        Event::RegionExported { paths, .. } => Some(paths[0].clone()),
        _ => None,
    }).unwrap();
    assert!(path.starts_with(project_dir.join("exports")));
    assert_eq!(hound::WavReader::open(&path).unwrap().duration(), 48_000);

    // Save, close, reopen: the region is there and the waveform comes from the file.
    rt.execute(Command::SaveProject).unwrap();
    rt.execute(Command::CloseProject { discard_changes: false }).unwrap();
    let events = rt.execute(Command::OpenProject { path: project_dir.clone(), read_only: false }).unwrap();
    let project = events.iter().find_map(|e| match e {
        Event::ProjectOpened { project, .. } => Some(project.clone()),
        _ => None,
    }).unwrap();
    let region = &project.regions()[0];
    assert_eq!((region.name.as_str(), region.span.start()), ("Hit", FrameCount(15_000)));
    until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::PeaksReady { .. })));
    rt.shutdown();
}
```

Run: `cargo test -p infamous-desktop --no-default-features --test headless a_region_is_marked`
Expected: PASS (and FAIL with the deliberate break described in the step title).

- [x] **Step 2: Smoke test**

Extend the smoke test of sub-project 4 (`scripts/desktop-smoke.sh` and what it starts) so the window
starts with the Editor tab visible (it is the default tab) and the run still exits cleanly on X11
and Wayland. Run `mise run desktop-smoke` (or the task name the script is registered under) and
paste the result line into your report.

- [x] **Step 3: Documentation**

`ARCHITECTURE.md` (keep its style):
1. The waveform pipeline: stem ready → peaks job → `PeakStore` → `cache/<key>.peaks` →
   `PeaksReady` → model keyed by `CacheKey` → `Waveform` view. Say why the key and not the stem id
   (undo).
2. Regions: project data that never reaches the engine; one undo step per drag; `CancelGesture`.
3. `ui-kit::timeline` (headless) vs `ui-kit::gui` timeline views; the rule that ui-kit takes frames
   and plain keys only.
4. The project folder: `cache/` now also holds `.peaks` files (derived, safe to delete);
   `exports/` receives region exports; `project.json` is format 2.

`README.md`: a **Waveforms and regions** section — the Editor tab, creating/moving/resizing a
region, Esc to cancel a drag, double-click to loop, the region strip, exporting a region (mixdown or
stems, repetitions), where the files go, renaming stems; and in **Importing old projects** that
regions come along when `beats.json` (or their saved times) are there. Verify every UI statement in
the running app.

- [x] **Step 4: The review**

Dispatch **fresh** reviewers (not the workers), each given only the branch diff against
`design/rust-rewrite`, `shared-constraints.md` and the spec:

1. *Correctness and data safety* — Review Focus 1–6, 8: find the named test, read it, try to break
   the behaviour by hand (truncate a `.peaks` file, put a symlink at `exports/`, hand-edit
   `project.json` regions, a 3-hour stem, a region past the end, cancel a stems export).
2. *UI* — run the app (`--fake-audio` and real audio), walk the manual checklists of Tasks 19–21,
   screenshots in both themes; Review Focus 7.
3. *Layering* — `cargo xtask arch-check` plus a read: no domain type in ui-kit, no I/O in
   application, no audio-thread change.

Write `docs/superpowers/reviews/2026-10-20-subproject-5-waveform-editor-review.md`:

```markdown
# Sub-project 5 (waveform editor) — review

**Date:** <today> · **Branch:** `feat/waveform-editor` · **Scope:** `design/rust-rewrite..feat/waveform-editor`
**Reviewers:** <who/what> · **Plan:** `plans/2026-10-20-waveform-editor/` · **Spec:** `specs/2026-10-20-waveform-editor-design.md`
```

one section per finding (id `W-A1`…, severity blocking / should fix / note, where, what happens, the
input that triggers it, the fix or the decision needed). Fix every blocking finding test-first in
its own `fix(...)` commit and mark it fixed.

- [x] **Step 5: Record the follow-ups**

The review contains the spec's G1–G6 plus what the reviewers add (do not delete entries):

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

- [x] **Step 6: Gate and commit**

```sh
mise run rs-check
mise run desktop-headless
git add -A ARCHITECTURE.md README.md docs apps/desktop/tests scripts
git commit -m "docs(waveform-editor): architecture notes, user guide and the sub-project 5 review"
```

- **Review note (round 12):** spec §6 says "`anywhere | wheel": scroll/zoom the
  timeline", but only `LaneArea` handles `MouseScroll` — a wheel over the ruler, the
  region bar, the editor header or the blank space below a short lane list does nothing
  (the lanes area consumes its own wheels, including the vertical pass-on). Decision:
  the implemented behaviour is **the timeline area only**, not literally "anywhere" —
  recorded here as a spec reconciliation for Step 3's docs pass; a panel-level fallback
  for unconsumed wheels is a possible follow-up, but a wheel over the region strip's own
  controls must never become a timeline scroll, so the fallback needs a target
  allow-list rather than a blanket panel handler.
- **Review note (round 13):** pre-existing, for Step 3's docs pass rather than a fix:
  **Space plays with a modal screen open.** With any modal screen up (settings, the
  export dialog, the confirm panels) and no field focused, `WindowEvent::KeyDown` still
  reaches `action_for` → Play, because the suspension it consults is only
  `model.text_focus` (`apps/desktop/src/shortcuts.rs:93`) and the screen lives in
  `Signals.screen`, which `action_for` never sees: the scrim swallows the *clicks* of
  the shell but not its chords. Deciding it needs a window-level guard — e.g. the Root's
  key arm asking `signals.screen == Screen::None` before mapping a chord, plus a test
  through `rooted()` — so it is recorded here as a follow-up, not done in round 13.

## As run (2026-10-23, the session that resumed after the restart)

- **Step 1 — walk:** `a_region_is_marked_looped_exported_and_survives_a_reopen` passes.
  Deliberate break: the one line that picks the peak path
  (`crates/adapters/audio-files/src/peaks.rs:185`) was changed to write
  `broken-<key>.peaks`; the walk failed at `apps/desktop/tests/headless.rs:190` (the
  `cache/<key>.peaks` assertion), `BREAK1_EXIT=101`; reverted, and
  `mise run desktop-headless` went green with the walk passing again.
- **Step 2 — smoke:** `mise run desktop-smoke` is not a task (the names are
  `desktop-smoke-x11` and `desktop-smoke-wayland`); both stop at their tool check here —
  `weston` and `xvfb-run` are not installed on this machine, so **X11 cannot be
  exercised at all**, and the scripted Wayland mode cannot start its compositor. The
  Wayland run itself was exercised on the live niri session instead: the app opened with
  `--smoke-test --fake-audio` and exited **0 with empty stderr**, and a screenshot shows
  the Editor tab as the default with the ruler, both labelled regions and both waveforms.
- **Step 3 — docs:** ARCHITECTURE's four items and README's two sections are in
  `774fd51`. Verified against the running app: the Editor tab is the default, the ruler,
  region bar (Verse/Chorus), lanes and playhead render, clean exit on Wayland. Not
  verifiable in this environment: every gesture (create/move/resize/drag/Esc/loop/export)
  — **no pointer-injection tool exists** (no ydotool/xdotool; `wtype` is keyboard-only
  and the window ignores injected keys), so interaction rests on the `gui-tests` suites
  and the headless walk.
- **Step 4 — review:** the three reviewers were interrupted by the 2026-10-23 restart
  before any delivered a report (transcripts kept in `/tmp/opencode/reviewer-*.out`); the
  findings `W-A1`…`W-D2` were compiled from those transcripts and re-verification, and
  written into `docs/superpowers/reviews/2026-10-20-subproject-5-waveform-editor-review.md`.
  No blocking finding; `W-D1`/`W-D2` (round 11) were fixed inside `774fd51`.
- **Step 5 — follow-ups:** G1–G8 kept verbatim, G9–G11 carry rounds 7, 12 and 13.
- **Step 6 — gates:** `rs-check` `RS_CHECK_EXIT=0` (17:18, `arch-check: ok`, licences ok)
  and `desktop-headless` `DESKTOP_HEADLESS_EXIT=0` (17:29), both on the shared
  `CARGO_TARGET_DIR`; commits `774fd51` (the task message) and `8e3eaac` (the review's
  findings), plus this record.
