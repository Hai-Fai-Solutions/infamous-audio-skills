# Task 30 — Mixer: strips with fader, pan, mute, solo and meters

> Task 30 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) and
> `api-inventory.md` first.
>
> **Depends on:** Task 28 · **Can run in parallel with:** 29, 32, 35 · **Shared files (append conflicts possible):** desktop hot spots (lib.rs, ui/mod.rs, ui/state.rs, ui/toolbar.rs, shortcuts.rs, assets/shell.css)

One strip per stem and a master strip. Every control is a ui-kit widget driven by a `ParamBinding`
whose three methods translate to commands: `begin_gesture` → `BeginGesture`, `set_normalized` → the
stem command (`SetGain`, `SetPan`, `SetTrim`, `Mute`, `Solo`), `end_gesture` → `EndGesture`. So one drag
is one undo step (Task 7) and the UI never touches a port. The bindings are headless and tested with a
fake `SessionIo`; the strip layout is a thin view.

Mapping (plain values are what the user sees):

| Control | Binding id | Range | Default | Format | Command |
|---|---|---|---|---|---|
| Fader | `fader` | −60 … +12 dB, linear | 0 | `Db { 1 }` | `SetGain { stem, fader: Db(v) }` |
| Trim | `trim` | −24 … +24 dB, linear | 0 | `Db { 1 }` | `SetTrim { stem, trim: Db(v) }` |
| Pan | `pan` | −1 … +1, linear | 0 | `Number { 2, "" }` | `SetPan { stem, pan: v }` |
| Mute | `mute` | toggle | off | – | `Mute { stem, muted }` |
| Solo | `solo` | toggle | off | – | `Solo { stem, solo }` |
| Limiter (master) | `limiter` | toggle | on | – | `SetSafetyLimiter(on)` |

A stem that is not `ready` (still being prepared) shows its name and "Preparing…" and no controls.

**Files:**
- Create: `apps/desktop/src/bindings.rs` (headless), `apps/desktop/src/ui/mixer.rs` (gui)
- Modify: `apps/desktop/src/lib.rs`, `apps/desktop/src/ui/{mod.rs,state.rs}`, `apps/desktop/assets/shell.css`

**Interfaces:**
- Consumes: `AppModel`, `StemView` (Task 26), `Command` (Tasks 6, 7), ui-kit `ParamBinding`, `ParamMeta`,
  `ValueRange`, `ValueFormat`, `Normalized`, `BindingError`, `MeterSource`, `MeterReading`, `Controller`, `Dial`/`labeled_slider`, `Toggle`, `Meter`.
- Produces (`infamous_desktop::bindings`):
  - `trait SessionIo { fn send(&self, command: Command) -> bool; fn mix_of(&self, stem: StemId) -> Option<StemMix>; fn peak_of(&self, stem: StemId) -> Peak; fn master_peak(&self) -> Peak; fn limiter_on(&self) -> bool; }`
    (implemented by `Ui` in the gui feature and by `FakeIo` in tests).
  - `MixParam::{Trim, Fader, Pan, Mute, Solo}`; `StemMixBinding::new(stem: StemId, param: MixParam, io: Rc<dyn SessionIo>) -> Self` (`ParamBinding`);
    `LimiterBinding::new(io: Rc<dyn SessionIo>) -> Self` (`ParamBinding`).
  - `StemMeterSource::new(stem: StemId, io: Rc<dyn SessionIo>)`, `MasterMeterSource::new(io)` (`MeterSource`; `peak_db` = `Peak::to_db().0`).
  - `StripKey { pub id: StemId, pub name: String, pub ready: bool }` and `strip_keys(model: &AppModel) -> Vec<StripKey>`
    (the list the mixer rebuilds from only when it changes).

- [ ] **Step 1: Write the failing tests**

`bindings.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::Event;
    use infamous_domain::{Project, ProjectName, StemSource};
    use infamous_units::{Db, SampleRate};
    use std::cell::RefCell;

    struct FakeIo {
        sent: RefCell<Vec<Command>>,
        accept: RefCell<bool>,
        mix: RefCell<StemMix>,
        peak: RefCell<Peak>,
    }

    impl FakeIo {
        fn new() -> Rc<Self> {
            Rc::new(Self { sent: RefCell::default(), accept: RefCell::new(true), mix: RefCell::new(StemMix::default()), peak: RefCell::default() })
        }
        fn sent(&self) -> Vec<Command> { self.sent.borrow().clone() }
    }

    impl SessionIo for FakeIo {
        fn send(&self, command: Command) -> bool { self.sent.borrow_mut().push(command); *self.accept.borrow() }
        fn mix_of(&self, stem: StemId) -> Option<StemMix> { (stem == StemId(1)).then(|| *self.mix.borrow()) }
        fn peak_of(&self, _: StemId) -> Peak { *self.peak.borrow() }
        fn master_peak(&self) -> Peak { *self.peak.borrow() }
        fn limiter_on(&self) -> bool { true }
    }

    fn binding(io: &Rc<FakeIo>, param: MixParam) -> StemMixBinding {
        StemMixBinding::new(StemId(1), param, io.clone())
    }

    #[test]
    fn the_fader_maps_minus_sixty_to_twelve_db_onto_the_unit_range() {
        let io = FakeIo::new();
        let b = binding(&io, MixParam::Fader);
        b.set_normalized(Normalized::new(0.0)).unwrap();
        b.set_normalized(Normalized::new(1.0)).unwrap();
        b.set_normalized(Normalized::new(60.0 / 72.0)).unwrap();
        let sent = io.sent();
        assert_eq!(sent[0], Command::SetGain { stem: StemId(1), fader: Db(-60.0) });
        assert_eq!(sent[1], Command::SetGain { stem: StemId(1), fader: Db(12.0) });
        match &sent[2] {
            Command::SetGain { fader, .. } => assert!(fader.0.abs() < 1e-3, "{fader:?}"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn trim_and_pan_send_their_own_commands() {
        let io = FakeIo::new();
        binding(&io, MixParam::Trim).set_normalized(Normalized::new(0.5)).unwrap();
        binding(&io, MixParam::Pan).set_normalized(Normalized::new(0.0)).unwrap();
        binding(&io, MixParam::Pan).set_normalized(Normalized::new(1.0)).unwrap();
        assert_eq!(io.sent(), vec![
            Command::SetTrim { stem: StemId(1), trim: Db(0.0) },
            Command::SetPan { stem: StemId(1), pan: -1.0 },
            Command::SetPan { stem: StemId(1), pan: 1.0 },
        ]);
    }

    #[test]
    fn mute_and_solo_are_toggles_around_one_half() {
        let io = FakeIo::new();
        binding(&io, MixParam::Mute).set_normalized(Normalized::new(1.0)).unwrap();
        binding(&io, MixParam::Mute).set_normalized(Normalized::new(0.0)).unwrap();
        binding(&io, MixParam::Solo).set_normalized(Normalized::new(1.0)).unwrap();
        assert_eq!(io.sent(), vec![
            Command::Mute { stem: StemId(1), muted: true },
            Command::Mute { stem: StemId(1), muted: false },
            Command::Solo { stem: StemId(1), solo: true },
        ]);
    }

    #[test]
    fn a_gesture_is_begin_set_end_and_a_refused_begin_is_an_error() {
        let io = FakeIo::new();
        let b = binding(&io, MixParam::Fader);
        b.begin_gesture().unwrap();
        b.set_normalized(Normalized::new(0.5)).unwrap();
        b.end_gesture().unwrap();
        let sent = io.sent();
        assert_eq!(sent[0], Command::BeginGesture);
        assert_eq!(sent[2], Command::EndGesture);
        *io.accept.borrow_mut() = false;
        assert!(matches!(b.begin_gesture(), Err(BindingError::Gesture(_))));
        assert!(matches!(b.set_normalized(Normalized::new(0.5)), Err(BindingError::Rejected(_))));
    }

    #[test]
    fn the_normalized_value_follows_the_stems_mix() {
        let io = FakeIo::new();
        *io.mix.borrow_mut() = StemMix { fader: Db(12.0), pan: -1.0, mute: true, trim: Db(-24.0), ..StemMix::default() };
        assert_eq!(binding(&io, MixParam::Fader).normalized().get(), 1.0);
        assert_eq!(binding(&io, MixParam::Pan).normalized().get(), 0.0);
        assert_eq!(binding(&io, MixParam::Trim).normalized().get(), 0.0);
        assert_eq!(binding(&io, MixParam::Mute).normalized().get(), 1.0);
        assert_eq!(binding(&io, MixParam::Solo).normalized().get(), 0.0);
        let gone = StemMixBinding::new(StemId(9), MixParam::Fader, io.clone());
        assert_eq!(gone.normalized(), gone.meta().default_normalized(), "an unknown stem reads as the default");
    }

    #[test]
    fn the_limiter_toggle_sends_the_safety_limiter_command() {
        let io = FakeIo::new();
        let b = LimiterBinding::new(io.clone());
        assert_eq!(b.normalized().get(), 1.0);
        b.set_normalized(Normalized::new(0.0)).unwrap();
        assert_eq!(io.sent(), vec![Command::SetSafetyLimiter(false)]);
    }

    #[test]
    fn meters_report_decibels_and_silence_is_the_floor() {
        let io = FakeIo::new();
        let source = StemMeterSource::new(StemId(1), io.clone());
        assert_eq!(source.read().peak_db, -120.0);
        *io.peak.borrow_mut() = Peak { left: 0.5, right: 0.25 };
        assert!((source.read().peak_db + 6.0206).abs() < 1e-3);
        assert!((MasterMeterSource::new(io).read().peak_db + 6.0206).abs() < 1e-3);
    }

    #[test]
    fn strip_keys_change_only_with_the_structure() {
        let mut p = Project::new(ProjectName::new("S").unwrap(), SampleRate(48_000));
        p.add_stem("kick".into(), StemSource::default()).unwrap();
        let mut m = AppModel::new(Default::default());
        m.apply(&Event::ProjectOpened { project: Box::new(p.clone()), path: "/m".into(), read_only: false });
        let before = strip_keys(&m);
        assert_eq!(before, vec![StripKey { id: StemId(1), name: "kick".into(), ready: false }]);
        m.apply(&Event::MixChanged { stem: StemId(1), mix: StemMix { fader: Db(-3.0), ..StemMix::default() } });
        assert_eq!(strip_keys(&m), before, "a fader move does not rebuild the strips");
        m.apply(&Event::EngineNotices(vec![]));
        p.rename_stem(StemId(1), "kick 2".into()).unwrap();
        m.apply(&Event::ProjectChanged(Box::new(p)));
        assert_ne!(strip_keys(&m), before);
    }
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features bindings` (FAIL: compile).

- [ ] **Step 3: Implement `bindings.rs`**

```rust
//! ui-kit parameter bindings that speak commands.

use std::rc::Rc;

use infamous_application::{Command, Peak};
use infamous_domain::{StemId, StemMix};
use infamous_ui_kit::binding::{BindingError, ParamBinding, ParamMeta};
use infamous_ui_kit::model::{MeterReading, MeterSource};
use infamous_ui_kit::value::{Normalized, ValueFormat, ValueRange};
use infamous_units::Db;

use crate::model::AppModel;

/// What bindings need from the running app. Implemented by the window's `Ui` handle.
pub trait SessionIo {
    /// Sends a command; `false` when it failed (the error is already on the status line).
    fn send(&self, command: Command) -> bool;
    /// A stem's current mix.
    fn mix_of(&self, stem: StemId) -> Option<StemMix>;
    /// A stem's latest peak.
    fn peak_of(&self, stem: StemId) -> Peak;
    /// The master's latest peak.
    fn master_peak(&self) -> Peak;
    /// Whether the safety limiter is on.
    fn limiter_on(&self) -> bool;
}

/// Which part of a stem's mix a binding controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MixParam { Trim, Fader, Pan, Mute, Solo }

fn range(min: f32, max: f32) -> ValueRange {
    ValueRange::linear(min, max).unwrap_or(ValueRange::UNIT)
}

fn meta_for(param: MixParam) -> ParamMeta {
    match param {
        MixParam::Fader => ParamMeta::continuous("fader", "Fader", range(-60.0, 12.0), 0.0, ValueFormat::Db { precision: 1 }),
        MixParam::Trim => ParamMeta::continuous("trim", "Trim", range(-24.0, 24.0), 0.0, ValueFormat::Db { precision: 1 }),
        MixParam::Pan => ParamMeta::continuous("pan", "Pan", range(-1.0, 1.0), 0.0, ValueFormat::Number { precision: 2, suffix: String::new() }),
        MixParam::Mute => ParamMeta::toggle("mute", "Mute", false),
        MixParam::Solo => ParamMeta::toggle("solo", "Solo", false),
    }
}

/// One control of one stem.
pub struct StemMixBinding {
    meta: ParamMeta,
    stem: StemId,
    param: MixParam,
    io: Rc<dyn SessionIo>,
}

impl StemMixBinding {
    /// A binding for `param` of `stem`.
    pub fn new(stem: StemId, param: MixParam, io: Rc<dyn SessionIo>) -> Self {
        Self { meta: meta_for(param), stem, param, io }
    }

    fn command(&self, value: Normalized) -> Command {
        let plain = self.meta.range.to_plain(value);
        let on = value.get() >= 0.5;
        match self.param {
            MixParam::Fader => Command::SetGain { stem: self.stem, fader: Db(plain) },
            MixParam::Trim => Command::SetTrim { stem: self.stem, trim: Db(plain) },
            MixParam::Pan => Command::SetPan { stem: self.stem, pan: plain },
            MixParam::Mute => Command::Mute { stem: self.stem, muted: on },
            MixParam::Solo => Command::Solo { stem: self.stem, solo: on },
        }
    }
}

impl ParamBinding for StemMixBinding {
    fn meta(&self) -> &ParamMeta { &self.meta }

    fn normalized(&self) -> Normalized {
        let Some(mix) = self.io.mix_of(self.stem) else {
            return self.meta.default_normalized();
        };
        match self.param {
            MixParam::Fader => self.meta.range.to_normalized(mix.fader.0),
            MixParam::Trim => self.meta.range.to_normalized(mix.trim.0),
            MixParam::Pan => self.meta.range.to_normalized(mix.pan),
            MixParam::Mute => Normalized::new(if mix.mute { 1.0 } else { 0.0 }),
            MixParam::Solo => Normalized::new(if mix.solo { 1.0 } else { 0.0 }),
        }
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        if self.io.send(Command::BeginGesture) { Ok(()) } else { Err(BindingError::Gesture("could not begin an edit".into())) }
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        if self.io.send(self.command(value)) { Ok(()) } else { Err(BindingError::Rejected(format!("{} was refused", self.meta.name))) }
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        if self.io.send(Command::EndGesture) { Ok(()) } else { Err(BindingError::Gesture("could not end an edit".into())) }
    }
}
```

`LimiterBinding` is the same shape with `ParamMeta::toggle("limiter", "Limiter", true)`,
`normalized()` from `io.limiter_on()` and `Command::SetSafetyLimiter(value.get() >= 0.5)`. The meter
sources:

```rust
/// Peak of one stem.
pub struct StemMeterSource { stem: StemId, io: Rc<dyn SessionIo> }
impl StemMeterSource { pub fn new(stem: StemId, io: Rc<dyn SessionIo>) -> Self { Self { stem, io } } }
impl MeterSource for StemMeterSource {
    fn read(&self) -> MeterReading { MeterReading { peak_db: self.io.peak_of(self.stem).to_db().0 } }
}
/// Peak of the master.
pub struct MasterMeterSource { io: Rc<dyn SessionIo> }
impl MasterMeterSource { pub fn new(io: Rc<dyn SessionIo>) -> Self { Self { io } } }
impl MeterSource for MasterMeterSource {
    fn read(&self) -> MeterReading { MeterReading { peak_db: self.io.master_peak().to_db().0 } }
}

/// What identifies a strip; the mixer rebuilds only when this list changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripKey { pub id: StemId, pub name: String, pub ready: bool }

/// The strips for `model`.
pub fn strip_keys(model: &AppModel) -> Vec<StripKey> {
    model.stems.iter().map(|s| StripKey { id: s.id, name: s.name.clone(), ready: s.ready }).collect()
}
```

(If `Db::FLOOR` is −120 the silence test passes; `Peak::to_db` returns it for zero.) Run:
`cargo test -p infamous-desktop --no-default-features bindings` — Expected: 8 passed.

- [ ] **Step 4: The mixer view (gui)**

`Ui` implements `SessionIo` (reads through `with_model`, sends through `send`). `ui/mixer.rs`: inside
the mixer `gui::panel`, `Binding::new(cx, strips_signal, move |cx| { … })` where `strips_signal:
Signal<Vec<StripKey>>` is set by the timer only when `strip_keys(model) != current` (compare before set).
For each key build, with `gui::column`:

- the name `Label` (click selects the stem: `ui.with_model`-free — send `UiEvent::SelectStem(id)` handled by
  the root, which calls `pump.model_mut().select_stem`); the selected strip gets class `selected` via a
  `Memo` over `selected_stem`;
- if `!ready`: a `Label` "Preparing…" with class `dim` and nothing else;
- otherwise a `Meter::new(cx, Rc::new(StemMeterSource::new(id, io.clone())), MeterKind::Level, stem_name)`
  — `Meter::new` takes **four** arguments (`cx`, `source`, `kind`, `name`); `stem_name` is the stem's
  display name, the same string the name `Label` shows, and it is the meter's accessible name — and the
  fader as a vertical `labeled_slider(cx, Controller::new(Rc::new(StemMixBinding::new(id, MixParam::Fader, io.clone()))), SliderLabels::default())`
  (the orientation and size come from the strip's CSS class `strip-fader`), a pan `Dial`, a trim `Dial`
  (smaller class `strip-trim`), `Toggle::new` for Mute and Solo (classes `mute`, `solo`), a small remove
  button `✕` sending `Command::RemoveStem(id)`;
- the effect summary line: one small `Label` per insert slot (`title`, class `missing` when missing) —
  Task 31 turns these into the rack.

The master strip (always present): meter from `MasterMeterSource`, `Toggle` for `LimiterBinding` labelled
"Limiter". One shared error handler (`ErrorHandler` from ui-kit) logs binding errors with
`tracing::warn!(ui.widget = …, error.type = …)`. Add `strip`, `strip-fader`, `strip-trim`, `selected`,
`dim`, `missing` to `shell.css`, tokens only.

- [ ] **Step 5: Smoke and visual check**

Smoke command exits 0. By hand (after Task 33 you can import; until then use the CLI-free path
`--project` on a project created by the headless test): fader drags change the sound and the meter,
Undo restores the fader in one step, mute/solo work, a stem still preparing shows "Preparing…".

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): mixer strips with command-driven bindings and live meters"
```
