//! Which part of the project the timeline shows: the first frame and the zoom.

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
        let mut v = Self {
            start: 0.0,
            frames_per_px: min_frames_per_px.max(1.0),
            width_px: width_px.max(1.0),
            total,
            min_frames_per_px: min_frames_per_px.max(1.0),
        };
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
        self.frames_per_px = self
            .frames_per_px
            .clamp(self.min_frames_per_px, self.fit_frames_per_px());
        let max_start = (self.total as f64 - self.span()).max(0.0);
        self.start = self.start.clamp(0.0, max_start);
    }

    /// Shows the whole project.
    pub fn fit(&mut self) {
        self.frames_per_px = self.fit_frames_per_px();
        self.start = 0.0;
    }

    /// The first visible frame.
    pub fn start(&self) -> f64 {
        self.start
    }
    /// Frames per pixel.
    pub fn frames_per_px(&self) -> f64 {
        self.frames_per_px
    }
    /// Width in pixels.
    pub fn width_px(&self) -> f32 {
        self.width_px
    }
    /// Frames of the project.
    pub fn total_frames(&self) -> u64 {
        self.total
    }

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
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let anchor = self.start + f64::from(px) * self.frames_per_px;
        self.frames_per_px =
            (self.frames_per_px / factor).clamp(self.min_frames_per_px, self.fit_frames_per_px());
        self.start = anchor - f64::from(px) * self.frames_per_px;
        self.clamp();
    }

    /// Scrolls by `dx` pixels (positive moves later in time).
    pub fn scroll_px(&mut self, dx: f32) {
        if !dx.is_finite() {
            return;
        }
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
        if frame >= first && frame < end {
            return false;
        }
        self.start = frame as f64;
        self.clamp();
        true
    }
}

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
