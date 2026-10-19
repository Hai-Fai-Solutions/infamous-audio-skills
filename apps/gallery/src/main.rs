//! Every ui-kit widget in one window, in either theme.
//!
//! `cargo run -p infamous-gallery [-- --light] [-- --smoke-test | --seconds N]`; `--smoke-test`
//! closes the window after two seconds so CI can run it under Xvfb.

mod options;

use std::rc::Rc;
use std::time::Instant;

use infamous_ui_kit::binding::{MemoryBinding, MetaError, ParamBinding, ParamMeta};
use infamous_ui_kit::gui::{
    self, Dial, Meter, Selector, SliderLabels, SliderSignals, SliderTrack, SyncTick, ThemeEvent,
    Toggle, labeled_slider, param_panel,
};
use infamous_ui_kit::input::{Controller, SliderModel};
use infamous_ui_kit::model::{MeterKind, MeterReading, MeterSource};
use infamous_ui_kit::theme::ThemeId;

use crate::options::Options;
use infamous_ui_kit::value::{Scale, Steps, ValueFormat, ValueRange};
use vizia::prelude::*;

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

fn bind(meta: ParamMeta) -> Rc<MemoryBinding> {
    Rc::new(MemoryBinding::new(meta))
}

fn controller(binding: &Rc<MemoryBinding>) -> Controller {
    Controller::new(binding.clone())
}

/// Builds a parameter or prints the error and exits with code 2.
///
/// The gallery is a demo: malformed metadata is a programmer error, not a runtime fault.
fn param(meta: Result<ParamMeta, MetaError>) -> ParamMeta {
    match meta {
        Ok(m) => m,
        Err(e) => {
            eprintln!("invalid parameter: {e}");
            std::process::exit(2);
        }
    }
}

/// How often [`infamous_ui_kit::gui::SyncTick`] fires (30 Hz; U10).
const TICKS_PER_SECOND: u64 = 30;

/// Closes the window after `seconds` × [`TICKS_PER_SECOND`] sync ticks.
///
/// The plan closed the window with a second Vizia timer, but `vizia_core 0.4.0`'s
/// `Context::modify_timer` busy-loops when a second timer is started while another one is
/// already running (its `while let` re-peeks a non-matching head without advancing), and
/// `start_sync`'s timer is always running. Counting the 30 Hz `SyncTick` on a root-attached
/// model closes the window on the same clock without a second timer; `WindowClose` is emitted
/// once, on the tick that exhausts the count.
struct CloseAfterTicks {
    ticks_left: u64,
}

impl Model for CloseAfterTicks {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &SyncTick, _| {
            if self.ticks_left == 0 {
                return;
            }
            self.ticks_left -= 1;
            if self.ticks_left == 0 {
                cx.emit(WindowEvent::WindowClose);
            }
        });
    }
}

fn main() -> Result<(), ApplicationError> {
    let args: Vec<String> = std::env::args().collect();
    let options = Options::parse(&args);
    let theme = options.theme;

    Application::new(move |cx| {
        gui::install(cx, theme, None);
        gui::start_sync(cx);
        if let Some(seconds) = options.close_after_seconds {
            // Saturating: a huge `--seconds` (u64::MAX) must not overflow-panic in debug.
            CloseAfterTicks {
                ticks_left: seconds.saturating_mul(TICKS_PER_SECOND),
            }
            .build(cx);
        }

        let wet = bind(param(ParamMeta::continuous(
            "wet",
            "Wet",
            ValueRange::linear(0.0, 100.0).unwrap_or(ValueRange::UNIT),
            100.0,
            ValueFormat::Percent { precision: 0 },
        )));
        let cutoff = bind(param(ParamMeta::continuous(
            "cutoff",
            "Cutoff",
            ValueRange::new(20.0, 20_000.0, Scale::Logarithmic).unwrap_or(ValueRange::UNIT),
            1000.0,
            ValueFormat::Hz,
        )));
        let reduction = Steps::new([1.0, 3.0, 7.0, 10.0])
            .ok()
            .and_then(|steps| {
                ParamMeta::stepped(
                    "gr",
                    "Reduction",
                    steps,
                    3.0,
                    ValueFormat::Db { precision: 0 },
                )
                .ok()
            })
            .map(bind);
        let threshold = bind(param(ParamMeta::continuous(
            "threshold",
            "Threshold",
            ValueRange::linear(-60.0, 0.0).unwrap_or(ValueRange::UNIT),
            -18.0,
            ValueFormat::Db { precision: 1 },
        )));
        let bypass = bind(param(ParamMeta::toggle("bypass", "Bypass", false)));
        let presets = ParamMeta::choice(
            "preset",
            "Preset",
            ["Off", "Drums", "Bass", "Vocals", "Guitar", "Master", "Auto"]
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            0,
        )
        .ok()
        .map(bind);
        let modes = ParamMeta::choice(
            "mode",
            "Mode",
            ["Peak", "RMS", "Hybrid"]
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            1,
        )
        .ok()
        .map(bind);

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
                    let (wet, cutoff, reduction) = (wet.clone(), cutoff.clone(), reduction.clone());
                    move |cx| {
                        gui::row(cx, move |cx| {
                            Dial::new(cx, controller(&wet));
                            Dial::new(cx, controller(&cutoff));
                            if let Some(reduction) = &reduction {
                                Dial::new(cx, controller(reduction));
                            }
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
                        SliderTrack::new(
                            cx,
                            controller(&threshold),
                            Orientation::Vertical,
                            signals,
                        );
                    }
                });
            });
            gui::row(cx, move |cx| {
                gui::panel(cx, "Meters", |cx| {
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
                });
                gui::panel(cx, "Switches", move |cx| {
                    Toggle::bypass(cx, controller(&bypass));
                    if let Some(presets) = &presets {
                        let _ = Selector::new(cx, controller(presets));
                    }
                    if let Some(modes) = &modes {
                        let _ = Selector::new(cx, controller(modes));
                    }
                });
            });
            let panel_bindings: Vec<Rc<dyn ParamBinding>> = vec![
                bind(param(ParamMeta::continuous(
                    "ratio",
                    "Ratio",
                    ValueRange::linear(1.0, 20.0).unwrap_or(ValueRange::UNIT),
                    4.0,
                    ValueFormat::Ratio { precision: 1 },
                ))),
                bind(param(ParamMeta::toggle("auto", "Auto makeup", true))),
            ];
            // Infallible by construction (all `MemoryBinding`s); a composition root with
            // fallible bindings would log here (shared-constraints' `ui.widget`, ... fields).
            param_panel(
                cx,
                "Generated panel",
                panel_bindings,
                Rc::new(|f| {
                    eprintln!("{} {} {:?} {}", f.param_id, f.widget, f.phase, f.error);
                }),
            );
        })
        .class("ui-surface")
        .width(Percentage(100.0))
        .height(Percentage(100.0));
    })
    .title("ui-kit gallery")
    .inner_size((900, 640))
    .run()
}
