//! Loop region and time map.

use infamous_units::FrameCount;

/// A loop over `[start, end)` in project frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopRegion {
    start: FrameCount,
    end: FrameCount,
}

/// Why a loop region was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LoopError {
    /// `end` is not after `start`.
    #[error("a loop region must end after it starts")]
    Empty,
}

impl LoopRegion {
    /// A loop over `[start, end)`.
    pub fn new(start: FrameCount, end: FrameCount) -> Result<Self, LoopError> {
        if end <= start {
            return Err(LoopError::Empty);
        }
        Ok(Self { start, end })
    }

    /// First frame of the loop.
    pub fn start(&self) -> FrameCount {
        self.start
    }

    /// Frame after the last frame of the loop.
    pub fn end(&self) -> FrameCount {
        self.end
    }
}

/// Maps output (project) time to source time. Only the identity exists until sub-project 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TimeMap;

impl TimeMap {
    /// The identity map: source frame = output frame.
    pub fn identity() -> Self {
        Self
    }

    /// Source frame that plays at `output`.
    pub fn source_frame(&self, output: FrameCount) -> FrameCount {
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loop_region_must_be_non_empty() {
        assert_eq!(
            LoopRegion::new(FrameCount(10), FrameCount(10)),
            Err(LoopError::Empty)
        );
        assert_eq!(
            LoopRegion::new(FrameCount(10), FrameCount(5)),
            Err(LoopError::Empty)
        );
        let r = LoopRegion::new(FrameCount(10), FrameCount(20)).unwrap();
        assert_eq!((r.start(), r.end()), (FrameCount(10), FrameCount(20)));
    }

    #[test]
    fn identity_time_map_returns_the_same_frame() {
        assert_eq!(
            TimeMap::identity().source_frame(FrameCount(12_345)),
            FrameCount(12_345)
        );
    }
}
