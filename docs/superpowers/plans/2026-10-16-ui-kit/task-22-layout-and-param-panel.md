# Task 22 — Layout helpers and the generated parameter panel

> This is Task 22 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 22: Layout helpers and the generated parameter panel

**Files:**
- Create: `crates/ui-kit/src/gui/{layout.rs,panel.rs}`
- Modify: `crates/ui-kit/src/gui/mod.rs`, `crates/ui-kit/assets/themes/widgets.css`,
  `crates/ui-kit/tests/theme_contract.rs`

**Interfaces:**
- Consumes: every widget (Tasks 17-21), `Controller`, `ErrorHandler` (Task 8), `ParamKind` (Task 7).
- Produces (`infamous_ui_kit::gui`):

```rust
pub fn panel<'a>(cx: &'a mut Context, title: &str, content: impl FnOnce(&mut Context) + 'static) -> Handle<'a, VStack>;
pub fn row(cx: &mut Context, content: impl FnOnce(&mut Context) + 'static) -> Handle<'_, HStack>;
pub fn column(cx: &mut Context, content: impl FnOnce(&mut Context) + 'static) -> Handle<'_, VStack>;
pub fn param_panel<'a>(cx: &'a mut Context, title: &str,
                       bindings: Vec<Rc<dyn ParamBinding>>, on_error: ErrorHandler) -> Handle<'a, VStack>;
```

`panel`, `row` and `column` only attach the classes `ui-panel` (with a `ui-panel-title` label),
`ui-row` and `ui-column`; spacing and sizes live in the stylesheet. `param_panel` is the overview's
fallback panel (spec section 5): per binding, `Continuous` -> `labeled_slider`, `Stepped` -> stepped
`Dial`, `Toggle` -> `Toggle`, `Choice` -> `Selector`; one error handler is shared by all controllers.
This task also adds the fourth CSS contract test (every defined token is used), now that all rules exist.

- [ ] **Step 1: Write the failing tests**

Replace `gui/mod.rs` with the final version:

```rust
//! The Vizia views (feature `gui`).

mod dial;
mod layout;
mod meter;
mod panel;
mod selector;
mod slider;
mod sync;
#[cfg(test)]
pub(crate) mod testing;
mod theme;
mod toggle;

pub use dial::{Dial, DialEvent};
pub use layout::{column, panel, row};
pub use meter::Meter;
pub use panel::param_panel;
pub use selector::{Selector, SelectorEvent};
pub use slider::{SliderEvent, SliderLabels, SliderSignals, SliderTrack, labeled_slider};
pub use sync::{SCROLL_IDLE, SYNC_INTERVAL, SyncTick, start_sync};
pub use theme::{ThemeEvent, ThemeManager, install};
pub use toggle::Toggle;
```

`crates/ui-kit/src/gui/layout.rs` (tests only for now):

```rust
//! Layout helpers: they attach classes and nothing else; spacing lives in the stylesheet.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::testing::Harness;

    #[test]
    fn helpers_nest() {
        let mut harness = Harness::new();
        let root = panel(harness.cx(), "Compressor", |cx| {
            row(cx, |cx| {
                column(cx, |cx| {
                    Label::new(cx, "a");
                });
            });
        })
        .entity();
        // The panel class sits on the nested tree's root; each helper's own class lands
        // exactly once among its descendants.
        assert!(
            has_class(&mut harness, root, "ui-panel"),
            "the panel root carries ui-panel"
        );
        assert_eq!(
            with_class(&mut harness, root, "ui-row").len(),
            1,
            "exactly one ui-row"
        );
        assert_eq!(
            with_class(&mut harness, root, "ui-column").len(),
            1,
            "exactly one ui-column"
        );
    }

    /// Whether `entity` currently carries `class` (what the stylesheet matches on).
    fn has_class(harness: &mut Harness, entity: Entity, class: &str) -> bool {
        EventContext::new_with_current(harness.cx(), entity)
            .get_entities_by_class(class)
            .contains(&entity)
    }

    /// Every entity in `entity`'s subtree carrying `class`, in tree order.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }
}
```

`crates/ui-kit/src/gui/panel.rs` (tests only for now):

```rust
//! A generic panel built from parameter metadata.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::{BindingCall, MemoryBinding, ParamBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::{Normalized, Steps, ValueFormat, ValueRange};

    #[test]
    fn every_parameter_kind_gets_a_control() {
        let mut harness = Harness::new();
        let steps = Steps::new([1.0, 3.0, 7.0, 10.0]).unwrap();
        let threshold = Rc::new(MemoryBinding::new(ParamMeta::continuous(
            "threshold",
            "Threshold",
            ValueRange::linear(-60.0, 0.0).unwrap(),
            -30.0,
            ValueFormat::Db { precision: 1 },
        )));
        let reduction = Rc::new(MemoryBinding::new(
            ParamMeta::stepped(
                "gr",
                "Reduction",
                steps,
                3.0,
                ValueFormat::Db { precision: 0 },
            )
            .unwrap(),
        ));
        let bindings: Vec<Rc<dyn ParamBinding>> = vec![
            threshold.clone(),
            reduction.clone(),
            Rc::new(MemoryBinding::new(ParamMeta::toggle(
                "bypass", "Bypass", false,
            ))),
            Rc::new(MemoryBinding::new(
                ParamMeta::choice("mode", "Mode", vec!["A".to_owned(), "B".to_owned()], 0).unwrap(),
            )),
        ];
        let root = param_panel(harness.cx(), "Compressor", bindings, Rc::new(|_| {})).entity();

        // One control per kind, identified by the root class each view attaches.
        for class in ["ui-labeled-slider", "ui-dial", "ui-toggle", "ui-selector"] {
            assert_eq!(
                with_class(&mut harness, root, class).len(),
                1,
                "exactly one `{class}` control in the panel"
            );
        }

        // Those counts alone cannot catch the Continuous and Stepped arms swapped with each
        // other — that still leaves one slider and one dial, just built for the other
        // parameter. Drive each control: the gesture must land on the binding its class
        // promises.
        let track = only(&mut harness, root, "ui-slider-track");
        harness.send(track, WindowEvent::KeyDown(Code::PageUp, None));
        assert_eq!(
            threshold.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.6)),
                BindingCall::End
            ],
            "the labelled slider drives the continuous parameter"
        );
        assert!(
            reduction.calls().is_empty(),
            "and the slider drives nothing else"
        );

        let dial = only(&mut harness, root, "ui-dial");
        harness.send(dial, WindowEvent::KeyDown(Code::PageUp, None));
        assert_eq!(
            reduction.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(2.0 / 3.0)),
                BindingCall::End
            ],
            "the dial drives the stepped parameter"
        );
        assert_eq!(
            threshold.calls().len(),
            3,
            "and the dial drives nothing else"
        );
    }

    /// Every entity in `entity`'s subtree carrying `class`, in tree order.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }

    /// The one entity in `entity`'s subtree carrying `class`.
    fn only(harness: &mut Harness, entity: Entity, class: &str) -> Entity {
        let found = with_class(harness, entity, class);
        assert_eq!(found.len(), 1, "exactly one `{class}` in the panel");
        found[0]
    }
}
```

Append the fourth contract test to `crates/ui-kit/tests/theme_contract.rs`, between
`every_token_the_widgets_use_is_defined_by_every_theme` and `widget_css_contains_no_literal_colours`:

```
#[test]
fn every_defined_token_is_used_by_the_widgets() {
    // "Used" means used by `widgets.css` — a composition root's own `user_css` does not count;
    // `both_themes_define_the_same_tokens` guarantees both themes define the same set, so the
    // Dark pass below covers every theme's definitions.
    let used = used_tokens(widgets_css());
    for token in defined_tokens(ThemeId::Dark.tokens()) {
        assert!(used.contains(&token), "{token} is defined but never used");
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit`
Expected: FAIL to compile (the library tests): ``cannot find function `panel` in this scope`` and
``cannot find function `param_panel` ``. After Step 3, the contract test still FAILS until Step 4:
``--ui-... is defined but never used`` for the tokens of the layout rules, if any are not yet used.

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `gui/layout.rs` with:

```rust
//! Layout helpers: they attach classes and nothing else; spacing lives in the stylesheet.

use vizia_core::prelude::*;

/// A titled group of controls.
pub fn panel<'a>(
    cx: &'a mut Context,
    title: &str,
    content: impl FnOnce(&mut Context) + 'static,
) -> Handle<'a, VStack> {
    let title = title.to_owned();
    VStack::new(cx, move |cx| {
        Label::new(cx, title)
            .class("ui-panel-title")
            .hoverable(false);
        content(cx);
    })
    .class("ui-panel")
}

/// Children side by side.
pub fn row(cx: &mut Context, content: impl FnOnce(&mut Context) + 'static) -> Handle<'_, HStack> {
    HStack::new(cx, content).class("ui-row")
}

/// Children stacked.
pub fn column(
    cx: &mut Context,
    content: impl FnOnce(&mut Context) + 'static,
) -> Handle<'_, VStack> {
    VStack::new(cx, content).class("ui-column")
}
```

Replace everything above `#[cfg(test)]` in `gui/panel.rs` with:

```rust
//! A generic panel built from parameter metadata.

use std::rc::Rc;

use vizia_core::prelude::*;

use super::{Dial, Selector, SliderLabels, Toggle, labeled_slider, panel};
use crate::binding::{ParamBinding, ParamKind};
use crate::input::{Controller, ErrorHandler};

/// One control per binding: continuous -> labelled slider, stepped -> stepped dial, toggle ->
/// toggle, choice -> selector. `on_error` receives every binding error.
///
/// A degenerate `Choice` (fewer than two options) is skipped silently: `Selector::new` yields
/// `None`, so that parameter renders no control — graceful (no crash, no leaked gesture) but
/// silent, the v1 trade-off. `ParamMeta::choice` cannot build such a meta; only a hand-built
/// one can reach this arm.
///
/// Errors reach `on_error` without the parameter id — `BindingError` carries none — so a
/// composition root using this shared handler cannot log `ui.param.id` as the spec's logging
/// table asks; a root that needs it must wrap each binding (or handle errors per widget).
pub fn param_panel<'a>(
    cx: &'a mut Context,
    title: &str,
    bindings: Vec<Rc<dyn ParamBinding>>,
    on_error: ErrorHandler,
) -> Handle<'a, VStack> {
    panel(cx, title, move |cx| {
        for binding in bindings {
            let controller = Controller::new(binding.clone()).with_error_handler(on_error.clone());
            match binding.meta().kind {
                ParamKind::Continuous => {
                    labeled_slider(cx, controller, SliderLabels::default());
                }
                ParamKind::Stepped(_) => {
                    Dial::new(cx, controller);
                }
                ParamKind::Toggle => {
                    Toggle::new(cx, controller);
                }
                ParamKind::Choice(_) => {
                    // A degenerate `Choice` (fewer than two options) also yields `None`: that
                    // parameter renders no control — graceful (no crash, no leaked gesture) but
                    // silent, which is the v1 trade-off; `ParamMeta::choice` cannot build one,
                    // only a hand-built meta can.
                    let _ = Selector::new(cx, controller);
                }
            }
        }
    })
}
```

- [ ] **Step 4: Add the layout rules**

Insert this section into `crates/ui-kit/assets/themes/widgets.css` directly after the `/* Base */`
section (before `/* Dial */`):

```css
/* Layout helpers */
.ui-panel {
    background-color: var(--ui-panel);
    corner-radius: 8px;
    padding: 12px;
    gap: 8px;
    layout-type: column;
    height: auto;
    width: auto;
}
.ui-panel-title {
    color: var(--ui-text-dim);
    font-size: 12px;
}
.ui-row {
    layout-type: row;
    gap: 12px;
    height: auto;
    width: auto;
}
.ui-column {
    layout-type: column;
    gap: 8px;
    height: auto;
    width: auto;
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit`
Expected: PASS: 122 unit tests (119 + 1 layout + 1 panel) and 6 `theme_contract` tests.

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add layout helpers and the generated parameter panel"
```

**Expected output:** `rs-check` green; one commit. The widget library is complete; the full
`widgets.css` equals the file in `assets/themes/` at this commit.
