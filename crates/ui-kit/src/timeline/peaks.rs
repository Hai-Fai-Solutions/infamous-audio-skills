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
        if from >= levels.frames() {
            break;
        }
        let first = (from / bucket) as usize;
        let last = (to.saturating_sub(1).max(from) / bucket) as usize;
        let (mut low, mut high) = (i16::MAX, i16::MIN);
        for index in first..=last.min(len.saturating_sub(1)) {
            let (min, max) = levels.pair(level, index);
            low = low.min(min);
            high = high.max(max);
        }
        if low > high {
            break;
        }
        out.push(Column {
            min: f32::from(low) / scale,
            max: f32::from(high) / scale,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Viewport;

    struct Levels {
        frames: u64,
        levels: Vec<Vec<(i16, i16)>>,
    }

    impl PeakLevels for Levels {
        fn frames(&self) -> u64 {
            self.frames
        }
        fn level_count(&self) -> usize {
            self.levels.len()
        }
        fn bucket_frames(&self, level: usize) -> u64 {
            128 * 4_u64.pow(level as u32)
        }
        fn level_len(&self, level: usize) -> usize {
            self.levels[level].len()
        }
        fn pair(&self, level: usize, index: usize) -> (i16, i16) {
            self.levels[level][index]
        }
    }

    fn flat(frames: u64, value: i16) -> Levels {
        let mut levels = Vec::new();
        let mut bucket = 128_u64;
        loop {
            let n = frames.div_ceil(bucket) as usize;
            levels.push(vec![(-value, value); n]);
            if n <= 1 {
                break;
            }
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
        assert_eq!(
            choose_level(&l, 50.0),
            0,
            "closer than the finest level uses the finest"
        );
    }

    #[test]
    fn one_column_per_visible_pixel_scaled_to_one() {
        let l = flat(128 * 100, i16::MAX);
        let v = Viewport::new(128 * 100, 100.0, 128.0);
        let mut out = Vec::new();
        columns(&l, &v, &mut out);
        assert_eq!(out.len(), 100);
        assert!(
            out.iter()
                .all(|c| (c.max - 1.0).abs() < 1e-4 && (c.min + 1.0).abs() < 1e-4)
        );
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

    /// Bench note (spec section 5), measured not asserted: eight lanes of a 3-hour project
    /// fitted to a 1920 px timeline must stay under 2 ms per redraw *in total*. Run once
    /// with `cargo test --release -p infamous-ui-kit --no-default-features -- --ignored
    /// --nocapture columns_for_eight`.
    #[test]
    #[ignore = "bench note: run with --release -- --ignored --nocapture"]
    #[allow(clippy::print_stdout)]
    fn columns_for_eight_lanes_at_1920_px_are_fast() {
        let total = 48_000_u64 * 3 * 3_600;
        let levels = flat(total, 100);
        let viewport = Viewport::new(total, 1_920.0, 128.0);
        let mut out = Vec::new();
        let started = std::time::Instant::now();
        for _ in 0..8 {
            columns(&levels, &viewport, &mut out);
        }
        println!(
            "8 lanes × 1920 px over a 3-hour source: {:?} (target: < 2 ms total)",
            started.elapsed()
        );
    }
}
