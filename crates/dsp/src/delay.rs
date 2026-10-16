//! Fixed sample delay used for latency compensation and the limiter's lookahead.

/// A delay of a fixed number of frames for one channel.
#[derive(Debug, Clone)]
pub struct DelayLine {
    buffer: Vec<f32>,
    position: usize,
}

impl DelayLine {
    /// A delay of `frames` frames (zero is a passthrough).
    pub fn new(frames: usize) -> Self {
        Self {
            buffer: vec![0.0; frames],
            position: 0,
        }
    }

    /// Delay in frames.
    pub fn delay(&self) -> usize {
        self.buffer.len()
    }

    /// Pushes one sample and returns the one from `delay` frames ago.
    pub fn process_sample(&mut self, input: f32) -> f32 {
        if self.buffer.is_empty() {
            return input;
        }
        let output = self.buffer[self.position];
        self.buffer[self.position] = input;
        self.position += 1;
        if self.position == self.buffer.len() {
            self.position = 0;
        }
        output
    }

    /// Delays a block in place.
    pub fn process(&mut self, block: &mut [f32]) {
        for sample in block {
            *sample = self.process_sample(*sample);
        }
    }

    /// Clears the delayed signal.
    pub fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.position = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_impulse_appears_after_the_delay() {
        let mut d = DelayLine::new(3);
        let mut buf = vec![1.0, 0.0, 0.0, 0.0, 0.0];
        d.process(&mut buf);
        assert_eq!(buf, vec![0.0, 0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn splitting_the_input_into_blocks_changes_nothing() {
        let input: Vec<f32> = (0..20).map(|i| i as f32).collect();
        let mut whole = input.clone();
        DelayLine::new(5).process(&mut whole);
        let mut split = input;
        let mut d = DelayLine::new(5);
        let (a, b) = split.split_at_mut(7);
        d.process(a);
        d.process(b);
        assert_eq!(whole, split);
    }

    #[test]
    fn zero_delay_is_a_passthrough() {
        let mut d = DelayLine::new(0);
        let mut buf = vec![0.5, -0.5];
        d.process(&mut buf);
        assert_eq!(buf, vec![0.5, -0.5]);
    }
}
