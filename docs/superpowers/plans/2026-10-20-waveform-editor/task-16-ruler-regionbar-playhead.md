# Task 16 — `ui-kit`: `Ruler`, `RegionBar`, `Playhead` views

> Task 16 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) and sections 1 and 2 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 14 · **Can run in parallel with:** 5, 11 · **Shared files:** **K** (`gui/mod.rs`, token files, `widgets.css`)

The interactive parts of the timeline (spec sections 5 and 6). They are built from plain elements
positioned in pixels, so the theme colours them through classes (`region-box c3` →
`--ui-region-3`) and no custom drawing is needed. Every pointer decision comes from Task 14
(`layout`, `hit`, `Drag`, `ticks`); the views only translate pointer events into
**`TimelineEvent`s that they emit upward** — the app's model turns those into commands.

Gestures (spec section 6):

| Where | Gesture | Emitted |
|---|---|---|
| ruler | click | `Seek(frame)` |
| ruler | drag | `LoopPreview { start, end }` while moving, `LoopSet { start, end }` on release |
| region bar | press on empty / body / edge | `RegionGestureBegin` |
| region bar | move while pressed | `RegionDrag(DragOutcome)` (only when it changed) |
| region bar | release | `RegionGestureEnd` |
| region bar | Esc while pressed | `RegionGestureCancel` (the release that follows emits nothing) |
| region bar | click without moving (≤ 3 px) | `RegionClicked(key)` instead of a drag |
| region bar | double-click on a region | `RegionLoop(key)` |

**Files:**
- Create: `crates/ui-kit/src/gui/timeline_event.rs`, `ruler.rs`, `region_bar.rs`, `playhead.rs`
- Modify: `crates/ui-kit/src/gui/mod.rs` (modules and `pub use`)
- Modify: `crates/ui-kit/tests/theme_contract.rs` — **correction:** its `view_classes()` file
  list is hard-coded (the same reason Task 15 modified it); the four new view files must join
  it or `every_ui_class_selector_is_set_by_a_view_and_every_view_class_has_a_rule` fails with
  "styled by widgets.css but set by no view".
- Modify: `crates/ui-kit/assets/themes/tokens-dark.css`, `tokens-light.css` (`--ui-region-0` … `-7`,
  `--ui-playhead`)
- Modify: `crates/ui-kit/assets/themes/widgets.css` (the rules below)

**Interfaces:**
- Consumes: Task 14 (`Viewport`, `ticks`, `RegionBox`, `layout`, `hit`, `Hit`, `Drag`, `DragOutcome`).
- Produces (in `infamous_ui_kit::gui`):
  - `pub enum TimelineEvent { Seek(u64), LoopPreview { start: u64, end: u64 }, LoopSet { start: u64, end: u64 }, RegionGestureBegin, RegionDrag(DragOutcome), RegionGestureEnd, RegionGestureCancel, RegionClicked(u32), RegionLoop(u32) }` — `Debug, Clone, PartialEq`
  - `pub struct RegionLabel { pub key: u32, pub start: u64, pub end: u64, pub name: String, pub colour: u8, pub selected: bool, pub past_end: bool }` — `Clone, PartialEq, Debug`
  - `Ruler::new(cx, viewport: Signal<Viewport>, rate: u32, loop_range: Signal<Option<(u64, u64)>>) -> Handle<Ruler>` — element `ruler`; ticks from `ticks(viewport, rate, 80.0)` — the view passes a fixed **80 px** minimum label gap, the headless ruler tests' own convention (`ruler.rs` model tests measure against 80). **Correction:** the `the_ticks_are_labelled_in_seconds` viewport (10 s = 480 000 frames over 1 000 px) *fits* at 480 frames per px, not the assumed 128 — at 80 px the 1 s step (100 px apart) is the finest that fits, so the labels come out `0:00 0:01 0:02`; a larger minimum (e.g. 240) would coarsen real rulers for nothing.
  - `RegionBar::new(cx, viewport: Signal<Viewport>, regions: Signal<Vec<RegionLabel>>) -> Handle<RegionBar>` — element `region-bar`; rows of 18 logical px, at most 3, a `+N` label when hidden > 0
  - `Playhead::new(cx, viewport: Signal<Viewport>, position: Signal<u64>) -> Handle<Playhead>` — element `playhead`, a 1 px line at `px_of(position)`, hidden when outside the view
- Tokens (both themes; values in the token files, never in Rust): `--ui-region-0` … `--ui-region-7`
  (dark: the v0.11.0 palette `#e57373 #64b5f6 #81c784 #ffb74d #ba68c8 #4db6ac #f06292 #a1887f`;
  light: the same hues darkened for contrast on a light panel — pick values with a contrast ratio
  ≥ 3:1 against `--ui-panel` of the light theme and note them in your report), `--ui-playhead`
  (`--ui-accent` value of each theme). **Chosen light values** (Material dark variants of the
  same hues; ratios against the light `--ui-panel` `#ffffff`):
  `#c62828 #1565c0 #2e7d32 #ef6c00 #6a1b9a #00695c #ad1457 #5d4037` — 5.62, 5.75, 5.13, 3.08,
  9.39, 6.61, 6.97, 9.32. **Round 4 correction:** light `--ui-region-3` is `#bf360c` (5.60 on
  white), darkened from `#ef6c00` (3.08) because `.region-name` paints `--ui-on-accent` (white)
  on it and 11 px text needs 4.5:1; `theme_contract`'s `TEXT_PAIRS` now pins
  `--ui-on-accent` on all eight region fills in both themes.

- [ ] **Step 1: Write the failing tests**

Each view file has harness tests. They need a parent model that records emitted
`TimelineEvent`s; put it in `gui/timeline_event.rs` under `#[cfg(test)]`:

```rust
#[cfg(test)]
pub(crate) mod recorder {
    use std::cell::RefCell;
    use std::rc::Rc;

    use vizia_core::prelude::*;

    use super::TimelineEvent;

    /// A model at the root that keeps every `TimelineEvent` it sees.
    pub(crate) struct Recorder(pub Rc<RefCell<Vec<TimelineEvent>>>);

    impl Model for Recorder {
        fn event(&mut self, _cx: &mut EventContext, event: &mut Event) {
            event.map(|e: &TimelineEvent, _| self.0.borrow_mut().push(e.clone()));
        }
    }
}
```

(If the harness's root does not see events emitted by a child, build the view inside a
`Recorder`-owning parent the way `api-inventory.md` section 2 says events bubble. **Verified:**
`cx.emit` targets the current entity with `Propagation::Up`, so a `Recorder` built into the
harness's root — before the view — sees every event the view emits.)

`region_bar.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::gui::testing::Harness;
    use crate::gui::timeline_event::recorder::Recorder;
    use crate::timeline::{DragOutcome, Viewport};

    fn bar(h: &mut Harness, regions: Vec<RegionLabel>) -> (Entity, Rc<RefCell<Vec<TimelineEvent>>>) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        Recorder(Rc::clone(&seen)).build(h.cx());
        // 1 000 px over 128 000 frames: 128 frames per pixel.
        let view = Signal::new(Viewport::new(128_000, 1_000.0, 128.0));
        let e = RegionBar::new(h.cx(), view, Signal::new(regions)).entity();
        h.set_bounds(e, BoundingBox { x: 0.0, y: 0.0, w: 1_000.0, h: 54.0 });
        (e, seen)
    }

    fn label(key: u32, start_px: u64, end_px: u64) -> RegionLabel {
        RegionLabel { key, start: start_px * 128, end: end_px * 128, name: format!("R{key}"), colour: 0, selected: false, past_end: false }
    }

    #[test]
    fn a_drag_on_empty_space_creates_a_region_in_one_gesture() {
        let mut h = Harness::new();
        let (_, seen) = bar(&mut h, vec![]);
        h.press_at(100.0, 5.0);
        h.move_to(300.0, 5.0);
        h.release();
        let seen = seen.borrow();
        assert_eq!(seen.first(), Some(&TimelineEvent::RegionGestureBegin));
        assert!(seen.contains(&TimelineEvent::RegionDrag(DragOutcome::Create { start: 12_800, end: 38_400 })));
        assert_eq!(seen.last(), Some(&TimelineEvent::RegionGestureEnd));
    }

    #[test]
    fn a_short_click_selects_instead_of_moving() {
        let mut h = Harness::new();
        let (_, seen) = bar(&mut h, vec![label(4, 100, 300)]);
        h.click_at(200.0, 5.0);
        assert_eq!(seen.borrow().as_slice(), &[TimelineEvent::RegionClicked(4)]);
    }

    #[test]
    fn escape_cancels_the_drag_and_the_release_emits_nothing() {
        let mut h = Harness::new();
        let (e, seen) = bar(&mut h, vec![label(4, 100, 300)]);
        h.press_at(200.0, 5.0);
        h.move_to(250.0, 5.0);
        h.send(e, WindowEvent::KeyDown(Code::Escape, None));
        h.release();
        let seen = seen.borrow();
        assert_eq!(seen.last(), Some(&TimelineEvent::RegionGestureCancel));
        assert!(!seen.contains(&TimelineEvent::RegionGestureEnd));
    }

    #[test]
    fn a_double_click_asks_for_the_region_loop() {
        let mut h = Harness::new();
        let (_, seen) = bar(&mut h, vec![label(4, 100, 300)]);
        h.click_at(200.0, 5.0);
        h.click_at(200.0, 5.0);
        assert!(seen.borrow().contains(&TimelineEvent::RegionLoop(4)));
    }

    #[test]
    fn each_region_box_carries_its_colour_class() {
        let mut h = Harness::new();
        let mut l = label(1, 0, 10);
        l.colour = 5;
        let (e, _) = bar(&mut h, vec![l]);
        h.sync();
        let cx = EventContext::new_with_current(h.cx(), e);
        assert_eq!(cx.get_entities_by_class("c5").len(), 1);
    }
}
```

(The double-click test assumes two quick clicks reach Vizia's double-click detection in the
harness, inventory section 2; if the harness cannot synthesise it, send the double-click event
directly and say so. **Verified:** `Harness::route` goes through the manager's
`internal_state_updates`, which replaces the second press with `MouseDoubleClick` — the test
works as written.)

`ruler.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::gui::testing::Harness;
    use crate::gui::timeline_event::recorder::Recorder;
    use crate::timeline::Viewport;

    fn ruler(h: &mut Harness, total: u64) -> (Entity, Rc<RefCell<Vec<TimelineEvent>>>) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        Recorder(Rc::clone(&seen)).build(h.cx());
        let view = Signal::new(Viewport::new(total, 1_000.0, 128.0));
        let e = Ruler::new(h.cx(), view, 48_000, Signal::new(None)).entity();
        h.set_bounds(e, BoundingBox { x: 0.0, y: 0.0, w: 1_000.0, h: 22.0 });
        (e, seen)
    }

    #[test]
    fn a_click_seeks() {
        let mut h = Harness::new();
        let (_, seen) = ruler(&mut h, 128_000);
        h.click_at(250.0, 10.0);
        assert_eq!(seen.borrow().as_slice(), &[TimelineEvent::Seek(32_000)]);
    }

    #[test]
    fn a_drag_sets_an_ordered_loop() {
        for (from, to) in [(100.0, 300.0), (300.0, 100.0)] {
            let mut h = Harness::new();
            let (_, seen) = ruler(&mut h, 128_000);
            h.press_at(from, 10.0);
            h.move_to(to, 10.0);
            h.release();
            let seen = seen.borrow();
            assert!(seen.iter().any(|e| matches!(e, TimelineEvent::LoopPreview { .. })));
            assert_eq!(seen.last(), Some(&TimelineEvent::LoopSet { start: 12_800, end: 38_400 }));
        }
    }

    #[test]
    fn the_ticks_are_labelled_in_seconds() {
        let mut h = Harness::new();
        let (e, _) = ruler(&mut h, 48_000 * 10);
        h.sync();
        let labels: Vec<String> = h.cx().with_current(e, |cx| {
            cx.try_data::<Ruler>().map(|r| r.labels()).unwrap_or_default()
        });
        assert_eq!(&labels[..3], &["0:00".to_owned(), "0:01".to_owned(), "0:02".to_owned()]);
    }
}
```

(`Ruler::labels(&self) -> Vec<String>` is a test-only accessor over the tick texts the ruler
built; a view test reads state, not pixels. **Correction:** it must sit *below* the code that
sets classes — the `theme_contract` scanner reads each view file only up to its first literal
`#[cfg(test)]`, so an accessor (or doc-comment mention) of that form above the classes makes
every class look unset.)

`playhead.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::testing::Harness;
    use crate::timeline::Viewport;

    #[test]
    fn the_line_follows_the_position_and_hides_outside_the_view() {
        let mut h = Harness::new();
        let view = Signal::new(Viewport::new(1_000_000, 1_000.0, 128.0)); // 1 000 frames per px
        let position = Signal::new(250_000_u64);
        let e = Playhead::new(h.cx(), view, position).entity();
        h.sync();
        let state = |h: &mut Harness| h.cx().with_current(e, |cx| cx.try_data::<Playhead>().map(|p| p.line()));
        assert_eq!(state(&mut h), Some(Some(250.0)));
        let mut zoomed = view.get();
        zoomed.zoom_at(0.0, 100.0); // clamped to 128 frames per px: 0 … 128 000 are visible
        view.set(zoomed);
        h.sync();
        assert_eq!(state(&mut h), Some(None), "hidden outside the view");
        position.set(64_000);
        h.sync();
        assert_eq!(state(&mut h), Some(Some(500.0)));
    }
}
```

(`Playhead::line(&self) -> Option<f32>` is the `left` in logical px, `None` when hidden; the
view keeps it in a signal that its element is bound to.)

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-ui-kit --features test-support -- ruler region_bar playhead`
Expected: FAIL to compile — `RegionBar`, `Ruler`, `Playhead`, `TimelineEvent` not found.

- [ ] **Step 3: Implement**

`RegionBar` (the pattern for all three):
- fields: the two signals, `drag: Option<(Drag, (f32, f32), bool /*moved*/)>`,
  `last: Option<DragOutcome>`, `cancelled: bool`, and the last `RegionLayout`.
- `new`: rebuilds the children from `(viewport, regions)`. **Correction:** this vizia rev has
  no lens/`SignalGet` zip for tuples (`Binding::new` takes one `S: SignalGet<T>`), so the two
  signals become **two nested `Binding`s** — the outer on the viewport re-subscribes the inner
  on the regions. For each `Placed`, an `Element` with classes `region-box`, `c{colour}`, plus
  `selected` / `past-end`, positioned with `left(Pixels(x0))`, `width(Pixels(x1 − x0))`,
  `top(Pixels(row · 18))`, `height(Pixels(16))`, `position_type(PositionType::Absolute)` and a
  `Label` child with the name (class `region-name`); a `+N` label (class `region-more`) when
  `hidden > 0`. **Correction:** `Handle::class` takes `&str` (not a `String`), so the colour
  class comes from a `const [&str; 8]` table indexed by `colour % 8`; the eight
  `.class("c0")` … `.class("c7")` literals the contract scanner keys on live in a doc comment
  next to the table — the precedent `waveform.rs` sets for `inaudible`.
- `event`:
  - `MouseDown(Left)`: `x, y` relative to the bar's bounds (inventory section 2 says whether the
    event coordinates are absolute); `row = y / 18`; `hit(&layout, x, row)`; the original span from
    the region with that key; `Drag::begin(hit, viewport.frame_at(x), original)`;
    `cx.capture()`; remember the press point; `moved = false`; `cancelled = false`.
  - `MouseMove` while pressed: once `|dx| > 3`, `moved = true` and emit `RegionGestureBegin`
    (once); then `drag.update(frame_at(x), total)`; emit `RegionDrag(outcome)` when it differs from
    `last` and is not `Nothing`.
  - `MouseUp(Left)`: `cx.release()`; when cancelled: nothing; when moved: `RegionGestureEnd`;
    otherwise a click: `RegionClicked(key)` for a body or edge hit, nothing on empty space.
  - `KeyDown(Escape)` while pressed and moved: emit `RegionGestureCancel`, `cancelled = true`.
  - `MouseDoubleClick(Left)` over a region: `RegionLoop(key)` (hit-test freshly: Vizia
    consumed the second `MouseDown`, so the layout from the first press may be stale).
  - The bar takes keyboard focus on press — **correction:** `cx.focus_with_visibility(false)`,
    the crate-wide convention (a plain `cx.focus()` also emits `FocusVisibility`), so Esc
    reaches it.
  - **Correction:** the children (boxes, names, ticks, the loop span, the playhead line) must
    be pointer-transparent or a real (laid-out) app hover-targets the child and the
    `meta.target != cx.current()` guard drops every press; the CSS below sets
    `pointer-events: none` on them (vizia's `Label` is *not* pointer-transparent by default —
    only `TextSpan` is).

`Ruler`: children are tick `Label`s (`ruler-tick`) at `left(Pixels(px))` and an optional
`ruler-loop` element spanning the loop range; press/move/release like the bar but simpler: no move
→ `Seek`, move → `LoopPreview`/`LoopSet` with the ordered range.

`Playhead`: one `Element` (`playhead-line`) whose `left` and `display` follow
`(viewport, position)` — again two nested `Binding`s (see the `RegionBar` correction), writing
the resolved px into a `Signal<Option<f32>>` the element binds and `Playhead::line()` reads
(compare-then-set: `Signal::set` has no equality short-circuit).

CSS (`widgets.css`) — **corrections to the sketch:** the vizia property is `corner-radius`
(there is no `border-radius`), a font size needs a unit (`11px`), the playhead line fills the
bar with `height: 100%` (the proven form for an absolutely positioned child), and the
pointer-transparency rule and the `region-more` rule are additions the sketch lacked:

```css
ruler { height: 22px; background-color: var(--ui-surface); }
ruler .ruler-tick { color: var(--ui-text-dim); font-size: 11px; }
ruler .ruler-loop { background-color: var(--ui-accent-dim); height: 4px; bottom: 0px; }
region-bar { height: 54px; background-color: var(--ui-surface); }
region-bar .region-box { corner-radius: 3px; }
region-bar .region-box.selected { border-width: 2px; border-color: var(--ui-focus); }
region-bar .region-box.past-end { opacity: 0.5; }
region-bar .region-name { color: var(--ui-on-accent); font-size: 11px; left: 4px; }
region-bar .region-more { color: var(--ui-text-dim); font-size: 11px; right: 4px; }
region-bar .c0 { background-color: var(--ui-region-0); }
/* … .c1 … .c7 the same way … */
region-bar .region-box, region-bar .region-name, region-bar .region-more,
ruler .ruler-tick, ruler .ruler-loop, playhead .playhead-line { pointer-events: none; }
playhead .playhead-line { width: 1px; height: 100%; background-color: var(--ui-playhead); }
```

Write out `.c1` … `.c7` in full (no comment placeholder in the real file). "Hatched past the end"
(spec section 9) is the `past-end` opacity: Vizia CSS has no pattern fill; note this in your
report so the spec can say "dimmed".

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-ui-kit --features test-support && cargo test -p infamous-ui-kit --test theme_contract`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/ui-kit docs/superpowers/plans/2026-10-20-waveform-editor/task-16-ruler-regionbar-playhead.md
git commit -m "feat(ui-kit): ruler, region bar and playhead views that turn pointer gestures into timeline events"
```
