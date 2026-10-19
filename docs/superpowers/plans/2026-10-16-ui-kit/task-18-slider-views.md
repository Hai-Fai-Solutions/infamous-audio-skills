# Task 18 — The slider track and the labelled slider

> This is Task 18 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 18: The slider track and the labelled slider

**Files:**
- Create: `crates/ui-kit/src/gui/slider.rs`
- Modify: `crates/ui-kit/src/gui/mod.rs`, `crates/ui-kit/assets/themes/widgets.css`

**Interfaces:**
- Consumes: `SliderModel`, `SliderInput`, `track_fraction`, `Controller` (Tasks 8, 12), `control_key`
  (Task 17), `SyncTick`, `SCROLL_IDLE`, `Harness` (Task 16).
- Produces (`infamous_ui_kit::gui`):

```rust
pub enum SliderEvent { ScrollIdle }
#[derive(Clone, Copy)]
pub struct SliderSignals { pub position: Signal<f32>, pub status: Signal<String> }
impl SliderSignals { pub fn new(model: &SliderModel) -> Self; }
pub struct SliderTrack { /* model, controller, signals, orientation, last_scroll */ }    // impl View
impl SliderTrack {
    pub fn new(cx: &mut Context, controller: Controller, orientation: Orientation,
               signals: SliderSignals) -> Handle<'_, Self>;
}
#[derive(Debug, Clone, Default)]
pub struct SliderLabels { pub left: Option<String>, pub right: Option<String> }
pub fn labeled_slider(cx: &mut Context, controller: Controller, labels: SliderLabels) -> Handle<'_, VStack>;
```

`labeled_slider` is the user-facing widget (spec section 5): a title and the live status value on the
first row, the track, and the left and right margin labels (defaults: the formatted minimum and
maximum). The title/status labels and the track share one `SliderSignals`, so the status text
follows every change, including host changes picked up by the sync tick. The track itself is the
interactive view: its own bounds are the track, so `cx.bounds()` plus `track_fraction` turn the
pointer into a fraction (inverted for `Orientation::Vertical`, where the minimum is at the bottom).
Role `Slider`; the accessibility text value is the status.

- [ ] **Step 1: Write the failing tests**

Replace `gui/mod.rs` with:

```rust
//! The Vizia views (feature `gui`).

mod dial;
mod slider;
mod sync;
#[cfg(test)]
pub(crate) mod testing;
mod theme;

pub use dial::{Dial, DialEvent};
pub use slider::{SliderEvent, SliderLabels, SliderSignals, SliderTrack, labeled_slider};
pub use sync::{SCROLL_IDLE, SYNC_INTERVAL, SyncTick, start_sync};
pub use theme::{ThemeEvent, ThemeManager, install};
```

`crates/ui-kit/src/gui/slider.rs` (tests only for now):

```rust
//! The Vizia views of the slider: the interactive track and the labelled composite.

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::binding::{BindingCall, MemoryBinding, ParamBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::{Normalized, ValueFormat, ValueRange};

    fn threshold() -> Rc<MemoryBinding> {
        Rc::new(MemoryBinding::new(ParamMeta::continuous(
            "threshold",
            "Threshold",
            ValueRange::linear(-60.0, 0.0).unwrap(),
            -30.0,
            ValueFormat::Db { precision: 1 },
        )))
    }

    fn track(harness: &mut Harness, binding: &Rc<MemoryBinding>) -> (Entity, SliderSignals) {
        let model = SliderModel::new(binding.meta().clone());
        let signals = SliderSignals::new(&model);
        let entity = SliderTrack::new(
            harness.cx(),
            Controller::new(binding.clone()),
            Orientation::Horizontal,
            signals,
        )
        .entity();
        (entity, signals)
    }

    #[test]
    fn keys_move_the_binding_and_the_status_follows() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, signals) = track(&mut harness, &binding);
        assert_eq!(signals.status.get(), "-30.0 dB");
        harness.send(entity, WindowEvent::KeyDown(Code::PageUp, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.6)),
                BindingCall::End
            ]
        );
        assert_eq!(signals.status.get(), "-24.0 dB");
        assert!((signals.position.get() - 0.6).abs() < 1e-6);
    }

    #[test]
    fn a_double_click_resets_and_a_sync_tick_follows_the_host() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, signals) = track(&mut harness, &binding);
        harness.send(entity, WindowEvent::KeyDown(Code::End, None));
        harness.send(entity, WindowEvent::MouseDoubleClick(MouseButton::Left));
        assert!((binding.normalized().get() - 0.5).abs() < 1e-6);
        binding.set_from_host(Normalized::new(0.25));
        harness.sync();
        assert_eq!(signals.status.get(), "-45.0 dB");
    }

    #[test]
    fn the_wheel_gesture_ends_when_the_sync_tick_outlives_the_idle_window() {
        let mut harness = Harness::new();
        let binding = threshold();
        let (entity, _signals) = track(&mut harness, &binding);
        harness.send(entity, WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::Set(Normalized::new(0.51))),
            "the wheel opened a scroll gesture"
        );
        // Production ends a wheel gesture from `sync()` once `last_scroll` has outlived
        // `SCROLL_IDLE` (the `SliderEvent` shortcut has no production sender); the harness
        // has no clock, so sleep past the window for real.
        std::thread::sleep(SCROLL_IDLE + std::time::Duration::from_millis(100));
        harness.sync();
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::End),
            "a tick after the idle window ends the wheel gesture"
        );
    }

    #[test]
    fn the_labelled_composite_builds_with_default_and_custom_margin_labels() {
        let mut harness = Harness::new();
        let binding = threshold();
        let labels = SliderLabels {
            left: Some("Soft".to_owned()),
            right: None,
        };
        labeled_slider(harness.cx(), Controller::new(binding), labels);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --lib gui::slider`
Expected: FAIL to compile: ``cannot find type `SliderTrack` in this scope``,
``cannot find type `SliderSignals` ``, ``cannot find function `labeled_slider` ``.

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `gui/slider.rs` with:

```rust
//! The Vizia views of the slider: the interactive track and the labelled composite.

use std::time::Instant;

use vizia_core::prelude::*;

use super::dial::control_key;
use super::sync::{SCROLL_IDLE, SyncTick};
use crate::input::{Controller, SliderInput, SliderModel, track_fraction};

/// Events a test or the application can send to a slider track directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliderEvent {
    /// End a scroll gesture now (the sync tick does this after [`SCROLL_IDLE`]).
    ScrollIdle,
}

/// The signals a slider track keeps up to date; the labels around it read the same signals.
#[derive(Clone, Copy)]
pub struct SliderSignals {
    /// Thumb position, `0..=1`.
    pub position: Signal<f32>,
    /// The live status text.
    pub status: Signal<String>,
}

impl SliderSignals {
    /// Signals initialised from `model`.
    pub fn new(model: &SliderModel) -> Self {
        Self {
            position: Signal::new(model.value().get()),
            status: Signal::new(model.status()),
        }
    }
}

/// The draggable track with its fill and thumb.
pub struct SliderTrack {
    model: SliderModel,
    controller: Controller,
    signals: SliderSignals,
    orientation: Orientation,
    last_scroll: Option<Instant>,
}

impl SliderTrack {
    /// Builds a track for `controller`'s parameter.
    ///
    /// Initialises the caller's `signals` from the host value before first paint, so a
    /// composite (`labeled_slider`, `param_panel`) may construct them with defaults.
    pub fn new(
        cx: &mut Context,
        controller: Controller,
        orientation: Orientation,
        signals: SliderSignals,
    ) -> Handle<'_, Self> {
        let mut model = SliderModel::new(controller.binding().meta().clone());
        model.set_host_value(controller.binding().normalized());
        signals.position.set(model.value().get());
        signals.status.set(model.status());
        let name = model.title().to_owned();
        let position = signals.position;
        let status = signals.status;

        Self {
            model,
            controller,
            signals,
            orientation,
            last_scroll: None,
        }
        .build(cx, move |cx| {
            let fill = HStack::new(cx, |cx| {
                Element::new(cx).class("ui-slider-thumb");
            })
            .class("ui-slider-fill")
            .alignment(Alignment::Right);
            match orientation {
                Orientation::Horizontal => {
                    fill.width(position.map(|p| Percentage(*p * 100.0)));
                }
                // Vertical input is correct (bottom = minimum, track_fraction inverts), but the
                // fill direction and the missing `.ui-slider-track.vertical` CSS are UNVERIFIED
                // until a human sees the render: the fill anchors at the track's top here, which
                // may oppose the bottom-is-minimum input. Nothing consumes Vertical yet; the
                // gallery (Task 23) must exercise it and Task 24's screenshot review decides the
                // fill direction and ships the `.vertical` rule then.
                Orientation::Vertical => {
                    fill.height(position.map(|p| Percentage(*p * 100.0)));
                }
            }
        })
        .class("ui-slider-track")
        .toggle_class("vertical", orientation == Orientation::Vertical)
        .navigable(true)
        .role(Role::Slider)
        .name(name)
        // Percent of range (position × 100), not the plain value; the real unit travels in
        // `text_value`.
        .numeric_value(position.map(|p| f64::from(*p) * 100.0))
        .text_value(status)
    }

    fn input(&mut self, input: SliderInput) {
        let effects = self.model.handle(input);
        self.controller.apply(&effects);
        self.refresh();
    }

    /// Pushes the model into the drawing/accessibility signals.
    ///
    /// Compare-then-set: `Signal::set` has no equality short-circuit, and the sync tick runs
    /// 30 times a second, so an unconditional write would re-run every binding 30×/s while
    /// the slider sits idle.
    fn refresh(&self) {
        let p = self.model.value().get();
        if self.signals.position.get() != p {
            self.signals.position.set(p);
        }
        let t = self.model.status();
        if self.signals.status.get() != t {
            self.signals.status.set(t);
        }
    }

    fn fraction(&self, cx: &EventContext, x: f32, y: f32) -> f32 {
        let bounds = cx.bounds();
        match self.orientation {
            Orientation::Horizontal => track_fraction(bounds.x, bounds.w, x, false),
            Orientation::Vertical => track_fraction(bounds.y, bounds.h, y, true),
        }
    }

    fn sync(&mut self) {
        self.model
            .set_host_value(self.controller.binding().normalized());
        if let Some(at) = self.last_scroll
            && at.elapsed() >= SCROLL_IDLE
        {
            self.last_scroll = None;
            self.input(SliderInput::ScrollIdle);
        }
        self.refresh();
    }
}

impl View for SliderTrack {
    fn element(&self) -> Option<&'static str> {
        Some("slider-track")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| self.sync());
        event.map(|e: &SliderEvent, _| match e {
            SliderEvent::ScrollIdle => {
                self.last_scroll = None;
                self.input(SliderInput::ScrollIdle);
            }
        });
        event.map(|window_event, _| {
            let fine = cx.modifiers().shift();
            let effects = self.model.set_enabled(!cx.is_disabled());
            self.controller.apply(&effects);
            match window_event {
                WindowEvent::MouseDown(MouseButton::Left) => {
                    // A press starts a fresh gesture; drop any wheel residue so the next
                    // sync tick cannot inject a zombie ScrollIdle into it.
                    self.last_scroll = None;
                    cx.capture();
                    cx.focus_with_visibility(false);
                    let (x, y) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
                    let fraction = self.fraction(cx, x, y);
                    self.input(SliderInput::PointerDown { fraction, fine });
                }
                WindowEvent::MouseMove(x, y) => {
                    let fraction = self.fraction(cx, *x, *y);
                    self.input(SliderInput::PointerMove { fraction, fine });
                }
                WindowEvent::MouseUp(MouseButton::Left) => {
                    cx.release();
                    self.input(SliderInput::PointerUp);
                }
                WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                    self.input(SliderInput::DoubleClick);
                }
                WindowEvent::MouseScroll(_, y) if *y != 0.0 => {
                    self.last_scroll = Some(Instant::now());
                    self.input(SliderInput::Scroll { notches: *y, fine });
                }
                WindowEvent::KeyDown(code, _) => {
                    if let Some(key) = control_key(*code) {
                        self.input(SliderInput::Key { key, fine });
                    }
                }
                _ => {}
            }
        });
    }
}

/// Optional texts of a [`labeled_slider`].
#[derive(Debug, Clone, Default)]
pub struct SliderLabels {
    /// Replaces the left margin label (default: the formatted minimum).
    pub left: Option<String>,
    /// Replaces the right margin label (default: the formatted maximum).
    pub right: Option<String>,
}

/// A slider with a title, a live status value and left and right margin labels.
pub fn labeled_slider(
    cx: &mut Context,
    controller: Controller,
    labels: SliderLabels,
) -> Handle<'_, VStack> {
    let texts = SliderModel::new(controller.binding().meta().clone())
        .with_labels(labels.left, labels.right);
    let signals = SliderSignals::new(&texts);
    let title = texts.title().to_owned();
    let (left, right) = (texts.left_label(), texts.right_label());

    VStack::new(cx, move |cx| {
        HStack::new(cx, |cx| {
            Label::new(cx, title)
                .class("ui-slider-title")
                .hoverable(false);
            Label::new(cx, signals.status)
                .class("ui-slider-status")
                .hoverable(false);
        })
        .class("ui-slider-head");
        SliderTrack::new(cx, controller, Orientation::Horizontal, signals);
        HStack::new(cx, |cx| {
            Label::new(cx, left)
                .class("ui-slider-margin-left")
                .hoverable(false);
            Label::new(cx, right)
                .class("ui-slider-margin-right")
                .hoverable(false);
        })
        .class("ui-slider-margins");
    })
    .class("ui-labeled-slider")
}
```

- [ ] **Step 4: Add the slider rules**

Append to `crates/ui-kit/assets/themes/widgets.css`:

```css
/* Labeled slider */
.ui-labeled-slider {
    layout-type: column;
    gap: 4px;
    width: 220px;
    height: auto;
}
.ui-slider-head {
    layout-type: row;
    width: 100%;
    height: auto;
}
.ui-slider-title {
    color: var(--ui-text);
    font-size: 13px;
    width: 1s;
}
.ui-slider-status {
    color: var(--ui-accent);
    font-size: 13px;
}
.ui-slider-margins {
    layout-type: row;
    width: 100%;
    height: auto;
}
.ui-slider-margin-left,
.ui-slider-margin-right {
    color: var(--ui-text-dim);
    font-size: 11px;
    width: 1s;
}
.ui-slider-margin-right {
    text-align: right;
}
.ui-slider-track {
    width: 100%;
    height: 18px;
    background-color: var(--ui-track);
    corner-radius: 4px;
}
.ui-slider-track:focus-visible {
    outline-width: 2px;
    outline-color: var(--ui-focus);
}
.ui-slider-track:disabled {
    opacity: 0.4;
}
.ui-slider-fill {
    background-color: var(--ui-accent-dim);
    corner-radius: 4px;
    height: 100%;
}
.ui-slider-thumb {
    background-color: var(--ui-thumb);
    corner-radius: 4px;
    width: 8px;
    height: 100%;
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit`
Expected: PASS: 109 unit tests (105 + 4 slider) and 5 `theme_contract` tests. The fourth slider
test `the_wheel_gesture_ends_when_the_sync_tick_outlives_the_idle_window` (phase E review
addition) sleeps past `SCROLL_IDLE` on the real clock and pins the `sync()` elapsed branch —
the slider's twin of the dial's production wheel-idle path — for about half a second.

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the slider track and the labelled slider"
```

**Expected output:** `rs-check` green; one commit.
