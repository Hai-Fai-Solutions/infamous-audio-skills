# Task 16 — Headless walk, docs and the sub-project 6a review

> Task 16 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) first.
> Runs last, after every other task is `done` in the ledger and `mise run rs-check` plus
> `mise run desktop-headless` are green.
>
> **Depends on:** all other tasks · **Can run in parallel with:** none · **Shared files:** none

**Files:**
- Modify: `apps/desktop/tests/headless.rs` (new test)
- Modify: `ARCHITECTURE.md`, `README.md`
- Modify: `docs/superpowers/specs/2026-10-21-tempo-analysis-design.md` (status → "implemented; see the review")
- Create: `docs/superpowers/reviews/2026-10-21-subproject-6a-tempo-analysis-review.md`

- [ ] **Step 1: The headless walk**

Add to `apps/desktop/tests/headless.rs` (it has `runtime` and `until`; copy the click fixture into
the test so it does not depend on `mir`'s files):

```rust
#[test]
fn the_tempo_is_found_corrected_saved_and_reopened() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("in")).unwrap();
    let wav = root.path().join("in/click.wav");
    // 20 s of clicks at 120 BPM, stereo 16-bit at 48 kHz.
    let spec = hound::WavSpec { channels: 2, sample_rate: 48_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(&wav, spec).unwrap();
    for n in 0..48_000 * 20_u32 {
        let in_click = (n + 12_000) % 24_000 < 480;
        let v = if in_click { ((n as f32 * 0.2).sin() * 20_000.0) as i16 } else { 0 };
        w.write_sample(v).unwrap();
        w.write_sample(v).unwrap();
    }
    w.finalize().unwrap();

    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    rt.execute(Command::NewProject { name: ProjectName::new("Song").unwrap(), parent: parent.clone(), sample_rate: SampleRate(48_000) }).unwrap();
    rt.execute(Command::ImportStems(vec![wav])).unwrap();
    until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::StemAdded { .. })));

    // The pump would send this 2 s later; the test sends it directly.
    rt.execute(Command::AnalyseTempo).unwrap();
    let events = until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::TempoAnalysed { .. })));
    let grid = events.iter().find_map(|e| match e {
        Event::TempoAnalysed { grid, .. } => Some(grid.clone()),
        _ => None,
    }).unwrap();
    let bpm = grid.median_bpm(SampleRate(48_000)).unwrap();
    assert!((bpm - 120.0).abs() < 2.0, "{bpm}");

    // ×2, then undo: the old grid is back without a new analysis.
    rt.execute(Command::SetTempoFactor(1)).unwrap();
    rt.execute(Command::AnalyseTempo).unwrap();
    until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::TempoAnalysed { .. })));
    rt.execute(Command::Undo).unwrap();
    assert!(rt.execute(Command::AnalyseTempo).unwrap().is_empty(), "the old grid's key matches again");

    // Downbeat and meter, then save and reopen: the grid comes from analysis/tempo.json.
    rt.execute(Command::SetDownbeat(Some(grid.beats()[2]))).unwrap();
    rt.execute(Command::SetBeatsPerBar(3)).unwrap();
    rt.execute(Command::SaveProject).unwrap();
    let dir = parent.join("Song.infamous");
    assert!(dir.join("analysis/tempo.json").is_file());
    rt.execute(Command::CloseProject { discard_changes: false }).unwrap();
    std::fs::remove_dir_all(dir.join("cache")).unwrap();
    let events = rt.execute(Command::OpenProject { path: dir, read_only: false }).unwrap();
    let project = events.iter().find_map(|e| match e {
        Event::ProjectOpened { project, .. } => Some(project.clone()),
        _ => None,
    }).unwrap();
    assert_eq!(project.beat_grid().map(|g| g.beats().len()), Some(grid.beats().len()));
    assert_eq!(project.tempo().beats_per_bar.value(), 3);
    rt.shutdown();
}
```

Run: `cargo test -p infamous-desktop --no-default-features --release --test headless the_tempo_is_found`
Expected: PASS. (It is written after the features; to see it fail once, change the factor in the
undo step to `2` locally and watch the `is_empty` assertion fail, then revert.)

- [ ] **Step 2: Documentation**

`ARCHITECTURE.md`: the tempo pipeline (pump wait → `AnalyseTempo` → key check → job →
`FileTempoAnalyzer` over `MixSource` → `mir::beats::analyse` → `TempoAnalysed`), why the key exists
(stale results, undo, `analysis/tempo.json`), why `mir` reads a `SampleSource` (memory), the
`analysis/` folder (part of the project, written on save; `cache/` is not needed for the grid).

`README.md`: a **Tempo and the beat grid** section — the automatic analysis, the curve and
suspects, ×2/÷2, "bar starts here" and right-click, the meter, excluding stems, snapping and Alt,
the transport's bar position; that the audio is never changed (stretching is sub-project 6b).
Verify every statement in the running app.

- [ ] **Step 3: The review**

Fresh reviewers (not the workers), each with only the branch diff against `design/rust-rewrite`,
`shared-constraints.md` and the spec:

1. *Algorithm* — the port against librosa 0.11.0's source, line by line for `beat.py` and
   `tempogram`; the golden margins of every clip (from the reports of Tasks 3–5); one extra real
   recording from the user, compared with v0.11.0's output by hand.
2. *Data safety* — Review Focus 1–7: break each by hand (hand-edit `analysis/tempo.json`, copy it
   from another project, symlink `analysis/`, exclude every stem, remove a stem while the job runs).
3. *UI* — Task 15's manual walkthrough in both themes; a 3-hour file (memory stays flat, progress
   moves, playback continues).

Write `docs/superpowers/reviews/2026-10-21-subproject-6a-tempo-analysis-review.md`:

```markdown
# Sub-project 6a (tempo analysis) — review

**Date:** <today> · **Branch:** `feat/tempo-analysis` · **Scope:** `design/rust-rewrite..feat/tempo-analysis`
**Reviewers:** <who/what> · **Plan:** `plans/2026-10-21-tempo-analysis/` · **Spec:** `specs/2026-10-21-tempo-analysis-design.md`
```

one section per finding (`T-A1`…, severity, where, what happens, the input, the fix); blocking
findings fixed test-first in their own `fix(...)` commits. The follow-ups H1–H7 of the spec are
copied in; reviewers add, never delete.

- [ ] **Step 4: Gate and commit**

```sh
mise run rs-check
mise run desktop-headless
git add -A ARCHITECTURE.md README.md docs apps/desktop/tests
git commit -m "docs(tempo-analysis): architecture notes, user guide and the sub-project 6a review"
```
