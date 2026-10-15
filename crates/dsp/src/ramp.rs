//! Linear value ramps. State advances per frame, so results never depend on the block size.

/// A value that moves linearly to a target over a number of frames.
#[derive(Debug, Clone, Copy)]
pub struct Ramp {
    current: f32,
    target: f32,
    step: f32,
    remaining: u32,
}

impl Ramp {
    /// A ramp resting at `value`.
    pub fn new(value: f32) -> Self {
        Self {
            current: value,
            target: value,
            step: 0.0,
            remaining: 0,
        }
    }

    /// Starts moving to `target`, reaching it after exactly `frames` calls to [`Ramp::next`].
    pub fn set_target(&mut self, target: f32, frames: u32) {
        if frames == 0 {
            self.current = target;
            self.target = target;
            self.step = 0.0;
            self.remaining = 0;
        } else {
            self.target = target;
            self.step = (target - self.current) / frames as f32;
            self.remaining = frames;
        }
    }

    /// Value for the next frame.
    #[allow(clippy::should_implement_trait)] // a ramp never ends, so it is not an `Iterator`
    pub fn next(&mut self) -> f32 {
        if self.remaining == 0 {
            return self.current;
        }
        self.remaining -= 1;
        if self.remaining == 0 {
            self.current = self.target;
        } else {
            self.current += self.step;
        }
        self.current
    }

    /// Current value without advancing.
    pub fn value(&self) -> f32 {
        self.current
    }

    /// True when the target has been reached.
    pub fn is_idle(&self) -> bool {
        self.remaining == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_reaches_the_target_in_exactly_n_frames() {
        let mut r = Ramp::new(0.0);
        r.set_target(1.0, 4);
        let values: Vec<f32> = (0..6).map(|_| r.next()).collect();
        assert_eq!(values, vec![0.25, 0.5, 0.75, 1.0, 1.0, 1.0]);
        assert!(r.is_idle());
    }

    #[test]
    fn zero_frames_jumps_immediately() {
        let mut r = Ramp::new(0.5);
        r.set_target(2.0, 0);
        assert_eq!(r.next(), 2.0);
        assert!(r.is_idle());
    }

    #[test]
    fn retargeting_mid_ramp_starts_from_the_current_value() {
        let mut r = Ramp::new(0.0);
        r.set_target(1.0, 4);
        r.next();
        r.next(); // 0.5
        r.set_target(0.0, 2);
        assert_eq!(r.next(), 0.25);
        assert_eq!(r.next(), 0.0);
    }
}
