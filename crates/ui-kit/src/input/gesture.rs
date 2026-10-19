//! Keeps `Begin` and `End` paired, whatever order the inputs arrive in.

use super::Effect;
use crate::value::Normalized;

/// Tracks whether a gesture is open and emits only well-formed effect sequences.
#[derive(Debug, Default)]
pub struct GestureTracker {
    open: bool,
}

impl GestureTracker {
    /// True between a `Begin` and its `End`.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Opens a gesture unless one is open.
    pub fn begin(&mut self, out: &mut Vec<Effect>) {
        if !self.open {
            self.open = true;
            out.push(Effect::Begin);
        }
    }

    /// Sets a value inside the gesture, opening it first if needed.
    pub fn set(&mut self, value: Normalized, out: &mut Vec<Effect>) {
        self.begin(out);
        out.push(Effect::Set(value));
    }

    /// Closes the gesture if one is open.
    pub fn end(&mut self, out: &mut Vec<Effect>) {
        if self.open {
            self.open = false;
            out.push(Effect::End);
        }
    }

    /// A one-shot change (key press, reset): `Begin Set End`, or just `Set` inside an open gesture.
    pub fn complete(&mut self, value: Normalized, out: &mut Vec<Effect>) {
        if self.open {
            out.push(Effect::Set(value));
        } else {
            out.extend([Effect::Begin, Effect::Set(value), Effect::End]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(v: f32) -> Normalized {
        Normalized::new(v)
    }

    #[test]
    fn set_opens_the_gesture_once() {
        let mut tracker = GestureTracker::default();
        let mut out = Vec::new();
        tracker.set(n(0.1), &mut out);
        tracker.set(n(0.2), &mut out);
        tracker.end(&mut out);
        assert_eq!(
            out,
            vec![
                Effect::Begin,
                Effect::Set(n(0.1)),
                Effect::Set(n(0.2)),
                Effect::End
            ]
        );
        assert!(!tracker.is_open());
    }

    #[test]
    fn end_without_begin_emits_nothing() {
        let mut tracker = GestureTracker::default();
        let mut out = Vec::new();
        tracker.end(&mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn complete_is_a_whole_gesture_when_none_is_open() {
        let mut tracker = GestureTracker::default();
        let mut out = Vec::new();
        tracker.complete(n(0.5), &mut out);
        assert_eq!(out, vec![Effect::Begin, Effect::Set(n(0.5)), Effect::End]);
        assert!(!tracker.is_open());
    }

    #[test]
    fn complete_inside_an_open_gesture_only_sets() {
        let mut tracker = GestureTracker::default();
        let mut out = Vec::new();
        tracker.begin(&mut out);
        tracker.complete(n(0.5), &mut out);
        assert_eq!(out, vec![Effect::Begin, Effect::Set(n(0.5))]);
        assert!(tracker.is_open());
    }
}
