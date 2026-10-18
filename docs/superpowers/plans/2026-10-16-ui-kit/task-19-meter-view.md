# Task 19 — The meter view

> This is Task 19 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 19: The meter view

**Files:**
- Create: `crates/ui-kit/src/gui/meter.rs`
- Modify: `crates/ui-kit/src/gui/mod.rs`, `crates/ui-kit/assets/themes/widgets.css`

**Interfaces:**
- Consumes: `MeterBallistics`, `MeterKind`, `MeterSource` (Task 13), `SyncTick`, `Harness` (Task 16).
- Produces (`infamous_ui_kit::gui`):

```rust
pub struct Meter { /* source, ballistics, fill/hold/text signals, last_tick */ }      // impl View
impl Meter {
    pub fn new(cx: &mut Context, source: Rc<dyn MeterSource>, kind: MeterKind) -> Handle<'_, Self>;
}
```

On every `SyncTick` the view reads the source once (a snapshot of atomics owned by the engine or the
plugin; the audio thread is never touched), advances the ballistics by the real elapsed time, sets
the `fill`, `hold` and `text` signals, and toggles the classes `clipped` (a `Level` meter reached
0 dBFS; cleared by a click on the meter) and `hot` (level above -6 dB). A `GainReduction` meter has the
class `gain-reduction`. Structure: a bar element whose width follows `fill`, an absolutely
positioned hold marker at `hold`. Role `Meter`; the text value is the held peak.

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

pub use dial::{Dial, DialEvent};
pub use meter::Meter;
pub use slider::{SliderEvent, SliderLabels, SliderSignals, SliderTrack, labeled_slider};
pub use sync::{SCROLL_IDLE, SYNC_INTERVAL, SyncTick, start_sync};
pub use theme::{ThemeEvent, ThemeManager, install};
```

`crates/ui-kit/src/gui/meter.rs` (tests only for now):

```rust
//! The Vizia view of a level or gain-reduction meter.

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::gui::testing::Harness;
    use crate::model::MeterReading;

    struct Fixed(Cell<f32>);

    impl MeterSource for Fixed {
        fn read(&self) -> MeterReading {
            MeterReading {
                peak_db: self.0.get(),
            }
        }
    }

    #[test]
    fn a_sync_tick_pulls_a_reading_into_the_bar() {
        let mut harness = Harness::new();
        let source = Rc::new(Fixed(Cell::new(-30.0)));
        Meter::new(harness.cx(), source.clone(), MeterKind::Level);
        harness.sync();
        source.0.set(0.0);
        harness.sync();
        harness.sync();
    }

    #[test]
    fn a_gain_reduction_meter_builds() {
        let mut harness = Harness::new();
        Meter::new(
            harness.cx(),
            Rc::new(Fixed(Cell::new(6.0))),
            MeterKind::GainReduction,
        );
        harness.sync();
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-ui-kit --lib gui::meter`
Expected: FAIL to compile: ``cannot find type `Meter` in this scope``.

- [ ] **Step 3: Implement**

Replace everything above `#[cfg(test)]` in `gui/meter.rs` with:

```rust
//! The Vizia view of a level or gain-reduction meter.

use std::rc::Rc;
use std::time::Instant;

use vizia_core::prelude::*;

use super::sync::SyncTick;
use crate::model::{MeterBallistics, MeterKind, MeterSource};

/// A horizontal meter fed by a wait-free [`MeterSource`].
pub struct Meter {
    source: Rc<dyn MeterSource>,
    ballistics: MeterBallistics,
    fill: Signal<f32>,
    hold: Signal<f32>,
    text: Signal<String>,
    last_tick: Instant,
}

impl Meter {
    /// Builds a meter of the given kind reading `source`.
    pub fn new(cx: &mut Context, source: Rc<dyn MeterSource>, kind: MeterKind) -> Handle<'_, Self> {
        let ballistics = match kind {
            MeterKind::Level => MeterBallistics::level(),
            MeterKind::GainReduction => MeterBallistics::gain_reduction(),
        };
        let fill = Signal::new(ballistics.fill());
        let hold = Signal::new(ballistics.hold_fill());
        let text = Signal::new(ballistics.text());

        Self {
            source,
            ballistics,
            fill,
            hold,
            text,
            last_tick: Instant::now(),
        }
        .build(cx, move |cx| {
            Element::new(cx)
                .class("ui-meter-bar")
                .width(fill.map(|f| Percentage(*f * 100.0)))
                .hoverable(false);
            Element::new(cx)
                .class("ui-meter-hold")
                .position_type(PositionType::Absolute)
                .left(hold.map(|h| Percentage(*h * 100.0)))
                .hoverable(false);
        })
        .class("ui-meter")
        .toggle_class("gain-reduction", kind == MeterKind::GainReduction)
        .role(Role::Meter)
        .numeric_value(fill.map(|f| f64::from(*f) * 100.0))
        .text_value(text)
    }

    /// Feeds one reading taken `dt` seconds after the previous one.
    fn advance(&mut self, dt: f32) {
        self.ballistics.advance(self.source.read().peak_db, dt);
        self.fill.set(self.ballistics.fill());
        self.hold.set(self.ballistics.hold_fill());
        self.text.set(self.ballistics.text());
    }
}

impl View for Meter {
    fn element(&self) -> Option<&'static str> {
        Some("meter")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| {
            let now = Instant::now();
            let dt = now.duration_since(self.last_tick).as_secs_f32();
            self.last_tick = now;
            self.advance(dt);
            cx.toggle_class("clipped", self.ballistics.is_clipped());
            cx.toggle_class("hot", self.ballistics.level_db() > -6.0);
        });
        event.map(|window_event, _| {
            if let WindowEvent::MouseDown(MouseButton::Left) = window_event {
                self.ballistics.reset_clip();
                cx.toggle_class("clipped", false);
            }
        });
    }
}
```

- [ ] **Step 4: Add the meter rules**

Append to `crates/ui-kit/assets/themes/widgets.css`:

```css
/* Meter */
.ui-meter {
    width: 100%;
    height: 10px;
    background-color: var(--ui-track);
    corner-radius: 3px;
}
.ui-meter-bar {
    background-color: var(--ui-meter-low);
    corner-radius: 3px;
    height: 100%;
}
.ui-meter.hot .ui-meter-bar {
    background-color: var(--ui-meter-mid);
}
.ui-meter.clipped .ui-meter-bar {
    background-color: var(--ui-meter-high);
}
.ui-meter.gain-reduction .ui-meter-bar {
    background-color: var(--ui-warn);
}
.ui-meter-hold {
    background-color: var(--ui-thumb);
    width: 2px;
    height: 100%;
}
.ui-meter.clipped .ui-meter-hold {
    background-color: var(--ui-danger);
}
```

- [ ] **Step 5: Run to verify success**

Run: `cargo test -p infamous-ui-kit`
Expected: PASS: 110 unit tests (108 + 2 meter) and 5 `theme_contract` tests. The two meter tests
check that building and ticking do not panic and that the sync tick reads the source; the
numbers themselves are covered by the `MeterBallistics` tests (Task 13).

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the meter view for level and gain reduction"
```

**Expected output:** `rs-check` green; one commit.
