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

A left click, or the **release** of Space, Enter or NumpadEnter (`WindowEvent::KeyUp`, never
`KeyDown` — key-downs auto-repeat ~30×/s while a key is held and a switch must flip once per
gesture), flips the state through a whole `Begin Set End` gesture (normalised 1 for on, 0 for off).
There is deliberately no `MouseDoubleClick` arm: a double-click is two presses, so it nets to zero
(the dial gives double-click meaning; a toggle must not). `SyncTick` follows the host value without
writing back. The state drives the `:checked` pseudo-class (`.checked(on)`), which the CSS styles;
the bypass variant styles `:checked` with the warning token. Role `Switch`; the parameter name is
the label, and — phase E review addition — the two spec-5 value shapes are set from the same
`on` signal: `numeric_value` 100/0 (percent of range, like the dial/slider) and `text_value`
"on"/"off".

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

    /// What the stylesheet and the accessibility tree read back: the `:checked` pseudo-class.
    fn is_checked(harness: &mut Harness, entity: Entity) -> bool {
        EventContext::new_with_current(harness.cx(), entity).is_checked()
    }

    /// Whether `entity` currently carries `class` (what the stylesheet matches on).
    fn has_class(harness: &mut Harness, entity: Entity, class: &str) -> bool {
        EventContext::new_with_current(harness.cx(), entity)
            .get_entities_by_class(class)
            .contains(&entity)
    }

    /// Whether the view holds keyboard focus, which `focus_with_visibility` hands it.
    fn is_focused(harness: &mut Harness, entity: Entity) -> bool {
        EventContext::new_with_current(harness.cx(), entity).is_focused()
    }

    #[test]
    fn a_click_toggles_through_a_whole_gesture() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::bypass(harness.cx(), Controller::new(binding.clone())).entity();
        assert!(
            has_class(&mut harness, toggle, "bypass"),
            "the bypass build carries the class its warning-coloured `:checked` hangs on"
        );
        // Focus 7: the switch reaches assistive tech as a Switch named for the parameter,
        // carrying both value shapes — percent-of-range and human text — off first.
        harness.backend.process_tree_updates();
        assert!(
            harness.cx().tree_updates.iter().flatten().any(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == Role::Switch
                        && node.label() == Some("Bypass")
                        && node.value() == Some("off")
                        && node.numeric_value() == Some(0.0)
                })
            }),
            "the toggle is exposed as a Switch named after the parameter, off"
        );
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
        assert!(
            is_checked(&mut harness, toggle),
            "the click also drove `:checked`, what the CSS and the a11y tree read"
        );
        assert!(
            is_focused(&mut harness, toggle),
            "the click took keyboard focus, without the focus-visible ring"
        );
        // The click also pushed the new value shapes to assistive tech.
        harness.backend.process_tree_updates();
        assert!(
            harness.cx().tree_updates.iter().flatten().any(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == Role::Switch
                        && node.value() == Some("on")
                        && node.numeric_value() == Some(100.0)
                })
            }),
            "the click pushed the on text and numeric values to assistive tech"
        );
    }

    #[test]
    fn space_toggles_back_and_a_sync_tick_follows_the_host() {
        let mut harness = Harness::new();
        let binding = bypass_binding();
        let toggle = Toggle::new(harness.cx(), Controller::new(binding.clone())).entity();
        assert!(
            !has_class(&mut harness, toggle, "bypass"),
            "the plain build has no `bypass` class"
        );
        assert!(
            !is_checked(&mut harness, toggle),
            "a toggle built from an off host value starts unchecked"
        );
        // A held key is one KeyDown plus auto-repeats (~30/s); a switch flips once per
        // gesture, so only the release — which never repeats — may activate it.
        harness.send(toggle, WindowEvent::KeyDown(Code::Space, None));
        harness.send(toggle, WindowEvent::KeyDown(Code::Space, None));
        assert_eq!(
            binding.calls().len(),
            0,
            "auto-repeat key-downs never reach the toggle"
        );
        assert!(
            !drawn(&mut harness, toggle) && !is_checked(&mut harness, toggle),
            "so a held Space has toggled nothing yet"
        );
        harness.send(toggle, WindowEvent::KeyUp(Code::Space, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::MAX),
                BindingCall::End
            ]
        );
        assert_eq!(
            binding.normalized(),
            Normalized::MAX,
            "the Space release wrote 1 back"
        );
        assert!(
            drawn(&mut harness, toggle),
            "the Space release turned the view on"
        );
        assert!(
            is_checked(&mut harness, toggle),
            "`:checked` follows the signal on"
        );
        harness.send(toggle, WindowEvent::KeyUp(Code::Space, None));
        assert_eq!(
            binding.calls().len(),
            6,
            "the second Space release toggles back"
        );
        assert!(
            !drawn(&mut harness, toggle) && !is_checked(&mut harness, toggle),
            "the second Space turned it off"
        );
        harness.send(toggle, WindowEvent::KeyUp(Code::Enter, None));
        assert!(
            drawn(&mut harness, toggle) && is_checked(&mut harness, toggle),
            "an Enter release activates too"
        );
        harness.send(toggle, WindowEvent::KeyUp(Code::NumpadEnter, None));
        assert_eq!(binding.calls().len(), 12, "NumpadEnter activates as well");
        assert_eq!(
            binding.normalized(),
            Normalized::MIN,
            "and wrote 0 back for off"
        );
        assert!(
            !drawn(&mut harness, toggle) && !is_checked(&mut harness, toggle),
            "the numpad's Enter closes the Focus-7 hole"
        );
        binding.set_from_host(Normalized::MAX);
        harness.sync();
        assert!(
            drawn(&mut harness, toggle),
            "the sync tick pulled the host's on state into the view"
        );
        assert!(
            is_checked(&mut harness, toggle),
            "and `:checked` followed it back on"
        );
        assert_eq!(binding.calls().len(), 12, "the sync tick adds no calls");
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
        // Percent of range like the siblings (a switch's range is off..on) and the
        // human-readable state, both from the one `on` signal.
        .numeric_value(on.map(|on| if *on { 100.0 } else { 0.0 }))
        .text_value(on.map(|on| {
            if *on {
                "on".to_owned()
            } else {
                "off".to_owned()
            }
        }))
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
                // No `MouseDoubleClick` arm: two presses net to zero (the dial gives it meaning).
                WindowEvent::MouseDown(MouseButton::Left) => {
                    cx.focus_with_visibility(false);
                    self.toggle();
                }
                // On release, never `KeyDown`: key-downs auto-repeat ~30×/s while held and a
                // switch flips once per gesture; `NumpadEnter` is Vizia's activation key too.
                WindowEvent::KeyUp(Code::Space | Code::Enter | Code::NumpadEnter, _) => {
                    self.toggle()
                }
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
Expected: PASS: 114 unit tests (112 + 2 toggle) and 5 `theme_contract` tests. The two toggle
tests read the view state back headlessly through `DataContext::try_data::<Toggle>` (as the
meter tests do) and through `EventContext` queries (`is_checked`, `get_entities_by_class`,
`is_focused`): the click test pins the whole `Begin Set(1) End` gesture, that the view turned on,
that `:checked` and the focus (taken without the focus-visible ring) followed it, and that the
`bypass` build carries its class; the key test pins that auto-repeat `KeyDown`s never toggle — the
activation is release-only, so Space, Enter and NumpadEnter releases each flip the state — that
the plain build has no `bypass` class, and both halves of the sync tick: the host's on state is
pulled into the view (`drawn` and `:checked` become true) while no call reaches the binding (no
echo). The view's `set_enabled(!cx.is_disabled())` wiring is pinned one level down by Task 14's
`a_disabled_toggle_ignores_clicks` (the same shape as the dial's view-level gap). The click test
additionally probes the accesskit node (the selector's proven `process_tree_updates` pattern):
role `Switch`, the parameter's name as label, and `value`/`numeric_value` before the click
("off"/0) and after it ("on"/100) — phase E review addition, mutation-killed by dropping either
new attribute.

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the toggle and bypass view"
```

**Expected output:** `rs-check` green; one commit.
