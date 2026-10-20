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
- Modify: `apps/desktop/src/lib.rs`, `apps/desktop/src/ui/mod.rs`

**Interfaces:**
- Consumes: `AppModel.transport` (Task 26), `Command::{Play,Pause,Seek,SetLoop}`, ui-kit `ParamBinding`,
  `ParamMeta`, `ValueRange`, `ValueFormat`, `Normalized`, `BindingError`, `Controller`, `labeled_slider`, `Toggle`.
- Produces (`infamous_desktop::transport`):
  - `format_time(frames: FrameCount, rate: SampleRate) -> String` — `m:ss.mmm` (`0:00.000`, `12:03.250`); rate 0 gives `0:00.000`.
  - `fraction_to_frames(fraction: f32, length: FrameCount) -> FrameCount` and `frames_to_fraction(position: FrameCount, length: FrameCount) -> f32` (both clamp; length 0 → 0).
  - `loop_commands`: `toggle_loop(model: &AppModel) -> Command` (off → whole project `[0, length)`; on → `SetLoop(None)`; length 0 → `SetLoop(None)`).
  - `SeekBinding::new(send: Rc<dyn Fn(Command) -> bool>, read: Rc<dyn Fn() -> (FrameCount, FrameCount)>) -> Self` implementing
    `ParamBinding` with meta id `"position"`, name `"Position"`, `ValueRange::linear(0.0, 1.0)`; `normalized()` = position/length;
    `begin_gesture`/`end_gesture` do nothing and return `Ok`; `set_normalized(v)` sends `Command::Seek(fraction_to_frames(v, length))` and maps a refused command to `BindingError::Rejected`.
  - `transport_label(model: &AppModel) -> String` — `"<pos> / <length>"`.

- [ ] **Step 1: Write the failing tests**

`transport.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::Event;
    use infamous_domain::{CacheKey, Channels, PreparedStem, Project, ProjectName, StemSource};
    use infamous_units::SampleRate;
    use std::cell::RefCell;
    use std::path::PathBuf;

    const RATE: SampleRate = SampleRate(48_000);

    #[test]
    fn time_is_minutes_seconds_milliseconds() {
        assert_eq!(format_time(FrameCount(0), RATE), "0:00.000");
        assert_eq!(format_time(FrameCount(48_000 * 723 + 12_000), RATE), "12:03.250");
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
        p.set_prepared(s, PreparedStem { key: CacheKey("k".into()), channels: Channels::Stereo, frames: FrameCount(frames) }).unwrap();
        let mut m = AppModel::new(Default::default());
        m.apply(&Event::ProjectOpened { project: Box::new(p), path: PathBuf::from("/m"), read_only: false });
        m
    }

    #[test]
    fn the_loop_toggle_covers_the_whole_project_or_clears() {
        let mut m = model_with_length(96_000);
        match toggle_loop(&m) {
            Command::SetLoop(Some(r)) => assert_eq!((r.start(), r.end()), (FrameCount(0), FrameCount(96_000))),
            other => panic!("unexpected {other:?}"),
        }
        m.apply(&Event::LoopChanged(Some(infamous_domain::LoopRegion::new(FrameCount(0), FrameCount(10)).unwrap())));
        assert_eq!(toggle_loop(&m), Command::SetLoop(None));
        assert_eq!(toggle_loop(&AppModel::new(Default::default())), Command::SetLoop(None), "nothing to loop yet");
    }

    #[test]
    fn the_label_shows_position_and_length() {
        let mut m = model_with_length(48_000 * 65);
        m.apply(&Event::Sought(FrameCount(48_000 * 5)));
        assert_eq!(transport_label(&m), "0:05.000 / 1:05.000");
    }

    fn binding(sent: Rc<RefCell<Vec<Command>>>, ok: bool) -> SeekBinding {
        SeekBinding::new(
            Rc::new(move |c| { sent.borrow_mut().push(c); ok }),
            Rc::new(|| (FrameCount(250), FrameCount(1_000))),
        )
    }

    #[test]
    fn the_seek_binding_reads_the_playhead_and_sends_seek_commands() {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let b = binding(sent.clone(), true);
        assert_eq!(b.normalized().get(), 0.25);
        b.begin_gesture().unwrap();
        b.set_normalized(Normalized::new(0.8)).unwrap();
        b.end_gesture().unwrap();
        assert_eq!(*sent.borrow(), vec![Command::Seek(FrameCount(800))], "a seek is not a gesture and not an edit");
        assert_eq!(b.meta().id, "position");
    }

    #[test]
    fn a_refused_seek_is_reported_as_rejected() {
        let b = binding(Rc::default(), false);
        assert!(matches!(b.set_normalized(Normalized::new(0.5)), Err(BindingError::Rejected(_))));
    }
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features transport` (FAIL: compile).

- [ ] **Step 3: Implement**

```rust
//! Transport logic: time text, seek mapping and the seek binding.

use std::rc::Rc;

use infamous_application::Command;
use infamous_domain::LoopRegion;
use infamous_ui_kit::binding::{BindingError, ParamBinding, ParamMeta};
use infamous_ui_kit::value::{Normalized, ValueFormat, ValueRange};
use infamous_units::{FrameCount, SampleRate};

use crate::model::AppModel;

/// `m:ss.mmm`.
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
    let f = if fraction.is_finite() { f64::from(fraction).clamp(0.0, 1.0) } else { 0.0 };
    FrameCount((f * length.0 as f64).round() as u64)
}

/// `position` as a fraction of `length`.
pub fn frames_to_fraction(position: FrameCount, length: FrameCount) -> f32 {
    if length.0 == 0 { 0.0 } else { (position.0 as f64 / length.0 as f64).clamp(0.0, 1.0) as f32 }
}

/// Loop the whole project, or clear the loop when one is set (or there is nothing to loop).
pub fn toggle_loop(model: &AppModel) -> Command {
    if model.transport.loop_region.is_some() {
        return Command::SetLoop(None);
    }
    match LoopRegion::new(FrameCount(0), model.transport.length) {
        Ok(region) => Command::SetLoop(Some(region)),
        Err(_) => Command::SetLoop(None),
    }
}

/// `"<position> / <length>"`.
pub fn transport_label(model: &AppModel) -> String {
    let t = &model.transport;
    format!("{} / {}", format_time(t.position, t.sample_rate), format_time(t.length, t.sample_rate))
}

/// The seek slider's parameter: reads the playhead, sends `Seek`.
pub struct SeekBinding {
    meta: ParamMeta,
    send: Rc<dyn Fn(Command) -> bool>,
    read: Rc<dyn Fn() -> (FrameCount, FrameCount)>,
}

impl SeekBinding {
    /// A binding over a command sender and a `(position, length)` reader.
    pub fn new(send: Rc<dyn Fn(Command) -> bool>, read: Rc<dyn Fn() -> (FrameCount, FrameCount)>) -> Self {
        let range = ValueRange::linear(0.0, 1.0).unwrap_or(ValueRange::UNIT);
        let meta = ParamMeta::continuous("position", "Position", range, 0.0, ValueFormat::Percent { precision: 0 });
        Self { meta, send, read }
    }
}

impl ParamBinding for SeekBinding {
    fn meta(&self) -> &ParamMeta { &self.meta }
    fn normalized(&self) -> Normalized {
        let (position, length) = (self.read)();
        Normalized::new(frames_to_fraction(position, length))
    }
    fn begin_gesture(&self) -> Result<(), BindingError> { Ok(()) }
    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        let (_, length) = (self.read)();
        if (self.send)(Command::Seek(fraction_to_frames(value.get(), length))) {
            Ok(())
        } else {
            Err(BindingError::Rejected("the engine refused to seek".into()))
        }
    }
    fn end_gesture(&self) -> Result<(), BindingError> { Ok(()) }
}
```

(`ValueRange::UNIT` is the constant range `0..=1` on a linear scale
(`crates/ui-kit/src/value/range.rs:43`); `ValueFormat::Percent` is a **struct variant**, so it needs
its precision: `ValueFormat::Percent { precision: 0 }` (`crates/ui-kit/src/value/format.rs:27`) — both
are recorded in `api-inventory.md`.) Run: `cargo test -p infamous-desktop --no-default-features
transport` — Expected: 6 passed.

- [ ] **Step 4: The transport view (gui)**

`ui/transport.rs`, in the gallery's style: inside the transport `gui::panel`, a `gui::row` with
`Button::new(cx, |cx| Label::new(cx, "⏮"))` (`on_press` → `ui.send(Command::Seek(FrameCount(0)))`), a
play/pause button whose label follows `model.transport.playing` (`Binding::new(cx, playing_signal, …)`),
the position label bound to `transport_label`, `labeled_slider(cx, Controller::new(Rc::new(SeekBinding::new(
send, read))), SliderLabels::default())` for seeking, and `Toggle::new(cx, Controller::new(loop_binding))` for the loop,
where `loop_binding` is a small `ParamBinding` (id `loop`, `ParamMeta::toggle`) whose `set_normalized`
sends `toggle_loop(model)`; its `normalized()` reads `model.transport.loop_region.is_some()`.
The sliders and the toggle follow the model through ui-kit's own `SyncTick` pull (`normalized()`), so no
extra signals are needed. The label signal is updated by the timer of Task 28 after each tick. Add the
classes `transport`, `transport-time` to `shell.css` using tokens only.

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
