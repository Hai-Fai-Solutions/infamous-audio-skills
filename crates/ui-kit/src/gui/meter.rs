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
