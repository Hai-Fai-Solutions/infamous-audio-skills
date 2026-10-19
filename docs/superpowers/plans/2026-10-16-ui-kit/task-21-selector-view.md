# Task 21 — The selector view

> This is Task 21 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 21: The selector view

**Files:**
- Create: `crates/ui-kit/src/gui/selector.rs`
- Modify: `crates/ui-kit/src/gui/mod.rs`, `crates/ui-kit/assets/themes/widgets.css`

**Interfaces:**
- Consumes: `SelectorModel`, `SelectorInput`, `Controller` (Tasks 8, 14), `ParamKind` (Task 7),
  `control_key` (Task 17), `SyncTick`, `Harness` (Task 16).
- Produces (`infamous_ui_kit::gui`):

```rust
pub enum SelectorEvent { Pick(usize), Next, Previous }        // sent by the selector's own buttons
pub struct Selector { /* model, controller, index signal */ }  // impl View
impl Selector {
    /// `None` when the parameter is not `ParamKind::Choice`.
    pub fn new(cx: &mut Context, controller: Controller) -> Option<Handle<'_, Self>>;
}
```

Up to five options render as segmented buttons (`.ui-selector-segment`, the selected one
`:checked`); more render as `<` label `>` (decision U15, no popup). The parameter name renders
as a caption above the control (`.ui-selector-caption`, the dial's caption pattern; the pill
moved to an inner `.ui-selector-row` so the caption sits above it — phase E review addition),
so two selectors side by side are never unlabelled. Clicking a segment or an arrow
emits a `SelectorEvent` to the selector (via `on_press`, which propagates upward); arrow keys
(Up/Right next, Down/Left previous) and the scroll wheel (one option per notch, fractions
accumulate) work too. Every change is a whole gesture. Role `RadioGroup` with `.navigable(true)`;
the accesskit node (read back through `BackendContext::process_tree_updates()`) carries that role,
the parameter's name and `Action::Focus`, plus — phase E review addition — the current option's
label as `value` and the index as percent-of-range `numeric_value` (index / last index × 100,
the dial's convention).

The shapes below were fixed in the Task 17-20 reviews after this plan text was written; the code
follows the fixed pattern:

- Arrow keys step on `WindowEvent::KeyDown` **on purpose**: they must auto-repeat while held, and
  each repeat is one complete three-call gesture. The toggle's release-only `KeyUp` rule applies
  to keys that *activate* (Space/Enter — releases never repeat); a selector has no such key, and
  its discrete actions are mouse presses.
- There is deliberately **no `MouseDown` arm** on the selector itself: a press lands on a segment
  or an arrow, and Vizia runs an `on_press` callback only when the press's target is that element
  (`cx.current == meta.target`, additionally gated on `!is_disabled()`, which inherits through the
  `disabled` style), so a bubbled press can never act on the wrong option.
- `input()` and the `SyncTick` arm push the model into the `index` signal through a
  compare-then-set `refresh()` (`Signal::set` has no equality short-circuit; the 30 Hz tick would
  otherwise re-run every `checked` binding while the selector sits idle), and a tick follows the
  host value in without echoing back (no `Controller` call).
- The tests assert state, not just binding calls (Tasks 19/20 precedent): layout classes (segments
  vs arrows vs current-label), the `:checked` pattern per segment, the `index` signal read back
  through `DataContext::try_data::<Selector>`, both sync-tick halves (host pull + no echo), the
  wheel wiring, the a11y exposure above, and a view-level disabled test (two disabled builds — one
  per input path — so a gate missing from either event arm is caught instead of masked by the arm
  that ran first).

- [ ] **Step 1: Write the failing tests**

Replace `gui/mod.rs` with:

```rust
//! The Vizia views (feature `gui`).

mod dial;
mod meter;
mod selector;
mod slider;
mod sync;
#[cfg(test)]
pub(crate) mod testing;
mod theme;
mod toggle;

pub use dial::{Dial, DialEvent};
pub use meter::Meter;
pub use selector::{Selector, SelectorEvent};
pub use slider::{SliderEvent, SliderLabels, SliderSignals, SliderTrack, labeled_slider};
pub use sync::{SCROLL_IDLE, SYNC_INTERVAL, SyncTick, start_sync};
pub use theme::{ThemeEvent, ThemeManager, install};
pub use toggle::Toggle;
```

`crates/ui-kit/src/gui/selector.rs` (tests only for now):

```rust
//! The Vizia view of a selector: segmented buttons or previous/next arrows.

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::binding::{BindingCall, MemoryBinding, ParamBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::Normalized;

    fn presets() -> Rc<MemoryBinding> {
        let options = ["Off", "Drums", "Bass", "Vocals", "Guitar", "Master", "Auto"];
        let meta = ParamMeta::choice(
            "preset",
            "Preset",
            options.iter().map(|s| (*s).to_owned()).collect(),
            0,
        )
        .unwrap();
        Rc::new(MemoryBinding::new(meta))
    }

    /// A five-option parameter: the largest set that still renders as segments.
    fn routing() -> Rc<MemoryBinding> {
        let options = ["In", "Bus 1", "Bus 2", "Bus 3", "Out"];
        let meta = ParamMeta::choice(
            "routing",
            "Routing",
            options.iter().map(|s| (*s).to_owned()).collect(),
            0,
        )
        .unwrap();
        Rc::new(MemoryBinding::new(meta))
    }

    /// The state a click, a key or a sync tick must have pushed into the built view.
    fn drawn(harness: &mut Harness, entity: Entity) -> usize {
        harness.cx().with_current(entity, |cx| {
            cx.try_data::<Selector>()
                .expect("the selector view is registered under its entity")
                .index
                .get()
        })
    }

    /// What the stylesheet and the accessibility tree read back: the `:checked` pseudo-class.
    fn is_checked(harness: &mut Harness, entity: Entity) -> bool {
        EventContext::new_with_current(harness.cx(), entity).is_checked()
    }

    /// Whether `entity` currently carries `class` (what the stylesheet matches on).
    fn has_class(harness: &mut Harness, entity: Entity, class: &str) -> bool {
        with_class(harness, entity, class).contains(&entity)
    }

    /// Every descendant of `entity` carrying `class`, in tree order.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }

    #[test]
    fn the_arrow_keys_step_through_the_options() {
        let mut harness = Harness::new();
        let binding = presets();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        // Seven options: the arrow layout, not the segmented one.
        assert!(has_class(&mut harness, selector, "ui-selector"));
        assert!(
            with_class(&mut harness, selector, "ui-selector-segment").is_empty(),
            "seven options do not fit the segmented layout"
        );
        assert_eq!(
            with_class(&mut harness, selector, "ui-selector-arrow").len(),
            2,
            "the arrow layout builds a previous and a next button"
        );
        assert_eq!(
            with_class(&mut harness, selector, "ui-selector-label").len(),
            1,
            "and one label showing the selected option"
        );
        assert_eq!(
            with_class(&mut harness, selector, "ui-selector-caption").len(),
            1,
            "and a caption naming the parameter above the control"
        );
        assert_eq!(
            drawn(&mut harness, selector),
            0,
            "the view starts on the first option"
        );
        // Focus 7: the group reaches assistive tech as a RadioGroup named for the
        // parameter, focusable like everything a mouse can reach, carrying the current
        // option as text value and its position as percent-of-range numeric value.
        harness.backend.process_tree_updates();
        assert!(
            harness.cx().tree_updates.iter().flatten().any(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == Role::RadioGroup
                        && node.label() == Some("Preset")
                        && node.supports_action(Action::Focus)
                        && node.value() == Some("Off")
                        && node.numeric_value() == Some(0.0)
                })
            }),
            "the selector is exposed as a focusable RadioGroup named after the parameter"
        );
        harness.send(selector, WindowEvent::KeyDown(Code::ArrowRight, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(1.0 / 6.0)),
                BindingCall::End
            ]
        );
        assert_eq!(
            drawn(&mut harness, selector),
            1,
            "the arrow pushed the view on one option"
        );
        // The step reached assistive tech too: text value = the option's label, numeric
        // value = its position in the range.
        harness.backend.process_tree_updates();
        assert!(
            harness.cx().tree_updates.iter().flatten().any(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == Role::RadioGroup
                        && node.value() == Some("Drums")
                        && node
                            .numeric_value()
                            .is_some_and(|v| (v - 100.0 / 6.0).abs() < 1e-6)
                })
            }),
            "stepping updates the selector's text and numeric values"
        );
        // Arrow keys step and auto-repeat on purpose (unlike a toggle's activation
        // keys, which must fire on release): a second key-down steps again…
        harness.send(selector, WindowEvent::KeyDown(Code::ArrowRight, None));
        assert_eq!(
            drawn(&mut harness, selector),
            2,
            "a repeated key-down steps again"
        );
        // …and Down is the previous option.
        harness.send(selector, WindowEvent::KeyDown(Code::ArrowDown, None));
        assert_eq!(drawn(&mut harness, selector), 1, "Down steps back");
        assert_eq!(
            binding.calls().len(),
            9,
            "each step is one whole three-call gesture"
        );
    }

    #[test]
    fn picking_an_option_sends_its_index() {
        let mut harness = Harness::new();
        let binding = presets();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        harness.send(selector, SelectorEvent::Pick(3));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.5)),
                BindingCall::End
            ]
        );
        assert!((binding.normalized().get() - 0.5).abs() < 1e-6);
        assert_eq!(
            drawn(&mut harness, selector),
            3,
            "the view shows the picked option"
        );
        // A sync tick follows the host without echoing: the host's value is pulled in…
        binding.set_from_host(Normalized::MAX);
        harness.sync();
        assert_eq!(
            drawn(&mut harness, selector),
            6,
            "the tick pulled the host's option into the view"
        );
        assert_eq!(
            binding.calls().len(),
            3,
            "…and the tick adds no calls of its own"
        );
    }

    #[test]
    fn the_wheel_steps_one_option_per_notch() {
        let mut harness = Harness::new();
        let binding = presets();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        // A fraction of a notch changes nothing yet but stays in the accumulator…
        harness.send(selector, WindowEvent::MouseScroll(0.0, 0.5));
        assert_eq!(binding.calls(), vec![], "half a notch is not a gesture yet");
        assert_eq!(
            drawn(&mut harness, selector),
            0,
            "and the view has not moved"
        );
        // …and the next half completes it: one option per accumulated notch, one gesture.
        harness.send(selector, WindowEvent::MouseScroll(0.0, 0.5));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(1.0 / 6.0)),
                BindingCall::End
            ]
        );
        assert_eq!(drawn(&mut harness, selector), 1, "a whole notch steps up");
        // A downward notch steps back — again one whole three-call gesture.
        harness.send(selector, WindowEvent::MouseScroll(0.0, -1.0));
        assert_eq!(
            drawn(&mut harness, selector),
            0,
            "the wheel steps both ways"
        );
        assert_eq!(
            binding.calls().len(),
            6,
            "each notch change is one whole three-call gesture"
        );
    }

    #[test]
    fn five_options_render_as_checked_segments() {
        let mut harness = Harness::new();
        let binding = routing();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        let segments = with_class(&mut harness, selector, "ui-selector-segment");
        assert_eq!(segments.len(), 5, "five options are five segments");
        assert!(
            with_class(&mut harness, selector, "ui-selector-arrow").is_empty(),
            "the segmented layout builds no arrows"
        );
        assert_eq!(
            with_class(&mut harness, selector, "ui-selector-caption").len(),
            1,
            "the segmented layout captions the parameter name above the control too"
        );
        let checked: Vec<bool> = segments
            .iter()
            .map(|segment| is_checked(&mut harness, *segment))
            .collect();
        assert_eq!(
            checked,
            vec![true, false, false, false, false],
            "the first option starts `:checked`"
        );
        harness.send(selector, SelectorEvent::Pick(2));
        assert_eq!(
            drawn(&mut harness, selector),
            2,
            "the view follows the pick"
        );
        let checked: Vec<bool> = segments
            .iter()
            .map(|segment| is_checked(&mut harness, *segment))
            .collect();
        assert_eq!(
            checked,
            vec![false, false, true, false, false],
            "`:checked` moved to the picked segment — what the stylesheet paints"
        );
    }

    #[test]
    fn a_disabled_selector_ignores_clicks_at_the_view() {
        let mut harness = Harness::new();
        // Park the host mid-range: the build must start on the host's option, and every
        // disabled input below has a different option to step to (an end-of-range index
        // would clamp its next step into a no-op and hide a missing disable gate).
        // Two disabled builds: each input path must gate on the view's disabled state by
        // itself — the first input to run would otherwise switch the model off for every
        // later one and mask a missing gate in the arms it did not go through.
        let keying = presets();
        keying.set_from_host(Normalized::new(0.5));
        // The Handle modifier consumes the handle, so disable in one expression; the
        // enabled direction is already pinned by the tests above.
        let keys = Selector::new(harness.cx(), Controller::new(keying.clone()))
            .unwrap()
            .disabled(true)
            .entity();
        assert!(
            EventContext::new_with_current(harness.cx(), keys).is_disabled(),
            "the selector really was built disabled"
        );
        assert_eq!(
            drawn(&mut harness, keys),
            3,
            "a disabled selector still starts on the host's option"
        );
        harness.send(keys, WindowEvent::KeyDown(Code::ArrowRight, None));
        harness.send(keys, WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(
            keying.calls(),
            vec![],
            "a disabled selector turns keys and scrolls into nothing"
        );
        assert_eq!(
            drawn(&mut harness, keys),
            3,
            "and keeps showing the selection"
        );

        let clicking = presets();
        clicking.set_from_host(Normalized::new(0.5));
        let click_target = Selector::new(harness.cx(), Controller::new(clicking.clone()))
            .unwrap()
            .disabled(true)
            .entity();
        harness.send(click_target, SelectorEvent::Pick(2));
        assert_eq!(
            clicking.calls(),
            vec![],
            "a disabled selector turns clicks into nothing"
        );
        assert_eq!(
            drawn(&mut harness, click_target),
            3,
            "and the clicked option never reached the view"
        );
        // The display keeps working while disabled: a tick still pulls the host value.
        clicking.set_from_host(Normalized::MAX);
        harness.sync();
        assert_eq!(
            drawn(&mut harness, click_target),
            6,
            "a tick follows the host even while the selector is disabled"
        );
        assert_eq!(clicking.calls(), vec![], "…without echoing anything back");
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --lib gui::selector`
Expected: FAIL to compile: ``cannot find type `Selector` in this scope`` (plus the expected
superset for `EventContext`/`SelectorEvent`/`WindowEvent`/`Code`, whose prelude import lives
above the not-yet-written `#[cfg(test)]` boundary).

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `gui/selector.rs` with:

```rust
//! The Vizia view of a selector: segmented buttons or previous/next arrows.

use vizia_core::prelude::*;

use super::dial::control_key;
use super::sync::SyncTick;
use crate::binding::ParamKind;
use crate::input::{ControlKey, Controller};
use crate::model::{SelectorInput, SelectorModel};

/// Events the selector's own buttons send to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectorEvent {
    /// Pick option `n`.
    Pick(usize),
    /// Step to the next option.
    Next,
    /// Step to the previous option.
    Previous,
}

/// A choice between named options.
pub struct Selector {
    model: SelectorModel,
    controller: Controller,
    index: Signal<usize>,
}

impl Selector {
    /// Builds a selector for a `Choice` parameter; `None` for a parameter of another kind, or
    /// for a `Choice` with fewer than two options (the model refuses those).
    pub fn new(cx: &mut Context, controller: Controller) -> Option<Handle<'_, Self>> {
        let meta = controller.binding().meta().clone();
        let ParamKind::Choice(options) = &meta.kind else {
            return None;
        };
        let options = options.clone();
        let mut model = SelectorModel::new(options.clone(), 0)?;
        model.set_host_value(controller.binding().normalized());
        let index = Signal::new(model.index());
        let segmented = model.is_segmented();
        let caption = meta.name.clone();
        let name = caption.clone();
        // Percent-of-range denominator and the option labels for the text value; the
        // model refuses fewer than two options, so `steps` cannot be zero.
        let steps = (options.len() - 1) as f64;
        let text_labels = options.clone();

        Some(
            Self {
                model,
                controller,
                index,
            }
            .build(cx, move |cx| {
                Label::new(cx, caption)
                    .class("ui-selector-caption")
                    .hoverable(false);
                HStack::new(cx, move |cx| {
                    if segmented {
                        for (position, option) in options.iter().enumerate() {
                            Label::new(cx, option.clone())
                                .class("ui-selector-segment")
                                .checked(index.map(move |i| *i == position))
                                .on_press(move |cx| cx.emit(SelectorEvent::Pick(position)));
                        }
                    } else {
                        let labels = options.clone();
                        Label::new(cx, "<")
                            .class("ui-selector-arrow")
                            .on_press(|cx| cx.emit(SelectorEvent::Previous));
                        Label::new(cx, index.map(move |i| labels[*i].clone()))
                            .class("ui-selector-label")
                            .hoverable(false);
                        Label::new(cx, ">")
                            .class("ui-selector-arrow")
                            .on_press(|cx| cx.emit(SelectorEvent::Next));
                    }
                })
                .class("ui-selector-row");
            })
            .class("ui-selector")
            .navigable(true)
            .role(Role::RadioGroup)
            .name(name)
            // Percent of range (option index / last index × 100) like the dial, and the
            // current option's label as the human-readable text value.
            .numeric_value(index.map(move |i| *i as f64 * 100.0 / steps))
            .text_value(index.map(move |i| text_labels[*i].clone())),
        )
    }

    fn input(&mut self, input: SelectorInput) {
        let effects = self.model.handle(input);
        self.controller.apply(&effects);
        self.refresh();
    }

    /// Pushes the model into the drawing/accessibility signal.
    ///
    /// Compare-then-set: `Signal::set` has no equality short-circuit, and the sync tick runs
    /// 30 times a second, so an unconditional write would re-run every `checked` binding
    /// 30×/s while the selector sits idle.
    fn refresh(&self) {
        let index = self.model.index();
        if self.index.get() != index {
            self.index.set(index);
        }
    }

    fn sync(&mut self) {
        self.model
            .set_host_value(self.controller.binding().normalized());
        self.refresh();
    }
}

impl View for Selector {
    fn element(&self) -> Option<&'static str> {
        Some("selector")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| self.sync());
        event.map(|e: &SelectorEvent, meta| {
            self.model.set_enabled(!cx.is_disabled());
            match e {
                SelectorEvent::Pick(position) => self.input(SelectorInput::Pick(*position)),
                SelectorEvent::Next => self.input(SelectorInput::Next),
                SelectorEvent::Previous => self.input(SelectorInput::Previous),
            }
            meta.consume();
        });
        event.map(|window_event, _| {
            // No `MouseDown` arm: a press lands on a segment or an arrow, whose `on_press`
            // Vizia gates on the press's own target (`cx.current == meta.target`), so a
            // bubbled press can never act on the wrong option.
            self.model.set_enabled(!cx.is_disabled());
            match window_event {
                WindowEvent::MouseScroll(_, y) if *y != 0.0 => {
                    self.input(SelectorInput::Scroll(*y));
                }
                // Arrow keys step, and auto-repeat on purpose — each repeated step is one
                // complete three-call gesture — so unlike a toggle's activation keys
                // (which fire on release, never repeats) `KeyDown` is correct here.
                WindowEvent::KeyDown(code, _) => match control_key(*code) {
                    Some(ControlKey::Up) => self.input(SelectorInput::Next),
                    Some(ControlKey::Down) => self.input(SelectorInput::Previous),
                    _ => {}
                },
                _ => {}
            }
        });
    }
}
```

- [ ] **Step 4: Add the selector rules**

Append to `crates/ui-kit/assets/themes/widgets.css`:

```css
/* Selector */
.ui-selector {
    layout-type: column;
    alignment: center;
    gap: 4px;
    width: auto;
    height: auto;
}
.ui-selector:focus-visible {
    outline-width: 2px;
    outline-color: var(--ui-focus);
}
.ui-selector:disabled {
    opacity: 0.4;
}
.ui-selector-caption {
    color: var(--ui-text-dim);
    font-size: 12px;
}
.ui-selector-row {
    layout-type: row;
    alignment: center;
    height: 26px;
    width: auto;
    background-color: var(--ui-track);
    corner-radius: 6px;
}
.ui-selector-segment,
.ui-selector-arrow {
    color: var(--ui-text);
    font-size: 12px;
    padding-left: 10px;
    padding-right: 10px;
    height: 100%;
    alignment: center;
    corner-radius: 6px;
}
.ui-selector-segment:checked {
    background-color: var(--ui-accent);
}
.ui-selector-segment:hover,
.ui-selector-arrow:hover {
    background-color: var(--ui-tick);
}
.ui-selector-label {
    color: var(--ui-text);
    font-size: 12px;
    min-width: 72px;
    text-align: center;
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit`
Expected: PASS: 119 unit tests (114 + 5 selector) and 5 `theme_contract` tests.

> Count note: this task originally expected 115 (113 + 2). The two planned tests were
> strengthened (state + a11y assertions, both sync-tick halves, key auto-repeat) and three were
> added — `the_wheel_steps_one_option_per_notch` (the plan's tests never exercised the
> `MouseScroll` arm positively), `five_options_render_as_checked_segments` (the segmented layout
> and its `:checked` pattern) and `a_disabled_selector_ignores_clicks_at_the_view` (Task 20's
> recorded `set_enabled` debt, closed here per arm) — so the count became 118 and task-22's
> expectation cascaded from 117 to 120. The phase E review then raised the base to 114
> (tasks 17-20 each grew by one or were already fixed), so this task's count is now 119 and
> task-22's cascades to 122. The phase E additions asserted here: the caption entity in both
> layouts, and the accesskit `value`/`numeric_value` pair at index 0 and after a step
> (mutation-killed by dropping either attribute or the caption label).

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit docs/superpowers/plans/2026-10-16-ui-kit
git commit -m "feat(ui-kit): add the selector view with segmented and arrow layouts"
```

**Expected output:** `rs-check` green; one commit.
