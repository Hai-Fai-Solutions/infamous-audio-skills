# Task 23 — The widget gallery app

> This is Task 23 of the ui-kit plan. Tasks run test-first, in order. Global constraints, verified Vizia facts, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are [`README.md`](README.md).

### Task 23: The widget gallery app

**Files:**
- Create: `apps/gallery/Cargo.toml`, `apps/gallery/src/main.rs`, `apps/gallery/src/options.rs`
- Modify: `Cargo.toml` (members and workspace dependencies)

**Interfaces:**
- Consumes: the whole `infamous_ui_kit` API (Tasks 4-22); `vizia` 0.4.0 with the winit backend.
- Produces: binary `infamous-gallery` (`cargo run -p infamous-gallery`):

```rust
pub struct Options { pub theme: ThemeId, pub close_after_seconds: Option<u64> }   // in apps/gallery/src/options.rs
impl Options { pub fn parse(args: &[String]) -> Self; }
// --light            start in the light theme
// --smoke-test       close the window after 2 s (CI under Xvfb)
// --seconds N        close the window after N s
```

The gallery shows every widget on `MemoryBinding`s: three dials (percent, a logarithmic frequency
dial, a **stepped** dial with the gain-reduction steps 1, 3, 7, 10 dB), two labelled sliders (one
with the margin labels "Soft" and "Hard"), a level meter and a gain-reduction meter fed by an
animated source, a bypass toggle, a seven-option preset selector (arrows) and a three-option
selector (segments), a generated `param_panel`, and a "Toggle theme" button. It is an `apps/*`
composition root and therefore may depend on `ui-kit` and `vizia`; it is **not** an example of
`ui-kit`, because a dev-dependency on `vizia` would be built even for `--no-default-features`
and break the headless guarantee (spec U17).

- [ ] **Step 1: Write the failing tests**

In the root `Cargo.toml`:

- add `"apps/gallery",` to `members` after `"apps/cli",`;
- add to `[workspace.dependencies]` (`infamous-ui-kit` is already there from Task 2):

```toml
vizia = { version = "=0.4.0", default-features = false, features = ["winit", "x11", "wayland", "accesskit"] }
```

(`winit`, `x11`, `wayland`, `accesskit` are the default features of `vizia` minus `clipboard` and
`markdown`, which would pull in `BSL-1.0` and `Unicode-DFS-2016` crates the policy does not allow.)

`apps/gallery/Cargo.toml`:

```toml
[package]
name = "infamous-gallery"
description = "Every ui-kit widget in one window, in either theme."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
infamous-ui-kit.workspace = true
vizia.workspace = true

[lints]
workspace = true
```

`apps/gallery/src/main.rs` (just enough for the tests to be found):

```rust
//! Every ui-kit widget in one window, in either theme.

mod options;

fn main() {}
```

`apps/gallery/src/options.rs` (tests only for now):

```rust
//! Command-line options of the gallery.

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Options {
        let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        Options::parse(&owned)
    }

    #[test]
    fn no_arguments_means_dark_and_no_timeout() {
        assert_eq!(
            parse(&[]),
            Options {
                theme: ThemeId::Dark,
                close_after_seconds: None
            }
        );
    }

    #[test]
    fn light_and_smoke_test_are_recognised() {
        let options = parse(&["--light", "--smoke-test"]);
        assert_eq!(options.theme, ThemeId::Light);
        assert_eq!(options.close_after_seconds, Some(2));
    }

    #[test]
    fn seconds_takes_a_number_and_ignores_garbage() {
        assert_eq!(parse(&["--seconds", "7"]).close_after_seconds, Some(7));
        assert_eq!(parse(&["--seconds", "soon"]).close_after_seconds, None);
        assert_eq!(parse(&["--bogus"]).close_after_seconds, None);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-gallery`
Expected: FAIL to compile: ``cannot find type `Options` in this scope``.

- [ ] **Step 3: Implement the options**

Replace everything above `#[cfg(test)]` in `options.rs` with:

```rust
//! Command-line options of the gallery.

use infamous_ui_kit::theme::ThemeId;

/// What the user asked for on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// The theme the window starts in.
    pub theme: ThemeId,
    /// Close the window after this many seconds (for CI); `None` runs until closed.
    pub close_after_seconds: Option<u64>,
}

impl Options {
    /// Parses `--light` and `--smoke-test` (close after 2 s) / `--seconds N`; unknown arguments are ignored.
    pub fn parse(args: &[String]) -> Self {
        let mut options = Self {
            theme: ThemeId::Dark,
            close_after_seconds: None,
        };
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--light" => options.theme = ThemeId::Light,
                "--smoke-test" => options.close_after_seconds = Some(2),
                "--seconds" => {
                    options.close_after_seconds = iter.next().and_then(|n| n.parse().ok());
                }
                _ => {}
            }
        }
        options
    }
}
```

- [ ] **Step 4: Run to verify success**

Run: `cargo test -p infamous-gallery`
Expected: PASS, 3 tests.

- [ ] **Step 5: Write the gallery**

Replace `apps/gallery/src/main.rs` with:

```rust
//! Every ui-kit widget in one window, in either theme.
//!
//! `cargo run -p infamous-gallery [-- --light] [-- --smoke-test | --seconds N]`; `--smoke-test`
//! closes the window after two seconds so CI can run it under Xvfb.

mod options;

use std::rc::Rc;
use std::time::{Duration, Instant};

use infamous_ui_kit::binding::{MemoryBinding, ParamBinding, ParamMeta};
use infamous_ui_kit::gui::{
    self, Dial, Meter, Selector, SliderLabels, ThemeEvent, Toggle, labeled_slider, param_panel,
};
use infamous_ui_kit::input::Controller;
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

fn main() -> Result<(), ApplicationError> {
    let args: Vec<String> = std::env::args().collect();
    let options = Options::parse(&args);
    let theme = options.theme;

    Application::new(move |cx| {
        gui::install(cx, theme, None);
        gui::start_sync(cx);
        if let Some(seconds) = options.close_after_seconds {
            let after = Duration::from_secs(seconds);
            let timer = cx.add_timer(after, Some(after), |cx, action| {
                if let TimerAction::Stop = action {
                    cx.emit(WindowEvent::WindowClose);
                }
            });
            cx.start_timer(timer);
        }

        let wet = bind(ParamMeta::continuous(
            "wet",
            "Wet",
            ValueRange::linear(0.0, 100.0).unwrap_or(ValueRange::UNIT),
            100.0,
            ValueFormat::Percent { precision: 0 },
        ));
        let cutoff = bind(ParamMeta::continuous(
            "cutoff",
            "Cutoff",
            ValueRange::new(20.0, 20_000.0, Scale::Logarithmic).unwrap_or(ValueRange::UNIT),
            1000.0,
            ValueFormat::Hz,
        ));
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
        let threshold = bind(ParamMeta::continuous(
            "threshold",
            "Threshold",
            ValueRange::linear(-60.0, 0.0).unwrap_or(ValueRange::UNIT),
            -18.0,
            ValueFormat::Db { precision: 1 },
        ));
        let bypass = bind(ParamMeta::toggle("bypass", "Bypass", false));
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
            Button::new(cx, |cx| Label::new(cx, "Toggle theme")).on_press(move |cx| {
                let next = if theme == ThemeId::Dark {
                    ThemeId::Light
                } else {
                    ThemeId::Dark
                };
                cx.emit(ThemeEvent::Select(next));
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
                    }
                });
            });
            gui::row(cx, move |cx| {
                gui::panel(cx, "Meters", |cx| {
                    let start = Instant::now();
                    Meter::new(cx, Rc::new(Swing { start, offset: 0.0 }), MeterKind::Level);
                    Meter::new(
                        cx,
                        Rc::new(Swing { start, offset: 1.0 }),
                        MeterKind::GainReduction,
                    );
                });
                gui::panel(cx, "Switches", move |cx| {
                    Toggle::bypass(cx, controller(&bypass));
                    if let Some(presets) = &presets {
                        Selector::new(cx, controller(presets));
                    }
                    if let Some(modes) = &modes {
                        Selector::new(cx, controller(modes));
                    }
                });
            });
            let panel_bindings: Vec<Rc<dyn ParamBinding>> = vec![
                bind(ParamMeta::continuous(
                    "ratio",
                    "Ratio",
                    ValueRange::linear(1.0, 20.0).unwrap_or(ValueRange::UNIT),
                    4.0,
                    ValueFormat::Ratio { precision: 1 },
                )),
                bind(ParamMeta::toggle("auto", "Auto makeup", true)),
            ];
            param_panel(cx, "Generated panel", panel_bindings, Rc::new(|_| {}));
        })
        .class("ui-surface")
        .width(Percentage(100.0))
        .height(Percentage(100.0));
    })
    .title("ui-kit gallery")
    .inner_size((900, 640))
    .run()
}
```

- [ ] **Step 6: Build, lint, and look at it**

```bash
cargo fmt --all
cargo clippy -p infamous-gallery --all-targets -- -D warnings
cargo run -p infamous-gallery                  # on a machine with a display
cargo run -p infamous-gallery -- --light
```

Expected: clippy clean. On a machine with a display the window opens. **Check by eye and write the
result into the commit message body**: dials show the arc and a head that turns; the stepped dial
rests only on four positions with four tick marks and shows `1 dB`, `3 dB`, `7 dB`, `10 dB`; the
sliders show title, status, margin labels and a filled track with a thumb; **one slider is built with
`Orientation::Vertical` and its fill is checked against the bottom-is-minimum input (the fill anchors
at the track's top in `gui/slider.rs` and `.ui-slider-track.vertical` ships no CSS yet — both are
deliberately unverified until this task; decide the fill direction and ship the `.vertical` rule here
or record why not)**; the meters move and the
level meter turns to the "hot" colour near the top; the bypass toggle and the selectors react to
clicks; "Toggle theme" switches the colours. Layout details that cannot be unit-tested (a thumb at the
wrong end, an arc drawn in the wrong direction, text overlapping) are fixed in `widgets.css` in this
task. Without a display, say so in the commit message and leave the visual check to Task 24's
screenshot artifact. Drag a dial with the mouse and confirm the value text follows.

- [ ] **Step 7: Gate and commit**

```bash
mise run rs-check
git add Cargo.toml apps/gallery
git commit -m "feat(gallery): add the widget gallery app for visual review in both themes"
```

**Expected output:** `rs-check` green (`arch-check` classifies `apps/gallery` as an app with a path
dependency on `ui-kit`); one commit.
