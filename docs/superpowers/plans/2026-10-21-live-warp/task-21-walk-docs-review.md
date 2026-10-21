# Task 21 — Headless walk, docs and the sub-project 6b review

> Task 21 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
> Runs last, after every other task is `done` and `mise run rs-check` plus `mise run desktop-headless` are green.
>
> **Depends on:** all other tasks · **Can run in parallel with:** none · **Shared files:** none

**Files:**
- Modify: `apps/desktop/tests/headless.rs`, `ARCHITECTURE.md`, `README.md`, the 6b spec (status)
- Create: `docs/superpowers/reviews/2026-10-21-subproject-6b-live-warp-review.md`

- [ ] **Step 1: The headless walk** (append to `apps/desktop/tests/headless.rs`, reusing 6a's click
  fixture writer from `the_tempo_is_found_corrected_saved_and_reopened`):

```rust
#[test]
fn a_band_is_slowed_made_steady_exported_as_heard_and_verified() {
    let root = tempfile::tempdir().unwrap();
    let wav = write_clicks(root.path(), 120.0, 20); // the helper extracted from 6a's walk
    let mut rt = runtime(root.path());
    let parent = root.path().join("projects");
    std::fs::create_dir_all(&parent).unwrap();
    rt.execute(Command::NewProject { name: ProjectName::new("Song").unwrap(), parent: parent.clone(), sample_rate: SampleRate(48_000) }).unwrap();
    rt.execute(Command::ImportStems(vec![wav])).unwrap();
    until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::StemAdded { .. })));
    rt.execute(Command::AnalyseTempo).unwrap();
    until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::TempoAnalysed { .. })));

    // Listening settings: neither dirty nor undoable.
    rt.execute(Command::SaveProject).unwrap();
    let events = rt.execute(Command::SetSpeed(0.8)).unwrap();
    assert!(!events.iter().any(|e| matches!(e, Event::DirtyChanged(true))));
    let events = rt.execute(Command::SetSteadyTempo(Some(120.0))).unwrap();
    assert!(events.iter().any(|e| matches!(e, Event::PracticeChanged { note: None, .. })));

    // Export the whole mix as heard: the name says so, the length is ≈ 20 s / 0.8, the verify ≈ 96 BPM.
    rt.execute(Command::ExportMix(Box::new(ExportRequest {
        path: root.path().join("mix.wav"),
        format: ExportFormat::Float32,
        mode: ExportMode::Peak,
        target_lufs: -23.0,
        ceiling_db: -1.0,
        render: RenderAs::AsHeard,
    })))
    .unwrap();
    let events = until(&mut rt, |e| e.iter().any(|x| matches!(x, Event::ExportFinished { .. })));
    let (path, outcome) = events.iter().find_map(|e| match e {
        Event::ExportFinished { path, outcome } => Some((path.clone(), *outcome)),
        _ => None,
    }).unwrap();
    let frames = hound::WavReader::open(&path).unwrap().duration();
    assert!((i64::from(frames) - 1_200_000).abs() < 4_800, "{frames}");
    let verify = outcome.verify.unwrap();
    assert!((verify.lowest_bpm - 96.0).abs() < 2.0 && (verify.highest_bpm - 96.0).abs() < 2.0, "{verify:?}");

    // Reopen: the settings are back, the project is clean.
    rt.execute(Command::CloseProject { discard_changes: false }).unwrap();
    let events = rt.execute(Command::OpenProject { path: parent.join("Song.infamous"), read_only: false }).unwrap();
    let project = events.iter().find_map(|e| match e { Event::ProjectOpened { project, .. } => Some(project.clone()), _ => None }).unwrap();
    assert_eq!(project.practice().speed.value(), 0.8);
    rt.shutdown();
}
```

(A user-chosen export path keeps its name — the suffix applies to names the app makes (region
exports); check the mix export's behaviour against Task 14 and adapt the assertion, not the code, if
the mix path is user-chosen. `ExportRequest` gains `render` in Task 14.)

Run: `cargo test -p infamous-desktop --no-default-features --release --test headless a_band_is_slowed`; PASS.

- [ ] **Step 2: Documentation** — `ARCHITECTURE.md`: the warp pipeline (settings + grid →
  `WarpPlan` → `set_warp` → core's `WarpState` → one `BlockWarp` per block for every voice →
  `WarpInput` → stretcher), why consumption is decided once (alignment), neutral bypass, latency
  compensation, kind changes through the reload path, offline quality, verify; the
  `beat-smoothing` crate and its seven methods; the build requirements (C++17, CMake). `README.md`:
  **Practising: speed, steady tempo, transpose** — the controls, the Warp panel, exports as heard and
  the verify line; the build requirements.

- [ ] **Step 3: The review** — fresh reviewers on the branch diff, `shared-constraints.md` and the
  spec: (1) *real time* — the warp path under `assert_no_alloc`, the stretcher wrappers' `process`
  read for hidden allocation or locks, Review Focus 1–3; (2) *planning* — Review Focus 4–5 by hand
  (a slipped rehearsal, extreme settings, a 3-hour grid) and the seven methods compared on one real
  recording, with listening; (3) *UI and exports* — Task 20's walkthrough, Review Focus 6–7.
  Write `docs/superpowers/reviews/2026-10-21-subproject-6b-live-warp-review.md` with the header

```markdown
# Sub-project 6b (live warp) — review

**Date:** <today> · **Branch:** `feat/live-warp` · **Scope:** `design/rust-rewrite..feat/live-warp`
**Reviewers:** <who/what> · **Plan:** `plans/2026-10-21-live-warp/` · **Spec:** `specs/2026-10-21-live-warp-design.md`
```

  one section per finding (`W6-A1`…), blocking ones fixed test-first; the follow-ups J1–J5 copied in.

- [ ] **Step 4: Gate and commit**

```sh
mise run rs-check
mise run desktop-headless
git add -A ARCHITECTURE.md README.md docs apps/desktop/tests
git commit -m "docs(live-warp): architecture notes, user guide and the sub-project 6b review"
```
