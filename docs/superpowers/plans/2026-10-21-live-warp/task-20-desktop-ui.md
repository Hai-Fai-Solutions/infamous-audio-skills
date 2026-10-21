# Task 20 — Desktop: transport controls, Warp panel, export option

> Task 20 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) and section 3 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 19 · **Can run in parallel with:** none · **Shared files:** **D** (`ui/mod.rs`, `ui/state.rs`, `assets/shell.css`), `ui/transport.rs`, `ui/region_export.rs`, the mix export dialog

The visible part (spec sections 1 and 6):

- **Transport:** a speed control (ui-kit `labeled_slider`, 50–150 %, 1 % steps, double-click → 100 %),
  a "Steady" toggle with its target BPM (− / value / + in 0.5 BPM steps; turning it on sends the rounded
  median), and transpose (− / value / +, −12…+12). Each change sends its `Set…` command; a drag of the
  speed slider sends commands as it moves (no gesture: listening settings are not undo steps).
- **Warp panel** (opened from a "Warp…" button next to the controls): the smoothing method (ui-kit
  `Selector` in its previous/next form over the seven names), the jitter tolerance (slider 5–30 ms),
  the stretcher (two-way selector Signalsmith / Bungee).
- **Status:** `PracticeView::status_line` as a dim line next to the tempo summary of 6a.
- **Exports:** the mix export and the region export dialog get "As heard (80 %, steady 124 BPM, +2 st)"
  / "Original"; "As heard" is preselected when the settings are not neutral; neutral shows only
  "Original" (nothing to choose). After a steady export the status shows `VerifyReport::summary`.

Headless decisions live in `apps/desktop/src/practice_ui.rs` and are tested; the views are thin.

**Files:**
- Create: `apps/desktop/src/practice_ui.rs`, `apps/desktop/src/ui/warp_panel.rs`
- Modify: `ui/transport.rs`, `ui/region_export.rs`, the mix export flow (`ui/mod.rs` `export_mix`), `ui/state.rs` (signals), `ui/mod.rs` (`ShellEvent::Practice(PracticeMsg)`), `assets/shell.css`

**Interfaces:**
- `practice_ui::as_heard_label(settings: &PracticeSettings) -> Option<String>` — `None` when neutral; else "As heard (80 %, steady 124 BPM, +2 st)" listing only the active parts
- `practice_ui::steady_toggle(model: &AppModel) -> Option<Command>` — on: `SetSteadyTempo(Some(rounded median))` (`None` without a grid: the button is disabled), off: `SetSteadyTempo(None)`
- `practice_ui::step_target(current: f64, up: bool) -> f64` — ±0.5, clamped to 40…240
- `PracticeMsg::{Speed(f64), SpeedReset, ToggleSteady, Target(bool), Transpose(bool), Method(SmoothingMethod), Jitter(u8), Stretcher(StretcherKind), OpenWarpPanel, CloseWarpPanel}`

- [ ] **Step 1: Write the failing tests** (`practice_ui.rs`):

```rust
#[cfg(test)]
mod tests {
    use infamous_application::Command;
    use infamous_domain::{AnalysisKey, AppSettings, BeatGrid, PracticeSettings, Semitones, Speed, SteadyTempo};
    use infamous_units::FrameCount;

    use super::*;
    use crate::model::AppModel;

    #[test]
    fn the_as_heard_label_lists_only_what_is_active() {
        assert_eq!(as_heard_label(&PracticeSettings::default()), None);
        let s = PracticeSettings { speed: Speed::new(0.8).unwrap(), steady: Some(SteadyTempo::new(124.0).unwrap()), transpose: Semitones::new(2).unwrap(), ..PracticeSettings::default() };
        assert_eq!(as_heard_label(&s).as_deref(), Some("As heard (80 %, steady 124 BPM, +2 st)"));
        let down = PracticeSettings { transpose: Semitones::new(-3).unwrap(), ..PracticeSettings::default() };
        assert_eq!(as_heard_label(&down).as_deref(), Some("As heard (−3 st)"));
    }

    #[test]
    fn steady_starts_at_the_rounded_median_and_needs_a_grid() {
        let mut m = AppModel::new(AppSettings::default());
        assert_eq!(steady_toggle(&m), None, "no grid, no steady");
        let beats = (0..20).map(|i| FrameCount(i * 23_200)).collect(); // 124.1 BPM
        m.tempo.grid = Some(BeatGrid::new(AnalysisKey::parse("k"), beats, 124.0).unwrap());
        m.transport.sample_rate = infamous_units::SampleRate(48_000);
        assert_eq!(steady_toggle(&m), Some(Command::SetSteadyTempo(Some(124.0))));
        m.practice.settings.steady = Some(SteadyTempo::new(124.0).unwrap());
        assert_eq!(steady_toggle(&m), Some(Command::SetSteadyTempo(None)));
    }

    #[test]
    fn the_target_steps_by_half_a_bpm_inside_its_range() {
        assert_eq!(step_target(124.0, true), 124.5);
        assert_eq!(step_target(40.0, false), 40.0);
        assert_eq!(step_target(240.0, true), 240.0);
    }
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-desktop --no-default-features practice_ui`; FAIL to compile.

- [ ] **Step 3: Implement** the three functions, then the views: the transport row (slider, toggle,
  steppers; the steady button disabled without a grid), the Warp panel, the two export dialogs'
  choice (a two-way `Selector`), the status line and the verify summary after an export (from
  `ExportFinished` / `RegionExported`). Root: `ShellEvent::Practice(msg)` → the matching command
  through `Ui::send`. CSS with tokens only.

- [ ] **Step 4: Run the tests and walk through it**

Run: `cargo test -p infamous-desktop --no-default-features && cargo test -p infamous-desktop --test css_contract && cargo build -p infamous-desktop`; PASS.

Manual walkthrough (report, screenshots in both themes): play a rehearsal; drag speed to 70 % →
slower, same pitch, the playhead slows, regions and the grid stay put; Steady → the band plays at the
rounded median, the grid stays where they played; set a target 8 % away → the warning; transpose
+2 → higher, same speed; Warp… → switch the method to Kalman and the stretcher to Bungee → playback
goes on after a short fade; seek and loop while stretched → no gaps; Undo after a fader move does not
touch the speed; save, reopen → the settings are back, the project is not marked unsaved; export a
region as heard → `-70pct-124bpm+2st` in the name, the verify line after it; export "Original" → no
suffix; return everything to neutral → the export dialog offers only "Original".

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add apps/desktop
git commit -m "feat(desktop): speed, steady tempo and transpose in the transport, the Warp panel and as-heard exports"
```
