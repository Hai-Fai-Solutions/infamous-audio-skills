# Task 14 — `desktop`: tempo model, 2-second wait, snapping, wiring

> Task 14 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) and section 2 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 8, 9, 10, 11 · **Can run in parallel with:** none · **Shared files:** **D** (`model/mod.rs`), `pump.rs`, `bootstrap.rs`, `editor.rs`

Headless desktop work (spec sections 3 and 5):

1. **`AppModel.tempo`** — settings, grid and a status, from the tempo events and every project
   rebuild.
2. **The pump's 2-second wait (T4)** — any event that can change the analysis inputs moves a
   deadline 2 s ahead; when the deadline passes, the pump sends `Command::AnalyseTempo` once.
3. **The editor model** — `GridBeat`s from the grid, snapping of every drag outcome and of the
   ruler's loop (Alt = free), the downbeat from a right-click, the bar position and BPM at the
   playhead.
4. **Wiring** — `bootstrap.rs` gives the session the `FileTempoAnalyzer`.

**Files:**
- Create: `apps/desktop/src/model/tempo.rs`
- Modify: `apps/desktop/src/model/mod.rs` (field, `apply` arms, `rebuild`, reset)
- Modify: `apps/desktop/src/pump.rs` (`tempo_due`, `TEMPO_WAIT`, the tick step, tests)
- Modify: `apps/desktop/src/editor.rs` (`grid_beats`, snapping in `commands_for`, `Gesture::DownbeatAt`, `alt`, `position_label`, tests)
- Modify: `apps/desktop/src/bootstrap.rs` (`.with_tempo(Arc::new(FileTempoAnalyzer::new()))`)

**Interfaces:**
- Consumes: Tasks 8–11 (commands, events, `FileTempoAnalyzer`), Task 12 (`GridBeat`, `snap`, `snap_outcome`, `SnapMode`), Task 6 (`BeatGrid` methods), sub-project 5's `EditorState`, `Gesture`, `TryFrom<TimelineEvent>`.
- Produces:
  - `model::TempoView { pub settings: TempoSettings, pub grid: Option<BeatGrid>, pub status: TempoStatus }`
  - `model::TempoStatus::{Idle, Analysing, Ready { used: usize, included: usize }, NoTempo, Failed(String)}`
  - `TempoView::summary(&self, rate: SampleRate) -> Option<String>` — `"Tempo 118–127 BPM, median 124 · 3 suspect beats"`,
    `"Tempo from 3 of 4 stems · …"` when `used < included`, `"No tempo found"`, `"Analysing tempo…"`, the failure text
  - `AppModel.tempo: TempoView`
  - `pub const TEMPO_WAIT: Duration = Duration::from_secs(2)`
  - `editor::grid_beats(model: &AppModel) -> Vec<GridBeat>`
  - `EditorState.alt: bool` (set by the view from the keyboard modifiers)
  - `Gesture::DownbeatAt(u64)` → `SetDownbeat(Some(nearest beat))`; `TryFrom<TimelineEvent>` maps `RulerContext(f)` to it
  - `editor::position_label(model: &AppModel, frame: FrameCount) -> Option<(String, Option<f64>)>` — `("34.2", Some(124.6))`

- [ ] **Step 1: Write the failing tests**

`model/tempo.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use infamous_domain::{AnalysisKey, BeatGrid};
    use infamous_units::{FrameCount, SampleRate};

    use super::*;

    fn grid(intervals: &[u64]) -> BeatGrid {
        let mut at = 0;
        let mut beats = vec![FrameCount(0)];
        for i in intervals {
            at += i;
            beats.push(FrameCount(at));
        }
        BeatGrid::new(AnalysisKey::parse("k"), beats, 120.0).unwrap()
    }

    #[test]
    fn the_summary_names_the_range_the_median_and_the_suspects() {
        let mut intervals = vec![24_000; 16];
        intervals[3] = 30_000;
        let view = TempoView {
            settings: Default::default(),
            grid: Some(grid(&intervals)),
            status: TempoStatus::Ready { used: 2, included: 2 },
        };
        let text = view.summary(SampleRate(48_000)).unwrap();
        assert!(text.starts_with("Tempo "), "{text}");
        assert!(text.contains("median 120"), "{text}");
        assert!(text.contains("1 suspect beat"), "{text}");
    }

    #[test]
    fn fewer_stems_heard_than_included_is_said() {
        let view = TempoView { settings: Default::default(), grid: Some(grid(&[24_000; 8])), status: TempoStatus::Ready { used: 3, included: 4 } };
        assert!(view.summary(SampleRate(48_000)).unwrap().starts_with("Tempo from 3 of 4 stems"));
    }

    #[test]
    fn the_other_states_have_their_texts() {
        let mut view = TempoView { settings: Default::default(), grid: None, status: TempoStatus::Analysing };
        assert_eq!(view.summary(SampleRate(48_000)).as_deref(), Some("Analysing tempo…"));
        view.status = TempoStatus::NoTempo;
        assert_eq!(view.summary(SampleRate(48_000)).as_deref(), Some("No tempo found"));
        view.status = TempoStatus::Failed("disk".into());
        assert_eq!(view.summary(SampleRate(48_000)).as_deref(), Some("Tempo: disk"));
        view.status = TempoStatus::Idle;
        assert_eq!(view.summary(SampleRate(48_000)), None);
    }
}
```

`model/mod.rs` tests:

```rust
    #[test]
    fn tempo_events_reach_the_model_and_a_rebuild_takes_the_project_grid() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::TempoAnalysing { key: AnalysisKey::parse("k") });
        assert_eq!(m.tempo.status, TempoStatus::Analysing);
        let g = BeatGrid::new(AnalysisKey::parse("k"), vec![FrameCount(0), FrameCount(24_000)], 120.0).unwrap();
        m.apply(&Event::TempoAnalysed { grid: Box::new(g.clone()), used: 1, included: 1 });
        assert_eq!(m.tempo.grid.as_ref(), Some(&g));
        let mut p = project();
        p.set_beat_grid(None);
        m.apply(&Event::ProjectChanged(Box::new(p)));
        assert_eq!(m.tempo.grid, None, "the project is the truth after a rebuild (undo)");
        m.apply(&Event::TempoFailed { reason: "No stems for the tempo".into() });
        assert_eq!(m.tempo.status, TempoStatus::Failed("No stems for the tempo".into()));
    }

    #[test]
    fn an_empty_grid_is_no_tempo() {
        let mut m = AppModel::new(AppSettings::default());
        let g = BeatGrid::new(AnalysisKey::parse("k"), vec![], 0.0).unwrap();
        m.apply(&Event::TempoAnalysed { grid: Box::new(g), used: 1, included: 1 });
        assert_eq!(m.tempo.status, TempoStatus::NoTempo);
    }
```

`pump.rs` tests (with the module's `ManualClock` and runtime fixture):

```rust
    #[test]
    fn the_tempo_is_analysed_two_seconds_after_the_inputs_last_changed() {
        let (mut pump, clock) = pump_with_project(); // the module's fixture of a project with stems
        pump.note_for_test(&Event::StemReady { stem: StemId(1) });
        clock.advance(Duration::from_millis(1_500));
        pump.note_for_test(&Event::StemReady { stem: StemId(2) });
        clock.advance(Duration::from_millis(1_900));
        pump.tick();
        assert_eq!(pump.analyses_sent_for_test(), 0, "1.9 s after the last change");
        clock.advance(Duration::from_millis(200));
        pump.tick();
        assert_eq!(pump.analyses_sent_for_test(), 1);
        pump.tick();
        assert_eq!(pump.analyses_sent_for_test(), 1, "sent once");
    }

    #[test]
    fn a_tempo_setting_change_also_waits() {
        let (mut pump, clock) = pump_with_project();
        pump.note_for_test(&Event::TempoSettingsChanged(TempoSettings::default()));
        clock.advance(TEMPO_WAIT);
        pump.tick();
        assert_eq!(pump.analyses_sent_for_test(), 1);
    }
```

(`note_for_test` feeds one event through the same path `apply_all` uses; `analyses_sent_for_test`
counts `AnalyseTempo` commands the pump sent. Both `#[cfg(test)]`. If the module's fixture is named
differently, use it and say so.)

`editor.rs` tests:

```rust
    fn model_with_grid() -> AppModel {
        let mut m = model_with_region(); // sub-project 5's fixture: 10 s at 48 kHz, region 3
        let beats = (0..20).map(|i| FrameCount(i * 24_000)).collect();
        m.tempo.grid = Some(BeatGrid::new(AnalysisKey::parse("k"), beats, 120.0).unwrap());
        m
    }

    #[test]
    fn grid_beats_carry_their_bar_numbers() {
        let m = model_with_grid();
        let beats = grid_beats(&m);
        assert_eq!(beats[0].bar, Some(1));
        assert_eq!(beats[1].bar, None);
        assert_eq!(beats[4].bar, Some(2));
    }

    #[test]
    fn drags_and_loops_snap_unless_alt_is_held() {
        let m = model_with_grid();
        let mut e = EditorState::new();
        e.sync(&m, 1_000.0); // 480 frames per px: beats 50 px apart → beat snapping
        e.commands_for(Gesture::Begin, &m);
        assert_eq!(
            e.commands_for(Gesture::Drag(DragOutcome::Create { start: 23_000, end: 50_000 }), &m),
            vec![Command::AddRegion { start: FrameCount(24_000), end: FrameCount(48_000) }]
        );
        e.commands_for(Gesture::End, &m);
        e.alt = true;
        e.commands_for(Gesture::Begin, &m);
        assert_eq!(
            e.commands_for(Gesture::Drag(DragOutcome::Create { start: 23_000, end: 50_000 }), &m),
            vec![Command::AddRegion { start: FrameCount(23_000), end: FrameCount(50_000) }]
        );
        e.alt = false;
        assert_eq!(
            e.commands_for(Gesture::LoopSet { start: 1_000, end: 47_000 }, &m),
            vec![Command::SetLoop(Some(LoopRegion::new(FrameCount(0), FrameCount(48_000)).unwrap()))]
        );
    }

    #[test]
    fn a_right_click_on_the_ruler_sets_the_downbeat_on_the_nearest_beat() {
        let m = model_with_grid();
        let mut e = EditorState::new();
        assert_eq!(e.commands_for(Gesture::DownbeatAt(50_000), &m), vec![Command::SetDownbeat(Some(FrameCount(48_000)))]);
        let mut empty = m.clone();
        empty.tempo.grid = None;
        assert!(e.commands_for(Gesture::DownbeatAt(50_000), &empty).is_empty());
    }

    #[test]
    fn the_position_label_is_bar_dot_beat_and_the_tempo() {
        let m = model_with_grid();
        assert_eq!(position_label(&m, FrameCount(5 * 24_000 + 100)), Some(("2.2".to_owned(), Some(120.0))));
        let mut empty = m.clone();
        empty.tempo.grid = None;
        assert_eq!(position_label(&empty, FrameCount(0)), None);
    }
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-desktop --no-default-features -- tempo pump editor`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`model/tempo.rs`: `TempoView`, `TempoStatus` (`Debug, Clone, PartialEq`), `summary`:

```rust
impl TempoView {
    /// The status bar's tempo line.
    pub fn summary(&self, rate: SampleRate) -> Option<String> {
        match &self.status {
            TempoStatus::Idle => None,
            TempoStatus::Analysing => Some("Analysing tempo…".into()),
            TempoStatus::NoTempo => Some("No tempo found".into()),
            TempoStatus::Failed(reason) => Some(format!("Tempo: {reason}")),
            TempoStatus::Ready { used, included } => {
                let grid = self.grid.as_ref()?;
                let median = grid.median_bpm(rate)?;
                let curve = grid.curve(rate);
                let (low, high) = curve.iter().fold((median, median), |(l, h), (_, b)| (l.min(*b), h.max(*b)));
                let suspects = grid.suspects().len();
                let from = if used < included { format!("Tempo from {used} of {included} stems · ") } else { "Tempo ".into() };
                Some(format!(
                    "{from}{:.0}–{:.0} BPM, median {:.0} · {suspects} suspect beat{}",
                    low, high, median, if suspects == 1 { "" } else { "s" }
                ))
            }
        }
    }
}
```

(With fewer stems the text reads "Tempo from 3 of 4 stems · 118–127 BPM, …"; the first test's
`starts_with("Tempo ")` holds for both forms.)

`model/mod.rs` arms:

```rust
            Event::TempoSettingsChanged(s) => self.tempo.settings = s.clone(),
            Event::TempoAnalysing { .. } => self.tempo.status = TempoStatus::Analysing,
            Event::TempoAnalysed { grid, used, included } => {
                self.tempo.status = if grid.is_empty() { TempoStatus::NoTempo } else { TempoStatus::Ready { used: *used, included: *included } };
                self.tempo.grid = Some((**grid).clone());
            }
            Event::TempoFailed { reason } => self.tempo.status = TempoStatus::Failed(reason.clone()),
```

`rebuild` sets `self.tempo.settings = project.tempo().clone(); self.tempo.grid = project.beat_grid().cloned();`
(the status stays); `reset_project_state` sets `self.tempo = TempoView::default()` (derive
`Default` with `TempoStatus::Idle`).

`pump.rs`: `tempo_due: Option<Instant>` and a counter for the test. In `apply_all`, for every
event in `StemAdded | StemReady | StemRemoved(_) | StemUnavailable | TempoSettingsChanged(_) |
ProjectOpened | ProjectChanged(_)`: `self.tempo_due = Some(self.clock.now() + TEMPO_WAIT)`. In
`tick`, after the autosave step:

```rust
        // 4b. the tempo analysis, two seconds after its inputs last changed.
        if self.tempo_due.is_some_and(|due| now >= due) {
            self.tempo_due = None;
            match self.runtime.execute(Command::AnalyseTempo) {
                Ok(produced) => events.extend(produced),
                Err(error) => tracing::warn!(%error, "the tempo analysis could not be started"),
            }
        }
```

`ProjectChanged` arrives after every undo/redo, which may change the inputs; the session's key check
makes the extra `AnalyseTempo` free when nothing changed.

`editor.rs`:

```rust
/// The grid as the timeline views take it: every beat, with its bar number on beat 1.
pub fn grid_beats(model: &AppModel) -> Vec<GridBeat> {
    let Some(grid) = model.tempo.grid.as_ref() else { return Vec::new() };
    grid.beats()
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let (bar, beat) = grid.bar_beat(i, &model.tempo.settings);
            GridBeat { frame: b.0, bar: (beat == 1).then_some(bar) }
        })
        .collect()
}

/// `bar.beat` at `frame` and the tempo there.
pub fn position_label(model: &AppModel, frame: FrameCount) -> Option<(String, Option<f64>)> {
    let grid = model.tempo.grid.as_ref().filter(|g| !g.is_empty())?;
    let index = grid.beats().partition_point(|b| *b <= frame).saturating_sub(1);
    let (bar, beat) = grid.bar_beat(index, &model.tempo.settings);
    Some((format!("{bar}.{beat}"), grid.bpm_at(frame, model.transport.sample_rate)))
}
```

In `commands_for`: compute `let beats = grid_beats(model); let mode = if self.alt { SnapMode::Free } else { SnapMode::Grid };`
once; `Gesture::Drag(o)` uses `snap_outcome(o, &beats, &self.viewport, mode)` before the existing
mapping; `Gesture::LoopSet { start, end }` snaps both ends (an empty result keeps the dragged
range); `Gesture::DownbeatAt(f)` → `model.tempo.grid.as_ref().and_then(|g| g.nearest_beat(FrameCount(f)))`
→ `vec![Command::SetDownbeat(Some(beat))]` or nothing. `TryFrom<TimelineEvent>` gets
`TimelineEvent::RulerContext(f) => Ok(Gesture::DownbeatAt(f))`.

`bootstrap.rs`: the `with_tempo` line next to `with_peaks`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-desktop --no-default-features && cargo build -p infamous-desktop`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add apps/desktop
git commit -m "feat(desktop): the tempo model, the two-second analysis wait and snapping to the beat grid"
```
