//! Ruler ticks and time labels.

use crate::timeline::Viewport;

/// The tick steps in seconds, finest first.
pub const STEPS_SECONDS: [f64; 16] = [
    0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0,
];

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
    let fallback = *STEPS_SECONDS.last().unwrap_or(&600.0);
    let step = STEPS_SECONDS
        .iter()
        .copied()
        .find(|s| s * rate / frames_per_px >= f64::from(min_label_px))
        .unwrap_or(fallback);
    (step * rate).round() as u64
}

/// `M:SS.mmm` (or `M:SS`); minutes keep counting past an hour.
pub fn format_time(frame: u64, rate: u32, with_millis: bool) -> String {
    let rate = u64::from(rate.max(1));
    let millis_total = frame.saturating_mul(1_000) / rate;
    let (minutes, seconds, millis) = (
        millis_total / 60_000,
        (millis_total / 1_000) % 60,
        millis_total % 1_000,
    );
    if with_millis {
        format!("{minutes}:{seconds:02}.{millis:03}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The ticks inside the view.
pub fn ticks(viewport: &Viewport, rate: u32, min_label_px: f32) -> Vec<Tick> {
    let step = tick_step_frames(viewport.frames_per_px(), rate, min_label_px).max(1);
    let with_millis = step < u64::from(rate.max(1));
    let (first, end) = viewport.visible();
    let mut frame = first.div_ceil(step).saturating_mul(step);
    let mut out = Vec::new();
    while frame <= end {
        out.push(Tick {
            px: viewport.px_of(frame),
            frame,
            label: format_time(frame, rate, with_millis),
        });
        // A step that would leave the frame counter ends the loop: a saturated counter
        // would still satisfy `frame <= end` when the view ends at `u64::MAX`.
        let Some(next) = frame.checked_add(step) else {
            break;
        };
        frame = next;
    }
    out
}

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

    #[test]
    fn ticks_at_the_end_of_the_largest_project_terminate() {
        // A project of `u64::MAX` frames, zoomed all the way in and scrolled to its end:
        // the last visible frame is `u64::MAX` itself, and the step must not loop forever
        // on it once `frame + step` would leave the counter.
        let mut v = Viewport::new(u64::MAX, 1_000.0, 128.0);
        v.zoom_at(0.0, 1e18); // 128 frames per pixel: the project no longer fits the view
        v.scroll_px(f32::MAX); // scroll to the very end
        let ticks = ticks(&v, 48_000, 80.0);
        assert!(!ticks.is_empty());
        assert!(ticks.windows(2).all(|w| w[1].frame > w[0].frame));
        assert!(ticks.len() < 100, "the view holds one screen of ticks");
    }
}
