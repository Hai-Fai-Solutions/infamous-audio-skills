# Task 29 — Transport bar: play, position, seek, loop

> Task 29 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) and
> `api-inventory.md` first.
>
> **Depends on:** Task 28 · **Can run in parallel with:** 30, 32, 35 · **Shared files (append conflicts possible):** desktop hot spots (lib.rs, ui/mod.rs, ui/state.rs, ui/toolbar.rs, shortcuts.rs, assets/shell.css)

The transport region: play/pause and stop-to-start buttons, the position text, a seek slider and a loop
toggle. Logic (headless, tested): time formatting, the mapping between seek-slider position and
frames, the `SeekBinding` that plugs the transport into ui-kit's `ParamBinding`, and the loop commands.
Seek and play are **not** edits (no undo, no gesture); the loop region *is* an edit (Task 7), so it
goes through `Command::SetLoop`.

**Files:**
- Create: `apps/desktop/src/transport.rs` (headless), `apps/desktop/src/ui/transport.rs` (gui)
- Modify: `apps/desktop/src/lib.rs`, `apps/desktop/src/ui/mod.rs`, `apps/desktop/src/ui/state.rs`,
  `apps/desktop/src/shortcuts.rs`, `apps/desktop/assets/shell.css`

**Interfaces:**
- Consumes: `AppModel.transport` (Task 26), `Command::{Play,Pause,Seek,SetLoop}`, ui-kit `ParamBinding`,
  `ParamMeta`, `ValueRange`, `ValueFormat`, `Normalized`, `BindingError`, `Controller`, `labeled_slider`, `Toggle`.
- Produces (`infamous_desktop::transport`):
  - `format_time(frames: FrameCount, rate: SampleRate) -> String` — `m:ss.mmm` (`0:00.000`, `12:03.250`); rate 0 gives `0:00.000`.
  - `fraction_to_frames(fraction: f32, length: FrameCount) -> FrameCount` and `frames_to_fraction(position: FrameCount, length: FrameCount) -> f32` (both clamp; length 0 → 0).
  - `loop_commands`: `toggle_loop(model: &AppModel) -> Command` (off → whole project `[0, length)`; on → `SetLoop(None)`; length 0 → `SetLoop(None)`)
    and `loop_command(on: bool, length: FrameCount) -> Command` (the same, from the wanted state).
  - `SeekBinding::new(send: Rc<dyn Fn(Command) -> bool>, read: Rc<dyn Fn() -> (FrameCount, FrameCount)>) -> Result<Self, MetaError>`
    implementing `ParamBinding` with meta id `"position"`, name `"Position"`, `ValueRange::linear(0.0, 100.0)`;
    `normalized()` = position/length; `begin_gesture`/`end_gesture` do nothing and return `Ok`;
    `set_normalized(v)` sends `Command::Seek(fraction_to_frames(v, length))` and maps a refused command to
    `BindingError::Rejected`.
  - `LoopBinding::new(send: Rc<dyn Fn(Command) -> bool>, read: Rc<dyn Fn() -> (bool, FrameCount)>) -> Result<Self, MetaError>`
    implementing `ParamBinding` with meta id `"loop"`, name `"Loop"`, `ParamMeta::toggle`; `normalized()` =
    "is a loop set"; `set_normalized(v)` sends the loop command for the wanted state.
  - `transport_label(model: &AppModel) -> String` — `"<pos> / <length>"`.

- [ ] **Step 1: Write the failing tests**

`transport.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::Event;
    use infamous_domain::{CacheKey, Channels, PreparedStem, Project, ProjectName, StemSource};
    use std::cell::RefCell;
    use std::path::PathBuf;

    const RATE: SampleRate = SampleRate(48_000);

    #[test]
    fn time_is_minutes_seconds_milliseconds() {
        assert_eq!(format_time(FrameCount(0), RATE), "0:00.000");
        assert_eq!(
            format_time(FrameCount(48_000 * 723 + 12_000), RATE),
            "12:03.250"
        );
        assert_eq!(format_time(FrameCount(47_999), RATE), "0:00.999");
        assert_eq!(format_time(FrameCount(10), SampleRate(0)), "0:00.000");
    }

    #[test]
    fn fractions_and_frames_convert_both_ways_and_clamp() {
        let len = FrameCount(1_000);
        assert_eq!(fraction_to_frames(0.5, len), FrameCount(500));
        assert_eq!(fraction_to_frames(2.0, len), len);
        assert_eq!(fraction_to_frames(-1.0, len), FrameCount(0));
        assert_eq!(fraction_to_frames(f32::NAN, len), FrameCount(0));
        assert_eq!(frames_to_fraction(FrameCount(250), len), 0.25);
        assert_eq!(frames_to_fraction(FrameCount(5_000), len), 1.0);
        assert_eq!(frames_to_fraction(FrameCount(10), FrameCount(0)), 0.0);
    }

    fn model_with_length(frames: u64) -> AppModel {
        let mut p = Project::new(ProjectName::new("S").unwrap(), RATE);
        let s = p.add_stem("a".into(), StemSource::default()).unwrap();
        p.set_prepared(
            s,
            PreparedStem {
                key: CacheKey("k".into()),
                channels: Channels::Stereo,
                frames: FrameCount(frames),
            },
        )
        .unwrap();
        let mut m = AppModel::new(Default::default());
        m.apply(&Event::ProjectOpened {
            project: Box::new(p),
            path: PathBuf::from("/m"),
            read_only: false,
        });
        m
    }

    #[test]
    fn the_loop_toggle_covers_the_whole_project_or_clears() {
        let mut m = model_with_length(96_000);
        match toggle_loop(&m) {
            Command::SetLoop(Some(r)) => {
                assert_eq!((r.start(), r.end()), (FrameCount(0), FrameCount(96_000)))
            }
            other => panic!("unexpected {other:?}"),
        }
        m.apply(&Event::LoopChanged(Some(
            infamous_domain::LoopRegion::new(FrameCount(0), FrameCount(10)).unwrap(),
        )));
        assert_eq!(toggle_loop(&m), Command::SetLoop(None));
        assert_eq!(
            toggle_loop(&AppModel::new(Default::default())),
            Command::SetLoop(None),
            "nothing to loop yet"
        );
    }

    #[test]
    fn the_label_shows_position_and_length() {
        let mut m = model_with_length(48_000 * 65);
        m.apply(&Event::Sought(FrameCount(48_000 * 5)));
        assert_eq!(transport_label(&m), "0:05.000 / 1:05.000");
    }

    fn binding(sent: Rc<RefCell<Vec<Command>>>, ok: bool) -> SeekBinding {
        SeekBinding::new(
            Rc::new(move |c| {
                sent.borrow_mut().push(c);
                ok
            }),
            Rc::new(|| (FrameCount(250), FrameCount(1_000))),
        )
        .unwrap()
    }

    #[test]
    fn the_seek_binding_reads_the_playhead_and_sends_seek_commands() {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let b = binding(sent.clone(), true);
        assert_eq!(b.normalized().get(), 0.25);
        b.begin_gesture().unwrap();
        b.set_normalized(Normalized::new(0.8)).unwrap();
        b.end_gesture().unwrap();
        assert_eq!(
            *sent.borrow(),
            vec![Command::Seek(FrameCount(800))],
            "a seek is not a gesture and not an edit"
        );
        assert_eq!(b.meta().id(), "position");
    }

    #[test]
    fn a_refused_seek_is_reported_as_rejected() {
        let b = binding(Rc::default(), false);
        assert!(matches!(
            b.set_normalized(Normalized::new(0.5)),
            Err(BindingError::Rejected(_))
        ));
    }

    #[test]
    fn the_seek_binding_keeps_the_written_value_until_the_host_moves() {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let host = Rc::new(Cell::new(FrameCount(250)));
        let b = SeekBinding::new(
            Rc::new(move |c| {
                sent.borrow_mut().push(c);
                true
            }),
            Rc::new({
                let host = Rc::clone(&host);
                move || (host.get(), FrameCount(1_000))
            }),
        )
        .unwrap();
        b.set_normalized(Normalized::new(0.8)).unwrap();
        assert_eq!(
            b.normalized().get(),
            0.8,
            "the written value is reported without waiting for a round trip"
        );
        host.set(FrameCount(400));
        assert_eq!(
            b.normalized().get(),
            0.4,
            "once the host moved, the host's own value is reported"
        );
    }

    #[test]
    fn the_seek_binding_satisfies_the_ui_kit_contract() {
        let b = binding(Rc::default(), true);
        infamous_ui_kit::binding::conformance::check(&b).unwrap();
    }

    #[test]
    fn the_loop_binding_reads_the_state_and_sends_the_loop_command() {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let recorder = Rc::clone(&sent);
        let host = Rc::new(Cell::new((false, FrameCount(1_000))));
        let b = LoopBinding::new(
            Rc::new(move |c| {
                recorder.borrow_mut().push(c);
                true
            }),
            Rc::new({
                let host = Rc::clone(&host);
                move || host.get()
            }),
        )
        .unwrap();
        assert_eq!(b.normalized().get(), 0.0);
        assert_eq!(b.meta().id(), "loop");
        b.set_normalized(Normalized::new(1.0)).unwrap();
        match sent.borrow().first() {
            Some(Command::SetLoop(Some(region))) => {
                assert_eq!((region.start(), region.end()), (FrameCount(0), FrameCount(1_000)))
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            b.normalized().get(),
            1.0,
            "the written value is reported without waiting for a round trip"
        );
        host.set((true, FrameCount(1_000)));
        assert_eq!(b.normalized().get(), 1.0);
    }

    #[test]
    fn the_loop_binding_satisfies_the_ui_kit_contract() {
        let host = Rc::new(Cell::new((false, FrameCount(1_000))));
        let b = LoopBinding::new(
            Rc::new(|_| true),
            Rc::new({
                let host = Rc::clone(&host);
                move || host.get()
            }),
        )
        .unwrap();
        infamous_ui_kit::binding::conformance::check(&b).unwrap();
    }

    #[test]
    fn a_seek_without_a_project_is_refused() {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let recorder = Rc::clone(&sent);
        let b = SeekBinding::new(
            Rc::new(move |c| {
                recorder.borrow_mut().push(c);
                true
            }),
            Rc::new(|| (FrameCount(0), FrameCount(0))),
        )
        .unwrap();
        assert!(matches!(
            b.set_normalized(Normalized::new(0.5)),
            Err(BindingError::Rejected(_))
        ));
        assert!(sent.borrow().is_empty(), "nothing is sent to the engine");
        assert_eq!(b.normalized().get(), 0.0);
    }
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features transport` (FAIL: compile).

- [ ] **Step 3: Implement**

```rust
//! Transport logic: the time text, the mapping between the slider and the frames, the
//! loop commands and the two bindings the transport's widgets drive.
//!
//! Everything in this module is plain Rust: the window (in `ui/transport.rs`) only wires
//! these pieces to Vizia, and every rule below is tested headless.

use std::cell::Cell;
use std::rc::Rc;

use infamous_application::Command;
use infamous_domain::LoopRegion;
use infamous_ui_kit::binding::{BindingError, MetaError, ParamBinding, ParamMeta};
use infamous_ui_kit::value::{Normalized, ValueFormat, ValueRange};
use infamous_units::{FrameCount, SampleRate};

use crate::model::AppModel;

/// `m:ss.mmm`.
///
/// A rate of zero is no rate at all: it shows `0:00.000` rather than dividing by zero.
pub fn format_time(frames: FrameCount, rate: SampleRate) -> String {
    if rate.0 == 0 {
        return "0:00.000".into();
    }
    let total_ms = frames.0.saturating_mul(1_000) / u64::from(rate.0);
    let (minutes, rest) = (total_ms / 60_000, total_ms % 60_000);
    format!("{minutes}:{:02}.{:03}", rest / 1_000, rest % 1_000)
}

/// The frame at `fraction` (0…1) of `length`; out-of-range and NaN clamp.
pub fn fraction_to_frames(fraction: f32, length: FrameCount) -> FrameCount {
    let f = if fraction.is_finite() {
        f64::from(fraction).clamp(0.0, 1.0)
    } else {
        0.0
    };
    FrameCount((f * length.0 as f64).round() as u64)
}

/// `position` as a fraction of `length`.
pub fn frames_to_fraction(position: FrameCount, length: FrameCount) -> f32 {
    if length.0 == 0 {
        0.0
    } else {
        (position.0 as f64 / length.0 as f64).clamp(0.0, 1.0) as f32
    }
}

/// The loop command for the wanted state: on loops the whole project, off clears it.
///
/// A project that is empty has nothing to loop, so "on" clears the loop instead.
pub fn loop_command(on: bool, length: FrameCount) -> Command {
    if !on {
        return Command::SetLoop(None);
    }
    match LoopRegion::new(FrameCount(0), length) {
        Ok(region) => Command::SetLoop(Some(region)),
        Err(_) => Command::SetLoop(None),
    }
}

/// Loop the whole project, or clear the loop when one is set (or there is nothing to loop).
pub fn toggle_loop(model: &AppModel) -> Command {
    if model.transport.loop_region.is_some() {
        return Command::SetLoop(None);
    }
    loop_command(true, model.transport.length)
}

/// `"<position> / <length>"`.
pub fn transport_label(model: &AppModel) -> String {
    let t = &model.transport;
    format!(
        "{} / {}",
        format_time(t.position, t.sample_rate),
        format_time(t.length, t.sample_rate)
    )
}

/// The metadata of the position parameter.
///
/// The id, the name, the range and the default are constants, so the constructor
/// cannot refuse them; the `Result` only says so out loud.
///
/// The range is 0…100 because the format is a percentage: `ValueFormat::Percent`
/// expects a plain value in 0…100. The binding itself works in the normalised space
/// (0…1), so the range only decides what the slider shows.
fn position_meta() -> Result<ParamMeta, MetaError> {
    let range = ValueRange::linear(0.0, 100.0).unwrap_or(ValueRange::UNIT);
    ParamMeta::continuous(
        "position",
        "Position",
        range,
        0.0,
        ValueFormat::Percent { precision: 0 },
    )
}

/// The metadata of the loop parameter.
fn loop_meta() -> Result<ParamMeta, MetaError> {
    ParamMeta::toggle("loop", "Loop", false)
}

/// The seek slider's parameter: reads the playhead, sends `Seek`.
///
/// A seek is neither a gesture nor an edit: the transport does not open one and the
/// history does not record one. The binding is read-your-writes: after a seek it
/// reports the value that was written until the host's own position moves, so the
/// slider does not jump back while the engine catches up.
pub struct SeekBinding {
    /// What the widget needs to know about the parameter.
    meta: ParamMeta,
    /// Sends a command; `false` means the application refused it.
    send: Rc<dyn Fn(Command) -> bool>,
    /// The current `(position, length)`.
    read: Rc<dyn Fn() -> (FrameCount, FrameCount)>,
    /// The value written last and the host value it was written against.
    optimistic: Cell<Option<(f32, f32)>>,
}

impl SeekBinding {
    /// A binding over a command sender and a `(position, length)` reader.
    pub fn new(
        send: Rc<dyn Fn(Command) -> bool>,
        read: Rc<dyn Fn() -> (FrameCount, FrameCount)>,
    ) -> Result<Self, MetaError> {
        Ok(Self {
            meta: position_meta()?,
            send,
            read,
            optimistic: Cell::new(None),
        })
    }
}

impl ParamBinding for SeekBinding {
    fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    fn normalized(&self) -> Normalized {
        let (position, length) = (self.read)();
        let host = frames_to_fraction(position, length);
        match self.optimistic.get() {
            // The host has not moved since the write: the written value is the
            // truth until it does.
            Some((written, seen)) if seen == host => Normalized::new(written),
            _ => Normalized::new(host),
        }
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        let (position, length) = (self.read)();
        if length.0 == 0 {
            // There is nothing to seek in.
            return Err(BindingError::Rejected(
                "there is nothing to seek in".to_owned(),
            ));
        }
        let host = frames_to_fraction(position, length);
        let frames = fraction_to_frames(value.get(), length);
        if (self.send)(Command::Seek(frames)) {
            self.optimistic.set(Some((value.get(), host)));
            Ok(())
        } else {
            Err(BindingError::Rejected(
                "the engine refused to seek".to_owned(),
            ))
        }
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }
}

/// The loop toggle's parameter: reads the loop state, sends the loop command.
///
/// The loop region is an edit (it belongs to the project), so it goes through
/// `Command::SetLoop` and the history records it. Like the seek, the binding is
/// read-your-writes: it reports the state that was written until the host's own
/// state moves.
pub struct LoopBinding {
    /// What the widget needs to know about the parameter.
    meta: ParamMeta,
    /// Sends a command; `false` means the application refused it.
    send: Rc<dyn Fn(Command) -> bool>,
    /// The current `(is looping, length)`.
    read: Rc<dyn Fn() -> (bool, FrameCount)>,
    /// The value written last and the host state it was written against.
    optimistic: Cell<Option<(f32, bool)>>,
}

impl LoopBinding {
    /// A binding over a command sender and a `(is looping, length)` reader.
    pub fn new(
        send: Rc<dyn Fn(Command) -> bool>,
        read: Rc<dyn Fn() -> (bool, FrameCount)>,
    ) -> Result<Self, MetaError> {
        Ok(Self {
            meta: loop_meta()?,
            send,
            read,
            optimistic: Cell::new(None),
        })
    }
}

impl ParamBinding for LoopBinding {
    fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    fn normalized(&self) -> Normalized {
        let (on, _length) = (self.read)();
        match self.optimistic.get() {
            // The host has not moved since the write: the written value is the
            // truth until it does.
            Some((written, seen)) if seen == on => Normalized::new(written),
            _ => Normalized::new(if on { 1.0 } else { 0.0 }),
        }
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        let wanted = value.get() >= 0.5;
        let (on, length) = (self.read)();
        let command = loop_command(wanted, length);
        if (self.send)(command) {
            self.optimistic.set(Some((value.get(), on)));
            Ok(())
        } else {
            Err(BindingError::Rejected(
                "the engine refused the loop".to_owned(),
            ))
        }
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        Ok(())
    }
}
```

(`ValueRange::UNIT` is the constant range `0..=1` on a linear scale
(`crates/ui-kit/src/value/range.rs:43`); `ValueFormat::Percent` is a **struct variant**, so it needs
its precision: `ValueFormat::Percent { precision: 0 }` (`crates/ui-kit/src/value/format.rs:27`) — both
are recorded in `api-inventory.md`.) Run: `cargo test -p infamous-desktop --no-default-features
transport` — Expected: 11 passed (the six above plus the five the ui-kit's read-your-writes
contract and the loop binding add).

- [ ] **Step 4: The transport view (gui)**

`ui/transport.rs`, in the gallery's style: inside the transport `gui::panel`, a `gui::row` with
a button that goes back to the start (`◀◀`, sending `Command::Seek(FrameCount(0))`), a play/pause
button whose label follows `model.transport.playing` (a `Signal<bool>` the heartbeat writes), the
position label bound to `transport_label` (a `Signal<String>` the heartbeat writes),
`labeled_slider(cx, Controller::new(Rc::new(SeekBinding::new(send, read))), SliderLabels::default())`
for seeking, and `Toggle::new(cx, Controller::new(loop_binding))` for the loop, where `loop_binding`
is the `LoopBinding` of the headless module; its `set_normalized` sends the loop command and its
`normalized()` reads `model.transport.loop_region.is_some()`.

The buttons do **not** capture the app: Vizia's `on_press` takes `Fn(&mut EventContext) + Send + Sync`,
so they send `ShellEvent::Action(UiAction)` to the window, and the root model carries it out —
exactly as the toolbar's buttons do. The play/pause button therefore sends the new
`UiAction::TogglePlay`, and `shortcuts::toggle_play(model)` (headless, tested) decides between
`Command::Play` and `Command::Pause`, exactly as the space bar's shortcut does.

The sliders and the toggle follow the model through ui-kit's own `SyncTick` pull (`normalized()`), so
no extra signals are needed; the two signals the heartbeat writes are the position text and the
playing state (plus `has_project`, which makes the transport idle without a project). The classes
`transport`, `transport-button`, `transport-time`, `transport-seek` and `transport-idle` go into
`shell.css` using tokens only.

- [ ] **Step 5: Smoke and visual check**

Re-run the Task 28 smoke command (exit 0). By hand with `--fake-audio`: create a project is not possible
yet (Task 33), so check the controls render, are disabled-looking at `0:00.000 / 0:00.000`, and Space
toggles the play button label.

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): transport bar with seek binding, time display and loop toggle"
```

## Deviations from the plan (Task 29, 2026-10-20)

- **`ParamMeta` has private fields** (`api-inventory.md`): the test reads `b.meta().id()`, not
  `b.meta().id`.
- **`ParamMeta::continuous`/`toggle` return `Result<_, MetaError>`**, and the workspace denies
  `unwrap`/`expect`/`panic` outside tests, so `SeekBinding::new` and `LoopBinding::new` return
  `Result<Self, MetaError>` instead of `Self`. The window logs the error and leaves the control out
  when a parameter cannot be described (it cannot happen: the ids, the names and the ranges are
  constants).
- **The ui-kit's `ParamBinding` contract is read-your-writes** (the plan's snippet predates it): both
  bindings keep an optimistic copy of the written value and report it until the host's own value
  moves. `binding::conformance::check` verifies it in the bindings' own tests.
- **The seek slider's range is `0…100`, not `0…1`**: `ValueFormat::Percent` expects a plain value in
  `0…100` (`crates/ui-kit/src/value/format.rs`), so the slider shows `0 % … 100 %`. The binding
  itself still works in the normalised space (`0…1`).
- **The plan's `SeekBinding` had no `LoopBinding`**; the loop toggle needs one, so it lives in the
  headless module too (`LoopBinding`), next to the loop commands.
- **The plan's "each button … `.on_press(…)` sending the same `UiAction`s"** cannot capture the `Ui`
  (Vizia's `on_press` takes `Fn(&mut EventContext) + Send + Sync`), so the buttons send
  `ShellEvent::Action(UiAction)` to the window, like the toolbar's buttons. `UiAction::TogglePlay` is
  new.
- **The transport region is wider than the mixer and the rack** (`width: 2s` in `shell.css`), because
  a bar of controls does not fit in a third of the window; the seek slider is narrower than the
  ui-kit's own (`transport-seek`, 160 px) so that the whole bar fits.
