//! Where a voice gets its frames from: the stream of a worker thread (live) or a direct reader
//! (offline).

use infamous_application::{PortError, SourceReader};
use infamous_units::FrameCount;

/// A source of interleaved frames for one stem.
pub(crate) trait StemInput: Send {
    /// Channels of the delivered frames (1 or 2).
    fn channels(&self) -> usize;

    /// Writes up to `frames` interleaved frames into `out` and returns how many were delivered;
    /// the caller silences the rest. Must not block, allocate or lock when used live.
    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize;

    /// Source reads that failed since the last call. Must not block, allocate or lock when
    /// used live. A failed read delivers nothing; it is never reported as the end of the source.
    fn take_read_errors(&mut self) -> u64;

    /// Whether a read failed and the input stays silent until the next restart. A failed input
    /// delivers nothing by design, so it is not an underrun. Must not block, allocate or lock.
    fn has_failed(&self) -> bool;

    /// The first read error since the last call, for callers that can afford to report it
    /// (offline renders). Inputs that only count errors for the audio thread return `None`.
    fn take_read_failure(&mut self) -> Option<PortError> {
        None
    }

    /// Repositions the input at `start`, optionally looping over `[start, end)`.
    fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>);

    /// Whether at least `min_frames` are buffered (or the source has ended).
    fn ready(&mut self, min_frames: usize) -> bool;
}

/// Frames that can be read from `position` before the loop wraps.
pub(crate) fn run_length(position: u64, loop_region: Option<(u64, u64)>, want: usize) -> usize {
    match loop_region {
        Some((_, end)) if position < end => (end - position).min(want as u64) as usize,
        _ => want,
    }
}

/// Position after reading up to the loop end.
pub(crate) fn wrap(position: u64, loop_region: Option<(u64, u64)>) -> u64 {
    match loop_region {
        Some((start, end)) if position == end => start,
        _ => position,
    }
}

/// Reads straight from a [`SourceReader`]; used by offline renders and tests.
pub(crate) struct DirectInput {
    reader: Box<dyn SourceReader>,
    channels: usize,
    position: u64,
    loop_region: Option<(u64, u64)>,
    read_errors: u64,
    first_failure: Option<PortError>,
    failed: bool,
}

impl DirectInput {
    pub fn new(reader: Box<dyn SourceReader>) -> Self {
        let channels = reader.info().channels.count();
        Self {
            reader,
            channels,
            position: 0,
            loop_region: None,
            read_errors: 0,
            first_failure: None,
            failed: false,
        }
    }
}

impl StemInput for DirectInput {
    fn channels(&self) -> usize {
        self.channels
    }

    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        let ch = self.channels;
        let mut done = 0;
        while done < frames {
            let limit = run_length(self.position, self.loop_region, frames - done);
            let slice = &mut out[done * ch..(done + limit) * ch];
            let read = match self.reader.read(FrameCount(self.position), slice) {
                Ok(read) => read,
                Err(error) => {
                    self.read_errors += 1;
                    self.failed = true;
                    self.first_failure.get_or_insert(error);
                    break;
                }
            };
            done += read;
            self.position += read as u64;
            if read < limit {
                break;
            }
            self.position = wrap(self.position, self.loop_region);
        }
        done
    }

    fn take_read_errors(&mut self) -> u64 {
        std::mem::take(&mut self.read_errors)
    }

    fn has_failed(&self) -> bool {
        self.failed
    }

    fn take_read_failure(&mut self) -> Option<PortError> {
        self.first_failure.take()
    }

    fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>) {
        self.failed = false;
        self.position = start;
        self.loop_region = loop_region;
    }

    fn ready(&mut self, _min_frames: usize) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;
    use infamous_application::SourceOpener;
    use infamous_domain::{CacheKey, Channels};

    #[test]
    fn a_failed_read_is_counted_and_reported_once_with_its_cause() {
        let opener = FailingOpener {
            inner: opener(vec![("a", Channels::Mono, vec![0.5; 100])]),
            fail_from: 10,
        };
        let mut input = DirectInput::new(opener.open(&CacheKey("a".into())).unwrap());
        let mut out = vec![0.0_f32; 64];
        assert_eq!(input.pull(&mut out, 8), 8);
        assert_eq!(input.take_read_errors(), 0);
        assert!(input.take_read_failure().is_none());

        assert_eq!(input.pull(&mut out, 8), 8); // a read that starts before 10 succeeds
        assert_eq!(input.take_read_errors(), 0);
        assert_eq!(input.pull(&mut out, 8), 0); // the next one starts past it and fails
        assert_eq!(input.take_read_errors(), 1);
        let failure = input.take_read_failure().unwrap();
        assert!(failure.0.contains("injected read failure"), "{}", failure.0);
        assert_eq!(input.take_read_errors(), 0);
        assert!(input.take_read_failure().is_none());
    }
}
