//! The outline of a waveform: top and bottom points per pixel column.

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
    let mut shape = WaveShape {
        top: Vec::with_capacity(count),
        bottom: Vec::with_capacity(count),
    };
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Column;

    #[test]
    fn a_full_scale_column_spans_the_lane() {
        let s = wave_shape(
            &[Column {
                min: -1.0,
                max: 1.0,
            }],
            10.0,
            0.0,
            100.0,
            40.0,
        );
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
        let cols = vec![
            Column {
                min: -0.5,
                max: 0.5
            };
            50
        ];
        let s = wave_shape(&cols, 0.0, 0.0, 20.0, 10.0);
        assert_eq!(s.top.len(), 20);
    }
}
