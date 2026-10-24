# Task 10 — `application`: regions in the legacy import

> Task 10 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 2, 5 (and 9 merged before, for the schedule) · **Can run in parallel with:** none (application chain) · **Shared files:** **A** (`session/mod.rs`), `legacy_ports.rs`, `session/legacy.rs`, `session/import.rs`

The old project's regions arrive with the import (spec section 8). The scanner (Task 13) already
converts their beats to seconds and maps their colours; this task makes the session put them into
the new project and fill in each region's stems **as the import jobs land**, because a stem gets its
id only when its file has been copied.

**Files:**
- Modify: `crates/application/src/legacy_ports.rs` (`LegacyRegion`, `LegacyPlan.regions`)
- Modify: `crates/application/src/lib.rs` (`pub use legacy_ports::LegacyRegion;`)
- Modify: `crates/application/src/session/legacy.rs` (apply the regions, tests)
- Modify: `crates/application/src/session/import.rs` (remember each import job's file name; add the
  new stem to the regions that ask for that file)
- Modify: `crates/application/src/session/mod.rs` (fields `legacy_region_stems`, `import_files`;
  the test helper `plan()` gets `regions: Vec::new()`)
- Modify: `crates/application/src/session/lifecycle.rs` (clear both maps where the epoch is bumped)
- Modify: `crates/adapters/legacy-import/src/scan.rs:202` (`regions: Vec::new()` — Task 13 fills it)

**Interfaces:**
- Consumes: Task 2 region methods; `LegacyPlan`, `ImportReport`, `SkippedItem`, `create_and_install`,
  `handle_import`.
- Produces:
  - `pub struct LegacyRegion { pub name: String, pub colour: u8, pub start_seconds: f64, pub end_seconds: f64, pub looping: bool, pub stem_files: Vec<String> }` — `Clone, PartialEq, Debug` (not `Eq`: floats)
  - `LegacyPlan { …, pub regions: Vec<LegacyRegion> }` — `LegacyPlan` loses `Eq` if it derives it
    (floats); keep `PartialEq`
  - Report lines: a region that cannot be placed becomes
    `SkippedItem { item: "region <name>", reason }`; the reasons are the `ProjectError`/`RegionError`
    texts, or `"its time is not a finite number"`

**Rules:**
- Seconds → frames: `(seconds * rate).round()`, refused when not finite or negative.
- The regions are placed right after the project is created, before any audio is ready, so the
  length check does not apply (Task 2's rule).
- A bad name falls back to `Region <id>`; a colour ≥ 8 falls back to the region's default colour.
- Placing the regions is part of creating the project: it is **not** an undo step; the project
  becomes dirty, like any project with unsaved changes.
- A file name in `stem_files` that no carried file has is dropped silently here (the scanner already
  reported it).

- [ ] **Step 1: Write the failing tests**

In `crates/application/src/session/legacy.rs`:

```rust
#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;

    use infamous_domain::ProjectName;
    use infamous_units::{FrameCount, SampleRate};

    use crate::command::{Command, CommandId};
    use crate::event::Event;
    use crate::fakes::{FakeEngine, FakeJobRunner, FakeLegacyScanner, FakeProjectRepository, FakeStemImporter};
    use crate::legacy_ports::{ImportReport, LegacyPlan, LegacyRegion};
    use crate::pipeline::CommandHandler;
    use crate::session::SessionHandler;

    fn region(name: &str, start: f64, end: f64, stems: &[&str]) -> LegacyRegion {
        LegacyRegion {
            name: name.into(),
            colour: 2,
            start_seconds: start,
            end_seconds: end,
            looping: true,
            stem_files: stems.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn import(regions: Vec<LegacyRegion>) -> (SessionHandler<FakeEngine>, FakeJobRunner, Vec<Event>) {
        let runner = FakeJobRunner::new();
        let plan = LegacyPlan {
            name: ProjectName::new("Old Song").unwrap(),
            audio_files: vec![PathBuf::from("/old/stems/drums.wav"), PathBuf::from("/old/stems/bass.wav")],
            report: ImportReport::default(),
            regions,
        };
        let mut h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(FakeProjectRepository::new()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()))
            .with_legacy(Box::new(FakeLegacyScanner::new(plan)));
        let events = h
            .handle(CommandId(1), &Command::ImportLegacyProject {
                source: PathBuf::from("/old"),
                parent: PathBuf::from("/music"),
                sample_rate: SampleRate(48_000),
            })
            .unwrap();
        (h, runner, events)
    }

    fn land_all(h: &mut SessionHandler<FakeEngine>, runner: &FakeJobRunner) {
        while let Some(event) = runner.run_next() {
            h.handle(CommandId(2), &Command::JobUpdate(event)).unwrap();
        }
    }

    #[test]
    fn old_regions_arrive_in_frames_with_their_name_colour_and_loop_flag() {
        let (h, _, _) = import(vec![region("Verse", 1.0, 2.5, &[])]);
        let r = &h.project().unwrap().regions()[0];
        assert_eq!(r.name.as_str(), "Verse");
        assert_eq!(r.colour.index(), 2);
        assert!(r.looping);
        assert_eq!((r.span.start(), r.span.end()), (FrameCount(48_000), FrameCount(120_000)));
    }

    #[test]
    fn a_region_gets_its_stems_as_their_imports_land() {
        let (mut h, runner, _) = import(vec![region("Groove", 0.0, 1.0, &["drums.wav"])]);
        assert!(h.project().unwrap().regions()[0].stems.is_empty(), "no stem has an id yet");
        land_all(&mut h, &runner);
        let project = h.project().unwrap();
        let drums = project.stems().iter().find(|s| s.name == "drums").unwrap().id;
        assert_eq!(project.regions()[0].stems, BTreeSet::from([drums]));
    }

    #[test]
    fn a_region_that_cannot_be_placed_is_reported_and_the_rest_imports() {
        let (h, _, events) = import(vec![
            region("Broken", 3.0, 2.0, &[]),
            region("Nan", f64::NAN, 2.0, &[]),
            region("Fine", 0.0, 1.0, &[]),
        ]);
        assert_eq!(h.project().unwrap().regions().len(), 1);
        let report = events.iter().find_map(|e| match e {
            Event::LegacyReport { report, .. } => Some(report.clone()),
            _ => None,
        }).unwrap();
        let items: Vec<&str> = report.skipped.iter().map(|s| s.item.as_str()).collect();
        assert!(items.contains(&"region Broken") && items.contains(&"region Nan"));
    }

    #[test]
    fn a_bad_name_or_colour_falls_back_to_the_defaults() {
        let mut bad = region("   ", 0.0, 1.0, &[]);
        bad.colour = 99;
        let (h, _, _) = import(vec![bad]);
        let r = &h.project().unwrap().regions()[0];
        assert_eq!(r.name.as_str(), "Region 1");
        assert_eq!(r.colour.index(), 1);
    }

    #[test]
    fn placing_the_regions_is_not_an_undo_step() {
        let (mut h, _, _) = import(vec![region("Verse", 0.0, 1.0, &[])]);
        let _ = h.handle(CommandId(3), &Command::Undo);
        assert_eq!(h.project().unwrap().regions().len(), 1);
    }

    #[test]
    fn an_unknown_stem_file_is_ignored() {
        let (mut h, runner, _) = import(vec![region("Solo", 0.0, 1.0, &["kazoo.wav"])]);
        land_all(&mut h, &runner);
        assert!(h.project().unwrap().regions()[0].stems.is_empty());
    }
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-application --features fakes session::legacy`
Expected: FAIL to compile — `LegacyRegion` and `LegacyPlan.regions` do not exist.

- [ ] **Step 3: Implement**

`legacy_ports.rs`: the struct (documented field by field: "in seconds of the old audio", "old file
names, `drums.wav`") and the field on `LegacyPlan` ("The old project's regions, already in seconds
and with a palette colour"). Remove `Eq` from `LegacyPlan`'s derive if present.

`session/mod.rs` fields:

```rust
    /// The regions of a legacy import that wait for a stem, by the old file name.
    legacy_region_stems: HashMap<String, Vec<RegionId>>,
    /// The file name each running import job copies.
    import_files: HashMap<JobId, String>,
```

`session/legacy.rs` — after `create_and_install` and **before** the import jobs are started:

```rust
        let mut skipped = Vec::new();
        self.place_legacy_regions(&plan.regions, rate, &mut skipped);
        // … the import, as before …
        let mut report = plan.report;
        report.skipped.extend(skipped);
        events.push(Event::LegacyReport { source: source.to_path_buf(), report });
```

```rust
    /// Puts the old regions into the new project; what cannot be placed is reported.
    fn place_legacy_regions(&mut self, regions: &[LegacyRegion], rate: SampleRate, skipped: &mut Vec<SkippedItem>) {
        let Some(mut next) = self.project.clone() else { return };
        for old in regions {
            let item = format!("region {}", old.name.trim());
            let frames = |s: f64| {
                let f = s * f64::from(rate.0);
                (f.is_finite() && f >= 0.0).then(|| FrameCount(f.round() as u64))
            };
            let (Some(start), Some(end)) = (frames(old.start_seconds), frames(old.end_seconds)) else {
                skipped.push(SkippedItem { item, reason: "its time is not a finite number".into() });
                continue;
            };
            let placed = RegionSpan::new(start, end)
                .map_err(|e| e.to_string())
                .and_then(|span| next.add_region(span).map_err(|e| e.to_string()));
            let id = match placed {
                Ok(id) => id,
                Err(reason) => {
                    skipped.push(SkippedItem { item, reason });
                    continue;
                }
            };
            // A bad name or colour keeps the default the region was given.
            let _ = next.rename_region(id, &old.name);
            if let Ok(colour) = RegionColour::new(old.colour) {
                let _ = next.set_region_colour(id, colour);
            }
            let _ = next.set_region_looping(id, old.looping);
            for file in &old.stem_files {
                self.legacy_region_stems.entry(file.clone()).or_default().push(id);
            }
        }
        // Region data never reaches the engine; this is part of creating the project, not a step.
        self.project = Some(next);
    }
```

The `let _ =` on the three setters is deliberate (the fallback is the default); clippy's
`let_underscore_must_use` is not enabled in this workspace — if it is, use `.ok();` instead.

`session/import.rs`:
- `import_stems`: the loop currently ends with `events.push(self.start(spec)?);` — there is no
  `let started = self.start(spec)?;` binding. Bind the event instead, and when it is
  `Event::JobStarted { id, .. }`, `self.import_files.insert(id, file_name)` where `file_name` is
  the source path's file name as text (a name that is not UTF-8 never equals a JSON name from the
  old project and gets no entry).
- `job_update`: take `let file` right after the stale-epoch check, for every event: a terminal
  event (`Finished`, `Failed`, `Cancelled`) takes `self.import_files.remove(&id)` with it, so
  failed and cancelled jobs do not leak entries; a progress report only reads it, because a
  `Progress` in between must not lose the name before the finish. Hand `file` through `finish` to
  `add_imported`.
- `add_imported(imported, file)`: after `next.add_stem(...)`, for every region id in
  `self.legacy_region_stems.get(file)` add the stem to that region's set (`set_region_stems` with
  the old set plus the stem) — inside the same edit, so it is the same undo step as the import.

`lifecycle.rs`: clear both maps next to every `self.epoch += 1`.

Fix the two `LegacyPlan { … }` literals named under **Files**.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-application --features fakes && cargo test -p infamous-adapter-legacy-import`
Expected: PASS; the existing legacy tests still pass.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/application crates/adapters/legacy-import
git commit -m "feat(application): an old project's regions arrive with the import and find their stems as the audio lands"
```

> **Review note (round 5 decision pending, round 8 addition)** — The mid-gesture `CancelGesture`
> destruction parked as "decision needed" in [`task-06-cancel-gesture.md`](task-06-cancel-gesture.md)
> (and [`task-18-editor-model.md`](task-18-editor-model.md)) additionally covers **`legacy_region_stems`
> fill-in as a victim type**: an import job landing mid-gesture adds the new stem to the old regions'
> sets, and Esc folds that fill-in back out of the restored snapshot — destroyed with no undo/redo —
> and the copied file is orphaned. `EndGesture` is safe-ish: the fill-in folds into the drag's single
> step, so undo/redo replay it.

> **Review note (round 8)** — `placing_the_regions_is_not_an_undo_step` only shows that an Undo right
> after the import is a no-op. The real property — no later Undo can lose the placed regions — holds
> by construction (the history is cleared at `create_and_install`, so every undo bottoms out at the
> created project) but nothing pinned it. Pinned now by
> `placed_regions_survive_a_later_edit_undo_and_redo` (place → land the import → undo → redo → the
> regions and their stem sets are intact).

> **Review note (round 8)** — Two known residues, pre-existing shapes that the regions join:
>
> - (7) If `handle_import` errors after `create_and_install` + `place_legacy_regions`, the new
>   project stays open and dirty — against "a failing command leaves the project untouched".
> - (8) `legacy_region_stems` entries are never pruned after matching: a much later manual import of
>   `drums.wav` can attach its stem to an old region, and two carried files with the same base name
>   in different subfolders both fill the same region.
