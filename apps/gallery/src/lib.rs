//! The gallery's view tree, built without a window so that it can be tested.
//!
//! `main.rs` only reads the command line and hands the result to [`build_gallery`]:
//! everything that can go wrong is reported as a [`BuildError`] instead of being replaced by
//! a fallback that would show up as a wrong-looking widget.

pub mod options;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use infamous_ui_kit::binding::{MemoryBinding, MetaError, ParamBinding, ParamMeta};
use infamous_ui_kit::gui::{
    self, Dial, DialModifiers, Meter, Selector, SliderLabels, SliderSignals, SliderTrack, SyncTick,
    TaskId, ThemeError, ThemeEvent, Ticker, Toggle, labeled_slider, param_panel,
};
use infamous_ui_kit::input::{Controller, SliderModel};
use infamous_ui_kit::model::{MeterError, MeterKind, MeterReading, MeterSource, SelectorError};
use infamous_ui_kit::theme::ThemeId;
use infamous_ui_kit::value::{RangeError, Scale, Steps, StepsError, ValueFormat, ValueRange};
use vizia::prelude::*;

pub use options::{Options, OptionsError};

/// Why the gallery's view tree could not be built.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// A parameter's metadata was rejected.
    #[error("invalid parameter: {0}")]
    Meta(#[from] MetaError),
    /// A value range was rejected.
    #[error("invalid range: {0}")]
    Range(#[from] RangeError),
    /// A set of steps was rejected.
    #[error("invalid steps: {0}")]
    Steps(#[from] StepsError),
    /// A meter's range was rejected.
    #[error("invalid meter: {0}")]
    Meter(#[from] MeterError),
    /// A selector could not be built.
    #[error("invalid selector: {0}")]
    Selector(#[from] SelectorError),
    /// The theme could not be installed.
    #[error("theme: {0}")]
    Theme(#[from] ThemeError),
}

/// A meter source that swings between -50 and -2 dB so the ballistics are visible.
struct Swing {
    start: Instant,
    offset: f32,
}

impl MeterSource for Swing {
    fn read(&self) -> MeterReading {
        let t = self.start.elapsed().as_secs_f32() + self.offset;
        MeterReading {
            peak_db: -26.0 + 24.0 * (t * 1.7).sin(),
        }
    }
}

/// The binding of one parameter.
fn bind(meta: ParamMeta) -> Rc<MemoryBinding> {
    Rc::new(MemoryBinding::new(meta))
}

/// The controller a widget drives a binding with.
fn controller(binding: &Rc<MemoryBinding>) -> Controller {
    Controller::new(binding.clone())
}

/// The first error a view builder ran into.
///
/// A view is built inside a closure that cannot return a result, so the fallible builders
/// (`Meter::with_range`, `Selector::new`) report through this instead: the gallery reads it
/// after the tree is built and turns it into a [`BuildError`].
#[derive(Clone, Default)]
struct Failures(Rc<RefCell<Option<BuildError>>>);

impl Failures {
    /// Records the first error; the later ones are dropped.
    fn record(&self, error: BuildError) {
        let mut slot = self.0.borrow_mut();
        if slot.is_none() {
            *slot = Some(error);
        }
    }

    /// The recorded error, if there is one.
    fn take(&self) -> Option<BuildError> {
        self.0.borrow_mut().take()
    }
}

/// Builds the gallery's whole view tree into `cx`.
///
/// The theme is installed, the sync timer started and the close-on-deadline machinery armed;
/// every parameter, range and meter is built for real, so a broken one is reported as a
/// [`BuildError`] instead of showing up as a wrong-looking widget.
pub fn build_gallery(cx: &mut Context, options: &Options) -> Result<(), BuildError> {
    gui::install(cx, options.theme, None)?;
    gui::start_sync(cx);
    if let Some(seconds) = options.close_after_seconds {
        let duration = Duration::from_secs(seconds);
        arm_close(cx, Instant::now() + duration);
    }
    build_tree(cx, options.theme)?;
    Ok(())
}

/// The gallery's own close: whichever of the two triggers fires first closes the window.
///
/// The wall-clock `deadline` is checked on every sync tick, so a stalled event loop cannot
/// stretch "two seconds" into minutes, and the one-shot [`Ticker::after`] closes the window
/// even when the clock is not consulted. The window closes exactly once.
pub fn arm_close(cx: &mut Context, deadline: Instant) -> TaskId {
    let closed = Rc::new(Cell::new(false));
    let delay = deadline.saturating_duration_since(Instant::now());
    cx.with_current(Entity::root(), |cx| {
        Deadline {
            deadline,
            closed: Rc::clone(&closed),
        }
        .build(cx);
        let flag = Rc::clone(&closed);
        let mut cx = EventContext::new(cx);
        Ticker::after(&mut cx, delay, move |cx| {
            if !flag.replace(true) {
                cx.emit(WindowEvent::WindowClose);
            }
        })
    })
}

/// The wall-clock half of the gallery's close.
struct Deadline {
    deadline: Instant,
    closed: Rc<Cell<bool>>,
}

impl Model for Deadline {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| {
            if Instant::now() >= self.deadline && !self.closed.replace(true) {
                cx.emit(WindowEvent::WindowClose);
            }
        });
    }
}

/// Builds the gallery's widgets.
fn build_tree(cx: &mut Context, theme: ThemeId) -> Result<(), BuildError> {
    let failures = Failures::default();
    // The tree is built inside a closure that owns its captures, so the failures are
    // collected in a clone the tree can hold on to.
    let in_tree = failures.clone();

    let wet = bind(ParamMeta::continuous(
        "wet",
        "Wet",
        ValueRange::linear(0.0, 100.0)?,
        100.0,
        ValueFormat::Percent { precision: 0 },
    )?);
    let cutoff = bind(ParamMeta::continuous(
        "cutoff",
        "Cutoff",
        ValueRange::new(20.0, 20_000.0, Scale::Logarithmic)?,
        1000.0,
        ValueFormat::Hz,
    )?);
    // A bipolar parameter: zero sits in the middle of the range, so its dial draws the arc
    // from the centre of the sweep.
    let trim = bind(ParamMeta::continuous(
        "trim",
        "Trim",
        ValueRange::linear(-12.0, 12.0)?,
        0.0,
        ValueFormat::Db { precision: 1 },
    )?);
    let reduction = bind(ParamMeta::stepped(
        "gr",
        "Reduction",
        Steps::new([1.0, 3.0, 7.0, 10.0])?,
        3.0,
        ValueFormat::Db { precision: 0 },
    )?);
    let threshold = bind(ParamMeta::continuous(
        "threshold",
        "Threshold",
        ValueRange::linear(-60.0, 0.0)?,
        -18.0,
        ValueFormat::Db { precision: 1 },
    )?);
    let bypass = bind(ParamMeta::toggle("bypass", "Bypass", false)?);
    let presets = bind(ParamMeta::choice(
        "preset",
        "Preset",
        ["Off", "Drums", "Bass", "Vocals", "Guitar", "Master", "Auto"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        0,
    )?);
    let modes = bind(ParamMeta::choice(
        "mode",
        "Mode",
        ["Peak", "RMS", "Hybrid"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        1,
    )?);
    let ratio = bind(ParamMeta::continuous(
        "ratio",
        "Ratio",
        ValueRange::linear(1.0, 20.0)?,
        4.0,
        ValueFormat::Ratio { precision: 1 },
    )?);
    let auto = bind(ParamMeta::toggle("auto", "Auto makeup", true)?);

    gui::column(cx, move |cx| {
        // The current theme lives in a `Signal`, not in the captured `theme` (a Copy of
        // the INITIAL theme): a `next` recomputed from that capture would emit the same
        // `Select` on every click. Toggle off the signal instead.
        let theme = Signal::new(theme);
        Button::new(cx, |cx| Label::new(cx, "Toggle theme")).on_press(move |cx| {
            let next = if theme.get() == ThemeId::Dark {
                ThemeId::Light
            } else {
                ThemeId::Dark
            };
            theme.set(next);
            cx.emit(ThemeEvent::Select(theme.get()));
        });

        gui::row(cx, move |cx| {
            gui::panel(cx, "Dials", {
                let (wet, cutoff, reduction, trim) =
                    (wet.clone(), cutoff.clone(), reduction.clone(), trim.clone());
                move |cx| {
                    let (wet, wet_without_value) = (wet.clone(), wet.clone());
                    gui::row(cx, move |cx| {
                        Dial::new(cx, controller(&wet));
                        Dial::new(cx, controller(&cutoff));
                        Dial::new(cx, controller(&reduction));
                    });
                    gui::row(cx, move |cx| {
                        // A bipolar dial: the arc grows from the centre of the sweep.
                        Dial::new(cx, controller(&trim));
                        // A dial without its value label; it shares the Wet parameter with
                        // the dial above, so both show the same value.
                        Dial::new(cx, controller(&wet_without_value)).show_value(false);
                        // A spacer takes the space the row leaves over.
                        gui::spacer(cx);
                    });
                }
            });
            gui::panel(cx, "Slider", {
                let threshold = threshold.clone();
                move |cx| {
                    labeled_slider(
                        cx,
                        controller(&threshold),
                        SliderLabels {
                            left: Some("Soft".to_owned()),
                            right: Some("Hard".to_owned()),
                        },
                    );
                    labeled_slider(cx, controller(&threshold), SliderLabels::default());
                    // The Step-6 vertical-track exercise: the same parameter on a bare
                    // `SliderTrack` with `Orientation::Vertical`, so the review can decide
                    // the fill direction (the input is bottom-is-minimum) and the
                    // `.ui-slider-track.vertical` rule ships with evidence.
                    let model = SliderModel::new(threshold.meta().clone());
                    let signals = SliderSignals::new(&model);
                    SliderTrack::new(cx, controller(&threshold), Orientation::Vertical, signals);
                }
            });
        });

        gui::row(cx, move |cx| {
            gui::panel(cx, "Meters", {
                let failures = in_tree.clone();
                move |cx| {
                    let start = Instant::now();
                    Meter::new(
                        cx,
                        Rc::new(Swing { start, offset: 0.0 }),
                        MeterKind::Level,
                        "Level",
                    );
                    Meter::new(
                        cx,
                        Rc::new(Swing { start, offset: 1.0 }),
                        MeterKind::GainReduction,
                        "Gain reduction",
                    );
                    // A meter that shows only the top of the range.
                    let start = Instant::now();
                    if let Err(error) = Meter::with_range(
                        cx,
                        Rc::new(Swing { start, offset: 0.5 }),
                        MeterKind::Level,
                        "Peak",
                        -30.0,
                        6.0,
                    ) {
                        failures.record(BuildError::Meter(error));
                    }
                }
            });
            gui::panel(cx, "Switches", {
                let (bypass, presets, modes) = (bypass.clone(), presets.clone(), modes.clone());
                let failures = in_tree.clone();
                move |cx| {
                    Toggle::bypass(cx, controller(&bypass));
                    if let Err(error) = Selector::new(cx, controller(&presets)) {
                        failures.record(BuildError::Selector(error));
                    }
                    if let Err(error) = Selector::new(cx, controller(&modes)) {
                        failures.record(BuildError::Selector(error));
                    }
                }
            });
        });

        // Infallible by construction (all `MemoryBinding`s); a composition root with
        // fallible bindings would log here (shared-constraints' `ui.widget`, ... fields).
        let panel_bindings: Vec<Rc<dyn ParamBinding>> = vec![ratio, auto];
        param_panel(
            cx,
            "Generated panel",
            panel_bindings,
            Rc::new(|f| {
                eprintln!("{} {} {:?} {}", f.param_id, f.widget, f.phase, f.error);
            }),
        );
    })
    .width(Percentage(100.0))
    .height(Percentage(100.0));

    match failures.take() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}
