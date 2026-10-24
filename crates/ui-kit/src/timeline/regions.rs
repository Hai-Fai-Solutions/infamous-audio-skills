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
    Create {
        /// First frame.
        start: u64,
        /// Frame after the last.
        end: u64,
    },
    /// Move a region to `start`.
    Move {
        /// The host's key.
        key: u32,
        /// The new first frame.
        start: u64,
    },
    /// Give a region a new span.
    Resize {
        /// The host's key.
        key: u32,
        /// The new first frame.
        start: u64,
        /// The new frame after the last.
        end: u64,
    },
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
            None => {
                row_end.push(0);
                row_end.len() - 1
            }
        };
        row_end[row] = b.end;
        if row >= max_rows {
            out.hidden += 1;
            continue;
        }
        out.placed.push(Placed {
            key: b.key,
            x0: viewport.px_of(b.start),
            x1: viewport.px_of(b.end),
            row,
        });
    }
    out
}

/// What is under `x` in `row`; edges win over bodies.
pub fn hit(layout: &RegionLayout, x: f32, row: usize) -> Hit {
    let mut body = None;
    for p in layout
        .placed
        .iter()
        .filter(|p| p.row == row && x >= p.x0 && x <= p.x1)
    {
        let edge = EDGE_PX.min((p.x1 - p.x0) / 3.0);
        if x <= p.x0 + edge {
            return Hit::LeftEdge(p.key);
        }
        if x >= p.x1 - edge {
            return Hit::RightEdge(p.key);
        }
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
        Self {
            hit,
            anchor: frame,
            original,
        }
    }

    /// What the drag asks for with the pointer at `frame`, in a project of `total` frames.
    pub fn update(&self, frame: u64, total: u64) -> DragOutcome {
        let frame = frame.min(total);
        match (self.hit, self.original) {
            (Hit::Empty, _) => {
                // The anchor was taken while the project may have been longer: it is
                // clamped like the pointer, so a create span never reaches past `total`.
                let anchor = self.anchor.min(total);
                let (start, end) = (anchor.min(frame), anchor.max(frame));
                if end > start {
                    DragOutcome::Create { start, end }
                } else {
                    DragOutcome::Nothing
                }
            }
            (Hit::Body(key), Some((start, end))) => {
                let len = end.saturating_sub(start);
                let max_start = total.saturating_sub(len);
                let moved = (start as i128 + frame as i128 - self.anchor as i128)
                    .clamp(0, max_start as i128);
                DragOutcome::Move {
                    key,
                    start: moved as u64,
                }
            }
            (Hit::LeftEdge(key), Some((_, end))) => DragOutcome::Resize {
                key,
                start: frame.min(end.saturating_sub(1)),
                end,
            },
            (Hit::RightEdge(key), Some((start, _))) => {
                let shortest = start.saturating_add(1);
                DragOutcome::Resize {
                    key,
                    start,
                    end: frame.max(shortest).min(total.max(shortest)),
                }
            }
            _ => DragOutcome::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Viewport;

    fn view() -> Viewport {
        Viewport::new(128 * 1_000, 1_000.0, 128.0) // 128 frames per pixel
    }

    fn b(key: u32, start_px: u64, end_px: u64) -> RegionBox {
        RegionBox {
            key,
            start: start_px * 128,
            end: end_px * 128,
        }
    }

    #[test]
    fn overlapping_regions_stack_in_rows() {
        let l = layout(
            &[
                b(1, 0, 100),
                b(2, 50, 150),
                b(3, 100, 200),
                b(4, 60, 70),
                b(5, 65, 66),
            ],
            &view(),
            3,
        );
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
        assert_eq!(
            d.update(500, 128_000),
            DragOutcome::Create {
                start: 500,
                end: 1_000
            }
        );
    }

    #[test]
    fn a_create_drag_never_exceeds_the_project() {
        // The anchor was taken while the project was longer; it may not reach past the
        // project the drag is reported in.
        let d = Drag::begin(Hit::Empty, u64::MAX, None);
        assert_eq!(
            d.update(0, 128_000),
            DragOutcome::Create {
                start: 0,
                end: 128_000
            }
        );
    }

    #[test]
    fn a_move_keeps_the_length_and_stays_inside() {
        let d = Drag::begin(Hit::Body(1), 1_000, Some((800, 1_800)));
        assert_eq!(
            d.update(1_500, 10_000),
            DragOutcome::Move {
                key: 1,
                start: 1_300
            }
        );
        assert_eq!(d.update(0, 10_000), DragOutcome::Move { key: 1, start: 0 });
        assert_eq!(
            d.update(99_999, 10_000),
            DragOutcome::Move {
                key: 1,
                start: 9_000
            }
        );
    }

    #[test]
    fn dragging_the_left_edge_past_the_right_keeps_one_frame() {
        let d = Drag::begin(Hit::LeftEdge(1), 800, Some((800, 1_800)));
        assert_eq!(
            d.update(5_000, 10_000),
            DragOutcome::Resize {
                key: 1,
                start: 1_799,
                end: 1_800
            }
        );
        let d = Drag::begin(Hit::RightEdge(1), 1_800, Some((800, 1_800)));
        assert_eq!(
            d.update(0, 10_000),
            DragOutcome::Resize {
                key: 1,
                start: 800,
                end: 801
            }
        );
        assert_eq!(
            d.update(99_999, 10_000),
            DragOutcome::Resize {
                key: 1,
                start: 800,
                end: 10_000
            }
        );
    }
}
