//! Transport state on the audio thread: position, loop, fades and phases.

use crate::input::wrap;

/// Position after playing `frames` frames from `position`.
pub(crate) fn advance(
    position: u64,
    frames: u64,
    loop_region: Option<(u64, u64)>,
    length: u64,
) -> u64 {
    let mut position = position;
    let mut remaining = frames;
    while remaining > 0 {
        match loop_region {
            Some((_, end)) if position < end => {
                let step = (end - position).min(remaining);
                position += step;
                remaining -= step;
                position = wrap(position, loop_region);
            }
            _ => {
                position = position.saturating_add(remaining);
                remaining = 0;
            }
        }
    }
    if loop_region.is_none() {
        position.min(length)
    } else {
        position
    }
}

/// What the transport will do once its fade-out has finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum After {
    /// Stop producing sound.
    Pause,
    /// Reposition, then keep playing once the streams are ready.
    Seek(u64),
    /// Reposition and stay paused (a pause arrived during the fade).
    SeekPaused(u64),
}

/// Phase of the transport state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Silent; streams keep their data.
    Paused,
    /// Producing sound.
    Running,
    /// Fading out before `After`.
    FadeOut(After),
    /// Playing was requested but streams are not ready yet; silent.
    Syncing,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advance_wraps_exactly_at_the_loop_end() {
        let region = Some((1_000, 3_000));
        assert_eq!(advance(2_998, 5, region, 10_000), 1_003);
        assert_eq!(advance(1_000, 2_000, region, 10_000), 1_000);
        assert_eq!(advance(1_000, 4_500, region, 10_000), 1_500);
    }

    #[test]
    fn advance_ignores_a_loop_that_is_already_behind() {
        assert_eq!(advance(5_000, 100, Some((1_000, 3_000)), 10_000), 5_100);
    }

    #[test]
    fn advance_stops_at_the_end_without_a_loop() {
        assert_eq!(advance(9_990, 100, None, 10_000), 10_000);
        assert_eq!(advance(10_000, 100, None, 10_000), 10_000);
    }
}
