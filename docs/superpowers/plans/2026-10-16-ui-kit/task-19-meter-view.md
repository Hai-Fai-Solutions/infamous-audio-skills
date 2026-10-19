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
pub struct Meter { /* source, ballistics, fill/hold/text signals, class state, last_tick */ }  // impl View
impl Meter {
    pub fn new(cx: &mut Context, source: Rc<dyn MeterSource>, kind: MeterKind,
               name: impl Into<String>) -> Handle<'_, Self>;
}
```

On every `SyncTick` the view reads the source once (a snapshot of atomics owned by the engine or the
plugin; the audio thread is never touched), advances the ballistics by the real elapsed time, sets
the `fill`, `hold` and `text` signals, and toggles the classes `clipped` (a `Level` meter reached
0 dBFS; cleared by a click on the meter) and `hot` (level above -6 dB). A `GainReduction` meter has the
class `gain-reduction`. Structure: a bar element whose width follows `fill`, an absolutely
positioned hold marker at `hold`. Role `Meter` under a `name` the caller passes in (a meter has
no parameter meta to take it from — phase E review addition, mirroring how the other views get
their name); the text value is the held peak.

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

    /// The state a sync tick (or a click) must have pushed into the built view.
    fn drawn(harness: &mut Harness, entity: Entity) -> (f32, String, bool) {
        harness.cx().with_current(entity, |cx| {
            let meter = cx
                .try_data::<Meter>()
                .expect("the meter view is registered under its entity");
            (
                meter.fill.get(),
                meter.text.get(),
                meter.ballistics.is_clipped(),
            )
        })
    }

    /// Whether `entity` currently carries `class` (what the stylesheet matches on).
    fn has_class(harness: &mut Harness, entity: Entity, class: &str) -> bool {
        let cx = EventContext::new_with_current(harness.cx(), entity);
        cx.get_entities_by_class(class).contains(&entity)
    }

    #[test]
    fn a_sync_tick_pulls_a_reading_into_the_bar() {
        let mut harness = Harness::new();
        let source = Rc::new(Fixed(Cell::new(-30.0)));
        let meter = Meter::new(harness.cx(), source.clone(), MeterKind::Level, "Output").entity();
        harness.sync();
        // The tick read the source: -30 dBFS fills half of the -60..0 range.
        assert_eq!(
            drawn(&mut harness, meter),
            (0.5, "-30.0 dB".to_owned(), false)
        );
        // Focus 7: the meter reaches assistive tech as a Meter under the caller's name,
        // carrying the reading as text value and percent-of-range as numeric value.
        harness.backend.process_tree_updates();
        assert!(
            harness.cx().tree_updates.iter().flatten().any(|update| {
                update.nodes.iter().any(|(_, node)| {
                    node.role() == Role::Meter
                        && node.label() == Some("Output")
                        && node.value() == Some("-30.0 dB")
                        && node.numeric_value() == Some(50.0)
                })
            }),
            "the meter is exposed with its caller-supplied name and the current reading"
        );
        assert!(
            !has_class(&mut harness, meter, "hot"),
            "-30 dBFS is below the -6 dB hot threshold"
        );
        assert!(
            !has_class(&mut harness, meter, "clipped"),
            "no full-scale reading yet"
        );
        source.0.set(0.0);
        harness.sync();
        assert_eq!(
            drawn(&mut harness, meter),
            (1.0, "0.0 dB".to_owned(), true),
            "the next tick pulled the new reading and latched the clip"
        );
        // The stylesheet-visible state: `hot` above -6 dB, `clipped` at 0 dBFS.
        assert!(
            has_class(&mut harness, meter, "hot"),
            "the bar is above -6 dB, so the `hot` class is on"
        );
        assert!(
            has_class(&mut harness, meter, "clipped"),
            "reaching 0 dBFS latches the `clipped` class"
        );
        harness.sync();
        assert_eq!(
            drawn(&mut harness, meter),
            (1.0, "0.0 dB".to_owned(), true),
            "a repeated full-scale reading changes nothing"
        );
        // A click on the meter clears the clip latch.
        harness.send(meter, WindowEvent::MouseDown(MouseButton::Left));
        assert!(
            !drawn(&mut harness, meter).2,
            "a click on the meter clears the clip"
        );
        assert!(
            !has_class(&mut harness, meter, "clipped"),
            "and takes the `clipped` class back off"
        );
    }

    #[test]
    fn a_disabled_meter_ignores_the_clip_clear_click() {
        let mut harness = Harness::new();
        let source = Rc::new(Fixed(Cell::new(0.0)));
        // The Handle modifier consumes the handle, so disable in one expression; the
        // enabled direction is already pinned by `a_sync_tick_pulls_a_reading_into_the_bar`.
        let meter = Meter::new(harness.cx(), source.clone(), MeterKind::Level, "Output")
            .disabled(true)
            .entity();
        harness.sync();
        assert!(
            drawn(&mut harness, meter).2,
            "the tick still latches the clip while disabled — the display keeps working"
        );
        harness.send(meter, WindowEvent::MouseDown(MouseButton::Left));
        assert!(
            drawn(&mut harness, meter).2,
            "a disabled meter ignores the clip-clear click"
        );
    }

    #[test]
    fn a_gain_reduction_meter_builds() {
        let mut harness = Harness::new();
        let source = Rc::new(Fixed(Cell::new(6.0)));
        let meter = Meter::new(
            harness.cx(),
            source.clone(),
            MeterKind::GainReduction,
            "Gain Reduction",
        )
        .entity();
        harness.sync();
        // 6 dB of a 0..24 range is a quarter bar, and a gain-reduction meter never clips.
        assert_eq!(
            drawn(&mut harness, meter),
            (0.25, "6.0 dB".to_owned(), false)
        );
        assert!(
            has_class(&mut harness, meter, "gain-reduction"),
            "the kind shows up as the `gain-reduction` class"
        );
        assert!(
            !has_class(&mut harness, meter, "clipped"),
            "positive reduction is never a clip"
        );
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

/// The level above which the `hot` class colours the bar (plan-specified; a gain-reduction
/// meter's floor is 0 dB, so it always sits above this — the stylesheet's rule order keeps
/// its bar on the gain-reduction colour).
const HOT_DB: f32 = -6.0;

/// A horizontal meter fed by a wait-free [`MeterSource`].
pub struct Meter {
    source: Rc<dyn MeterSource>,
    ballistics: MeterBallistics,
    fill: Signal<f32>,
    hold: Signal<f32>,
    text: Signal<String>,
    /// The `clipped` class as last applied to the view (compare-then-set).
    clipped_class: bool,
    /// The `hot` class as last applied to the view (compare-then-set).
    hot_class: bool,
    last_tick: Instant,
}

impl Meter {
    /// Builds a meter of the given kind reading `source`, labelled `name` for assistive
    /// tech (a meter has no [`ParamMeta`](crate::binding::ParamMeta) to take it from).
    pub fn new(
        cx: &mut Context,
        source: Rc<dyn MeterSource>,
        kind: MeterKind,
        name: impl Into<String>,
    ) -> Handle<'_, Self> {
        let ballistics = match kind {
            MeterKind::Level => MeterBallistics::level(),
            MeterKind::GainReduction => MeterBallistics::gain_reduction(),
        };
        let name = name.into();
        let fill = Signal::new(ballistics.fill());
        let hold = Signal::new(ballistics.hold_fill());
        let text = Signal::new(ballistics.text());

        Self {
            source,
            ballistics,
            fill,
            hold,
            text,
            clipped_class: false,
            hot_class: false,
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
        .name(name)
        // Percent of range (fill × 100), not the plain value; the real unit travels in
        // `text_value`.
        .numeric_value(fill.map(|f| f64::from(*f) * 100.0))
        .text_value(text)
    }

    /// Feeds one reading taken `dt` seconds after the previous one and pushes the result
    /// into the drawing/accessibility signals.
    ///
    /// Compare-then-set: `Signal::set` has no equality short-circuit, and the sync tick runs
    /// 30 times a second, so an unconditional write would re-run every bound property 30×/s
    /// while the meter sits idle.
    fn advance(&mut self, dt: f32) {
        self.ballistics.advance(self.source.read().peak_db, dt);
        let f = self.ballistics.fill();
        if self.fill.get() != f {
            self.fill.set(f);
        }
        let h = self.ballistics.hold_fill();
        if self.hold.get() != h {
            self.hold.set(h);
        }
        let t = self.ballistics.text();
        if self.text.get() != t {
            self.text.set(t);
        }
    }

    /// Toggles the `clipped` and `hot` classes when they changed.
    ///
    /// Compare-then-set for the same reason as [`Self::advance`]:
    /// [`EventContext::toggle_class`] marks the view for a style pass unconditionally, so
    /// toggling on every sync tick would re-run CSS matching 30×/s even while idle.
    fn refresh_classes(&mut self, cx: &mut EventContext) {
        let clipped = self.ballistics.is_clipped();
        if self.clipped_class != clipped {
            self.clipped_class = clipped;
            cx.toggle_class("clipped", clipped);
        }
        let hot = self.ballistics.level_db() > HOT_DB;
        if self.hot_class != hot {
            self.hot_class = hot;
            cx.toggle_class("hot", hot);
        }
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
            self.refresh_classes(cx);
        });
        event.map(|window_event, _| {
            if let WindowEvent::MouseDown(MouseButton::Left) = window_event {
                // A disabled meter ignores the click, like the interactive views do.
                if !cx.is_disabled() {
                    // A click on the meter clears the clip latch; the source re-latches it if it
                    // still reports a clipping reading on the next tick.
                    self.ballistics.reset_clip();
                    self.refresh_classes(cx);
                }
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
Expected: PASS: 112 unit tests (109 + 3 meter) and 5 `theme_contract` tests. The two meter tests
pull a reading into the fill/text state on a tick, pin the `hot`/`clipped`/`gain-reduction`
classes (read back headlessly through `EventContext::get_entities_by_class`), and check that a
click clears the clip latch; the ballistics numbers themselves are additionally covered by the
`MeterBallistics` tests (Task 13). The sync-tick test also probes the accesskit node
(`BackendContext::process_tree_updates()` → `Context::tree_updates`, the selector's proven
Focus-7 pattern): role `Meter`, the caller-supplied name as label, the reading as text value
and percent-of-range as numeric value — mutation-killed by dropping `.name(name)`.

- [ ] **Step 6: Gate and commit**

```bash
cargo fmt --all
mise run rs-check
git add crates/ui-kit
git commit -m "feat(ui-kit): add the meter view for level and gain reduction"
```

**Expected output:** `rs-check` green; one commit.
