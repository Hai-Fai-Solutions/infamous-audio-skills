//! ui-kit parameter bindings that speak commands.
//!
//! The mixer never touches a port: every control it shows is a ui-kit widget driven by a
//! binding that turns the widget's three calls into commands. One drag is therefore one
//! undo step (the application coalesces the commands between `BeginGesture` and
//! `EndGesture`), and the widget never blocks on the engine.
//!
//! Everything in this module is plain Rust: it is tested without a window, against a
//! fake [`SessionIo`].

use std::cell::Cell;
use std::rc::Rc;

use infamous_application::{Command, Peak};
use infamous_domain::{StemId, StemMix};
use infamous_ui_kit::binding::{BindingError, MetaError, ParamBinding, ParamMeta};
use infamous_ui_kit::model::{MeterReading, MeterSource};
use infamous_ui_kit::value::{Normalized, ValueFormat, ValueRange};
use infamous_units::Db;

use crate::model::{AppModel, SlotView};

/// What the bindings need from the running app.
///
/// Implemented by the window's [`Ui`](crate::ui::state::Ui) handle in the `gui` feature
/// and by a fake in the tests.
pub trait SessionIo {
    /// Sends a command; `false` when it failed (the error is already on the status line).
    fn send(&self, command: Command) -> bool;
    /// A stem's current mix; `None` when the stem is not in the open project.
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
pub enum MixParam {
    /// The input gain before the chain.
    Trim,
    /// The fader after the chain.
    Fader,
    /// The panning, −1 (left) … +1 (right).
    Pan,
    /// The mute switch.
    Mute,
    /// The solo switch.
    Solo,
}

/// The range of a plain value; the constants of this module are always valid, so a
/// refused range falls back to the unit range rather than panicking.
fn range(min: f32, max: f32) -> ValueRange {
    ValueRange::linear(min, max).unwrap_or(ValueRange::UNIT)
}

/// The metadata of one part of a stem's mix.
///
/// The fader covers −60 … +12 dB and the trim −24 … +24 dB, both on a linear scale; the
/// pan covers −1 … +1. The mute and the solo are toggles.
fn meta_for(param: MixParam) -> Result<ParamMeta, MetaError> {
    match param {
        MixParam::Fader => ParamMeta::continuous(
            "fader",
            "Fader",
            range(-60.0, 12.0),
            0.0,
            ValueFormat::Db { precision: 1 },
        ),
        MixParam::Trim => ParamMeta::continuous(
            "trim",
            "Trim",
            range(-24.0, 24.0),
            0.0,
            ValueFormat::Db { precision: 1 },
        ),
        MixParam::Pan => ParamMeta::continuous(
            "pan",
            "Pan",
            range(-1.0, 1.0),
            0.0,
            ValueFormat::Number {
                precision: 2,
                suffix: String::new(),
            },
        ),
        MixParam::Mute => ParamMeta::toggle("mute", "Mute", false),
        MixParam::Solo => ParamMeta::toggle("solo", "Solo", false),
    }
}

/// One control of one stem.
///
/// The binding is **read-your-writes**: after a write it reports the value that was
/// written until the host's own mix moves, so the widget does not jump back while the
/// application catches up (the ui-kit's binding contract).
pub struct StemMixBinding {
    /// What the widget needs to know about the parameter.
    meta: ParamMeta,
    /// The stem this control belongs to.
    stem: StemId,
    /// Which part of the mix this control is.
    param: MixParam,
    /// The running app.
    io: Rc<dyn SessionIo>,
    /// The value written last and the host value it was written against.
    optimistic: Cell<Option<(f32, f32)>>,
}

impl StemMixBinding {
    /// A binding for `param` of `stem`.
    pub fn new(stem: StemId, param: MixParam, io: Rc<dyn SessionIo>) -> Result<Self, MetaError> {
        Ok(Self {
            meta: meta_for(param)?,
            stem,
            param,
            io,
            optimistic: Cell::new(None),
        })
    }

    /// The host's own value, normalised.
    ///
    /// A stem that is not in the open project reads as the parameter's default.
    fn host(&self) -> f32 {
        let Some(mix) = self.io.mix_of(self.stem) else {
            return self.meta.default_normalized().get();
        };
        match self.param {
            MixParam::Fader => self.meta.range().to_normalized(mix.fader.0).get(),
            MixParam::Trim => self.meta.range().to_normalized(mix.trim.0).get(),
            MixParam::Pan => self.meta.range().to_normalized(mix.pan).get(),
            MixParam::Mute => {
                if mix.mute {
                    1.0
                } else {
                    0.0
                }
            }
            MixParam::Solo => {
                if mix.solo {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }

    /// The command that sets the parameter to `value`.
    fn command(&self, value: Normalized) -> Command {
        let plain = self.meta.range().to_plain(value);
        let on = value.get() >= 0.5;
        match self.param {
            MixParam::Fader => Command::SetGain {
                stem: self.stem,
                fader: Db(plain),
            },
            MixParam::Trim => Command::SetTrim {
                stem: self.stem,
                trim: Db(plain),
            },
            MixParam::Pan => Command::SetPan {
                stem: self.stem,
                pan: plain,
            },
            MixParam::Mute => Command::Mute {
                stem: self.stem,
                muted: on,
            },
            MixParam::Solo => Command::Solo {
                stem: self.stem,
                solo: on,
            },
        }
    }
}

impl ParamBinding for StemMixBinding {
    fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    fn normalized(&self) -> Normalized {
        let host = self.host();
        match self.optimistic.get() {
            // The host has not moved since the write: the written value is the truth
            // until it does.
            Some((written, seen)) if seen == host => Normalized::new(written),
            _ => Normalized::new(host),
        }
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        if self.io.send(Command::BeginGesture) {
            Ok(())
        } else {
            Err(BindingError::Gesture("could not begin an edit".into()))
        }
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        let host = self.host();
        if self.io.send(self.command(value)) {
            self.optimistic.set(Some((value.get(), host)));
            Ok(())
        } else {
            Err(BindingError::Rejected(format!(
                "{} was refused",
                self.meta.name()
            )))
        }
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        if self.io.send(Command::EndGesture) {
            Ok(())
        } else {
            Err(BindingError::Gesture("could not end an edit".into()))
        }
    }
}

/// The master safety limiter's toggle.
///
/// Like the stem's controls it is read-your-writes: the toggle shows what the user asked
/// for until the master section of the model catches up.
pub struct LimiterBinding {
    /// What the widget needs to know about the parameter.
    meta: ParamMeta,
    /// The running app.
    io: Rc<dyn SessionIo>,
    /// The value written last and the host state it was written against.
    optimistic: Cell<Option<(f32, bool)>>,
}

impl LimiterBinding {
    /// A binding over the running app.
    pub fn new(io: Rc<dyn SessionIo>) -> Result<Self, MetaError> {
        Ok(Self {
            meta: ParamMeta::toggle("limiter", "Limiter", true)?,
            io,
            optimistic: Cell::new(None),
        })
    }
}

impl ParamBinding for LimiterBinding {
    fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    fn normalized(&self) -> Normalized {
        let host = self.io.limiter_on();
        match self.optimistic.get() {
            Some((written, seen)) if seen == host => Normalized::new(written),
            _ => Normalized::new(if host { 1.0 } else { 0.0 }),
        }
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        if self.io.send(Command::BeginGesture) {
            Ok(())
        } else {
            Err(BindingError::Gesture("could not begin an edit".into()))
        }
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        let host = self.io.limiter_on();
        if self.io.send(Command::SetSafetyLimiter(value.get() >= 0.5)) {
            self.optimistic.set(Some((value.get(), host)));
            Ok(())
        } else {
            Err(BindingError::Rejected("the limiter was refused".into()))
        }
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        if self.io.send(Command::EndGesture) {
            Ok(())
        } else {
            Err(BindingError::Gesture("could not end an edit".into()))
        }
    }
}

/// The peak of one stem, in decibels.
pub struct StemMeterSource {
    /// The stem this meter shows.
    stem: StemId,
    /// The running app.
    io: Rc<dyn SessionIo>,
}

impl StemMeterSource {
    /// A source for the peak of `stem`.
    pub fn new(stem: StemId, io: Rc<dyn SessionIo>) -> Self {
        Self { stem, io }
    }
}

impl MeterSource for StemMeterSource {
    fn read(&self) -> MeterReading {
        MeterReading {
            peak_db: self.io.peak_of(self.stem).to_db().0,
        }
    }
}

/// The peak of the master bus, in decibels.
pub struct MasterMeterSource {
    /// The running app.
    io: Rc<dyn SessionIo>,
}

impl MasterMeterSource {
    /// A source for the peak of the master bus.
    pub fn new(io: Rc<dyn SessionIo>) -> Self {
        Self { io }
    }
}

impl MeterSource for MasterMeterSource {
    fn read(&self) -> MeterReading {
        MeterReading {
            peak_db: self.io.master_peak().to_db().0,
        }
    }
}

/// What identifies a strip; the mixer rebuilds only when this list changes.
#[derive(Debug, Clone, PartialEq)]
pub struct StripKey {
    /// The stem the strip belongs to.
    pub id: StemId,
    /// The stem's display name.
    pub name: String,
    /// Whether the stem's audio is ready to play.
    pub ready: bool,
    /// The insert effects the strip's summary line shows.
    pub inserts: Vec<SlotView>,
}

/// The strips for `model`.
///
/// The list changes when the project changes its stems (a stem is added, removed, renamed
/// or becomes ready) or its insert effects; a fader move does not change it, so the
/// mixer does not rebuild its strips for every tick.
pub fn strip_keys(model: &AppModel) -> Vec<StripKey> {
    model
        .stems
        .iter()
        .map(|stem| StripKey {
            id: stem.id,
            name: stem.name.clone(),
            ready: stem.ready,
            inserts: stem.insert_slots.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::Event;
    use infamous_domain::{Project, ProjectName, StemSource};
    use infamous_units::{Db, SampleRate};
    use std::cell::RefCell;

    /// A [`SessionIo`] that records what it was asked to do.
    struct FakeIo {
        sent: RefCell<Vec<Command>>,
        accept: RefCell<bool>,
        mix: RefCell<StemMix>,
        peak: RefCell<Peak>,
    }

    impl FakeIo {
        fn new() -> Rc<Self> {
            Rc::new(Self {
                sent: RefCell::default(),
                accept: RefCell::new(true),
                mix: RefCell::new(StemMix::default()),
                peak: RefCell::default(),
            })
        }

        fn sent(&self) -> Vec<Command> {
            self.sent.borrow().clone()
        }
    }

    impl SessionIo for FakeIo {
        fn send(&self, command: Command) -> bool {
            self.sent.borrow_mut().push(command);
            *self.accept.borrow()
        }

        fn mix_of(&self, stem: StemId) -> Option<StemMix> {
            (stem == StemId(1)).then(|| *self.mix.borrow())
        }

        fn peak_of(&self, _: StemId) -> Peak {
            *self.peak.borrow()
        }

        fn master_peak(&self) -> Peak {
            *self.peak.borrow()
        }

        fn limiter_on(&self) -> bool {
            true
        }
    }

    fn binding(io: &Rc<FakeIo>, param: MixParam) -> StemMixBinding {
        StemMixBinding::new(StemId(1), param, io.clone()).unwrap()
    }

    #[test]
    fn the_fader_maps_minus_sixty_to_twelve_db_onto_the_unit_range() {
        let io = FakeIo::new();
        let b = binding(&io, MixParam::Fader);
        b.set_normalized(Normalized::new(0.0)).unwrap();
        b.set_normalized(Normalized::new(1.0)).unwrap();
        b.set_normalized(Normalized::new(60.0 / 72.0)).unwrap();
        let sent = io.sent();
        assert_eq!(
            sent[0],
            Command::SetGain {
                stem: StemId(1),
                fader: Db(-60.0)
            }
        );
        assert_eq!(
            sent[1],
            Command::SetGain {
                stem: StemId(1),
                fader: Db(12.0)
            }
        );
        match &sent[2] {
            Command::SetGain { fader, .. } => assert!(fader.0.abs() < 1e-3, "{fader:?}"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn trim_and_pan_send_their_own_commands() {
        let io = FakeIo::new();
        binding(&io, MixParam::Trim)
            .set_normalized(Normalized::new(0.5))
            .unwrap();
        binding(&io, MixParam::Pan)
            .set_normalized(Normalized::new(0.0))
            .unwrap();
        binding(&io, MixParam::Pan)
            .set_normalized(Normalized::new(1.0))
            .unwrap();
        assert_eq!(
            io.sent(),
            vec![
                Command::SetTrim {
                    stem: StemId(1),
                    trim: Db(0.0)
                },
                Command::SetPan {
                    stem: StemId(1),
                    pan: -1.0
                },
                Command::SetPan {
                    stem: StemId(1),
                    pan: 1.0
                },
            ]
        );
    }

    #[test]
    fn mute_and_solo_are_toggles_around_one_half() {
        let io = FakeIo::new();
        binding(&io, MixParam::Mute)
            .set_normalized(Normalized::new(1.0))
            .unwrap();
        binding(&io, MixParam::Mute)
            .set_normalized(Normalized::new(0.0))
            .unwrap();
        binding(&io, MixParam::Solo)
            .set_normalized(Normalized::new(1.0))
            .unwrap();
        assert_eq!(
            io.sent(),
            vec![
                Command::Mute {
                    stem: StemId(1),
                    muted: true
                },
                Command::Mute {
                    stem: StemId(1),
                    muted: false
                },
                Command::Solo {
                    stem: StemId(1),
                    solo: true
                },
            ]
        );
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
        assert!(matches!(
            b.set_normalized(Normalized::new(0.5)),
            Err(BindingError::Rejected(_))
        ));
    }

    #[test]
    fn the_normalized_value_follows_the_stems_mix() {
        let io = FakeIo::new();
        *io.mix.borrow_mut() = StemMix {
            fader: Db(12.0),
            pan: -1.0,
            mute: true,
            trim: Db(-24.0),
            ..StemMix::default()
        };
        assert_eq!(binding(&io, MixParam::Fader).normalized().get(), 1.0);
        assert_eq!(binding(&io, MixParam::Pan).normalized().get(), 0.0);
        assert_eq!(binding(&io, MixParam::Trim).normalized().get(), 0.0);
        assert_eq!(binding(&io, MixParam::Mute).normalized().get(), 1.0);
        assert_eq!(binding(&io, MixParam::Solo).normalized().get(), 0.0);
        let gone = StemMixBinding::new(StemId(9), MixParam::Fader, io.clone()).unwrap();
        assert_eq!(
            gone.normalized(),
            gone.meta().default_normalized(),
            "an unknown stem reads as the default"
        );
    }

    #[test]
    fn the_limiter_toggle_sends_the_safety_limiter_command() {
        let io = FakeIo::new();
        let b = LimiterBinding::new(io.clone()).unwrap();
        assert_eq!(b.normalized().get(), 1.0);
        b.set_normalized(Normalized::new(0.0)).unwrap();
        assert_eq!(io.sent(), vec![Command::SetSafetyLimiter(false)]);
    }

    #[test]
    fn meters_report_decibels_and_silence_is_the_floor() {
        let io = FakeIo::new();
        let source = StemMeterSource::new(StemId(1), io.clone());
        assert_eq!(source.read().peak_db, -120.0);
        *io.peak.borrow_mut() = Peak {
            left: 0.5,
            right: 0.25,
        };
        assert!((source.read().peak_db + 6.0206).abs() < 1e-3);
        assert!((MasterMeterSource::new(io).read().peak_db + 6.0206).abs() < 1e-3);
    }

    #[test]
    fn strip_keys_change_only_with_the_structure() {
        let mut p = Project::new(ProjectName::new("S").unwrap(), SampleRate(48_000));
        p.add_stem("kick".into(), StemSource::default()).unwrap();
        let mut m = AppModel::new(Default::default());
        m.apply(&Event::ProjectOpened {
            project: Box::new(p.clone()),
            path: "/m".into(),
            read_only: false,
        });
        let before = strip_keys(&m);
        assert_eq!(
            before,
            vec![StripKey {
                id: StemId(1),
                name: "kick".into(),
                ready: false,
                inserts: vec![],
            }]
        );
        m.apply(&Event::MixChanged {
            stem: StemId(1),
            mix: StemMix {
                fader: Db(-3.0),
                ..StemMix::default()
            },
        });
        assert_eq!(
            strip_keys(&m),
            before,
            "a fader move does not rebuild the strips"
        );
        m.apply(&Event::EngineNotices(vec![]));
        p.rename_stem(StemId(1), "kick 2".into()).unwrap();
        m.apply(&Event::ProjectChanged(Box::new(p)));
        assert_ne!(strip_keys(&m), before);
    }

    #[test]
    fn the_stem_binding_reports_the_written_value_until_the_host_moves() {
        let io = FakeIo::new();
        let b = binding(&io, MixParam::Fader);
        b.set_normalized(Normalized::new(0.25)).unwrap();
        assert_eq!(
            b.normalized().get(),
            0.25,
            "the written value is reported without waiting for a round trip"
        );
        *io.mix.borrow_mut() = StemMix {
            fader: Db(-24.0),
            ..StemMix::default()
        };
        assert_eq!(
            b.normalized().get(),
            0.5,
            "once the host moved, the host's own value is reported"
        );
    }

    #[test]
    fn the_stem_binding_satisfies_the_ui_kit_contract() {
        let io = FakeIo::new();
        let b = binding(&io, MixParam::Fader);
        infamous_ui_kit::binding::conformance::check(&b).unwrap();
    }

    #[test]
    fn the_limiter_binding_satisfies_the_ui_kit_contract() {
        let io = FakeIo::new();
        let b = LimiterBinding::new(io).unwrap();
        infamous_ui_kit::binding::conformance::check(&b).unwrap();
    }
}
