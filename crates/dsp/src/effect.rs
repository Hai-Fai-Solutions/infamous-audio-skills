//! The effect interface shared by the engine and (later) the plugins.

/// Which channel layouts an effect accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelSupport {
    /// Runs on one or two channels.
    Either,
    /// One channel only; on a stereo signal the engine runs two copies.
    MonoOnly,
    /// Two channels only; a mono signal is duplicated to L/R before it.
    StereoOnly,
}

/// A real-time audio effect. `process` must not allocate, lock or block.
pub trait AudioEffect: Send {
    /// Accepted channel layouts.
    fn channel_support(&self) -> ChannelSupport;

    /// Latency in frames that the engine compensates on the other stems.
    fn latency(&self) -> u32 {
        0
    }

    /// Clears internal state (called on seek).
    fn reset(&mut self);

    /// Processes one block in place; all channel slices have the same length.
    fn process(&mut self, channels: &mut [&mut [f32]]);
}

#[cfg(test)]
mod tests {}
