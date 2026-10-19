# Task 13 — M1 (meter), M10, I8 (meter range): the meter

> Task 13 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Tasks 1, 8 · **Can run in parallel with:** Tasks 14, 15, 16 · **Shared files:** `assets/themes/widgets.css` (**C**: this task owns the meter rules in round 5)
> **Gates:** Task 18 (the gallery shows a custom-range meter)

**The gaps.** (M1, probed) `MeterBallistics::new(Level, f32::NAN, 0.0)` and `new(Level, 0.0, -3000.0)`
**panic** in `advance` (`meter.rs:75`, `f32::clamp` with NaN or inverted bounds); `new(.., -10.0, -10.0)` gives
`fill() == 1` (division by zero, `meter.rs:134`); an inverted range gives `-0`. (M10) the hot threshold
`HOT_DB = -6` makes a gain-reduction meter permanently `hot` and relies on CSS rule order to show the warn
colour; the numeric accessibility value changes every 33 ms tick (screen-reader chatter); the 2 px hold marker
is positioned at `left: hold%`, so at 100 % it may overhang the track (layout unverified visually). (I8) the
meter range is fixed to −60..0 / 0..24: `Meter::new(cx, source, kind, name)` offers only the two defaults.
The vertical meter is **deferred** (decision D1; Task 21 amends the spec).

**Files:**
- Modify: `crates/ui-kit/src/model/meter.rs`, `model/mod.rs` (export), `crates/ui-kit/src/gui/meter.rs`
- Modify: `crates/ui-kit/assets/themes/widgets.css` (meter rules only)

**Interfaces (Produces):**

```rust
// model/meter.rs
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MeterError { #[error("meter range must be finite")] NotFinite, #[error("floor must be below ceiling")] EmptyRange }
impl MeterBallistics { pub fn new(kind: MeterKind, floor_db: f32, ceiling_db: f32) -> Result<Self, MeterError>; } // level()/gain_reduction() stay infallible
// gui/meter.rs — Meter::new keeps its signature (the gallery is not touched in this round)
impl Meter { pub fn with_range(cx: &mut Context, source: Rc<dyn MeterSource>, kind: MeterKind, name: &str, floor_db: f32, ceiling_db: f32) -> Result<Handle<'_, Self>, MeterError>; }
```

Use the real parameter types of `Meter::new` (read `gui/meter.rs:33`); the line above is the shape.

- [ ] **Step 1: Write the failing tests**

Model: `a_nan_range_is_an_error`, `an_inverted_or_empty_range_is_an_error`, `advance_never_panics_on_nan_readings`
(reading NaN/±inf holds the last level), `fill_stays_in_zero_to_one`, `a_custom_range_maps_the_reading_to_the_fill`
(e.g. −30..6 dB). View: `a_level_meter_is_hot_above_the_threshold`, `a_gain_reduction_meter_is_never_hot`
(the class `hot` is absent for any reading), `the_accessibility_value_changes_only_by_half_a_decibel_or_on_clip`
(drive 20 ticks of ±0.05 dB noise → ≤ 1 numeric-value change; read via `tree_updates` like the toggle test),
`with_range_builds_and_reports_errors`.

- [ ] **Step 2: Run — expect FAIL** (compile, then the hot/chatter assertions).

- [ ] **Step 3: Implement.** Validate in `new`. Set `hot` only for `MeterKind::Level`; remove the
CSS-order dependency from `widgets.css` (the `.ui-meter.gain-reduction` rule no longer needs to override
`hot`). Update the a11y numeric value only when `|Δ| ≥ 0.5 dB` or the clip latch changes; keep `text_value`
in step. For the hold marker, **only if** a pure-CSS fix is obviously correct (`margin-left: -2px` or a
`min`/`clamp`-style bound that Vizia's CSS supports), apply it; otherwise leave it and record "overhang at
100 % unverified, needs a display" in your report. Task 8's class cross-check must stay green.

- [ ] **Step 4: Gates**: as Task 9 plus `cargo test -p infamous-ui-kit --test theme_contract`.

- [ ] **Step 5: Mutation checks:** make `new` accept NaN → `a_nan_range_is_an_error` fails; set `hot` for
gain-reduction again → its test fails. Restore from copies.

- [ ] **Step 6: Commit**

```bash
git add crates/ui-kit
git commit -m "fix(ui-kit): validated meter ballistics, configurable range, quiet accessibility value (review M1, M10, I8)"
```
