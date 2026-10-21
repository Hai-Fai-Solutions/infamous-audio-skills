# Task 13 — `ui-kit`: `BeatGridOverlay`, `TempoCurve`, bar labels on the `Ruler`

> Task 13 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) and sections 1–2 of [`api-inventory.md`](api-inventory.md) and of sub-project 5's `api-inventory.md` (Vizia drawing and pointer API) first.
>
> **Depends on:** 12 · **Can run in parallel with:** 2, 7 · **Shared files:** **K** (`gui/mod.rs`, token files, `widgets.css`), `gui/ruler.rs`, `gui/timeline_event.rs`

Three thin views over Task 12 (spec section 5):

- **`BeatGridOverlay`** — custom `draw`: bar lines in the element's `border-color`
  (`--ui-grid-bar`), beat lines in its `color` (`--ui-grid-beat`), 1 px each; it ignores the
  pointer (`hoverable(false)`), so the region bar and lanes underneath keep their gestures.
- **`TempoCurve`** — custom `draw`: the curve as a 1.5 px polyline in `color` (`--ui-tempo`),
  suspect dots (r = 2 px) in `border-color` (`--ui-warn`); a `Label` child with the median; while
  hovering, a second `Label` (`tempo-hover`) shows the text a host closure returns for the frame
  under the pointer ("bar 34: 126.2 BPM").
- **`Ruler`** learns bar labels: a `bars: Signal<Vec<GridLine>>`; when it is non-empty the ruler
  labels bars (`bar_labels`, ≥ 40 px apart) instead of times. A **right-click** on the ruler emits
  `TimelineEvent::RulerContext(frame)` (the app turns it into "bar starts here").

**Files:**
- Create: `crates/ui-kit/src/gui/beat_grid.rs`, `crates/ui-kit/src/gui/tempo_curve.rs`
- Modify: `crates/ui-kit/src/gui/ruler.rs`, `gui/timeline_event.rs` (`RulerContext(u64)`), `gui/mod.rs`
- Modify: `crates/ui-kit/assets/themes/tokens-dark.css`, `tokens-light.css` (`--ui-grid-bar`,
  `--ui-grid-beat`, `--ui-tempo`), `widgets.css`

**Interfaces** (`infamous_ui_kit::gui`):
- `BeatGridOverlay::new(cx, viewport: Signal<Viewport>, beats: Signal<Vec<GridBeat>>) -> Handle<BeatGridOverlay>` — element `beat-grid`; `#[cfg(test)] fn lines(&self) -> Vec<GridLine>`
- `TempoCurve::new(cx, viewport: Signal<Viewport>, curve: Signal<Vec<(u64, f64)>>, suspects: Signal<Vec<u64>>, median: Signal<Option<f64>>, hover: Rc<dyn Fn(u64) -> Option<String>>) -> Handle<TempoCurve>` — element `tempo-curve`, 28 px; `#[cfg(test)] fn points(&self) -> Vec<(f32, f32)>`, `fn hover_text(&self) -> String`
- `Ruler::new` gains a `bars: Signal<Vec<GridBeat>>` parameter (all callers of sub-project 5 pass an empty signal until Task 15); `#[cfg(test)] fn labels(&self) -> Vec<String>` (exists since sub-project 5) returns bar numbers when bars are given
- `TimelineEvent::RulerContext(u64)`
- Tokens: `--ui-grid-bar` (dark `#4a505b`, light `#b9c0ca`), `--ui-grid-beat` (dark `#2f333a`, light `#dde2e8`), `--ui-tempo` (= the `--ui-accent` value of each theme)

- [ ] **Step 1: Write the failing tests**

`gui/beat_grid.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::testing::Harness;
    use crate::timeline::{GridBeat, Viewport};

    #[test]
    fn the_overlay_draws_what_the_grid_model_says() {
        let mut h = Harness::new();
        let beats: Vec<GridBeat> = (0..64).map(|i| GridBeat { frame: i * 24_000, bar: (i % 4 == 0).then(|| (i / 4 + 1) as i64) }).collect();
        let view = Signal::new(Viewport::new(1_536_000, 1_000.0, 128.0));
        let e = BeatGridOverlay::new(h.cx(), view, Signal::new(beats.clone())).entity();
        h.sync();
        let lines = h.cx().with_current(e, |cx| cx.try_data::<BeatGridOverlay>().map(|o| o.lines())).unwrap();
        assert_eq!(lines, crate::timeline::grid_lines(&beats, &view.get()));
    }

    #[test]
    fn the_overlay_lets_the_pointer_through() {
        let mut h = Harness::new();
        let e = BeatGridOverlay::new(h.cx(), Signal::new(Viewport::new(1, 1.0, 128.0)), Signal::new(Vec::new())).entity();
        assert!(!h.cx().with_current(e, |cx| cx.is_hoverable()), "hoverable(false)");
    }
}
```

`gui/tempo_curve.rs`:

```rust
#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::gui::testing::Harness;
    use crate::timeline::Viewport;

    #[test]
    fn the_curve_follows_its_signals_and_the_hover_asks_the_host() {
        let mut h = Harness::new();
        let view = Signal::new(Viewport::new(400_000, 400.0, 128.0));
        let curve = Signal::new(vec![(0_u64, 100.0), (100_000, 120.0)]);
        let e = TempoCurve::new(h.cx(), view, curve, Signal::new(vec![]), Signal::new(Some(110.0)),
            Rc::new(|frame| Some(format!("at {frame}"))))
            .entity();
        h.set_bounds(e, BoundingBox { x: 0.0, y: 0.0, w: 400.0, h: 28.0 });
        h.sync();
        let points = h.cx().with_current(e, |cx| cx.try_data::<TempoCurve>().map(|c| c.points())).unwrap();
        assert_eq!(points.len(), 2);
        h.move_to(50.0, 10.0);
        let text = h.cx().with_current(e, |cx| cx.try_data::<TempoCurve>().map(|c| c.hover_text())).unwrap();
        assert_eq!(text, "at 50000");
    }
}
```

`gui/ruler.rs` (add to the module's tests):

```rust
    #[test]
    fn with_bars_the_ruler_labels_bars() {
        let mut h = Harness::new();
        let beats: Vec<GridBeat> = (0..256).map(|i| GridBeat { frame: i * 24_000, bar: (i % 4 == 0).then(|| (i / 4 + 1) as i64) }).collect();
        let view = Signal::new(Viewport::new(256 * 24_000, 1_000.0, 128.0));
        let e = Ruler::new(h.cx(), view, 48_000, Signal::new(None), Signal::new(beats)).entity();
        h.sync();
        let labels = h.cx().with_current(e, |cx| cx.try_data::<Ruler>().map(|r| r.labels())).unwrap();
        assert_eq!(&labels[..3], &["1".to_owned(), "5".to_owned(), "9".to_owned()]);
    }

    #[test]
    fn a_right_click_asks_for_the_beat_context() {
        let mut h = Harness::new();
        let (e, seen) = ruler(&mut h, 128_000); // the module's helper; give it an empty bars signal
        h.press_button_at(MouseButton::Right, 250.0, 10.0);
        h.release_button(MouseButton::Right);
        assert!(seen.borrow().contains(&TimelineEvent::RulerContext(32_000)));
        let _ = e;
    }
```

(If the harness has no right-button helpers, send `WindowEvent::MouseDown(MouseButton::Right)` with
the cursor placed by `move_to`, as the inventory describes.)

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-ui-kit --features test-support -- beat_grid tempo_curve ruler`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

- `BeatGridOverlay`: fields `viewport`, `beats`, `lines: RefCell<Vec<GridLine>>`; a `Binding` on
  both signals recomputes `lines` with `grid_lines` and requests a redraw; `draw` strokes each line
  from top to bottom of the bounds (`x = bounds.x + line.px · scale`), `strong` with
  `cx.border_color()`, the rest with `cx.font_color()`. Built with `.hoverable(false)` and
  `position_type(Absolute)` so it overlays its parent.
- `TempoCurve`: `points` from `curve_points(curve, viewport, 28)`; suspects as dots at their frame's
  x on the curve's y (interpolated between neighbouring points); the median label at `median_y`;
  `MouseMove` → `frame_at(x)` → `hover(frame)` → the hover label's text and position; `MouseLeave`
  hides it. Colours from `font_color` / `border_color`.
- `Ruler`: the extra signal; when `bars` is non-empty its tick labels are
  `bar_labels(&bars, &viewport, 40.0)` with `label.to_string()`; otherwise the time ticks of
  sub-project 5. `MouseDown(Right)` emits `RulerContext(viewport.frame_at(x))` and does nothing else.
- Every existing `Ruler::new` caller in ui-kit tests passes `Signal::new(Vec::new())`.

`widgets.css`:

```css
beat-grid { color: var(--ui-grid-beat); border-color: var(--ui-grid-bar); }
tempo-curve { height: 28px; color: var(--ui-tempo); border-color: var(--ui-warn); background-color: var(--ui-surface); }
tempo-curve .tempo-median { color: var(--ui-text-dim); font-size: 10; }
tempo-curve .tempo-hover { color: var(--ui-text); background-color: var(--ui-panel); font-size: 11; }
```

(`border-color` without `border-width` draws no border in Vizia — the overlay only reads it as a
colour. If Vizia does draw it, set `border-width: 0px` explicitly and say so.)

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-ui-kit --features test-support && cargo test -p infamous-ui-kit --test theme_contract`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): the beat grid overlay, the tempo curve lane and bar labels on the ruler"
```
