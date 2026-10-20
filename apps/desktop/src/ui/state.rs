//! State shared by all views: the pump (commands + model), the dialogs and the signals.
//!
//! The views never touch the pump: they send a command through [`Ui`] and read the
//! model through the signals. The heartbeat (the window's 30 Hz ticker) writes the
//! model into the signals, so a view never has to know that a pump exists.

use std::cell::RefCell;
use std::rc::Rc;

use infamous_application::{Command, Peak};
use infamous_domain::{StemId, StemMix};
use vizia::prelude::Signal;

use crate::bindings::{SessionIo, StripKey};
use crate::controls::Controls;
use crate::dialogs::Dialogs;
use crate::model::{AppModel, Severity};
use crate::pump::Pump;

/// Cloneable handle to the running app.
#[derive(Clone)]
pub struct Ui {
    pump: Rc<RefCell<Pump>>,
    dialogs: Rc<dyn Dialogs>,
}

impl Ui {
    /// A handle over the given pump and dialogs.
    ///
    /// The pump stays on the thread that built it: the engine's plugin instances belong
    /// to that thread for their whole life (spec S5).
    pub fn new(pump: Pump, dialogs: Rc<dyn Dialogs>) -> Self {
        Self {
            pump: Rc::new(RefCell::new(pump)),
            dialogs,
        }
    }

    /// Sends a command; errors become the status line. Returns whether it succeeded.
    pub fn send(&self, command: Command) -> bool {
        self.pump.borrow_mut().run(command)
    }

    /// Reads the model.
    pub fn with_model<T>(&self, read: impl FnOnce(&AppModel) -> T) -> T {
        read(self.pump.borrow().model())
    }

    /// One heartbeat.
    pub fn tick(&self) {
        self.pump.borrow_mut().tick();
    }

    /// File dialogs.
    pub fn dialogs(&self) -> &dyn Dialogs {
        &*self.dialogs
    }

    /// Puts a line in the status bar.
    pub fn set_status(&self, severity: Severity, text: impl Into<String>) {
        self.pump
            .borrow_mut()
            .model_mut()
            .set_status(severity, text.into());
    }

    /// Clears the status bar.
    pub fn dismiss_status(&self) {
        self.pump.borrow_mut().model_mut().dismiss_status();
    }

    /// Picks the stem the user selected.
    pub fn select_stem(&self, stem: StemId) {
        self.pump.borrow_mut().model_mut().select_stem(Some(stem));
    }
}

/// The mixer's bindings talk to the running app through this handle.
///
/// The window's [`Ui`] is the one implementation: it reads the model and sends the
/// commands, so a binding never touches a port.
impl SessionIo for Ui {
    fn send(&self, command: Command) -> bool {
        Ui::send(self, command)
    }

    fn mix_of(&self, stem: StemId) -> Option<StemMix> {
        self.with_model(|model| {
            model
                .stems
                .iter()
                .find(|view| view.id == stem)
                .map(|view| view.mix)
        })
    }

    fn peak_of(&self, stem: StemId) -> Peak {
        self.with_model(|model| {
            model
                .stems
                .iter()
                .find(|view| view.id == stem)
                .map(|view| view.peak)
                .unwrap_or_default()
        })
    }

    fn master_peak(&self) -> Peak {
        self.with_model(|model| model.master.peak)
    }

    fn limiter_on(&self) -> bool {
        self.with_model(|model| model.master.safety_limiter)
    }
}

/// The parts of the model the views read through signals.
///
/// Every signal is written by the heartbeat and read by the views, so a view never
/// holds the model and never blocks on the pump.
#[derive(Clone, Copy)]
pub struct Signals {
    /// The status line's text.
    pub status: Signal<String>,
    /// Whether there is a status line at all.
    pub has_status: Signal<bool>,
    /// The status line's severity: `info`, `warning` or `error`.
    pub severity: Signal<String>,
    /// The running jobs, as one line of text.
    pub jobs: Signal<String>,
    /// The engine's load, as `dsp 12 %`.
    pub dsp: Signal<String>,
    /// The open project's name, with a `•` when it has unsaved changes.
    pub project: Signal<String>,
    /// Which of the shell's controls can be used.
    ///
    /// The answer comes from the model's own rule (see [`crate::controls`]); a control
    /// is **enabled** when the model says the action behind it is possible.
    pub controls: Signal<Controls>,
    /// The transport's position and length, as `"0:05.000 / 1:05.000"`.
    pub transport_time: Signal<String>,
    /// Whether the transport is playing.
    pub transport_playing: Signal<bool>,
    /// The strips of the mixer: one per stem.
    ///
    /// The list changes only when the structure of the project changes, so the mixer
    /// rebuilds its strips when the list really changed and not on every tick.
    pub strips: Signal<Vec<StripKey>>,
    /// The stem the user picked; the mixer marks that strip as selected.
    pub selected_stem: Signal<Option<StemId>>,
}

impl Signals {
    /// The signals of a window that has shown nothing yet.
    pub fn new() -> Self {
        Self {
            status: Signal::new(String::new()),
            has_status: Signal::new(false),
            severity: Signal::new("info".to_owned()),
            jobs: Signal::new(String::new()),
            dsp: Signal::new("dsp —".to_owned()),
            project: Signal::new(String::new()),
            controls: Signal::new(Controls::default()),
            transport_time: Signal::new("0:00.000 / 0:00.000".to_owned()),
            transport_playing: Signal::new(false),
            strips: Signal::new(Vec::new()),
            selected_stem: Signal::new(None),
        }
    }
}

impl Default for Signals {
    fn default() -> Self {
        Self::new()
    }
}
