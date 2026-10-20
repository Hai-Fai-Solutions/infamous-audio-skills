//! State shared by all views: the pump (commands + model), the dialogs and the signals.
//!
//! The views never touch the pump: they send a command through [`Ui`] and read the
//! model through the signals. The heartbeat (the window's 30 Hz ticker) writes the
//! model into the signals, so a view never has to know that a pump exists.

use std::cell::RefCell;
use std::rc::Rc;

use infamous_application::Command;
use vizia::prelude::Signal;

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
    /// Whether an undo would do something.
    pub can_undo: Signal<bool>,
    /// Whether a redo would do something.
    pub can_redo: Signal<bool>,
    /// Whether there is anything to save.
    pub can_save: Signal<bool>,
    /// The transport's position and length, as `"0:05.000 / 1:05.000"`.
    pub transport_time: Signal<String>,
    /// Whether the transport is playing.
    pub transport_playing: Signal<bool>,
    /// Whether a project is open; the transport is idle without one.
    pub has_project: Signal<bool>,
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
            can_undo: Signal::new(false),
            can_redo: Signal::new(false),
            can_save: Signal::new(false),
            transport_time: Signal::new("0:00.000 / 0:00.000".to_owned()),
            transport_playing: Signal::new(false),
            has_project: Signal::new(false),
        }
    }
}

impl Default for Signals {
    fn default() -> Self {
        Self::new()
    }
}
