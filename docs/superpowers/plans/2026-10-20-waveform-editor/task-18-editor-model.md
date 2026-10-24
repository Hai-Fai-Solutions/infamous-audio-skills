# Task 18 — `desktop`: editor model, waveform cache, bootstrap wiring

> Task 18 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) and section 4 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 5, 6, 7, 9, 10, 11, 12, 13 · **Can run in parallel with:** none · **Shared files:** **D** (`lib.rs`, `model/mod.rs`), `bootstrap.rs`, `Cargo.toml` of the app

Everything the Editor tab decides, headless (sub-project 4's rule: the model is a pure function of
events; the views only read it). Three parts:

1. **`AppModel` learns regions and waveforms.** Regions are rebuilt from every project the events
   carry; waveforms are kept by `CacheKey` for the whole open project, so an undo that brings a stem
   back shows its waveform at once (Review Focus 1).
2. **`editor.rs`: the editor's own state** — viewport, lane height, follow, the tab of the bottom
   area, the region being created — and the **mapping from `TimelineEvent` to commands**.
3. **Wiring:** `bootstrap.rs` gives the session the `FilePeakStore`.

**Files:**
- Create: `apps/desktop/src/editor.rs`, `apps/desktop/src/model/editor.rs` (`RegionView`)
- Modify: `apps/desktop/src/model/mod.rs` (fields, arms of `apply` and `rebuild`, tests)
- Modify: `apps/desktop/src/model/project.rs` (`StemView.cache_key`)
- Modify: `apps/desktop/src/lib.rs` (`pub mod editor;`)
- Modify: `apps/desktop/src/bootstrap.rs` (`.with_peaks(Arc::new(FilePeakStore::new()))`)
- Modify: `apps/desktop/Cargo.toml` (`infamous-dsp.workspace = true` — it was only a
  **dev**-dependency and has to become a regular one: `AppModel::waveforms` holds
  `Arc<PeakPyramid>` in non-test code)

**Interfaces:**
- Consumes: the commands and events of Tasks 5–10, `infamous_ui_kit::timeline::{Viewport, PeakLevels, DragOutcome}`, `infamous_ui_kit::gui::TimelineEvent` (feature `gui` only — see below), `FilePeakStore` (Task 12).
- Produces:
  - `model::RegionView { pub id: RegionId, pub name: String, pub colour: u8, pub start: FrameCount, pub end: FrameCount, pub looping: bool, pub stems: BTreeSet<StemId> }`
  - `AppModel` fields: `pub regions: Vec<RegionView>`, `pub waveforms: HashMap<CacheKey, Arc<PeakPyramid>>`, `pub waveform_failed: HashSet<CacheKey>`, `pub selected_region: Option<RegionId>`
  - `AppModel::select_region(&mut self, Option<RegionId>)`
  - `StemView { …, pub cache_key: Option<CacheKey> }`
  - `editor::Waveform(pub Arc<PeakPyramid>)` with `impl PeakLevels`
  - `editor::LaneHeight::{Compact, Normal, Tall, Custom(f32)}` — `px() -> f32` (36, 64, 110, custom clamped 24…240)
  - `editor::BottomTab::{Editor, Rack}`
  - `editor::EditorState` — `new() -> Self` (tab `Editor`, lane `Normal`, follow on, a 1-frame viewport), fields `pub viewport: Viewport`, `pub lane: LaneHeight`, `pub follow: bool`, `pub tab: BottomTab`, private `creating: Option<RegionId>`, `in_gesture: bool`
  - `EditorState::sync(&mut self, model: &AppModel, width_px: f32)` — keeps the viewport's total at `max(model.transport.length, end of the last region)` and its width; pages with `follow` while playing
  - `editor::Gesture` — the headless twin of `TimelineEvent` (so the mapping is testable without the `gui` feature): `Seek(u64)`, `LoopSet { start, end }`, `Begin`, `Drag(DragOutcome)`, `End`, `Cancel`, `Clicked(u32)`, `Loop(u32)`
  - `EditorState::commands_for(&mut self, gesture: Gesture, model: &AppModel) -> Vec<Command>`
  - `EditorState::note_event(&mut self, event: &Event)` — remembers the id of a region created in the open gesture (`RegionAdded`)
  - `#[cfg(feature = "gui")] impl TryFrom<TimelineEvent> for Gesture { type Error = (); }` (`LoopPreview` is `Err(())`: the ruler draws it, no command; `RegionGestureBegin` → `Begin`, `RegionDrag` → `Drag`, `RegionGestureEnd` → `End`, `RegionGestureCancel` → `Cancel`, `RegionClicked` → `Clicked`, `RegionLoop` → `Loop`)
  - `editor::region_labels(model: &AppModel) -> Vec<RegionLabel>` (`gui` only; `past_end` when `end > transport.length` and the length is > 0)

**Mapping rules** (`commands_for`):

| Gesture | Commands |
|---|---|
| `Seek(f)` | `Seek(f)` |
| `LoopSet { start, end }` | `SetLoop(Some(LoopRegion(start, end)))` |
| `Begin` | `BeginGesture` |
| `Drag(Create { start, end })` | the first in a gesture: `AddRegion`; once `RegionAdded` was noted: `ResizeRegion` of that region |
| `Drag(Move { key, start })` | `MoveRegion` |
| `Drag(Resize { key, start, end })` | `ResizeRegion` |
| `End` | `EndGesture` |
| `Cancel` | `CancelGesture` (it also removes a region the gesture created: the snapshot predates it) |
| `Clicked(key)` | none; `model.select_region(Some(key))` happens in the view; then `Seek(start of key)` |
| `Loop(key)` | `SetLoop(Some(span of key))` |

- **Review note (round 4):** `TimelineEvent` → `Command` is unwired by design this round (Task 18
  owns `TryFrom<TimelineEvent> for Gesture`, Task 20 owns the Root handler), and
  `RegionGestureCancel` has **no command counterpart until Task 6's `CancelGesture` lands** — so a
  cancelled drag only stays out of the undo history once Task 6 is merged. Keep it visible.
- **Review note (round 5):** **A job result that lands mid-gesture is destroyed by Esc without a
  trace — decision needed; behaviour left as the spec makes it.** The interleaving: the user opens
  a gesture (`BeginGesture`) → an import/prepare job finishes while the drag is open and is applied
  (`add_imported` / `StemPrepared`) → the user presses Esc. Inside a gesture `snapshot()` is `None`
  (`session/mod.rs`), so `add_imported` (`crates/application/src/session/import.rs:347-359`)
  records **no step**, and `StemPrepared` never records by design
  (`crates/application/src/session/import.rs:292-313`); `CancelGesture` then restores the
  gesture-start snapshot, so the imported stem — or the stem's prepared flag — is **silently
  destroyed with no undo and no redo entry** (unrecoverable in session). For the import the audio
  file has already been copied into the project folder and is left **orphaned**: `stale_audio` only
  sweeps `removed_audio` (`crates/application/src/session/import.rs:405`), which a cancelled import
  never entered. Options to decide between: **(a)** defer applying job results while
  `history.in_gesture()` (hold the finished result until the gesture closes), vs **(b)** accept the
  spec-literal behaviour and document it — prepare then simply re-runs on reopen (the reverted stem
  has `prepared == None` and its file is still in the folder), while the import case remains the
  lossy one. No behaviour change until a human decides. (Same note in
  [`task-06-cancel-gesture.md`](task-06-cancel-gesture.md).)
- **Review note (round 10):** **A fitted view stops fitting when the window narrows —
  behaviour left as the plan's snippet makes it; flagged, not redesigned.** In
  `EditorState::sync` (`apps/desktop/src/editor.rs`), `was_fitted` is only evaluated inside the
  `if self.viewport.total_frames() != total` branch, so a pure window-width change keeps the
  old `frames_per_px` and the shown span shrinks below the project when the window gets
  narrower. The fix is to re-fit on the width change too (re-evaluate `was_fitted` before
  `set_width` and call `fit()` again when it holds); this note records the UX gap rather than
  changing the plan's code.

- [x] **Step 1: Write the failing tests**

`apps/desktop/src/editor.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use infamous_application::{Command, Event};
    use infamous_domain::{AppSettings, LoopRegion, RegionId};
    use infamous_ui_kit::timeline::DragOutcome;
    use infamous_units::FrameCount;

    use super::*;
    use crate::model::{AppModel, RegionView};

    fn model_with_region() -> AppModel {
        let mut m = AppModel::new(AppSettings::default());
        m.transport.length = FrameCount(48_000 * 10);
        m.regions = vec![RegionView {
            id: RegionId(3),
            name: "Verse".into(),
            colour: 3,
            start: FrameCount(1_000),
            end: FrameCount(2_000),
            looping: false,
            stems: Default::default(),
        }];
        m
    }

    #[test]
    fn a_create_drag_adds_once_then_resizes_the_new_region() {
        let m = model_with_region();
        let mut e = EditorState::new();
        assert_eq!(e.commands_for(Gesture::Begin, &m), vec![Command::BeginGesture]);
        assert_eq!(
            e.commands_for(Gesture::Drag(DragOutcome::Create { start: 10, end: 20 }), &m),
            vec![Command::AddRegion { start: FrameCount(10), end: FrameCount(20) }]
        );
        e.note_event(&Event::RegionAdded(RegionId(7)));
        assert_eq!(
            e.commands_for(Gesture::Drag(DragOutcome::Create { start: 10, end: 40 }), &m),
            vec![Command::ResizeRegion { region: RegionId(7), start: FrameCount(10), end: FrameCount(40) }]
        );
        assert_eq!(e.commands_for(Gesture::End, &m), vec![Command::EndGesture]);
        // The next gesture starts fresh.
        e.commands_for(Gesture::Begin, &m);
        assert!(matches!(
            e.commands_for(Gesture::Drag(DragOutcome::Create { start: 1, end: 2 }), &m).as_slice(),
            [Command::AddRegion { .. }]
        ));
    }

    #[test]
    fn cancel_is_a_cancelled_gesture() {
        let m = model_with_region();
        let mut e = EditorState::new();
        e.commands_for(Gesture::Begin, &m);
        assert_eq!(e.commands_for(Gesture::Cancel, &m), vec![Command::CancelGesture]);
    }

    #[test]
    fn a_click_seeks_to_the_region_and_a_double_click_loops_it() {
        let m = model_with_region();
        let mut e = EditorState::new();
        assert_eq!(e.commands_for(Gesture::Clicked(3), &m), vec![Command::Seek(FrameCount(1_000))]);
        assert_eq!(
            e.commands_for(Gesture::Loop(3), &m),
            vec![Command::SetLoop(Some(LoopRegion::new(FrameCount(1_000), FrameCount(2_000)).unwrap()))]
        );
        assert!(e.commands_for(Gesture::Loop(99), &m).is_empty(), "an unknown key does nothing");
    }

    #[test]
    fn the_viewport_covers_the_audio_and_every_region() {
        let mut m = model_with_region();
        m.regions[0].end = FrameCount(48_000 * 20);
        let mut e = EditorState::new();
        e.sync(&m, 1_000.0);
        assert_eq!(e.viewport.total_frames(), 48_000 * 20);
        assert_eq!(e.viewport.width_px(), 1_000.0);
    }

    #[test]
    fn follow_pages_only_while_playing() {
        let mut m = model_with_region();
        let mut e = EditorState::new();
        e.sync(&m, 100.0);
        e.viewport.zoom_at(0.0, 100.0);
        m.transport.position = FrameCount(48_000 * 9);
        e.sync(&m, 100.0);
        assert_eq!(e.viewport.start(), 0.0, "paused: the view stays");
        m.transport.playing = true;
        e.sync(&m, 100.0);
        assert!(e.viewport.start() > 0.0);
    }

    #[test]
    fn lane_heights_are_clamped() {
        assert_eq!(LaneHeight::Custom(5.0).px(), 24.0);
        assert_eq!(LaneHeight::Custom(500.0).px(), 240.0);
        assert_eq!(LaneHeight::Normal.px(), 64.0);
    }

    #[test]
    fn a_waveform_answers_the_timeline_model() {
        let mut b = infamous_dsp::PeakBuilder::new(1);
        b.push(&[0.5; 1_000]);
        let w = Waveform(Arc::new(b.finish()));
        use infamous_ui_kit::timeline::PeakLevels;
        assert_eq!((w.frames(), w.bucket_frames(0), w.level_len(0)), (1_000, 128, 8));
        assert_eq!(w.pair(0, 0).1, infamous_dsp::to_peak_sample(0.5));
    }
}
```

`model/mod.rs` tests (next to the existing ones; `project()` is the module's fixture):

```rust
    #[test]
    fn regions_follow_the_events_and_a_new_region_is_selected() {
        let mut m = AppModel::new(AppSettings::default());
        let mut p = project();
        let id = p.add_region(RegionSpan::new(FrameCount(0), FrameCount(10)).unwrap()).unwrap();
        m.apply(&Event::RegionAdded(id));
        m.apply(&Event::RegionsChanged(p.regions().to_vec()));
        assert_eq!(m.regions.len(), 1);
        assert_eq!(m.selected_region, Some(id));
        m.apply(&Event::RegionsChanged(Vec::new()));
        assert_eq!(m.selected_region, None, "a removed region is not selected any more");
    }

    #[test]
    fn a_rebuild_takes_the_regions_from_the_project() {
        let mut m = AppModel::new(AppSettings::default());
        let mut p = project();
        p.add_region(RegionSpan::new(FrameCount(0), FrameCount(10)).unwrap()).unwrap();
        m.apply(&Event::ProjectChanged(Box::new(p)));
        assert_eq!(m.regions.len(), 1);
    }

    #[test]
    fn peaks_survive_a_project_rebuild() {
        let mut m = AppModel::new(AppSettings::default());
        let key = CacheKey("k".into());
        let peaks = Arc::new(infamous_dsp::PeakBuilder::new(1).finish());
        m.apply(&Event::PeaksReady { key: key.clone(), peaks });
        m.apply(&Event::ProjectChanged(Box::new(project())));
        assert!(m.waveforms.contains_key(&key));
        m.apply(&Event::ProjectClosed);
        assert!(m.waveforms.is_empty(), "closing forgets them");
    }

    #[test]
    fn a_failed_waveform_is_remembered_until_it_is_ready() {
        let mut m = AppModel::new(AppSettings::default());
        let key = CacheKey("k".into());
        m.apply(&Event::PeaksFailed { key: key.clone(), reason: "disk".into() });
        assert!(m.waveform_failed.contains(&key));
        m.apply(&Event::PeaksReady { key: key.clone(), peaks: Arc::new(infamous_dsp::PeakBuilder::new(1).finish()) });
        assert!(!m.waveform_failed.contains(&key));
    }

    #[test]
    fn a_finished_region_export_says_where_the_files_are() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::RegionExported {
            region: RegionId(1),
            paths: vec![PathBuf::from("/p/exports/a.wav"), PathBuf::from("/p/exports/b.wav")],
        });
        let status = m.status.unwrap();
        assert!(status.text.contains("2 files") && status.text.contains("exports"));
    }

    #[test]
    fn a_stem_view_knows_its_cache_key() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectChanged(Box::new(project())));
        assert!(m.stems.iter().all(|s| s.cache_key.is_some() == s.ready));
    }
```

(Adjust the field names `status.text` / `ProjectView` to what `model/status.rs` has. Use the
fixture's own import list; add `RegionSpan`, `RegionId`, `CacheKey`, `Arc`, `PathBuf` as needed.)

- [x] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-desktop --no-default-features -- editor model::`
(the `--` is required: cargo takes only one positional TESTNAME, libtest takes the two filters)
Expected: FAIL to compile — `EditorState`, `Gesture`, `RegionView`, `waveforms` not found.

- [x] **Step 3: Implement**

`model/editor.rs`: `RegionView` and `fn region_view(r: &Region) -> RegionView`.

`model/mod.rs` `apply` arms:

```rust
            Event::RegionAdded(id) => self.selected_region = Some(*id),
            Event::RegionsChanged(regions) => self.set_regions(regions),
            Event::PeaksReady { key, peaks } => {
                self.waveform_failed.remove(key);
                self.waveforms.insert(key.clone(), Arc::clone(peaks));
            }
            Event::PeaksFailed { key, .. } => {
                self.waveform_failed.insert(key.clone());
            }
            Event::RegionExported { paths, .. } => {
                let folder = paths.first().and_then(|p| p.parent()).map(|p| p.display().to_string()).unwrap_or_default();
                let count = paths.len();
                self.set_status(Severity::Info, format!("Exported {count} file{} to {folder}", if count == 1 { "" } else { "s" }));
            }
```

`set_regions` rebuilds `self.regions` and clears `selected_region` when it is gone. `rebuild` calls
`set_regions(project.regions())` and fills `StemView.cache_key` from `stem.prepared`.
`reset_project_state` (the `ProjectClosed` path) clears regions, waveforms, failures and the
selection. `RegionAdded` arrives before `RegionsChanged` in one command; the selection survives
because `set_regions` keeps a selection that exists in the new list.

`editor.rs`: the types of the **Interfaces** block; `commands_for` per the table; `note_event`
stores `creating = Some(id)` on `RegionAdded` while `in_gesture`; `Begin` sets `in_gesture`,
`End`/`Cancel` clear both. `sync`:

```rust
    pub fn sync(&mut self, model: &AppModel, width_px: f32) {
        let regions_end = model.regions.iter().map(|r| r.end.0).max().unwrap_or(0);
        let total = model.transport.length.0.max(regions_end).max(1);
        if self.viewport.total_frames() != total {
            let was_fitted = self.viewport.frames_per_px() * f64::from(self.viewport.width_px()) >= self.viewport.total_frames() as f64;
            self.viewport.set_total(total);
            if was_fitted { self.viewport.fit(); }
        }
        if (self.viewport.width_px() - width_px).abs() > 0.5 {
            self.viewport.set_width(width_px);
        }
        if self.follow && model.transport.playing {
            self.viewport.follow(model.transport.position.0);
        }
    }
```

`EditorState::new()` builds `Viewport::new(1, 1.0, f64::from(PEAK_BASE_FRAMES))` (the finest peaks
level is the closest zoom, spec section 4).

`Waveform` implements `PeakLevels` by delegating to `PeakPyramid` (`pair` returns
`(p.min, p.max)` of `level(l)[index]`, `(0, 0)` out of range).

`bootstrap.rs`: `.with_peaks(Arc::new(FilePeakStore::new()))` next to `.with_exporter(…)`.

The `gui`-only pieces (`TryFrom<TimelineEvent>`, `region_labels`) sit behind
`#[cfg(feature = "gui")]`; the headless tests do not need them.

- [x] **Step 4: Run the tests**

Run: `cargo test -p infamous-desktop --no-default-features` and `cargo build -p infamous-desktop`
Expected: PASS; the GUI build compiles.

- [x] **Step 5: Gate and commit**

```sh
mise run rs-check
git add apps/desktop
git commit -m "feat(desktop): the editor model — regions, waveforms by cache key, and gestures mapped to commands"
```
