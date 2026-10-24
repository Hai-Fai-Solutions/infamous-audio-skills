# Task 15 — `ui-kit`: `Waveform` view

> Task 15 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) and sections 1 and 2 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 14 · **Can run in parallel with:** 2, 4, 17 · **Shared files:** **K** (`gui/mod.rs`, token files, `widgets.css`)

One lane's waveform (spec section 5): it draws the visible columns of Task 14's `columns()` as a
filled min/max shape, in the CSS colour of the element, so the theme decides the colour. It has
three states: preparing, ready, no waveform. All geometry is a pure function, tested headless; the
view itself only calls it and fills a path.

**Files:**
- Create: `crates/ui-kit/src/gui/waveform.rs`
- Create: `crates/ui-kit/src/timeline/shape.rs` (pure geometry)
- Modify: `crates/ui-kit/src/timeline/mod.rs` (`mod shape; pub use shape::{WaveShape, wave_shape};`)
- Modify: `crates/ui-kit/src/gui/mod.rs` (`mod waveform; pub use waveform::{WaveState, Waveform};`)
- Modify: `crates/ui-kit/assets/themes/tokens-dark.css`, `tokens-light.css` (`--ui-wave`, `--ui-wave-dim`)
- Modify: `crates/ui-kit/assets/themes/widgets.css` (the `waveform` rules)
- Modify: `crates/ui-kit/tests/theme_contract.rs` — its `view_classes()` scan is a fixed
  `include_str!` list: `waveform.rs` must be added or `.waveform-note` fails the contract;
  and `inaudible` must join `STYLED_ELSEWHERE`, because the class is toggled by the *caller*
  (Task 20's editor) outside ui-kit, so no view in this crate sets it.

**Interfaces:**
- Consumes: Task 14 (`Viewport`, `PeakLevels`, `Column`, `columns`).
- Produces:
  - `timeline::WaveShape { pub top: Vec<(f32, f32)>, pub bottom: Vec<(f32, f32)> }` and
    `wave_shape(columns: &[Column], x: f32, y: f32, w: f32, h: f32) -> WaveShape` — for column *i*,
    `top[i] = (x + i + 0.5, mid − max · h/2)`, `bottom[i] = (x + i + 0.5, mid − min · h/2)`; a column
    thinner than one physical pixel is widened to 1 px so silence is a visible line
  - `gui::WaveState` — `Clone`: `Preparing`, `Ready(Arc<dyn PeakLevels + Send + Sync>)`, `Failed`
  - `gui::Waveform::new(cx, state: Signal<WaveState>, viewport: Signal<Viewport>) -> Handle<Waveform>`
    — element name `waveform`; a child label `waveform-note` shows "preparing…" / "no waveform"
    (hidden when ready); class `inaudible` is set by the caller (`.toggle_class`)
- Tokens: `--ui-wave` (dark `#7cc4ff`, light `#2a6fa8`), `--ui-wave-dim` (dark `#4a5a6a`, light `#a9b8c6`)

- [ ] **Step 1: Write the failing tests**

`timeline/shape.rs`:

```rust
//! The outline of a waveform: top and bottom points per pixel column.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Column;

    #[test]
    fn a_full_scale_column_spans_the_lane() {
        let s = wave_shape(&[Column { min: -1.0, max: 1.0 }], 10.0, 0.0, 100.0, 40.0);
        assert_eq!(s.top, vec![(10.5, 0.0)]);
        assert_eq!(s.bottom, vec![(10.5, 40.0)]);
    }

    #[test]
    fn silence_is_still_a_visible_line() {
        let s = wave_shape(&[Column { min: 0.0, max: 0.0 }], 0.0, 0.0, 100.0, 40.0);
        let (top, bottom) = (s.top[0].1, s.bottom[0].1);
        assert!((bottom - top - 1.0).abs() < 1e-6, "one pixel tall");
    }

    #[test]
    fn columns_beyond_the_lane_width_are_dropped() {
        let cols = vec![Column { min: -0.5, max: 0.5 }; 50];
        let s = wave_shape(&cols, 0.0, 0.0, 20.0, 10.0);
        assert_eq!(s.top.len(), 20);
    }
}
```

`gui/waveform.rs` tests (headless harness):

```rust
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::gui::testing::Harness;
    use crate::timeline::{PeakLevels, Viewport};

    struct Flat;
    impl PeakLevels for Flat {
        fn frames(&self) -> u64 { 1_280 }
        fn level_count(&self) -> usize { 1 }
        fn bucket_frames(&self, _: usize) -> u64 { 128 }
        fn level_len(&self, _: usize) -> usize { 10 }
        fn pair(&self, _: usize, _: usize) -> (i16, i16) { (-100, 100) }
    }

    fn note_text(h: &mut Harness, entity: Entity) -> Option<String> {
        h.cx().with_current(entity, |cx| cx.try_data::<Waveform>().map(|w| w.note.get()))
    }

    #[test]
    fn the_note_follows_the_state() {
        let mut h = Harness::new();
        let state = Signal::new(WaveState::Preparing);
        let view = Signal::new(Viewport::new(1_280, 10.0, 128.0));
        let w = Waveform::new(h.cx(), state, view).entity();
        h.sync();
        assert_eq!(note_text(&mut h, w).as_deref(), Some("preparing…"));
        state.set(WaveState::Failed);
        h.sync();
        assert_eq!(note_text(&mut h, w).as_deref(), Some("no waveform"));
        state.set(WaveState::Ready(Arc::new(Flat)));
        h.sync();
        assert_eq!(note_text(&mut h, w).as_deref(), Some(""));
    }

    #[test]
    fn the_element_is_named_waveform_for_the_stylesheet() {
        let mut h = Harness::new();
        let w = Waveform::new(h.cx(), Signal::new(WaveState::Preparing), Signal::new(Viewport::new(1, 1.0, 128.0))).entity();
        // `Context` has no `element()` method: the element name lives on Vizia's
        // crate-private `ViewHandler`. The public read is
        // `EventContext::get_entity_by_element_id`, which walks the subtree of the
        // current entity (the entity itself included) comparing view element names.
        let cx = EventContext::new_with_current(h.cx(), w);
        assert_eq!(cx.get_entity_by_element_id("waveform"), Some(w));
    }
}
```

(Use the signal constructor `Signal::new`; `Harness::sync` delivers the sync tick. There is
no "read the element name" call in api-inventory.md section 1 or in the meter tests — the
plan originally claimed both; the real call is `EventContext::get_entity_by_element_id`,
as above.)

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-ui-kit --features test-support waveform && cargo test -p infamous-ui-kit --no-default-features shape`
Expected: FAIL to compile — `wave_shape`, `Waveform`, `WaveState` not found.

- [ ] **Step 3: Implement**

`shape.rs`:

```rust
use crate::timeline::Column;

/// The outline of a waveform, left to right.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WaveShape {
    /// The upper edge, one point per column.
    pub top: Vec<(f32, f32)>,
    /// The lower edge, one point per column.
    pub bottom: Vec<(f32, f32)>,
}

/// The outline of `columns` in the box `x, y, w, h`; at least one pixel tall everywhere.
pub fn wave_shape(columns: &[Column], x: f32, y: f32, w: f32, h: f32) -> WaveShape {
    let mid = y + h / 2.0;
    let half = h / 2.0;
    let count = columns.len().min(w.max(0.0).floor() as usize);
    let mut shape = WaveShape { top: Vec::with_capacity(count), bottom: Vec::with_capacity(count) };
    for (i, c) in columns.iter().take(count).enumerate() {
        let cx = x + i as f32 + 0.5;
        let mut top = mid - c.max.clamp(-1.0, 1.0) * half;
        let mut bottom = mid - c.min.clamp(-1.0, 1.0) * half;
        if bottom - top < 1.0 {
            let centre = (top + bottom) / 2.0;
            top = centre - 0.5;
            bottom = centre + 0.5;
        }
        shape.top.push((cx, top));
        shape.bottom.push((cx, bottom));
    }
    shape
}
```

`gui/waveform.rs`: a `View` with fields `state: Signal<WaveState>`, `viewport: Signal<Viewport>`,
`note: Signal<String>` (the label's text), and a `columns: RefCell<Vec<Column>>` scratch buffer.
- `new` builds the element and a `Label::new(cx, note).class("waveform-note")`, and binds
  `state` so the note is `"preparing…"`, `"no waveform"` or `""` (and the label is hidden when
  empty: `.display(...)` bound to the note being non-empty).
- `draw`: `cx.draw_background(canvas)`; if `Ready(data)`: compute `columns(&*data, &viewport, …)`
  into the scratch buffer with the viewport as the caller gives it (logical pixels: one column per
  logical pixel; the editor keeps the viewport's width equal to the lane's logical width, Task 20),
  build `wave_shape(&columns, 0.0, 0.0, viewport.width_px(), bounds.h / scale)` and map every point
  to `(bounds.x + px · scale, bounds.y + py · scale)` with `scale = cx.scale_factor()`; make one
  closed path (top points left to right, bottom points right to left) and fill it with
  `cx.font_color()`; then `cx.draw_border(canvas)`.
  Build the path with **`vg::PathBuilder`**, not `vg::Path`: the inventory's "`vg::Path` *is*
  `skia_safe::Path`" is true, but skia-safe 0.93.1's `Path` is a `Handle<SkPath>` with no
  `move_to`/`line_to`/`close` — those live on `PathBuilder`, whose `detach()` yields the `Path`
  that `canvas.draw_path` takes (this is what vizia's own `DrawContext::build_path` does). The
  paint is `vg::Paint::default()` + `set_color(…)` + `set_anti_alias(true)`.
- A change of `state` or `viewport` requests a redraw. From inside `event` the usable call is
  `EventContext::needs_redraw()` (inventory §1 records the `DrawContext` one, which is only
  callable during `draw`); both insert the current entity into the parent window's
  `redraw_list`. Compare-then-set: remember the last `(ready-payload, viewport)` pair and only
  call it when it changed — `Signal::set` runs no code of its own, so the view pulls the signals
  on the sync tick, like the meter and the slider.

Tokens in both theme files; `widgets.css`:

```css
waveform {
    color: var(--ui-wave);
    background-color: var(--ui-panel);
    height: 1s;
}

waveform.inaudible {
    color: var(--ui-wave-dim);
}

waveform .waveform-note {
    color: var(--ui-text-dim);
    left: 1s;
    right: 1s;
    top: 1s;
    bottom: 1s;
}
```

- [ ] **Step 4: Run the tests, then measure**

Run the commands of Step 2, then `cargo test -p infamous-ui-kit --test theme_contract`.
Expected: PASS.

Measure: add `#[test] #[ignore] fn columns_for_eight_lanes_at_1920_px_are_fast()` in
`timeline/peaks.rs` that times `columns()` for 8 lanes × 1920 px over a 3-hour flat source and
prints the time; run it once with `cargo test --release -p infamous-ui-kit --no-default-features -- --ignored --nocapture columns_for_eight`
and put the number in your report (target from the spec: under 2 ms in total).

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): a waveform view drawn in the theme's colour, with preparing and failed states"
```

**Manual check:** none in this task (the editor tab of Task 20 shows it).
