# Task 20 — The toggle and bypass view

> This is Task 20 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 20: The toggle and bypass view

**Files:**
- Create: `crates/ui-kit/src/gui/toggle.rs`
- Modify: `crates/ui-kit/src/gui/mod.rs`, `crates/ui-kit/assets/themes/widgets.css`

**Interfaces:**
- Consumes: `ToggleModel`, `ToggleInput`, `Controller` (Tasks 8, 14), `SyncTick`, `Harness` (Task 16).
- Produces (`infamous_ui_kit::gui`):

```rust
pub struct Toggle { /* model, controller, on signal */ }                  // impl View
impl Toggle {
    pub fn new(cx: &mut Context, controller: Controller) -> Handle<'_, Self>;      // plain toggle
    pub fn bypass(cx: &mut Context, controller: Controller) -> Handle<'_, Self>;   // class `bypass`: on = bypassed
}
```

A left click, Space or Enter flips the state through a whole `Begin Set End` gesture (normalised 1
for on, 0 for off); `SyncTick` follows the host value without writing back. The state drives the
`:checked` pseudo-class (`.checked(on)`), which the CSS styles; the bypass variant styles
`:checked` with the warning token. Role `Switch`; the parameter name is the label.

- [ ] **Step 1: Write the failing tests**

Replace `gui/mod.rs` with:

```rust
//! The Vizia views (feature `gui`).

mod dial;
mod meter;
mod slider;
mod sync;
#[cfg(test)]
pub(crate) mod testing;
mod theme;
mod toggle;

pub use dial::{Dial, DialEvent};
pub use meter::Meter;
pub use slider::{SliderEvent, SliderLabels, SliderSignals, SliderTrack, labeled_slider};
pub use sync::{SCROLL_IDLE, SYNC_INTERVAL, SyncTick, start_sync};
pub use theme::{ThemeEvent, ThemeManager, install};
pub use toggle::Toggle;
```

`crates/ui-kit/src/gui/toggle.rs` (tests only for now):

```rust
//! The Vizia view of a toggle and of the bypass variant.

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::binding::{BindingCall, MemoryBinding, ParamBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::Normalized;

    fn bypass_binding() -> Rc<MemoryBinding> {
        Rc::new(MemoryBinding::new(ParamMeta::toggle(
            "bypass", "Bypass", false,
        )))
    }

    /// The state a click, a key or a sync tick must have pushed into the built view.
    fn drawn(harness: &mut Harness, entity: Entity) -> bool {
        harness.cx().with_current(entity, |cx| {
            cx.try_data::<Toggle>()
                .expect("the toggle view is registered under its entity")
                .on
                .get()
        })
    }

    #[test]
    fn a_click_toggles_through_a_whole_gesture() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(toggle, WindowEvent::MouseDown(MouseButton::Left));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::MAX),
                BindingCall::End
            ]
        );
        assert!(drawn(&mut harness, toggle), "the click turned the view on");
    }

    #[test]
    fn space_toggles_back_and_a_sync_tick_follows_the_host() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(toggle, WindowEvent::KeyDown(Code::Space, None));
        harness.send(toggle, WindowEvent::KeyDown(Code::Space, None));
        assert_eq!(binding.normalized(), Normalized::MIN);
        assert!(
            !drawn(&mut harness, toggle),
            "the second Space turned it off"
        );
        binding.set_from_host(Normalized::MAX);
        harness.sync();
        assert!(
            drawn(&mut harness, toggle),
            "the sync tick pulled the host's on state into the view"
        );
        assert_eq!(binding.calls().len(), 6, "the sync tick adds no calls");
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --lib gui::toggle`
Expected: FAIL to compile: ``cannot find type `Toggle` in this scope``.

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `gui/toggle.rs` with:

```rust
//! The Vizia view of a toggle and of the bypass variant.

use vizia_core::prelude::*;

use super::sync::SyncTick;
use crate::input::Controller;
use crate::model::{ToggleInput, ToggleModel};

/// An on/off switch; `bypass` styling marks "on" as a warning state.
pub struct Toggle {
    model: ToggleModel,
    controller: Controller,
    on: Signal<bool>,
}

impl Toggle {
    /// A plain toggle labelled with the parameter name.
    pub fn new(cx: &mut Context, controller: Controller) -> Handle<'_, Self> {
        Self::build_view(cx, controller, false)
    }

    /// A bypass button: on means bypassed.
    pub fn bypass(cx: &mut Context, controller: Controller) -> Handle<'_, Self> {
        Self::build_view(cx, controller, true)
    }

    fn build_view(cx: &mut Context, controller: Controller, bypass: bool) -> Handle<'_, Self> {
        let binding = controller.binding().clone();
        let mut model = ToggleModel::new(false);
        model.set_host_value(binding.normalized());
        let on = Signal::new(model.is_on());
        let label = binding.meta().name.clone();
        let name = label.clone();

        Self {
            model,
            controller,
            on,
        }
        .build(cx, move |cx| {
            Label::new(cx, label)
                .class("ui-toggle-label")
                .hoverable(false);
        })
        .class("ui-toggle")
        .toggle_class("bypass", bypass)
        .checked(on)
        .navigable(true)
        .role(Role::Switch)
        .name(name)
    }

    fn toggle(&mut self) {
        let effects = self.model.handle(ToggleInput::Toggle);
        self.controller.apply(&effects);
        self.refresh();
    }

    /// Pushes the model into the drawing/accessibility signal.
    ///
    /// Compare-then-set: `Signal::set` has no equality short-circuit, and the sync tick runs
    /// 30 times a second, so an unconditional write would re-run the `checked` binding 30×/s
    /// while the toggle sits idle.
    fn refresh(&self) {
        let on = self.model.is_on();
        if self.on.get() != on {
            self.on.set(on);
        }
    }

    fn sync(&mut self) {
        self.model
            .set_host_value(self.controller.binding().normalized());
        self.refresh();
    }
}

impl View for Toggle {
    fn element(&self) -> Option<&'static str> {
        Some("toggle")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| self.sync());
        event.map(|window_event, _| {
            self.model.set_enabled(!cx.is_disabled());
            match window_event {
                WindowEvent::MouseDown(MouseButton::Left) => {
                    cx.focus_with_visibility(false);
                    self.toggle();
                }
                WindowEvent::KeyDown(Code::Space | Code::Enter, _) => self.toggle(),
                _ => {}
            }
        });
    }
}
```

- [ ] **Step 4: Add the toggle rules**

Append to `crates/ui-kit/assets/themes/widgets.css`:

```css
/* Toggle and bypass */
.ui-toggle {
    layout-type: row;
    alignment: center;
    gap: 6px;
    height: 26px;
    width: auto;
    padding-left: 10px;
    padding-right: 10px;
    background-color: var(--ui-track);
    corner-radius: 13px;
}
.ui-toggle:checked {
    background-color: var(--ui-accent);
}
.ui-toggle.bypass:checked {
    background-color: var(--ui-warn);
}
.ui-toggle:focus-visible {
    outline-width: 2px;
    outline-color: var(--ui-focus);
}
.ui-toggle:disabled {
    opacity: 0.4;
}
.ui-toggle-label {
    color: var(--ui-text);
    font-size: 12px;
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit`
Expected: PASS: 113 unit tests (111 + 2 toggle) and 5 `theme_contract` tests. The two toggle
tests read the view state back headlessly through `DataContext::try_data::<Toggle>` (as the
meter tests do): the click test pins the whole `Begin Set(1) End` gesture and that the view
turned on, and the Space test pins both halves of the sync tick — the host's on state is
pulled into the view (`drawn` becomes true) while no call reaches the binding (no echo). The
view's `set_enabled(!cx.is_disabled())` wiring is pinned one level down by Task 14's
`a_disabled_toggle_ignores_clicks` (the same shape as the dial's view-level gap).

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the toggle and bypass view"
```

**Expected output:** `rs-check` green; one commit.
