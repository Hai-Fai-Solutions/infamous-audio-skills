//! A choice between named options.

use crate::input::settle::Settle;
use crate::input::{Effect, GestureTracker};
use crate::value::Normalized;

/// Options up to this many are drawn as segmented buttons; more use previous/next arrows.
pub const SEGMENTED_MAX: usize = 5;

/// A window event for a selector.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SelectorInput {
    /// Next option (arrow right/up, next button).
    Next,
    /// Previous option (arrow left/down, previous button).
    Previous,
    /// Pick option `index` (click on a segment).
    Pick(usize),
    /// Scroll wheel, positive upwards, in notches (fractions accumulate).
    Scroll(f32),
}

/// State of one selector. The normalised value of option `i` is `i / (len - 1)`.
#[derive(Debug)]
pub struct SelectorModel {
    options: Vec<String>,
    index: usize,
    scroll_accumulated: f32,
    enabled: bool,
    gesture: GestureTracker,
    settle: Settle,
}

impl SelectorModel {
    /// A selector over `options` (at least two) starting at `index`; `None` for fewer than two.
    pub fn new(options: Vec<String>, index: usize) -> Option<Self> {
        if options.len() < 2 {
            return None;
        }
        let index = index.min(options.len() - 1);
        Some(Self {
            options,
            index,
            scroll_accumulated: 0.0,
            enabled: true,
            gesture: GestureTracker::default(),
            settle: Settle::default(),
        })
    }

    /// All option labels.
    pub fn options(&self) -> &[String] {
        &self.options
    }

    /// The selected index.
    pub fn index(&self) -> usize {
        self.index
    }

    /// The selected label.
    pub fn label(&self) -> &str {
        &self.options[self.index]
    }

    /// True when the options fit a segmented control.
    pub fn is_segmented(&self) -> bool {
        self.options.len() <= SEGMENTED_MAX
    }

    /// The normalised value of option `index`.
    pub fn normalized_of(&self, index: usize) -> Normalized {
        Normalized::new(index as f32 / (self.options.len() - 1) as f32)
    }

    /// Takes a value from the host.
    pub fn set_host_value(&mut self, value: Normalized) {
        if self.settle.accept(value) {
            let last = (self.options.len() - 1) as f32;
            self.index = (value.get() * last).round() as usize;
        }
    }

    /// Enables or disables input.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// True when the selector accepts input.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Handles one input as a complete gesture when the selection changes.
    pub fn handle(&mut self, input: SelectorInput) -> Vec<Effect> {
        let mut out = Vec::new();
        if !self.enabled {
            return out;
        }
        let last = self.options.len() - 1;
        let target = match input {
            SelectorInput::Next => (self.index + 1).min(last),
            SelectorInput::Previous => self.index.saturating_sub(1),
            SelectorInput::Pick(index) => index.min(last),
            SelectorInput::Scroll(notches) => {
                // A non-finite notch count would poison the accumulator (NaN makes every
                // later scroll truncate to zero), and a huge finite one saturates the i64
                // cast, so the index add must saturate rather than overflow.
                if !notches.is_finite() {
                    return out;
                }
                self.scroll_accumulated += notches;
                let whole = self.scroll_accumulated.trunc();
                self.scroll_accumulated -= whole;
                (self.index as i64)
                    .saturating_add(whole as i64)
                    .clamp(0, last as i64) as usize
            }
        };
        if target != self.index {
            self.index = target;
            let value = self.normalized_of(target);
            self.settle.wrote(value);
            self.gesture.complete(value, &mut out);
            if !self.gesture.is_open() {
                self.settle.ended();
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn presets() -> SelectorModel {
        let names = ["Off", "Drums", "Bass", "Vocals", "Guitar", "Master", "Auto"];
        SelectorModel::new(names.iter().map(|s| (*s).to_owned()).collect(), 0).unwrap()
    }

    #[test]
    fn fewer_than_two_options_is_refused() {
        assert!(SelectorModel::new(vec!["Only".to_owned()], 0).is_none());
    }

    #[test]
    fn next_and_previous_stop_at_the_ends_without_empty_gestures() {
        let mut selector = presets();
        assert!(selector.handle(SelectorInput::Previous).is_empty());
        let next = selector.handle(SelectorInput::Next);
        assert_eq!(next.len(), 3);
        assert_eq!(selector.label(), "Drums");
        selector.handle(SelectorInput::Pick(6));
        assert!(selector.handle(SelectorInput::Next).is_empty());
    }

    #[test]
    fn picking_sends_the_normalised_index() {
        let mut selector = presets();
        let effects = selector.handle(SelectorInput::Pick(3));
        assert_eq!(effects[1], Effect::Set(Normalized::new(0.5)));
    }

    #[test]
    fn scroll_accumulates_fractions() {
        let mut selector = presets();
        assert!(selector.handle(SelectorInput::Scroll(0.5)).is_empty());
        assert_eq!(selector.handle(SelectorInput::Scroll(0.5)).len(), 3);
        assert_eq!(selector.index(), 1);
    }

    #[test]
    fn host_values_select_the_nearest_option() {
        let mut selector = presets();
        selector.set_host_value(Normalized::new(1.0));
        assert_eq!(selector.label(), "Auto");
    }

    #[test]
    fn five_options_are_segmented_and_seven_are_not() {
        let five = SelectorModel::new((0..5).map(|i| i.to_string()).collect(), 0).unwrap();
        assert!(five.is_segmented());
        assert!(!presets().is_segmented());
    }

    #[test]
    fn a_disabled_selector_ignores_input() {
        let mut selector = presets();
        selector.set_enabled(false);
        assert!(selector.handle(SelectorInput::Next).is_empty());
        assert_eq!(selector.index(), 0);
        // A scroll while disabled leaves no residue in the accumulator: once
        // re-enabled, half a notch is still just half a notch.
        assert!(selector.handle(SelectorInput::Scroll(0.5)).is_empty());
        selector.set_enabled(true);
        assert!(selector.handle(SelectorInput::Scroll(0.5)).is_empty());
        assert_eq!(selector.index(), 0);
        assert_eq!(selector.handle(SelectorInput::Next).len(), 3);
        assert_eq!(selector.index(), 1);
    }

    #[test]
    fn non_finite_scrolls_are_ignored() {
        let mut selector = presets();
        assert!(selector.handle(SelectorInput::Scroll(f32::NAN)).is_empty());
        assert!(
            selector
                .handle(SelectorInput::Scroll(f32::INFINITY))
                .is_empty()
        );
        assert_eq!(selector.index(), 0);
        // The accumulator survives: a real notch still does nothing on its own…
        assert!(selector.handle(SelectorInput::Scroll(0.5)).is_empty());
        // …and a second one steps exactly once, so NaN never poisoned the residue.
        assert_eq!(selector.handle(SelectorInput::Scroll(0.5)).len(), 3);
        assert_eq!(selector.index(), 1);
    }

    #[test]
    fn huge_scrolls_clamp_to_the_ends_without_overflowing() {
        let mut selector = presets();
        selector.handle(SelectorInput::Pick(3));
        assert_eq!(selector.handle(SelectorInput::Scroll(1e30)).len(), 3);
        assert_eq!(
            selector.index(),
            6,
            "a huge scroll clamps to the last option"
        );
        assert_eq!(selector.handle(SelectorInput::Scroll(-1e30)).len(), 3);
        assert_eq!(
            selector.index(),
            0,
            "a huge negative scroll clamps to the first"
        );
        // The accumulator drained: a fresh half notch is just half a notch.
        assert!(selector.handle(SelectorInput::Scroll(0.5)).is_empty());
        assert_eq!(selector.handle(SelectorInput::Scroll(0.5)).len(), 3);
        assert_eq!(selector.index(), 1);
    }

    #[test]
    fn after_release_a_stale_host_value_does_not_snap_the_control_back() {
        use crate::input::settle::SETTLE_TICKS;

        let names = ["A", "B", "C", "D", "E", "F"];
        let mut selector =
            SelectorModel::new(names.iter().map(|s| (*s).to_owned()).collect(), 0).unwrap();
        selector.handle(SelectorInput::Pick(4));
        assert_eq!(selector.index(), 4);
        assert!((selector.normalized_of(4).get() - 0.8).abs() < 1e-6);

        selector.set_host_value(Normalized::MIN);
        assert_eq!(
            selector.index(),
            4,
            "the first stale host value must be ignored"
        );

        for _ in 0..SETTLE_TICKS {
            selector.set_host_value(Normalized::MIN);
        }
        assert_eq!(
            selector.index(),
            0,
            "the host value wins once the settle window closes"
        );
    }
}
