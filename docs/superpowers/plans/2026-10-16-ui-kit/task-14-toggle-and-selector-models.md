# Task 14 — Toggle and selector models

> This is Task 14 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 14: Toggle and selector models

**Files:**
- Create: `crates/ui-kit/src/model/{toggle.rs,selector.rs}`
- Modify: `crates/ui-kit/src/model/mod.rs`

**Interfaces:**
- Consumes: `Effect`, `GestureTracker` (Task 8), `Normalized` (Task 4).
- Produces (`infamous_ui_kit::model`):

```rust
pub enum ToggleInput { Toggle }
pub struct ToggleModel { /* on, enabled, gesture */ }
impl ToggleModel {
    pub fn new(on: bool) -> Self;      pub fn is_on(&self) -> bool;
    pub fn set_host_value(&mut self, value: Normalized);        // >= 0.5 is on
    pub fn set_enabled(&mut self, enabled: bool);               pub fn is_enabled(&self) -> bool;
    pub fn handle(&mut self, input: ToggleInput) -> Vec<Effect>;   // [Begin, Set(1 or 0), End]
}
pub const SEGMENTED_MAX: usize = 5;
pub enum SelectorInput { Next, Previous, Pick(usize), Scroll(f32) }
pub struct SelectorModel { /* options, index, scroll_accumulated, enabled, gesture */ }
impl SelectorModel {
    pub fn new(options: Vec<String>, index: usize) -> Option<Self>;   // None for fewer than two options
    pub fn options(&self) -> &[String];  pub fn index(&self) -> usize;  pub fn label(&self) -> &str;
    pub fn is_segmented(&self) -> bool;                      // options <= SEGMENTED_MAX
    pub fn normalized_of(&self, index: usize) -> Normalized; // index / (len - 1)
    pub fn set_host_value(&mut self, value: Normalized);
    pub fn set_enabled(&mut self, enabled: bool);            pub fn is_enabled(&self) -> bool;
    pub fn handle(&mut self, input: SelectorInput) -> Vec<Effect>;   // a whole gesture, nothing if unchanged
}
```

- [ ] **Step 1: Write the failing tests**

Replace `model/mod.rs` with the final version:

```rust
//! View-models of the widgets that are not dials or sliders.

mod meter;
mod selector;
mod toggle;

pub use meter::{
    FALL_DB_PER_SECOND, HOLD_SECONDS, MeterBallistics, MeterKind, MeterReading, MeterSource,
};
pub use selector::{SEGMENTED_MAX, SelectorInput, SelectorModel};
pub use toggle::{ToggleInput, ToggleModel};
```

`crates/ui-kit/src/model/toggle.rs` (tests only for now):

```rust
//! An on/off control.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggling_is_a_complete_gesture_to_one_or_zero() {
        let mut toggle = ToggleModel::new(false);
        assert_eq!(
            toggle.handle(ToggleInput::Toggle),
            vec![Effect::Begin, Effect::Set(Normalized::MAX), Effect::End]
        );
        assert!(toggle.is_on());
        assert_eq!(
            toggle.handle(ToggleInput::Toggle),
            vec![Effect::Begin, Effect::Set(Normalized::MIN), Effect::End]
        );
    }

    #[test]
    fn host_values_set_the_state_at_one_half() {
        let mut toggle = ToggleModel::new(false);
        toggle.set_host_value(Normalized::new(0.5));
        assert!(toggle.is_on());
        toggle.set_host_value(Normalized::new(0.49));
        assert!(!toggle.is_on());
    }

    #[test]
    fn a_disabled_toggle_ignores_clicks() {
        let mut toggle = ToggleModel::new(false);
        toggle.set_enabled(false);
        assert!(toggle.handle(ToggleInput::Toggle).is_empty());
        assert!(!toggle.is_on());
    }
}
```

`crates/ui-kit/src/model/selector.rs` (tests only for now):

```rust
//! A choice between named options.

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
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --no-default-features model::`
Expected: FAIL to compile: ``cannot find type `ToggleModel` in this scope`` and
``cannot find type `SelectorModel` in this scope``.

- [ ] **Step 3: Implement the toggle**

Replace everything above `#[cfg(test)]` in `toggle.rs` with:

```rust
//! An on/off control.

use crate::input::{Effect, GestureTracker};
use crate::value::Normalized;

/// A window event for a toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleInput {
    /// Click, Space or Enter.
    Toggle,
}

/// State of one toggle; the normalised value is 0 (off) or 1 (on).
#[derive(Debug)]
pub struct ToggleModel {
    on: bool,
    enabled: bool,
    gesture: GestureTracker,
}

impl ToggleModel {
    /// A toggle that starts in the given state.
    pub fn new(on: bool) -> Self {
        Self {
            on,
            enabled: true,
            gesture: GestureTracker::default(),
        }
    }

    /// True when on.
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// Takes a value from the host (`>= 0.5` is on).
    pub fn set_host_value(&mut self, value: Normalized) {
        self.on = value.get() >= 0.5;
    }

    /// Enables or disables input.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// True when the toggle accepts input.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Flips the state as a complete gesture.
    pub fn handle(&mut self, input: ToggleInput) -> Vec<Effect> {
        let mut out = Vec::new();
        if !self.enabled {
            return out;
        }
        match input {
            ToggleInput::Toggle => {
                self.on = !self.on;
                let value = if self.on {
                    Normalized::MAX
                } else {
                    Normalized::MIN
                };
                self.gesture.complete(value, &mut out);
            }
        }
        out
    }
}
```

- [ ] **Step 4: Implement the selector**

Replace everything above `#[cfg(test)]` in `selector.rs` with:

```rust
//! A choice between named options.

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
        let last = (self.options.len() - 1) as f32;
        self.index = (value.get() * last).round() as usize;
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
            self.gesture.complete(self.normalized_of(target), &mut out);
        }
        out
    }
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit --no-default-features`
Expected: PASS, 92 tests (80 + 3 toggle + 9 selector). The headless core is complete.

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run ui-kit-headless
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the toggle and selector models"
```

**Expected output:** `rs-check` and `ui-kit-headless` green; one commit.
