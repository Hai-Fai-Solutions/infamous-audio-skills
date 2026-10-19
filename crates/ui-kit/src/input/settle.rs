//! Read-your-writes settling window.
//!
//! After a gesture ends, the widget ignores the host value for a short window so that a
//! lagging binding does not snap the control back to the old value.

use crate::value::Normalized;

/// Number of sync ticks the settle window lasts.
pub(crate) const SETTLE_TICKS: u8 = 8; // 8 × 33 ms ≈ 250 ms

/// Tolerance used when comparing a host value with the last value written by the widget.
const EPSILON: f32 = 1e-6;

/// Tracks the value written during the last gesture and decides when a host value may
/// replace the widget's own value after the gesture ends.
#[derive(Debug, Default)]
pub(crate) struct Settle {
    last_written: Option<Normalized>,
    ticks_left: u8,
}

impl Settle {
    /// Call whenever the widget produces a `Set` effect.
    pub(crate) fn wrote(&mut self, value: Normalized) {
        self.last_written = Some(value);
        self.ticks_left = 0;
    }

    /// Call when the gesture ends.
    pub(crate) fn ended(&mut self) {
        if self.last_written.is_some() {
            self.ticks_left = SETTLE_TICKS;
        }
    }

    /// Returns `true` when `host` must be adopted.
    ///
    /// Outside a window the host value is always accepted. Inside the window the host
    /// value is accepted only when it matches the last written value or when the window
    /// has ticked down to zero.
    pub(crate) fn accept(&mut self, host: Normalized) -> bool {
        if self.ticks_left == 0 {
            return true;
        }
        if let Some(last) = self.last_written
            && (host.get() - last.get()).abs() < EPSILON
        {
            self.ticks_left = 0;
            return true;
        }
        if self.ticks_left > 0 {
            self.ticks_left -= 1;
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(v: f32) -> Normalized {
        Normalized::new(v)
    }

    #[test]
    fn outside_a_window_everything_is_accepted() {
        let mut settle = Settle::default();
        assert!(settle.accept(n(0.1)));
        assert!(settle.accept(n(0.2)));
    }

    #[test]
    fn a_stale_value_is_ignored_for_the_window() {
        let mut settle = Settle::default();
        settle.wrote(n(0.8));
        settle.ended();
        assert!(
            !settle.accept(n(0.1)),
            "the old host value must be ignored right after release"
        );
    }

    #[test]
    fn the_written_value_ends_the_window_early() {
        let mut settle = Settle::default();
        settle.wrote(n(0.8));
        settle.ended();
        assert!(settle.accept(n(0.8)));
        assert!(
            settle.accept(n(0.1)),
            "the window closed on the matching value"
        );
    }

    #[test]
    fn a_different_value_wins_after_the_window() {
        let mut settle = Settle::default();
        settle.wrote(n(0.8));
        settle.ended();
        for _ in 0..SETTLE_TICKS {
            assert!(!settle.accept(n(0.1)));
        }
        assert!(settle.accept(n(0.1)));
    }

    #[test]
    fn a_new_write_cancels_the_window() {
        let mut settle = Settle::default();
        settle.wrote(n(0.8));
        settle.ended();
        assert!(!settle.accept(n(0.1)));
        settle.wrote(n(0.9));
        assert!(
            settle.accept(n(0.1)),
            "a new write cancels the settle window"
        );
    }
}
