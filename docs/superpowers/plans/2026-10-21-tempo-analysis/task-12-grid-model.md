# Task 12 — `ui-kit`: grid lines, bar ticks, snapping, curve geometry

> Task 12 of the tempo analysis plan. Read [`shared-constraints.md`](shared-constraints.md) and section 2 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 1, 6 · **Shared files:** **K** (`timeline/mod.rs`)

Everything the grid views decide (spec section 5), headless, next to sub-project 5's timeline model.
ui-kit knows no domain type: the app hands it plain `GridBeat`s (a frame, and the bar number when
the beat starts a bar) and curve points.

**Files:**
- Create: `crates/ui-kit/src/timeline/grid.rs`, `crates/ui-kit/src/timeline/curve.rs`
- Modify: `crates/ui-kit/src/timeline/mod.rs`

**Interfaces** (`infamous_ui_kit::timeline`):
- `GridBeat { pub frame: u64, pub bar: Option<i64> }` — `bar` is `Some(n)` on beat 1 of bar *n*
- `GridLine { pub px: f32, pub strong: bool, pub label: Option<i64> }`
- `pub const MIN_LINE_PX: f32 = 6.0`, `pub const SNAP_BEAT_PX: f32 = 12.0`
- `grid_lines(beats: &[GridBeat], viewport: &Viewport) -> Vec<GridLine>` — only lines inside the view;
  beat lines (`strong: false`) only when beats are ≥ `MIN_LINE_PX` apart (median spacing); bar lines
  (`strong: true`) thinned to every 2ᵏ-th bar (counted from bar 1) until ≥ `MIN_LINE_PX` apart; a
  kept bar line carries its number in `label`
- `bar_labels(beats: &[GridBeat], viewport: &Viewport, min_label_px: f32) -> Vec<GridLine>` — the bar
  lines whose labels fit (every 1, 2, 4, 8 … bars, the smallest step whose spacing ≥ `min_label_px`)
- `SnapMode::{Free, Grid}`
- `snap(frame: u64, beats: &[GridBeat], viewport: &Viewport, mode: SnapMode) -> u64` — `Free` or no beats:
  unchanged; beats ≥ `SNAP_BEAT_PX` apart: the nearest beat; denser: the nearest bar start (or the
  nearest beat when there is no bar)
- `snap_outcome(outcome: DragOutcome, beats: &[GridBeat], viewport: &Viewport, mode: SnapMode) -> DragOutcome` —
  `Create`/`Resize`: both ends snapped, an empty result keeps the unsnapped one; `Move`: the start snapped
- `curve_points(curve: &[(u64, f64)], viewport: &Viewport, height: f32) -> Vec<(f32, f32)>` — x in px,
  y from the top: the curve's own maximum at 2 px, its minimum at `height − 2`; a flat curve in the
  middle; points outside the view dropped except one on each side (so the line reaches the edges)
- `median_y(curve: &[(u64, f64)], median: f64, height: f32) -> f32` — where the median label sits

- [ ] **Step 1: Write the failing tests**

`timeline/grid.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{DragOutcome, Viewport};

    /// `n` beats every `interval` frames, 4 per bar, bar 1 at beat `downbeat`.
    fn beats(n: u64, interval: u64, downbeat: i64) -> Vec<GridBeat> {
        (0..n as i64)
            .map(|i| {
                let offset = i - downbeat;
                let bar = (offset.rem_euclid(4) == 0).then(|| offset.div_euclid(4) + 1);
                GridBeat { frame: i as u64 * interval, bar }
            })
            .collect()
    }

    fn view(total: u64, width: f32) -> Viewport {
        Viewport::new(total, width, 128.0)
    }

    #[test]
    fn beat_and_bar_lines_when_there_is_room() {
        // 64 beats of 24 000 frames over 1 536 000 frames on 1 000 px: 15.6 px per beat.
        let lines = grid_lines(&beats(64, 24_000, 0), &view(1_536_000, 1_000.0));
        assert_eq!(lines.iter().filter(|l| l.strong).count(), 16);
        assert_eq!(lines.iter().filter(|l| !l.strong).count(), 48);
        assert_eq!(lines.iter().find(|l| l.strong).unwrap().label, Some(1));
    }

    #[test]
    fn dense_beats_are_hidden_and_bars_are_thinned() {
        // 4 096 beats on 1 000 px: beats 0.24 px apart, bars 0.98 px → every 8th bar (7.8 px).
        let lines = grid_lines(&beats(4_096, 24_000, 0), &view(4_096 * 24_000, 1_000.0));
        assert!(lines.iter().all(|l| l.strong));
        let labels: Vec<i64> = lines.iter().filter_map(|l| l.label).take(3).collect();
        assert_eq!(labels, vec![1, 9, 17]);
    }

    #[test]
    fn a_pickup_bar_is_numbered_zero() {
        let lines = grid_lines(&beats(16, 24_000, 2), &view(384_000, 1_000.0));
        let first_bar = lines.iter().find(|l| l.strong).unwrap();
        assert_eq!(first_bar.label, Some(1), "beats 0 and 1 are a pickup without a bar line");
    }

    #[test]
    fn bar_labels_never_overlap() {
        let labels = bar_labels(&beats(256, 24_000, 0), &view(256 * 24_000, 1_000.0), 40.0);
        assert!(labels.windows(2).all(|w| w[1].px - w[0].px >= 40.0));
        assert_eq!(labels[0].label, Some(1));
    }

    #[test]
    fn snapping_follows_zoom_and_alt() {
        let b = beats(64, 24_000, 0);
        let close = view(1_536_000, 1_000.0); // 15.6 px per beat → beats
        assert_eq!(snap(30_000, &b, &close, SnapMode::Grid), 24_000);
        assert_eq!(snap(30_000, &b, &close, SnapMode::Free), 30_000, "Alt never snaps");
        let far = view(64 * 24_000 * 4, 500.0); // 1.9 px per beat → bars
        assert_eq!(snap(30_000, &b, &far, SnapMode::Grid), 0);
        assert_eq!(snap(70_000, &b, &far, SnapMode::Grid), 96_000);
        assert_eq!(snap(30_000, &[], &close, SnapMode::Grid), 30_000, "no grid, no snap");
    }

    #[test]
    fn a_drag_outcome_is_snapped_without_becoming_empty() {
        let b = beats(64, 24_000, 0);
        let v = view(1_536_000, 1_000.0);
        assert_eq!(
            snap_outcome(DragOutcome::Create { start: 23_000, end: 50_000 }, &b, &v, SnapMode::Grid),
            DragOutcome::Create { start: 24_000, end: 48_000 }
        );
        assert_eq!(
            snap_outcome(DragOutcome::Create { start: 23_000, end: 25_000 }, &b, &v, SnapMode::Grid),
            DragOutcome::Create { start: 23_000, end: 25_000 },
            "both ends on the same beat: kept as dragged"
        );
        assert_eq!(
            snap_outcome(DragOutcome::Move { key: 1, start: 47_000 }, &b, &v, SnapMode::Grid),
            DragOutcome::Move { key: 1, start: 48_000 }
        );
    }
}
```

`timeline/curve.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Viewport;

    #[test]
    fn the_curve_spans_its_own_range() {
        let v = Viewport::new(400_000, 400.0, 128.0); // 1 000 frames per px
        let pts = curve_points(&[(0, 100.0), (100_000, 120.0), (200_000, 110.0)], &v, 28.0);
        assert_eq!(pts, vec![(0.0, 26.0), (100.0, 2.0), (200.0, 14.0)]);
    }

    #[test]
    fn a_flat_curve_sits_in_the_middle() {
        let v = Viewport::new(400_000, 400.0, 128.0);
        let pts = curve_points(&[(0, 120.0), (100_000, 120.0)], &v, 28.0);
        assert!(pts.iter().all(|(_, y)| *y == 14.0));
    }

    #[test]
    fn points_outside_keep_one_neighbour_each_side() {
        let mut v = Viewport::new(1_000_000, 100.0, 128.0);
        v.zoom_at(0.0, 10.0); // 0 … 100 000 visible
        v.scroll_px(50.0);    // 50 000 … 150 000
        let curve: Vec<(u64, f64)> = (0..10).map(|i| (i * 100_000, 120.0 + i as f64)).collect();
        let pts = curve_points(&curve, &v, 28.0);
        assert_eq!(pts.len(), 3, "0, 100 000 (inside) and 200 000");
    }

    #[test]
    fn an_empty_curve_has_no_points() {
        assert!(curve_points(&[], &Viewport::new(10, 10.0, 128.0), 28.0).is_empty());
    }
}
```

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-ui-kit --no-default-features timeline::`
Expected: FAIL to compile.

- [ ] **Step 3: Implement**

`grid.rs`:

```rust
//! The bar and beat grid: which lines to draw, which labels fit, and snapping.

use crate::timeline::{DragOutcome, Viewport};

/// Lines closer than this are not drawn.
pub const MIN_LINE_PX: f32 = 6.0;
/// Below this beat spacing, drags snap to bars instead of beats.
pub const SNAP_BEAT_PX: f32 = 12.0;

/// One beat of the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridBeat {
    /// Where it is.
    pub frame: u64,
    /// The bar it starts, when it is beat 1.
    pub bar: Option<i64>,
}

/// A line to draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridLine {
    /// Where.
    pub px: f32,
    /// A bar line (else a beat line).
    pub strong: bool,
    /// The bar number to write next to it.
    pub label: Option<i64>,
}

/// Whether to snap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapMode {
    /// Never (Alt held).
    Free,
    /// To the grid.
    Grid,
}

/// Median pixel distance between consecutive items of `frames`.
fn spacing_px(frames: impl Iterator<Item = u64>, viewport: &Viewport) -> f32 {
    let frames: Vec<u64> = frames.collect();
    let mut gaps: Vec<u64> = frames.windows(2).map(|w| w[1] - w[0]).collect();
    if gaps.is_empty() { return f32::INFINITY; }
    gaps.sort_unstable();
    (gaps[gaps.len() / 2] as f64 / viewport.frames_per_px()) as f32
}

/// The smallest power-of-two bar step whose spacing reaches `min_px`.
fn bar_step(beats: &[GridBeat], viewport: &Viewport, min_px: f32) -> i64 {
    let bar_px = spacing_px(beats.iter().filter(|b| b.bar.is_some()).map(|b| b.frame), viewport);
    let mut step = 1_i64;
    while bar_px * (step as f32) < min_px && step < (1 << 20) {
        step *= 2;
    }
    step
}

fn visible(px: f32, viewport: &Viewport) -> bool {
    px >= 0.0 && px <= viewport.width_px()
}

/// The lines to draw inside the view.
pub fn grid_lines(beats: &[GridBeat], viewport: &Viewport) -> Vec<GridLine> {
    let show_beats = spacing_px(beats.iter().map(|b| b.frame), viewport) >= MIN_LINE_PX;
    let step = bar_step(beats, viewport, MIN_LINE_PX);
    beats
        .iter()
        .filter_map(|b| {
            let px = viewport.px_of(b.frame);
            if !visible(px, viewport) { return None; }
            match b.bar {
                Some(n) if (n - 1).rem_euclid(step) == 0 => Some(GridLine { px, strong: true, label: Some(n) }),
                Some(_) => show_beats.then_some(GridLine { px, strong: false, label: None }),
                None => show_beats.then_some(GridLine { px, strong: false, label: None }),
            }
        })
        .collect()
}

/// The bar lines whose labels fit `min_label_px` apart.
pub fn bar_labels(beats: &[GridBeat], viewport: &Viewport, min_label_px: f32) -> Vec<GridLine> {
    let step = bar_step(beats, viewport, min_label_px);
    beats
        .iter()
        .filter_map(|b| {
            let n = b.bar?;
            let px = viewport.px_of(b.frame);
            ((n - 1).rem_euclid(step) == 0 && visible(px, viewport)).then_some(GridLine { px, strong: true, label: Some(n) })
        })
        .collect()
}

fn nearest(frame: u64, candidates: impl Iterator<Item = u64>) -> Option<u64> {
    candidates.min_by_key(|c| c.abs_diff(frame))
}

/// `frame` snapped to the grid.
pub fn snap(frame: u64, beats: &[GridBeat], viewport: &Viewport, mode: SnapMode) -> u64 {
    if mode == SnapMode::Free || beats.is_empty() { return frame; }
    let beat_px = spacing_px(beats.iter().map(|b| b.frame), viewport);
    let to_beats = || nearest(frame, beats.iter().map(|b| b.frame));
    let snapped = if beat_px >= SNAP_BEAT_PX {
        to_beats()
    } else {
        nearest(frame, beats.iter().filter(|b| b.bar.is_some()).map(|b| b.frame)).or_else(to_beats)
    };
    snapped.unwrap_or(frame)
}

/// A drag's outcome snapped to the grid; never empty.
pub fn snap_outcome(outcome: DragOutcome, beats: &[GridBeat], viewport: &Viewport, mode: SnapMode) -> DragOutcome {
    let s = |f| snap(f, beats, viewport, mode);
    match outcome {
        DragOutcome::Create { start, end } => {
            let (a, b) = (s(start), s(end));
            if b > a { DragOutcome::Create { start: a, end: b } } else { outcome }
        }
        DragOutcome::Resize { key, start, end } => {
            let (a, b) = (s(start), s(end));
            if b > a { DragOutcome::Resize { key, start: a, end: b } } else { outcome }
        }
        DragOutcome::Move { key, start } => DragOutcome::Move { key, start: s(start) },
        DragOutcome::Nothing => DragOutcome::Nothing,
    }
}
```

Check `dense_beats_are_hidden_and_bars_are_thinned`: 1 024 bars on 1 000 px → 0.98 px per bar →
step 8 (7.8 px) → labels 1, 9, 17 ✓. In `snapping_follows_zoom_and_alt` "far": 6 144 000 frames on
500 px = 12 288 frames per px → beats 1.95 px apart → bars; 30 000 is nearer bar 1 (0) than bar 2
(96 000) ✓; 70 000 → 96 000 ✓.

`curve.rs`:

```rust
//! The tempo curve lane's geometry.

use crate::timeline::Viewport;

/// Points of the curve in the lane: x in px, y from the top.
pub fn curve_points(curve: &[(u64, f64)], viewport: &Viewport, height: f32) -> Vec<(f32, f32)> {
    let (low, high) = curve.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), (_, v)| (l.min(*v), h.max(*v)));
    let y = |v: f64| -> f32 {
        if high - low < 1e-9 { height / 2.0 } else { (2.0 + (high - v) / (high - low) * f64::from(height - 4.0)) as f32 }
    };
    let (first, end) = viewport.visible();
    let inside: Vec<usize> = (0..curve.len()).filter(|i| curve[*i].0 >= first && curve[*i].0 <= end).collect();
    let (from, to) = match (inside.first(), inside.last()) {
        (Some(a), Some(b)) => (a.saturating_sub(1), (b + 1).min(curve.len().saturating_sub(1))),
        _ => {
            let after = curve.iter().position(|(f, _)| *f > end).unwrap_or(curve.len());
            (after.saturating_sub(1), after.min(curve.len().saturating_sub(1)))
        }
    };
    if curve.is_empty() { return Vec::new(); }
    curve[from..=to].iter().map(|(f, v)| (viewport.px_of(*f), y(*v))).collect()
}

/// The y of the median label.
pub fn median_y(curve: &[(u64, f64)], median: f64, height: f32) -> f32 {
    let (low, high) = curve.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), (_, v)| (l.min(*v), h.max(*v)));
    if high - low < 1e-9 { height / 2.0 } else { (2.0 + (high - median.clamp(low, high)) / (high - low) * f64::from(height - 4.0)) as f32 }
}
```

`the_curve_spans_its_own_range`: 100 → y = 2 + 20/20·24 = 26; 120 → 2; 110 → 14 ✓. The
`points_outside…` test: visible 50 000…150 000 → inside index 1 → from 0, to 2 → 3 points ✓.

`mod.rs`: `mod curve; mod grid;` and
`pub use curve::{curve_points, median_y}; pub use grid::{GridBeat, GridLine, MIN_LINE_PX, SNAP_BEAT_PX, SnapMode, bar_labels, grid_lines, snap, snap_outcome};`

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-ui-kit --no-default-features timeline::`
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): bar and beat grid lines, bar labels, snapping and the tempo curve's geometry"
```
