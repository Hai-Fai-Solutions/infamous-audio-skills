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
`:checked`); more render as `<` label `>` (decision U15, no popup). Clicking a segment or an arrow
emits a `SelectorEvent` to the selector (via `on_press`, which propagates upward); arrow keys
(Up/Right next, Down/Left previous) and the scroll wheel (one option per notch, fractions
accumulate) work too. Every change is a whole gesture. Role `RadioGroup`.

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

    #[test]
    fn the_arrow_keys_step_through_the_options() {
        let mut harness = Harness::new();
        let binding = presets();
        let selector = Selector::new(harness.cx(), Controller::new(binding.clone()))
            .unwrap()
            .entity();
        harness.send(selector, WindowEvent::KeyDown(Code::ArrowRight, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(1.0 / 6.0)),
                BindingCall::End
            ]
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
        assert!((binding.normalized().get() - 0.5).abs() < 1e-6);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --lib gui::selector`
Expected: FAIL to compile: ``cannot find type `Selector` in this scope``.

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
    /// Builds a selector for a `Choice` parameter; `None` for a parameter of another kind.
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
        let name = meta.name.clone();

        Some(
            Self {
                model,
                controller,
                index,
            }
            .build(cx, move |cx| {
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
            .class("ui-selector")
            .navigable(true)
            .role(Role::RadioGroup)
            .name(name),
        )
    }

    fn input(&mut self, input: SelectorInput) {
        let effects = self.model.handle(input);
        self.controller.apply(&effects);
        self.index.set(self.model.index());
    }
}

impl View for Selector {
    fn element(&self) -> Option<&'static str> {
        Some("selector")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| {
            self.model
                .set_host_value(self.controller.binding().normalized());
            self.index.set(self.model.index());
        });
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
            self.model.set_enabled(!cx.is_disabled());
            match window_event {
                WindowEvent::MouseScroll(_, y) if *y != 0.0 => {
                    self.input(SelectorInput::Scroll(*y));
                }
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
    layout-type: row;
    alignment: center;
    height: 26px;
    width: auto;
    background-color: var(--ui-track);
    corner-radius: 6px;
}
.ui-selector:focus-visible {
    outline-width: 2px;
    outline-color: var(--ui-focus);
}
.ui-selector:disabled {
    opacity: 0.4;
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
Expected: PASS: 110 unit tests (108 + 2 selector) and 4 `theme_contract` tests.

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the selector view with segmented and arrow layouts"
```

**Expected output:** `rs-check` green; one commit.
