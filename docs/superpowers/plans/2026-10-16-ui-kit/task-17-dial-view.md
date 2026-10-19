# Task 17 — The dial view

> This is Task 17 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 17: The dial view

**Files:**
- Create: `crates/ui-kit/src/gui/dial.rs`
- Modify: `crates/ui-kit/src/gui/mod.rs`, `crates/ui-kit/assets/themes/widgets.css`

**Interfaces:**
- Consumes: `DialModel`, `DialInput`, `ControlKey`, `Controller` (Tasks 8-11), `SyncTick`,
  `SCROLL_IDLE`, `Harness` (Task 16), Vizia `ArcTrack`, `Ticks`, `KnobMode` (verified in Task 0).
- Produces (`infamous_ui_kit::gui`):

```rust
pub enum DialEvent { ScrollIdle }                                  // ends a scroll gesture now
pub struct Dial { /* model, controller, position + text signals, last_scroll */ }   // impl View
impl Dial { pub fn new(cx: &mut Context, controller: Controller) -> Handle<'_, Self>; }
pub(super) fn control_key(code: Code) -> Option<ControlKey>;       // arrows, Page, Home, End -> ControlKey
```

The view is a thin shell (decision U8): window events become `DialInput`s (`MouseDown` -> `PointerDown`
at `cx.mouse().cursor_y`, `MouseMove`, `MouseUp`, `MouseScroll(_, y)` -> `Scroll { notches: y }`,
`MouseDoubleClick`, `KeyDown`), the effects go through the `Controller`, and two signals (`position`
and `text`) feed the drawing and the accessibility text. The fine-adjust modifier is
`cx.modifiers().shift()`. `SyncTick` pulls `binding.normalized()` into the model (host changes are
never echoed back to the binding) and ends a scroll gesture once the wheel has been idle for
`SCROLL_IDLE`. Structure: caption label, a face (`Ticks` when stepped, an `ArcTrack` bound to
`position`, a head rotated by `position * 300 - 150` degrees) and a value label, with accessibility
role `Slider`, the parameter name, the numeric value and the formatted text.

- [ ] **Step 1: Write the failing tests**

Replace `gui/mod.rs` with:

```rust
//! The Vizia views (feature `gui`).

mod dial;
mod sync;
#[cfg(test)]
pub(crate) mod testing;
mod theme;

pub use dial::{Dial, DialEvent};
pub use sync::{SCROLL_IDLE, SYNC_INTERVAL, SyncTick, start_sync};
pub use theme::{ThemeEvent, ThemeManager, install};
```

`crates/ui-kit/src/gui/dial.rs` (tests only for now):

```rust
//! The Vizia view of a dial: a thin shell around [`DialModel`].

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::binding::{BindingCall, MemoryBinding, ParamBinding, ParamMeta};
    use crate::gui::testing::Harness;
    use crate::value::{Normalized, ValueFormat, ValueRange};

    fn wet() -> Rc<MemoryBinding> {
        Rc::new(MemoryBinding::new(ParamMeta::continuous(
            "wet",
            "Wet",
            ValueRange::linear(0.0, 100.0).unwrap(),
            50.0,
            ValueFormat::Percent { precision: 0 },
        )))
    }

    #[test]
    fn keys_drive_the_binding_through_the_view() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(dial, WindowEvent::KeyDown(Code::PageUp, None));
        assert_eq!(
            binding.calls(),
            vec![
                BindingCall::Begin,
                BindingCall::Set(Normalized::new(0.6)),
                BindingCall::End
            ]
        );
    }

    #[test]
    fn the_shift_modifier_makes_keys_fine() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.set_shift(true);
        harness.send(dial, WindowEvent::KeyDown(Code::PageUp, None));
        assert!((binding.normalized().get() - 0.51).abs() < 1e-6);
    }

    #[test]
    fn a_double_click_resets_to_the_default() {
        let mut harness = Harness::new();
        let binding = wet();
        binding.set_from_host(Normalized::new(0.9));
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(dial, WindowEvent::MouseDoubleClick(MouseButton::Left));
        assert!((binding.normalized().get() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn scrolling_opens_a_gesture_that_the_idle_event_closes() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(dial, WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::Set(Normalized::new(0.51)))
        );
        harness.send(dial, DialEvent::ScrollIdle);
        assert_eq!(binding.calls().last(), Some(&BindingCall::End));
    }

    #[test]
    fn a_recent_scroll_is_not_closed_by_a_sync_tick() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(dial, WindowEvent::MouseScroll(0.0, 1.0));
        // The wheel was just used, so `last_scroll` is fresh: a tick arriving before
        // `SCROLL_IDLE` has elapsed must leave the gesture open (the positive half — a tick
        // *after* the idle window — is `the_wheel_gesture_ends_when_the_sync_tick_outlives_the_idle_window`).
        harness.sync();
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::Set(Normalized::new(0.51))),
            "a tick must not end a scroll gesture that is still open"
        );
    }

    #[test]
    fn the_wheel_gesture_ends_when_the_sync_tick_outlives_the_idle_window() {
        let mut harness = Harness::new();
        let binding = wet();
        let dial = Dial::new(harness.cx(), Controller::new(binding.clone())).entity();
        harness.send(dial, WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::Set(Normalized::new(0.51))),
            "the wheel opened a scroll gesture"
        );
        // Production ends a wheel gesture from `sync()` once `last_scroll` has outlived
        // `SCROLL_IDLE` (the `DialEvent` above is only the test/application shortcut); the
        // harness has no clock, so sleep past the window for real.
        std::thread::sleep(SCROLL_IDLE + std::time::Duration::from_millis(100));
        harness.sync();
        assert_eq!(
            binding.calls().last(),
            Some(&BindingCall::End),
            "a tick after the idle window ends the wheel gesture"
        );
    }

    #[test]
    fn a_sync_tick_follows_the_host_value() {
        let mut harness = Harness::new();
        let binding = wet();
        Dial::new(harness.cx(), Controller::new(binding.clone()));
        binding.set_from_host(Normalized::new(0.25));
        harness.sync();
        assert!(
            binding.calls().is_empty(),
            "host changes are not echoed back"
        );
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --lib gui::dial`
Expected: FAIL to compile: ``cannot find type `Dial` in this scope`` and ``cannot find type `DialEvent` ``.

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `gui/dial.rs` with:

```rust
//! The Vizia view of a dial: a thin shell around [`DialModel`].

use std::time::Instant;

use vizia_core::prelude::*;

use super::sync::{SCROLL_IDLE, SyncTick};
use crate::input::{ControlKey, Controller, DialInput, DialModel};

/// Events a test or the application can send to a dial directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialEvent {
    /// End a scroll gesture now (the sync tick does this after [`SCROLL_IDLE`]).
    ScrollIdle,
}

/// A radial dial, continuous or stepped depending on the parameter.
pub struct Dial {
    model: DialModel,
    controller: Controller,
    position: Signal<f32>,
    text: Signal<String>,
    last_scroll: Option<Instant>,
}

impl Dial {
    /// Builds a dial that drives `controller`'s binding.
    pub fn new(cx: &mut Context, controller: Controller) -> Handle<'_, Self> {
        let binding = controller.binding().clone();
        let mut model = DialModel::new(binding.meta().clone());
        model.set_host_value(binding.normalized());
        let position = Signal::new(model.position().get());
        let text = Signal::new(model.text());
        let caption = model.meta().name.clone();
        let ticks = model.tick_positions().len();
        let name = caption.clone();

        Self {
            model,
            controller,
            position,
            text,
            last_scroll: None,
        }
        .build(cx, move |cx| {
            Label::new(cx, caption)
                .class("ui-dial-caption")
                .hoverable(false);
            ZStack::new(cx, move |cx| {
                if ticks > 1 {
                    Ticks::new(
                        cx,
                        Percentage(100.0),
                        Percentage(10.0),
                        Pixels(2.0),
                        300.0,
                        KnobMode::Discrete(ticks),
                    )
                    .class("ui-dial-ticks");
                }
                ArcTrack::new(
                    cx,
                    false,
                    Percentage(100.0),
                    Percentage(15.0),
                    -240.0,
                    60.0,
                    KnobMode::Continuous,
                )
                .value(position)
                .class("ui-dial-track");
                HStack::new(cx, |cx| {
                    Element::new(cx).class("ui-dial-tick");
                })
                .bind(position, move |handle| {
                    handle.rotate(Angle::Deg(position.get() * 300.0 - 150.0));
                })
                .class("ui-dial-head");
            })
            .class("ui-dial-face")
            .hoverable(false);
            Label::new(cx, text).class("ui-dial-value").hoverable(false);
        })
        .class("ui-dial")
        // Deliberate theming hook: themes may style `.ui-dial.stepped`, but v1 ships no rule.
        .toggle_class("stepped", ticks > 1)
        .navigable(true)
        .role(Role::Slider)
        .name(name)
        // Percent of range (position × 100), not the plain value; the real unit travels in
        // `text_value`.
        .numeric_value(position.map(|p| f64::from(*p) * 100.0))
        .text_value(text)
    }

    fn input(&mut self, input: DialInput) {
        let effects = self.model.handle(input);
        self.controller.apply(&effects);
        self.refresh();
    }

    /// Pushes the model into the drawing/accessibility signals.
    ///
    /// Compare-then-set: `Signal::set` has no equality short-circuit, and the sync tick runs
    /// 30 times a second, so an unconditional write would re-run every binding 30×/s while
    /// the dial sits idle.
    fn refresh(&self) {
        let p = self.model.position().get();
        if self.position.get() != p {
            self.position.set(p);
        }
        let t = self.model.text();
        if self.text.get() != t {
            self.text.set(t);
        }
    }

    fn sync(&mut self) {
        self.model
            .set_host_value(self.controller.binding().normalized());
        if let Some(at) = self.last_scroll
            && at.elapsed() >= SCROLL_IDLE
        {
            self.last_scroll = None;
            self.input(DialInput::ScrollIdle);
        }
        self.refresh();
    }
}

impl View for Dial {
    fn element(&self) -> Option<&'static str> {
        Some("dial")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| self.sync());
        event.map(|e: &DialEvent, _| match e {
            DialEvent::ScrollIdle => {
                self.last_scroll = None;
                self.input(DialInput::ScrollIdle);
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
                    self.input(DialInput::PointerDown {
                        y: cx.mouse().cursor_y,
                    });
                }
                WindowEvent::MouseMove(_, y) => self.input(DialInput::PointerMove { y: *y, fine }),
                WindowEvent::MouseUp(MouseButton::Left) => {
                    cx.release();
                    self.input(DialInput::PointerUp);
                }
                WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                    self.input(DialInput::DoubleClick);
                }
                WindowEvent::MouseScroll(_, y) if *y != 0.0 => {
                    self.last_scroll = Some(Instant::now());
                    self.input(DialInput::Scroll { notches: *y, fine });
                }
                WindowEvent::KeyDown(code, _) => {
                    if let Some(key) = control_key(*code) {
                        self.input(DialInput::Key { key, fine });
                    }
                }
                _ => {}
            }
        });
    }
}

/// Maps a physical key to the keys every control understands.
pub(super) fn control_key(code: Code) -> Option<ControlKey> {
    match code {
        Code::ArrowUp | Code::ArrowRight => Some(ControlKey::Up),
        Code::ArrowDown | Code::ArrowLeft => Some(ControlKey::Down),
        Code::PageUp => Some(ControlKey::PageUp),
        Code::PageDown => Some(ControlKey::PageDown),
        Code::Home => Some(ControlKey::Home),
        Code::End => Some(ControlKey::End),
        _ => None,
    }
}
```

- [ ] **Step 4: Add the dial rules**

Append this section to `crates/ui-kit/assets/themes/widgets.css`:

```css
/* Dial */
.ui-dial {
    layout-type: column;
    alignment: center;
    gap: 4px;
    width: 72px;
    height: auto;
}
.ui-dial:focus-visible {
    outline-width: 2px;
    outline-color: var(--ui-focus);
}
.ui-dial:disabled {
    opacity: 0.4;
}
.ui-dial-caption {
    color: var(--ui-text-dim);
    font-size: 12px;
}
.ui-dial-face {
    width: 56px;
    height: 56px;
}
.ui-dial-track {
    color: var(--ui-accent);
    background-color: var(--ui-track);
}
.ui-dial-ticks {
    background-color: var(--ui-tick);
}
.ui-dial-head {
    background-color: var(--ui-panel);
    border-width: 2px;
    border-color: var(--ui-tick);
    corner-radius: 50%;
    width: 60%;
    height: 60%;
    alignment: top-center;
}
.ui-dial-tick {
    background-color: var(--ui-thumb);
    corner-radius: 1px;
    width: 3px;
    height: 10px;
}
.ui-dial-value {
    color: var(--ui-text);
    font-size: 12px;
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit`
Expected: PASS: 106 unit tests (99 + 7 dial) and 5 `theme_contract` tests (the new rules use only
defined tokens and no literal colour). The seventh dial test
`the_wheel_gesture_ends_when_the_sync_tick_outlives_the_idle_window` (phase E review addition)
sleeps past `SCROLL_IDLE` on the real clock and pins the `sync()` elapsed branch — the only
production path that ends a wheel gesture by timeout — for about half a second.

Pointer positions need layout, which the harness does not run, so drag-by-pixel behaviour is covered
by the `DialModel` tests (Tasks 10-11), and the geometry is checked visually in the gallery (Task 23).

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the dial view, free-running and stepped"
```

**Expected output:** `rs-check` green; one commit.
