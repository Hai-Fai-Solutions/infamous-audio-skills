# Task 14 — `ui-kit`: headless timeline model

> Task 14 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 1, 3, 8 · **Shared files:** **K** (`crates/ui-kit/src/lib.rs`)

Everything the timeline views decide, without Vizia (spec section 5, W8): the viewport, the ruler's
tick steps and labels, the waveform columns, and the region bar's layout, hit testing and drags.
It knows frames, pixels and plain keys (`u32`) — never a domain type. The views of Tasks 15–16 are
thin shells over this module.

**Files:**
- Create: `crates/ui-kit/src/timeline/mod.rs`, `viewport.rs`, `ruler.rs`, `peaks.rs`, `regions.rs`
- Modify: `crates/ui-kit/src/lib.rs` (`pub mod timeline;` — headless, outside `gui`)

**Interfaces** (all in `infamous_ui_kit::timeline`):
- `Viewport` — `Copy, PartialEq, Debug`
  - `Viewport::new(total_frames: u64, width_px: f32, min_frames_per_px: f64) -> Viewport` — fitted
  - `start() -> f64`, `frames_per_px() -> f64`, `width_px() -> f32`, `total_frames() -> u64`
  - `frame_at(px: f32) -> u64` (clamped to `[0, total]`), `px_of(frame: u64) -> f32`
  - `visible() -> (u64, u64)` — first frame and the frame after the last visible one
  - `zoom_at(&mut self, px: f32, factor: f64)` — `factor > 1` zooms in; the frame under `px` stays under `px`
  - `scroll_px(&mut self, dx: f32)`, `set_width(&mut self, px: f32)`, `set_total(&mut self, frames: u64)`, `fit(&mut self)`
  - `follow(&mut self, frame: u64) -> bool` — when `frame` is outside the view, the view pages so `frame` is at the left edge; returns whether it moved
  - zoom is clamped to `[min_frames_per_px, fit]` where `fit = max(total / width, min)`; the start to `[0, max(0, total − visible span)]`
- `ruler`:
  - `pub const STEPS_SECONDS: [f64; 16] = [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0]`
  - `tick_step_frames(frames_per_px: f64, rate: u32, min_label_px: f32) -> u64` — the smallest step whose spacing is ≥ `min_label_px`
  - `ticks(viewport: &Viewport, rate: u32, min_label_px: f32) -> Vec<Tick>` with `Tick { px: f32, frame: u64, label: String }`
  - `format_time(frame: u64, rate: u32, with_millis: bool) -> String` — `M:SS.mmm` or `M:SS` (minutes are not wrapped at 60)
- `peaks`:
  - `pub trait PeakLevels { fn frames(&self) -> u64; fn level_count(&self) -> usize; fn bucket_frames(&self, level: usize) -> u64; fn level_len(&self, level: usize) -> usize; fn pair(&self, level: usize, index: usize) -> (i16, i16); }`
  - `choose_level(levels: &dyn PeakLevels, frames_per_px: f64) -> usize` — the coarsest level whose bucket ≤ `frames_per_px`, else 0
  - `columns(levels: &dyn PeakLevels, viewport: &Viewport, out: &mut Vec<Column>)` with `Column { min: f32, max: f32 }` in −1…1, one per visible pixel; a pixel past the audio gets no column (the vector is shorter)
- `regions`:
  - `RegionBox { pub key: u32, pub start: u64, pub end: u64 }`
  - `layout(boxes: &[RegionBox], viewport: &Viewport, max_rows: usize) -> RegionLayout` with
    `RegionLayout { pub placed: Vec<Placed>, pub hidden: usize }`, `Placed { pub key: u32, pub x0: f32, pub x1: f32, pub row: usize }`;
    greedy: sorted by start, each box takes the first row whose last box ended at or before its start; boxes beyond `max_rows` are counted in `hidden`
  - `pub const EDGE_PX: f32 = 6.0`
  - `hit(layout: &RegionLayout, x: f32, row: usize) -> Hit` — `Hit::{Empty, Body(u32), LeftEdge(u32), RightEdge(u32)}`; edges win over bodies; a box narrower than `3 · EDGE_PX` has edges of a third of its width
  - `Drag::begin(hit: Hit, frame: u64, original: Option<(u64, u64)>) -> Drag`; `Drag::update(&self, frame: u64, total: u64) -> DragOutcome` with
    `DragOutcome::{Create { start, end }, Move { key, start }, Resize { key, start, end }, Nothing}`;
    a create needs ≥ 1 frame (else `Nothing`), a move keeps the length and stays in `[0, total − len]`, a resize keeps ≥ 1 frame and stays in `[0, total]`

- [x] **Step 1: Write the failing tests**

`viewport.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    const MIN: f64 = 128.0;

    #[test]
    fn a_new_viewport_fits_the_whole_project() {
        let v = Viewport::new(48_000 * 60, 1_000.0, MIN);
        assert_eq!(v.start(), 0.0);
        assert_eq!(v.frames_per_px(), 2_880.0);
        assert_eq!(v.visible(), (0, 2_880_000));
    }

    #[test]
    fn zooming_keeps_the_frame_under_the_pointer() {
        let mut v = Viewport::new(48_000 * 60, 1_000.0, MIN);
        let under = v.frame_at(250.0);
        v.zoom_at(250.0, 4.0);
        assert_eq!(v.frames_per_px(), 720.0);
        assert!((v.frame_at(250.0) as i64 - under as i64).abs() <= 1);
    }

    #[test]
    fn zoom_is_clamped_at_both_ends() {
        let mut v = Viewport::new(48_000 * 60, 1_000.0, MIN);
        v.zoom_at(500.0, 1e9);
        assert_eq!(v.frames_per_px(), MIN);
        v.zoom_at(500.0, 1e-9);
        assert_eq!(v.frames_per_px(), 2_880.0);
        assert_eq!(v.start(), 0.0, "fully zoomed out shows the start");
    }

    #[test]
    fn scrolling_stops_at_both_ends() {
        let mut v = Viewport::new(100_000, 100.0, MIN);
        v.zoom_at(0.0, 4.0);
        v.scroll_px(-50.0);
        assert_eq!(v.start(), 0.0);
        v.scroll_px(1e9);
        let (_, end) = v.visible();
        assert_eq!(end, 100_000);
    }

    #[test]
    fn a_short_project_is_shown_at_the_closest_zoom() {
        let v = Viewport::new(1_000, 1_000.0, MIN);
        assert_eq!(v.frames_per_px(), MIN, "never closer than the finest peaks");
    }

    #[test]
    fn a_three_hour_project_fits_without_overflow() {
        let total = 48_000_u64 * 3 * 3_600;
        let mut v = Viewport::new(total, 1_920.0, MIN);
        assert_eq!(v.frame_at(1_920.0), total);
        v.zoom_at(1_919.0, 1e6);
        v.scroll_px(f32::MAX);
        let (_, end) = v.visible();
        assert_eq!(end, total);
    }

    #[test]
    fn follow_pages_when_the_playhead_leaves_the_view() {
        let mut v = Viewport::new(1_000_000, 100.0, MIN);
        v.zoom_at(0.0, 10.0);
        assert!(!v.follow(500));
        let (_, end) = v.visible();
        assert!(v.follow(end + 10));
        assert_eq!(v.start(), (end + 10) as f64);
    }

    #[test]
    fn a_zero_width_viewport_does_not_divide_by_zero() {
        let v = Viewport::new(1_000, 0.0, MIN);
        assert!(v.frames_per_px().is_finite());
    }
}
```

`ruler.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Viewport;

    #[test]
    fn labels_never_overlap() {
        // 1 000 frames per pixel at 48 kHz: 80 px are 1.67 s, so the step is 2 s.
        assert_eq!(tick_step_frames(1_000.0, 48_000, 80.0), 96_000);
        assert_eq!(tick_step_frames(128.0, 48_000, 80.0), 24_000, "0.5 s");
    }

    #[test]
    fn the_coarsest_step_is_used_when_nothing_fits() {
        assert_eq!(tick_step_frames(1e9, 48_000, 80.0), 600 * 48_000);
    }

    #[test]
    fn times_are_minutes_seconds_and_millis() {
        assert_eq!(format_time(48_000 * 75 + 24_000, 48_000, true), "1:15.500");
        assert_eq!(format_time(48_000 * 3_725, 48_000, false), "62:05");
        assert_eq!(format_time(0, 48_000, true), "0:00.000");
    }

    #[test]
    fn ticks_are_on_whole_steps_inside_the_view() {
        let v = Viewport::new(48_000 * 10, 1_000.0, 128.0);
        let ticks = ticks(&v, 48_000, 80.0);
        assert_eq!(ticks[0].frame, 0);
        assert!(ticks.windows(2).all(|w| w[1].px - w[0].px >= 80.0));
        assert!(ticks.iter().all(|t| t.px >= 0.0 && t.px <= 1_000.0));
    }
}
```

`peaks.rs` tests (a test-only `PeakLevels` over plain vectors):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Viewport;

    struct Levels {
        frames: u64,
        levels: Vec<Vec<(i16, i16)>>,
    }

    impl PeakLevels for Levels {
        fn frames(&self) -> u64 { self.frames }
        fn level_count(&self) -> usize { self.levels.len() }
        fn bucket_frames(&self, level: usize) -> u64 { 128 * 4_u64.pow(level as u32) }
        fn level_len(&self, level: usize) -> usize { self.levels[level].len() }
        fn pair(&self, level: usize, index: usize) -> (i16, i16) { self.levels[level][index] }
    }

    fn flat(frames: u64, value: i16) -> Levels {
        let mut levels = Vec::new();
        let mut bucket = 128_u64;
        loop {
            let n = frames.div_ceil(bucket) as usize;
            levels.push(vec![(-value, value); n]);
            if n <= 1 { break; }
            bucket *= 4;
        }
        Levels { frames, levels }
    }

    #[test]
    fn the_coarsest_level_that_still_fits_a_pixel_is_chosen() {
        let l = flat(1_000_000, 100);
        assert_eq!(choose_level(&l, 128.0), 0);
        assert_eq!(choose_level(&l, 600.0), 1);
        assert_eq!(choose_level(&l, 2_048.0), 2);
        assert_eq!(choose_level(&l, 50.0), 0, "closer than the finest level uses the finest");
    }

    #[test]
    fn one_column_per_visible_pixel_scaled_to_one() {
        let l = flat(128 * 100, i16::MAX);
        let v = Viewport::new(128 * 100, 100.0, 128.0);
        let mut out = Vec::new();
        columns(&l, &v, &mut out);
        assert_eq!(out.len(), 100);
        assert!(out.iter().all(|c| (c.max - 1.0).abs() < 1e-4 && (c.min + 1.0).abs() < 1e-4));
    }

    #[test]
    fn pixels_past_the_audio_get_no_column() {
        let l = flat(128 * 10, 50);
        let v = Viewport::new(128 * 100, 100.0, 128.0);
        let mut out = Vec::new();
        columns(&l, &v, &mut out);
        assert_eq!(out.len(), 10);
    }

    #[test]
    fn a_column_takes_the_outer_peaks_of_its_buckets() {
        // 256 frames per pixel: level 0 (128-frame buckets) is used, two buckets per column.
        let mut l = flat(128 * 8, 10);
        l.levels[0][1] = (-500, 900);
        let v = Viewport::new(128 * 8, 4.0, 128.0);
        let mut out = Vec::new();
        columns(&l, &v, &mut out);
        assert!((out[0].max - 900.0 / 32_767.0).abs() < 1e-4);
        assert!((out[0].min + 500.0 / 32_767.0).abs() < 1e-4);
    }
}
```

`regions.rs` tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Viewport;

    fn view() -> Viewport {
        Viewport::new(128 * 1_000, 1_000.0, 128.0) // 128 frames per pixel
    }

    fn b(key: u32, start_px: u64, end_px: u64) -> RegionBox {
        RegionBox { key, start: start_px * 128, end: end_px * 128 }
    }

    #[test]
    fn overlapping_regions_stack_in_rows() {
        let l = layout(&[b(1, 0, 100), b(2, 50, 150), b(3, 100, 200), b(4, 60, 70), b(5, 65, 66)], &view(), 3);
        let row = |k| l.placed.iter().find(|p| p.key == k).unwrap().row;
        assert_eq!((row(1), row(2), row(3), row(4)), (0, 1, 0, 2));
        assert_eq!(l.hidden, 1, "the fifth needs a fourth row");
    }

    #[test]
    fn edges_win_over_bodies() {
        let l = layout(&[b(1, 100, 300)], &view(), 3);
        assert_eq!(hit(&l, 102.0, 0), Hit::LeftEdge(1));
        assert_eq!(hit(&l, 298.0, 0), Hit::RightEdge(1));
        assert_eq!(hit(&l, 200.0, 0), Hit::Body(1));
        assert_eq!(hit(&l, 50.0, 0), Hit::Empty);
        assert_eq!(hit(&l, 200.0, 1), Hit::Empty);
    }

    #[test]
    fn a_narrow_region_can_still_be_moved() {
        let l = layout(&[b(1, 100, 106)], &view(), 3);
        assert_eq!(hit(&l, 103.0, 0), Hit::Body(1));
    }

    #[test]
    fn a_create_drag_needs_at_least_one_frame() {
        let d = Drag::begin(Hit::Empty, 1_000, None);
        assert_eq!(d.update(1_000, 128_000), DragOutcome::Nothing);
        assert_eq!(d.update(500, 128_000), DragOutcome::Create { start: 500, end: 1_000 });
    }

    #[test]
    fn a_move_keeps_the_length_and_stays_inside() {
        let d = Drag::begin(Hit::Body(1), 1_000, Some((800, 1_800)));
        assert_eq!(d.update(1_500, 10_000), DragOutcome::Move { key: 1, start: 1_300 });
        assert_eq!(d.update(0, 10_000), DragOutcome::Move { key: 1, start: 0 });
        assert_eq!(d.update(99_999, 10_000), DragOutcome::Move { key: 1, start: 9_000 });
    }

    #[test]
    fn dragging_the_left_edge_past_the_right_keeps_one_frame() {
        let d = Drag::begin(Hit::LeftEdge(1), 800, Some((800, 1_800)));
        assert_eq!(d.update(5_000, 10_000), DragOutcome::Resize { key: 1, start: 1_799, end: 1_800 });
        let d = Drag::begin(Hit::RightEdge(1), 1_800, Some((800, 1_800)));
        assert_eq!(d.update(0, 10_000), DragOutcome::Resize { key: 1, start: 800, end: 801 });
        assert_eq!(d.update(99_999, 10_000), DragOutcome::Resize { key: 1, start: 800, end: 10_000 });
    }
}
```

`mod.rs`:

```rust
//! The timeline model: viewport, ruler, waveform columns and region layout, without Vizia.

mod peaks;
mod regions;
pub mod ruler;
mod viewport;

pub use peaks::{Column, PeakLevels, choose_level, columns};
pub use regions::{Drag, DragOutcome, EDGE_PX, Hit, Placed, RegionBox, RegionLayout, hit, layout};
pub use ruler::{Tick, format_time, tick_step_frames, ticks};
pub use viewport::Viewport;
```

- [x] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-ui-kit --no-default-features timeline::`
Expected: FAIL to compile — the types and functions do not exist.

- [x] **Step 3: Implement**

`viewport.rs`:

```rust
/// Which frames are on screen: the first frame and the frames per pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    start: f64,
    frames_per_px: f64,
    width_px: f32,
    total: u64,
    min_frames_per_px: f64,
}

impl Viewport {
    /// A view that fits `total` frames into `width_px`, never closer than `min_frames_per_px`.
    pub fn new(total: u64, width_px: f32, min_frames_per_px: f64) -> Self {
        let mut v = Self { start: 0.0, frames_per_px: min_frames_per_px.max(1.0), width_px: width_px.max(1.0), total, min_frames_per_px: min_frames_per_px.max(1.0) };
        v.fit();
        v
    }

    fn fit_frames_per_px(&self) -> f64 {
        (self.total as f64 / f64::from(self.width_px)).max(self.min_frames_per_px)
    }

    fn span(&self) -> f64 {
        self.frames_per_px * f64::from(self.width_px)
    }

    fn clamp(&mut self) {
        self.frames_per_px = self.frames_per_px.clamp(self.min_frames_per_px, self.fit_frames_per_px());
        let max_start = (self.total as f64 - self.span()).max(0.0);
        self.start = self.start.clamp(0.0, max_start);
    }

    /// Shows the whole project.
    pub fn fit(&mut self) {
        self.frames_per_px = self.fit_frames_per_px();
        self.start = 0.0;
    }

    /// The first visible frame.
    pub fn start(&self) -> f64 { self.start }
    /// Frames per pixel.
    pub fn frames_per_px(&self) -> f64 { self.frames_per_px }
    /// Width in pixels.
    pub fn width_px(&self) -> f32 { self.width_px }
    /// Frames of the project.
    pub fn total_frames(&self) -> u64 { self.total }

    /// The frame at pixel `px`, clamped to the project.
    pub fn frame_at(&self, px: f32) -> u64 {
        let f = self.start + f64::from(px) * self.frames_per_px;
        // Clamped to [0, total], so the cast cannot overflow.
        f.clamp(0.0, self.total as f64).round() as u64
    }

    /// The pixel of `frame` (may be outside the view).
    pub fn px_of(&self, frame: u64) -> f32 {
        ((frame as f64 - self.start) / self.frames_per_px) as f32
    }

    /// The first visible frame and the frame after the last.
    pub fn visible(&self) -> (u64, u64) {
        (self.frame_at(0.0), self.frame_at(self.width_px))
    }

    /// Zooms by `factor` (above 1 is closer) around pixel `px`.
    pub fn zoom_at(&mut self, px: f32, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 { return; }
        let anchor = self.start + f64::from(px) * self.frames_per_px;
        self.frames_per_px = (self.frames_per_px / factor).clamp(self.min_frames_per_px, self.fit_frames_per_px());
        self.start = anchor - f64::from(px) * self.frames_per_px;
        self.clamp();
    }

    /// Scrolls by `dx` pixels (positive moves later in time).
    pub fn scroll_px(&mut self, dx: f32) {
        if !dx.is_finite() { return; }
        self.start += f64::from(dx) * self.frames_per_px;
        self.clamp();
    }

    /// The view got another width; the start stays.
    pub fn set_width(&mut self, px: f32) {
        self.width_px = px.max(1.0);
        self.clamp();
    }

    /// The project got another length.
    pub fn set_total(&mut self, frames: u64) {
        self.total = frames;
        self.clamp();
    }

    /// Pages so `frame` is at the left edge when it is outside the view.
    pub fn follow(&mut self, frame: u64) -> bool {
        let (first, end) = self.visible();
        if frame >= first && frame < end { return false; }
        self.start = frame as f64;
        self.clamp();
        true
    }
}
```

`a_three_hour_project_fits_without_overflow` scrolls by `f32::MAX`: `f64::from(f32::MAX) *
frames_per_px` is finite in `f64`, and `clamp` brings it back. `follow` in the test pages to
`end + 10`, which `clamp` keeps because the project is long enough.

`ruler.rs`:

```rust
//! Ruler ticks and time labels.

use crate::timeline::Viewport;

/// The tick steps in seconds, finest first.
pub const STEPS_SECONDS: [f64; 16] = [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0];

/// One labelled tick.
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    /// Where it is drawn.
    pub px: f32,
    /// The frame it marks.
    pub frame: u64,
    /// Its label.
    pub label: String,
}

/// The finest step whose ticks are at least `min_label_px` apart.
pub fn tick_step_frames(frames_per_px: f64, rate: u32, min_label_px: f32) -> u64 {
    let rate = f64::from(rate.max(1));
    let step = STEPS_SECONDS
        .iter()
        .copied()
        .find(|s| s * rate / frames_per_px >= f64::from(min_label_px))
        .unwrap_or(STEPS_SECONDS[STEPS_SECONDS.len() - 1]);
    (step * rate).round() as u64
}

/// `M:SS.mmm` (or `M:SS`); minutes keep counting past an hour.
pub fn format_time(frame: u64, rate: u32, with_millis: bool) -> String {
    let rate = u64::from(rate.max(1));
    let millis_total = frame * 1_000 / rate;
    let (minutes, seconds, millis) = (millis_total / 60_000, (millis_total / 1_000) % 60, millis_total % 1_000);
    if with_millis { format!("{minutes}:{seconds:02}.{millis:03}") } else { format!("{minutes}:{seconds:02}") }
}

/// The ticks inside the view.
pub fn ticks(viewport: &Viewport, rate: u32, min_label_px: f32) -> Vec<Tick> {
    let step = tick_step_frames(viewport.frames_per_px(), rate, min_label_px).max(1);
    let with_millis = step < u64::from(rate.max(1));
    let (first, end) = viewport.visible();
    let mut frame = first.div_ceil(step) * step;
    let mut out = Vec::new();
    while frame <= end {
        out.push(Tick { px: viewport.px_of(frame), frame, label: format_time(frame, rate, with_millis) });
        frame += step;
    }
    out
}
```

`frame * 1_000` overflows only above 1.8e16 frames (12 000 years at 48 kHz); use
`frame.saturating_mul(1_000)` anyway.

`peaks.rs`:

```rust
//! Waveform columns from multi-resolution peaks.

use crate::timeline::Viewport;

/// Peaks at several resolutions; the app implements it over its own pyramid type.
pub trait PeakLevels {
    /// Frames of the source.
    fn frames(&self) -> u64;
    /// Number of levels (at least one).
    fn level_count(&self) -> usize;
    /// Frames per bucket of `level`.
    fn bucket_frames(&self, level: usize) -> u64;
    /// Buckets in `level`.
    fn level_len(&self, level: usize) -> usize;
    /// `(min, max)` of bucket `index` of `level`.
    fn pair(&self, level: usize, index: usize) -> (i16, i16);
}

/// One pixel column of a waveform, −1 … 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    /// The lowest sample.
    pub min: f32,
    /// The highest sample.
    pub max: f32,
}

/// The coarsest level whose bucket is not wider than a pixel.
pub fn choose_level(levels: &dyn PeakLevels, frames_per_px: f64) -> usize {
    (0..levels.level_count())
        .rev()
        .find(|l| levels.bucket_frames(*l) as f64 <= frames_per_px)
        .unwrap_or(0)
}

/// One column per visible pixel that has audio.
pub fn columns(levels: &dyn PeakLevels, viewport: &Viewport, out: &mut Vec<Column>) {
    out.clear();
    let level = choose_level(levels, viewport.frames_per_px());
    let bucket = levels.bucket_frames(level).max(1);
    let len = levels.level_len(level);
    let scale = f32::from(i16::MAX);
    let width = viewport.width_px().ceil() as usize;
    for px in 0..width {
        let from = viewport.frame_at(px as f32);
        let to = viewport.frame_at(px as f32 + 1.0);
        if from >= levels.frames() { break; }
        let first = (from / bucket) as usize;
        let last = (to.saturating_sub(1).max(from) / bucket) as usize;
        let (mut low, mut high) = (i16::MAX, i16::MIN);
        for index in first..=last.min(len.saturating_sub(1)) {
            let (min, max) = levels.pair(level, index);
            low = low.min(min);
            high = high.max(max);
        }
        if low > high { break; }
        out.push(Column { min: f32::from(low) / scale, max: f32::from(high) / scale });
    }
}
```

`regions.rs`:

```rust
//! The region bar: rows for overlapping regions, hit testing and drags.

use crate::timeline::Viewport;

/// Pixels at each end of a region that grab its edge.
pub const EDGE_PX: f32 = 6.0;

/// A region as the bar sees it: a key the host chooses and a span in frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionBox {
    /// The host's key (the app uses the region id).
    pub key: u32,
    /// First frame.
    pub start: u64,
    /// Frame after the last.
    pub end: u64,
}

/// A region placed on the bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// The host's key.
    pub key: u32,
    /// Left pixel.
    pub x0: f32,
    /// Right pixel.
    pub x1: f32,
    /// Its row, 0 at the top.
    pub row: usize,
}

/// All placed regions and how many did not fit.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RegionLayout {
    /// The regions that have a row.
    pub placed: Vec<Placed>,
    /// The regions beyond the last row.
    pub hidden: usize,
}

/// What a pointer is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// No region.
    Empty,
    /// The middle of a region.
    Body(u32),
    /// The left edge of a region.
    LeftEdge(u32),
    /// The right edge of a region.
    RightEdge(u32),
}

/// What a drag asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragOutcome {
    /// A new region.
    Create { start: u64, end: u64 },
    /// Move a region to `start`.
    Move { key: u32, start: u64 },
    /// Give a region a new span.
    Resize { key: u32, start: u64, end: u64 },
    /// Nothing yet.
    Nothing,
}

/// Rows for the regions, greedy by start.
pub fn layout(boxes: &[RegionBox], viewport: &Viewport, max_rows: usize) -> RegionLayout {
    let mut sorted: Vec<RegionBox> = boxes.to_vec();
    sorted.sort_by_key(|b| (b.start, b.key));
    let mut row_end: Vec<u64> = Vec::new();
    let mut out = RegionLayout::default();
    for b in sorted {
        let row = match row_end.iter().position(|end| *end <= b.start) {
            Some(row) => row,
            None => { row_end.push(0); row_end.len() - 1 }
        };
        row_end[row] = b.end;
        if row >= max_rows { out.hidden += 1; continue; }
        out.placed.push(Placed { key: b.key, x0: viewport.px_of(b.start), x1: viewport.px_of(b.end), row });
    }
    out
}

/// What is under `x` in `row`; edges win over bodies.
pub fn hit(layout: &RegionLayout, x: f32, row: usize) -> Hit {
    let mut body = None;
    for p in layout.placed.iter().filter(|p| p.row == row && x >= p.x0 && x <= p.x1) {
        let edge = EDGE_PX.min((p.x1 - p.x0) / 3.0);
        if x <= p.x0 + edge { return Hit::LeftEdge(p.key); }
        if x >= p.x1 - edge { return Hit::RightEdge(p.key); }
        body.get_or_insert(p.key);
    }
    body.map_or(Hit::Empty, Hit::Body)
}

/// A drag in progress: what was grabbed, where, and the region's span then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drag {
    hit: Hit,
    anchor: u64,
    original: Option<(u64, u64)>,
}

impl Drag {
    /// Starts a drag at `frame` on `hit`; `original` is the grabbed region's span.
    pub fn begin(hit: Hit, frame: u64, original: Option<(u64, u64)>) -> Self {
        Self { hit, anchor: frame, original }
    }

    /// What the drag asks for with the pointer at `frame`, in a project of `total` frames.
    pub fn update(&self, frame: u64, total: u64) -> DragOutcome {
        let frame = frame.min(total);
        match (self.hit, self.original) {
            (Hit::Empty, _) => {
                let (start, end) = (self.anchor.min(frame), self.anchor.max(frame));
                if end > start { DragOutcome::Create { start, end } } else { DragOutcome::Nothing }
            }
            (Hit::Body(key), Some((start, end))) => {
                let len = end - start;
                let moved = (start as i128 + frame as i128 - self.anchor as i128).clamp(0, total.saturating_sub(len) as i128);
                DragOutcome::Move { key, start: moved as u64 }
            }
            (Hit::LeftEdge(key), Some((_, end))) => DragOutcome::Resize { key, start: frame.min(end - 1), end },
            (Hit::RightEdge(key), Some((start, _))) => DragOutcome::Resize { key, start, end: frame.max(start + 1).min(total.max(start + 1)) },
            _ => DragOutcome::Nothing,
        }
    }
}
```

Document every field of the `DragOutcome` variants (`missing_docs` applies to them).

- [x] **Step 4: Run the tests**

Run: `cargo test -p infamous-ui-kit --no-default-features timeline::`
Expected: PASS (22 tests: 8 viewport, 4 ruler, 4 peaks, 6 regions).

- [x] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): a headless timeline model — viewport, ruler, waveform columns and region drags"
```
