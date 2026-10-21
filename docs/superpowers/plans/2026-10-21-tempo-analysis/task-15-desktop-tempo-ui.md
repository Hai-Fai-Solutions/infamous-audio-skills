# Task 15 — `desktop`: tempo controls, overlay, curve lane, transport

> Task 15 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) and section 2 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 13, 14 · **Can run in parallel with:** none · **Shared files:** **D** (`ui/mod.rs`, `ui/state.rs`, `assets/shell.css`), `ui/editor.rs`, `ui/transport.rs`, `ui/statusbar.rs`

The visible part of spec section 5: the tempo controls in the Editor header, the curve lane, the
grid overlay, bar labels on the ruler, `bar.beat` and BPM in the transport, the tempo line in the
status bar, and Alt for free drags. All decisions are in Task 14's headless model; this task adds
two small label functions and wires views.

**Files:**
- Modify: `apps/desktop/src/editor.rs` (`factor_label`, `meter_choices`, tests)
- Modify: `apps/desktop/src/ui/editor.rs` (header controls, curve lane, overlay, ruler bars)
- Modify: `apps/desktop/src/ui/transport.rs`, `apps/desktop/src/ui/statusbar.rs`
- Modify: `apps/desktop/src/ui/state.rs` (signals: `grid_beats`, `tempo_curve`, `tempo_suspects`, `tempo_median`, `tempo_factor`, `tempo_meter`, `tempo_excluded`, `position_label`, `tempo_status`)
- Modify: `apps/desktop/src/ui/mod.rs` (`EditorMsg::{TempoFactor(i8), Meter(u8), DownbeatHere, ToggleTempoStem(StemId), Alt(bool)}`; heartbeat writes the signals; key events update Alt)
- Modify: `apps/desktop/assets/shell.css`

**Interfaces:**
- Consumes: Task 13 (`BeatGridOverlay`, `TempoCurve`, `Ruler` with bars, `RulerContext`), Task 14 (`TempoView`, `grid_beats`, `position_label`, `EditorState.alt`, `Gesture::DownbeatAt`).
- Produces:
  - `editor::factor_label(factor: TempoFactor) -> Option<&'static str>` — `None` for 0, else `"×2"`, `"×4"`, `"÷2"`, `"÷4"`
  - `editor::meter_choices() -> [(u8, &'static str); 6]` — `(2, "2/4") … (7, "7/4")`
  - `EditorMsg::DownbeatHere` → `SetDownbeat(Some(nearest beat to the playhead))`

Header layout (after sub-project 5's zoom/follow/lanes controls):

```
Tempo: [÷2] [×2] ×2 · [◀ 4/4 ▶] · [Bar starts here] · [Stems…]
```

- ÷2 / ×2 send `SetTempoFactor(current ∓ 1)` (disabled at −2 / 2); the label is `factor_label`.
- The meter uses ui-kit's `Selector` in its previous/next form (six choices exceed the segmented
  limit) and sends `SetBeatsPerBar`.
- "Bar starts here" sends `DownbeatHere`; disabled without a grid.
- "Stems…" toggles a small panel listing every stem with a toggle (`SetTempoExcluded`).

- [ ] **Step 1: Write the failing tests**

`apps/desktop/src/editor.rs` tests:

```rust
    #[test]
    fn the_factor_label_names_the_correction() {
        assert_eq!(factor_label(TempoFactor::new(0).unwrap()), None);
        assert_eq!(factor_label(TempoFactor::new(1).unwrap()), Some("×2"));
        assert_eq!(factor_label(TempoFactor::new(2).unwrap()), Some("×4"));
        assert_eq!(factor_label(TempoFactor::new(-1).unwrap()), Some("÷2"));
        assert_eq!(factor_label(TempoFactor::new(-2).unwrap()), Some("÷4"));
    }

    #[test]
    fn the_meter_offers_two_to_seven() {
        let choices = meter_choices();
        assert_eq!(choices[0], (2, "2/4"));
        assert_eq!(choices[5], (7, "7/4"));
    }

    #[test]
    fn bar_starts_here_uses_the_beat_nearest_the_playhead() {
        let mut m = model_with_grid();
        m.transport.position = FrameCount(50_000);
        let mut e = EditorState::new();
        assert_eq!(
            e.commands_for(Gesture::DownbeatAt(m.transport.position.0), &m),
            vec![Command::SetDownbeat(Some(FrameCount(48_000)))]
        );
    }
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-desktop --no-default-features editor::`
Expected: FAIL to compile — `factor_label`, `meter_choices` not found.

- [ ] **Step 3: Implement the headless part**

```rust
/// The header's text for a tempo correction; nothing when there is none.
pub fn factor_label(factor: TempoFactor) -> Option<&'static str> {
    match factor.value() {
        1 => Some("×2"),
        2 => Some("×4"),
        -1 => Some("÷2"),
        -2 => Some("÷4"),
        _ => None,
    }
}

/// The meters the header offers.
pub fn meter_choices() -> [(u8, &'static str); 6] {
    [(2, "2/4"), (3, "3/4"), (4, "4/4"), (5, "5/4"), (6, "6/4"), (7, "7/4")]
}
```

`EditorMsg::DownbeatHere` reuses `Gesture::DownbeatAt(model.transport.position.0)`.

- [ ] **Step 4: Implement the views**

- `ui/editor.rs`:
  - the header controls above;
  - `TempoCurve::new(cx, signals.viewport, signals.tempo_curve, signals.tempo_suspects, signals.tempo_median, hover)`
    between the ruler and the region bar, shown only when there is a grid (`display` bound to
    `grid_beats` being non-empty); `hover` is an `Rc` closure that reads the model through `Ui` and
    returns `"bar {bar}: {bpm:.1} BPM"` from `position_label`;
  - `Ruler::new(…, signals.grid_beats)` (the sub-project 5 call gains the signal);
  - one `BeatGridOverlay::new(cx, signals.viewport, signals.grid_beats)` positioned absolutely over
    the region bar and the lanes (inside the `ZStack` that holds the lanes and the playhead, below
    the playhead), left offset 120 px like the playhead;
  - the "Stems…" panel: a `VStack` of rows (stem name + toggle) bound to `tempo_excluded`.
- Root: `TimelineEvent::RulerContext` already maps to `Gesture::DownbeatAt` through `TryFrom`; the
  new `EditorMsg` arms send their commands through `Ui::send`. `KeyDown`/`KeyUp` of Alt (and the
  modifiers carried by pointer events, per the inventory) emit `EditorMsg::Alt(bool)`, which sets
  `EditorState.alt`.
- `ui/transport.rs`: next to the time, a `Label` bound to `position_label` (`"bar 34.2"`) and one to
  its BPM (`"♩ 124.6"`); both empty without a grid.
- `ui/statusbar.rs`: the tempo summary (`TempoView::summary`) as a second, dim text after the job
  progress; errors still win the main status line.
- Heartbeat: writes `grid_beats` (`editor::grid_beats`), `tempo_curve` (`grid.curve(rate)` as
  `(u64, f64)`), `tempo_suspects` (the frame of each suspect interval's first beat), `tempo_median`,
  `tempo_factor`, `tempo_meter`, `tempo_excluded`, `position_label`, `tempo_status`.

`shell.css` (tokens only):

```css
.tempo-controls { child-space: 4px; }
.tempo-factor { color: var(--ui-warn); }
.tempo-stems-panel { background-color: var(--ui-panel); border-width: 1px; border-color: var(--ui-tick); }
.transport-bar-position { color: var(--ui-text); }
.transport-bpm { color: var(--ui-text-dim); }
.status-tempo { color: var(--ui-text-dim); }
```

- [ ] **Step 5: Run the tests and walk through it**

Run: `cargo test -p infamous-desktop --no-default-features && cargo test -p infamous-desktop --test css_contract && cargo build -p infamous-desktop`
Expected: PASS.

Manual walkthrough (results into your report, a screenshot per theme):
`cargo run -p infamous-desktop -- --fake-audio`; create a project; import the rehearsal excerpt and
two more stems → "Analysing tempo… N %" in the status bar, then the summary; bar lines and numbers
appear, the curve lane shows the drift; zoom out → beat lines disappear, bar numbers thin to 1, 2,
4, 8 …; play → the transport shows `bar.beat` and BPM; drag a region → its edges land on beats
(bars when zoomed out); hold Alt → free; right-click a beat on the ruler → it becomes bar 1;
`Bar starts here` with the playhead on a beat does the same; ×2 → after 2 s the grid doubles, Undo →
the old grid at once (no "Analysing"); 3/4 → bar numbers change without an analysis; Stems… →
exclude one → after 2 s "Tempo from 2 of 3 stems"; exclude all → "No stems for the tempo", grid
gone; save, reopen → the grid is there before any analysis; delete `cache/` and reopen → still there.

- [ ] **Step 6: Gate and commit**

```sh
mise run rs-check
git add apps/desktop
git commit -m "feat(desktop): tempo controls, the beat grid overlay, the tempo curve lane and bar positions in the transport"
```
