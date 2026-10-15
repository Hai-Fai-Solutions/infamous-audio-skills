//! Block-independent crossfades between an old and a new signal.

/// Gain curve of a crossfade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FadeShape {
    /// Gains sum to 1: right for two versions of the same (correlated) signal.
    Linear,
    /// Squared gains sum to 1: right for unrelated signals.
    EqualPower,
}

/// A crossfade of fixed length, advanced one frame at a time.
#[derive(Debug, Clone, Copy)]
pub struct Crossfade {
    shape: FadeShape,
    length: u32,
    position: u32,
}

impl Crossfade {
    /// A fade over `frames` frames.
    pub fn new(shape: FadeShape, frames: u32) -> Self {
        Self {
            shape,
            length: frames,
            position: 0,
        }
    }

    /// `(old, new)` gains for the next frame; ends at `(0, 1)`.
    #[allow(clippy::should_implement_trait)] // yields `(0, 1)` forever, so it is not an `Iterator`
    pub fn next(&mut self) -> (f32, f32) {
        if self.position >= self.length {
            return (0.0, 1.0);
        }
        self.position += 1;
        let t = self.position as f32 / self.length as f32;
        match self.shape {
            FadeShape::Linear => (1.0 - t, t),
            FadeShape::EqualPower => {
                let (sin, cos) = (t * std::f32::consts::FRAC_PI_2).sin_cos();
                (cos, sin)
            }
        }
    }

    /// True once every frame of the fade has been produced.
    pub fn is_done(&self) -> bool {
        self.position >= self.length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_gains_sum_to_one_and_end_on_the_new_signal() {
        let mut f = Crossfade::new(FadeShape::Linear, 8);
        for _ in 0..8 {
            let (old, new) = f.next();
            assert!((old + new - 1.0).abs() < 1e-6);
        }
        assert!(f.is_done());
        assert_eq!(f.next(), (0.0, 1.0));
    }

    #[test]
    fn equal_power_squares_sum_to_one() {
        let mut f = Crossfade::new(FadeShape::EqualPower, 16);
        for _ in 0..16 {
            let (old, new) = f.next();
            assert!((old * old + new * new - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn zero_length_is_done_immediately() {
        let mut f = Crossfade::new(FadeShape::Linear, 0);
        assert!(f.is_done());
        assert_eq!(f.next(), (0.0, 1.0));
    }
}
