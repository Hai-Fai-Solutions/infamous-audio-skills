//! The window: the tree of views, the heartbeat and the keyboard.
//!
//! The window is thin. Everything that decides *what happens* lives in the headless
//! parts of the crate — the model, the options, the shortcut table, the close policy
//! and the dialogs — and is tested without a window. This module only wires those
//! parts to Vizia.
//!
//! **One timer per window.** [`gui::start_sync`] starts the window's only Vizia timer
//! (a second one makes Vizia's `modify_timer` busy-loop the window at 100 % CPU), so
//! the 30 Hz heartbeat is scheduled on the ui-kit's [`gui::Ticker`] and never on
//! `cx.add_timer`.

pub mod mixer;
pub mod plugins;
pub mod rack;
pub mod state;
pub mod statusbar;
pub mod toolbar;
pub mod transport;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use infamous_application::{Command, ExportRequest};
use infamous_domain::{ExportFormat, ExportMode, PluginId, SlotId, StemId};
use infamous_ui_kit::gui;
use infamous_ui_kit::theme::ThemeId;
use vizia::prelude::*;

use crate::bootstrap::Runtime;
use crate::close_policy::{self, CloseDecision};
use crate::controls::{Control, Controls};
use crate::dialogs::{Dialogs, NativeDialogs};
use crate::model::{AppModel, Severity};
use crate::options::Cli;
use crate::plugin_rows::{PluginAction, PluginClick, plugin_click};
use crate::pump::{Pump, SystemClock};
use crate::rack::{EffectChoice, RackTarget, SlotRow};
use crate::shortcuts::{self, Chord, KeyName, UiAction};

use state::{RackHeader, RackPanel, Signals, Ui};

/// The stylesheet of the shell.
///
/// It is compiled into the binary, so the window looks the same wherever the app is
/// started from. The colours are the ui-kit's tokens and nothing else (decision U13).
const SHELL_CSS: &str = include_str!("../../assets/shell.css");

/// The screen the window shows over the shell.
///
/// The shell itself is [`Screen::None`]; the other screens are the **modal panels
/// inside the window**, not new OS windows (spec section 4). Each of them is built by
/// its own view and shown while the screen says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// The shell: no panel over it.
    None,
    /// The plugin manager.
    Plugins,
    /// The settings.
    Settings,
    /// The new-project dialog.
    NewProject,
    /// The open-project dialog.
    OpenProject,
    /// The import of an old project.
    Legacy,
    /// The confirmation of unsaved work.
    ConfirmUnsaved,
    /// The recovery of a newer autosave.
    Recovery,
}

/// The events the shell's own views send to the window.
#[derive(Debug, Clone, PartialEq)]
pub enum ShellEvent {
    /// Carry out an action.
    Action(UiAction),
    /// Clear the status line.
    DismissStatus,
    /// Pick the stem the user clicked.
    SelectStem(StemId),
    /// Pick the effect slot the user clicked and ask for its parameters.
    SelectSlot(SlotId),
    /// Add an effect to the rack's chain.
    AddEffect(RackTarget, EffectChoice),
    /// Flip the bypass of a slot.
    ToggleBypass(SlotRow),
    /// Move a slot one place up or down in the rack's chain.
    MoveEffect {
        /// The slot that moves.
        slot: SlotId,
        /// Whether it moves up (or down).
        up: bool,
    },
    /// Take a slot out of its chain.
    RemoveEffect(SlotRow),
    /// Close the screen that is over the shell.
    CloseScreen,
    /// Look at the plugin folders again.
    RescanPlugins,
    /// Carry out an action on a plugin of the plugin manager.
    PluginAction(PluginId, PluginAction),
}

/// Opens the window and runs the app until the window is closed.
///
/// The runtime stays on the main thread: it owns the engine, whose plugin instances
/// belong to that thread for their whole life (spec S5).
pub fn launch(runtime: Runtime, cli: &Cli) -> anyhow::Result<()> {
    let settings = runtime.settings.clone();
    let notices = runtime.startup_notices.clone();
    // The command line wins over the stored setting: the user asked for this theme now.
    let theme = if cli.light || settings.ui.light_theme {
        ThemeId::Light
    } else {
        ThemeId::Dark
    };
    let dialogs: Rc<dyn Dialogs> = Rc::new(NativeDialogs::new());
    let mut pump = Pump::new(runtime, AppModel::new(settings), Box::new(SystemClock));
    if !notices.is_empty() {
        // What the user must know about the start-up comes first.
        pump.model_mut()
            .set_status(Severity::Warning, notices.join("; "));
    }
    let ui = Ui::new(pump, dialogs);
    let close_after = cli.close_after();
    let project = cli.project.clone();

    Application::new(move |cx| {
        if let Err(error) = build(cx, &ui, theme, close_after, project.clone()) {
            eprintln!("error: {error}");
            std::process::exit(2);
        }
    })
    .title("infamous-audio")
    .inner_size((1200, 800))
    .run()?;

    Ok(())
}

/// Builds the window's tree and starts the heartbeat.
fn build(
    cx: &mut Context,
    ui: &Ui,
    theme: ThemeId,
    close_after: Option<Duration>,
    project: Option<PathBuf>,
) -> Result<(), gui::ThemeError> {
    // The theme first: it brings the tokens and the widget rules. The shell's own
    // stylesheet comes after them, so it can restyle what the kit styles.
    gui::install(cx, theme, None)?;
    cx.add_stylesheet(SHELL_CSS)
        .map_err(|error| gui::ThemeError::Css(format!("the shell stylesheet: {error}")))?;
    // The one timer of this window.
    gui::start_sync(cx);

    let signals = Signals::new();
    let (status_entity, transport_entity) = build_tree(cx, &signals, ui);
    let shell = Shell {
        ui: ui.clone(),
        signals,
        status_entity,
        transport_entity,
        pending_project: Rc::new(RefCell::new(project)),
        title: Rc::new(RefCell::new(String::new())),
    };

    // The root model: the keyboard shortcuts and the close request.
    cx.with_current(Entity::root(), |cx| {
        Root {
            ui: ui.clone(),
            signals,
        }
        .build(cx);
    });

    // The heartbeat: 30 ticks a second, on the ui-kit's ticker.
    let ticker = shell.clone();
    cx.with_current(Entity::root(), |cx| {
        let mut cx = EventContext::new(cx);
        gui::Ticker::every(&mut cx, Duration::from_millis(33), move |cx| {
            ticker.tick(cx);
        });
    });

    if let Some(after) = close_after {
        arm_close(cx, Instant::now() + after);
    }
    Ok(())
}

/// The window's tree: the toolbar, the three regions and the status bar.
///
/// The transport is one of the three regions (the mixer and the rack are still
/// placeholders); the transport's own view lives in [`transport`].
fn build_tree(cx: &mut Context, signals: &Signals, ui: &Ui) -> (Entity, Entity) {
    let status_entity = Rc::new(Cell::new(Entity::null()));
    let capture = Rc::clone(&status_entity);
    let transport_entity = Rc::new(Cell::new(Entity::null()));
    let capture_transport = Rc::clone(&transport_entity);
    let signals = *signals;
    let ui = ui.clone();

    gui::column(cx, move |cx| {
        toolbar::build(cx, signals);
        gui::row(cx, move |cx| {
            capture_transport.set(transport::build(cx, signals, ui.clone()).entity());
            mixer::build(cx, signals, ui.clone()).class("shell-region");
            rack::build(cx, signals, ui.clone()).class("shell-region");
        })
        .class("shell-regions");
        capture.set(statusbar::build(cx, signals));
    })
    .class("shell-window")
    .width(Stretch(1.0))
    .height(Stretch(1.0));

    // The screens that are over the shell: they are children of the window's root, so
    // that they cover the whole window.
    plugins::build(cx, signals);

    (status_entity.get(), transport_entity.get())
}

/// Everything the window's views share.
#[derive(Clone)]
struct Shell {
    /// The pump, the model and the dialogs.
    ui: Ui,
    /// The signals the views read.
    signals: Signals,
    /// The element that carries the status line's severity class.
    status_entity: Entity,
    /// The element that carries the transport's idle class.
    transport_entity: Entity,
    /// The project the command line asked for; it is opened after the first tick.
    pending_project: Rc<RefCell<Option<PathBuf>>>,
    /// The title the window had last, so it is only set when it changes.
    title: Rc<RefCell<String>>,
}

impl Shell {
    /// One heartbeat: the pump's tick, then the model into the signals.
    fn tick(&self, cx: &mut EventContext) {
        // The project of the command line is opened once the window is up.
        if let Some(path) = self.pending_project.borrow_mut().take() {
            self.ui.send(Command::OpenProject {
                path,
                read_only: false,
            });
        }
        self.ui.tick();
        self.refresh(cx);
    }

    /// Writes the model into the signals the views read.
    fn refresh(&self, cx: &mut EventContext) {
        let (
            status,
            has_status,
            severity,
            jobs,
            dsp,
            project,
            controls,
            title,
            transport_time,
            transport_playing,
            strips,
            selected_stem,
            rack_header,
            rack_rows,
            rack_selected,
            rack_panel,
            plugin_rows,
            allow_third_party,
        ) = self.ui.with_model(|model| {
            let status = model.status.clone();
            let severity = match status.as_ref().map(|line| line.severity) {
                Some(Severity::Info) => "info",
                Some(Severity::Warning) => "warning",
                Some(Severity::Error) => "error",
                None => "info",
            };
            let has_status = status.is_some();
            let status = status.map_or_else(String::new, |line| line.text);
            let jobs = model
                .jobs
                .iter()
                .map(|job| format!("{} {} %", job.label, (job.fraction * 100.0).round() as i32))
                .collect::<Vec<_>>()
                .join(", ");
            let dsp = match model.health.as_ref() {
                Some(health) => format!("dsp {} %", (health.dsp_load * 100.0).round() as i32),
                None => "dsp —".to_owned(),
            };
            let project = model.project.as_ref().map_or_else(String::new, |project| {
                if project.dirty {
                    format!("{} •", project.name)
                } else {
                    project.name.clone()
                }
            });
            let title = match model.project.as_ref() {
                Some(project) => {
                    if project.dirty {
                        format!("{} * — infamous-audio", project.name)
                    } else {
                        format!("{} — infamous-audio", project.name)
                    }
                }
                None => "infamous-audio".to_owned(),
            };
            // The rack: the chain of the selected stem (or the master), its rows and the
            // parameters of the slot the user picked.
            let target = crate::rack::rack_target(model);
            let rack_header = RackHeader {
                target,
                title: crate::rack::target_title(model, target),
                effects: crate::rack::available_effects(model),
            };
            let rack_rows = crate::rack::rack_rows(model, target);
            let rack_panel = model.selected_slot.and_then(|slot| {
                let row = crate::rack::find_row(model, target, slot)?;
                let ids = model
                    .effect_params
                    .get(&slot)
                    .map(|params| params.iter().map(|param| param.id).collect())
                    .unwrap_or_default();
                Some(RackPanel {
                    slot,
                    title: row.title,
                    missing: row.missing,
                    ids,
                })
            });
            (
                status,
                has_status,
                severity,
                jobs,
                dsp,
                project,
                Controls::of(model),
                title,
                crate::transport::transport_label(model),
                model.transport.playing,
                crate::bindings::strip_keys(model),
                model.selected_stem,
                rack_header,
                rack_rows,
                model.selected_slot,
                rack_panel,
                crate::plugin_rows::plugin_rows(model),
                model.settings.plugins.allow_third_party,
            )
        });

        self.signals.status.set(status);
        self.signals.has_status.set(has_status);
        self.signals.severity.set(severity.to_owned());
        self.signals.jobs.set(jobs);
        self.signals.dsp.set(dsp);
        self.signals.project.set(project);
        // The controls are written only when they really changed: the views rebuild
        // themselves when the answer changes, and the heartbeat runs 30 times a second.
        if self.signals.controls.get() != controls {
            self.signals.controls.set(controls);
        }
        self.signals.transport_time.set(transport_time);
        self.signals.transport_playing.set(transport_playing);
        // The strips of the mixer are written only when the structure of the project
        // really changed: the mixer rebuilds its strips when the list changes, and the
        // heartbeat runs 30 times a second.
        if self.signals.strips.get() != strips {
            self.signals.strips.set(strips);
        }
        if self.signals.selected_stem.get() != selected_stem {
            self.signals.selected_stem.set(selected_stem);
        }
        // The rack's own lists are written only when they really changed: the rack
        // rebuilds its rows and its panel when they do, and a drag must not replace the
        // widget under the pointer.
        if self.signals.rack_header.get() != rack_header {
            self.signals.rack_header.set(rack_header);
        }
        if self.signals.rack_rows.get() != rack_rows {
            self.signals.rack_rows.set(rack_rows);
        }
        if self.signals.rack_selected.get() != rack_selected {
            self.signals.rack_selected.set(rack_selected);
        }
        if self.signals.rack_panel.get() != rack_panel {
            self.signals.rack_panel.set(rack_panel);
        }
        // The plugin list is written only when it really changed: the panel rebuilds
        // its rows when it does, and the heartbeat runs 30 times a second.
        if self.signals.plugin_rows.get() != plugin_rows {
            self.signals.plugin_rows.set(plugin_rows);
        }
        if self.signals.allow_third_party.get() != allow_third_party {
            self.signals.allow_third_party.set(allow_third_party);
        }

        // The colour of the status line follows the severity.
        cx.with_current(self.status_entity, |cx| {
            cx.toggle_class("info", severity == "info");
            cx.toggle_class("warning", severity == "warning");
            cx.toggle_class("error", severity == "error");
        });

        // The transport is idle exactly when it is not enabled: the model says there
        // is nothing to play.
        cx.with_current(self.transport_entity, |cx| {
            cx.toggle_class("transport-idle", !controls.get(Control::Transport));
        });

        // The title of the window follows the project.
        let mut last = self.title.borrow_mut();
        if *last != title {
            *last = title.clone();
            cx.emit(WindowEvent::SetTitle(title));
        }
    }
}

/// The window's root model: the keyboard shortcuts, the close request and the actions
/// the views send.
struct Root {
    /// The running app.
    ui: Ui,
    /// The signals the views read and the root writes.
    signals: Signals,
}

impl Root {
    /// The action the key press means, if any.
    fn action_for(&self, code: Code, modifiers: Modifiers) -> Option<UiAction> {
        let chord = chord(code, modifiers)?;
        self.ui
            .with_model(|model| shortcuts::action_for(chord, model))
    }

    /// Carries out an action on a plugin of the plugin manager.
    ///
    /// An action that loses something the user may care about — removing a plugin that
    /// the open project uses — asks first: the first click only arms the button, and
    /// the second one carries the command out.
    fn plugin_action(&mut self, id: PluginId, action: PluginAction) {
        let rows = self.signals.plugin_rows.get();
        let Some(row) = rows.iter().find(|row| row.id == id) else {
            return;
        };
        let pending = self.signals.plugin_confirm.get();
        match plugin_click(row, action, pending.as_ref()) {
            PluginClick::Ask(confirm) => {
                self.signals.plugin_confirm.set(Some(confirm));
            }
            PluginClick::Run(command) => {
                self.signals.plugin_confirm.set(None);
                self.ui.send(command);
                // The catalog's answer is only a notification; the list is asked for
                // again so that it shows the catalog's new states.
                self.ui.send(Command::ListPlugins);
            }
        }
    }
}

impl Model for Root {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        // The modifiers are read before the event is mapped: the mapping closure cannot
        // borrow the context.
        let modifiers = *cx.modifiers();

        event.map(|shell_event: &ShellEvent, _| match shell_event {
            ShellEvent::Action(action) => run_action(&self.ui, &self.signals, action.clone()),
            ShellEvent::DismissStatus => self.ui.dismiss_status(),
            ShellEvent::SelectStem(stem) => self.ui.select_stem(*stem),
            ShellEvent::SelectSlot(slot) => self.ui.select_slot(*slot),
            ShellEvent::AddEffect(target, choice) => self.ui.add_effect(*target, choice),
            ShellEvent::ToggleBypass(row) => {
                self.ui.send(crate::rack::toggle_bypass(row));
            }
            ShellEvent::MoveEffect { slot, up } => {
                let target = self.ui.with_model(crate::rack::rack_target);
                if let Some(command) = self
                    .ui
                    .with_model(|model| crate::rack::move_slot(model, target, *slot, *up))
                {
                    self.ui.send(command);
                }
            }
            ShellEvent::RemoveEffect(row) => {
                self.ui.send(crate::rack::remove_effect(row));
            }
            ShellEvent::CloseScreen => {
                // The screen goes away and nothing waits for a click any more.
                self.signals.screen.set(Screen::None);
                self.signals.plugin_confirm.set(None);
            }
            ShellEvent::RescanPlugins => {
                self.ui.send(Command::RescanPlugins);
            }
            ShellEvent::PluginAction(id, action) => {
                self.plugin_action(id.clone(), *action);
            }
        });

        event.map(|window_event: &WindowEvent, _| {
            if let WindowEvent::KeyDown(code, _) = window_event
                && let Some(action) = self.action_for(*code, modifiers)
            {
                run_action(&self.ui, &self.signals, action);
            }
            if let WindowEvent::WindowClose = window_event {
                // The close policy decides what the window does. `CloseNow` closes; the
                // two asking decisions open the confirmation panel, which arrives with
                // the project flows (Task 33) — until then the window closes.
                let decision = self.ui.with_model(close_policy::decide);
                if decision != CloseDecision::CloseNow {
                    tracing::debug!(?decision, "the window closes without asking");
                }
            }
        });
    }
}

/// Carries out one action.
///
/// The toolbar buttons and the keyboard shortcuts both come here, so the two can never
/// do different things.
pub(crate) fn run_action(ui: &Ui, signals: &Signals, action: UiAction) {
    match action {
        UiAction::Run(command) => {
            ui.send(command);
        }
        UiAction::TogglePlay => {
            // The transport's button does not know the state; the window does, exactly
            // as the space bar's shortcut does.
            let command = ui.with_model(shortcuts::toggle_play);
            ui.send(command);
        }
        UiAction::OpenProject => open_project(ui),
        UiAction::ImportStems => import_stems(ui),
        UiAction::ExportMix => export_mix(ui),
        // The flows that arrive with the project and plugin screens.
        UiAction::NewProject => {
            ui.set_status(
                Severity::Info,
                "Creating a new project is not available yet.",
            );
        }
        UiAction::OpenPlugins => {
            // The panel is over the shell, and the list is asked for once: the catalog
            // answers with the plugins it knows.
            signals.screen.set(Screen::Plugins);
            signals.plugin_confirm.set(None);
            ui.send(Command::ListPlugins);
        }
        UiAction::OpenSettings => {
            ui.set_status(Severity::Info, "The settings are not available yet.");
        }
        UiAction::OpenLegacyImport => {
            ui.set_status(
                Severity::Info,
                "Importing an old project is not available yet.",
            );
        }
    }
}

/// Asks for a project folder and opens it.
fn open_project(ui: &Ui) {
    let start = ui.with_model(|model| {
        model
            .project
            .as_ref()
            .and_then(|project| project.path.as_ref())
            .and_then(|path| path.parent())
            .map(Path::to_path_buf)
    });
    let Some(path) = ui.dialogs().pick_folder("Open a project", start.as_deref()) else {
        return;
    };
    ui.send(Command::OpenProject {
        path,
        read_only: false,
    });
}

/// Asks for audio files and imports them into the open project.
fn import_stems(ui: &Ui) {
    let files = ui.dialogs().pick_files("Import audio", None);
    if files.is_empty() {
        return;
    }
    ui.send(Command::ImportStems(files));
}

/// Asks where the mix should be written and renders it there.
fn export_mix(ui: &Ui) {
    let Some(path) = ui.dialogs().save_file("Export the mix", "mix.wav", None) else {
        return;
    };
    ui.send(Command::ExportMix(Box::new(ExportRequest {
        path,
        format: ExportFormat::Float32,
        mode: ExportMode::Peak,
        target_lufs: -23.0,
        ceiling_db: -1.0,
    })));
}

/// The key the app binds, if any.
fn key_name(code: Code) -> Option<KeyName> {
    match code {
        Code::Space => Some(KeyName::Space),
        Code::KeyZ => Some(KeyName::Z),
        Code::KeyY => Some(KeyName::Y),
        Code::KeyS => Some(KeyName::S),
        Code::KeyO => Some(KeyName::O),
        Code::KeyI => Some(KeyName::I),
        Code::KeyN => Some(KeyName::N),
        Code::KeyE => Some(KeyName::E),
        _ => None,
    }
}

/// The chord the key press means, if the app binds the key at all.
fn chord(code: Code, modifiers: Modifiers) -> Option<Chord> {
    Some(Chord {
        code: key_name(code)?,
        ctrl_or_cmd: ctrl_or_cmd(&modifiers),
        shift: modifiers.shift(),
    })
}

/// Whether the platform's "command" modifier is held: Cmd on macOS, Ctrl everywhere
/// else.
fn ctrl_or_cmd(modifiers: &Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.logo()
    } else {
        modifiers.ctrl()
    }
}

/// Closes the window after the given time.
///
/// The deadline is checked on every sync tick as well, so a stalled event loop cannot
/// stretch "two seconds" into minutes, and the window closes exactly once.
fn arm_close(cx: &mut Context, deadline: Instant) {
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
        gui::Ticker::after(&mut cx, delay, move |cx| {
            if !flag.replace(true) {
                cx.emit(WindowEvent::WindowClose);
            }
        });
    });
}

/// The wall-clock half of the window's close.
struct Deadline {
    /// When the window closes.
    deadline: Instant,
    /// Whether the window has already been closed.
    closed: Rc<Cell<bool>>,
}

impl Model for Deadline {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &gui::SyncTick, _| {
            if Instant::now() >= self.deadline && !self.closed.replace(true) {
                cx.emit(WindowEvent::WindowClose);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys the app binds, and only those.
    #[test]
    fn the_bound_keys_are_the_ones_the_shortcut_table_names() {
        let bound = [
            (Code::Space, KeyName::Space),
            (Code::KeyZ, KeyName::Z),
            (Code::KeyY, KeyName::Y),
            (Code::KeyS, KeyName::S),
            (Code::KeyO, KeyName::O),
            (Code::KeyI, KeyName::I),
            (Code::KeyN, KeyName::N),
            (Code::KeyE, KeyName::E),
        ];
        for (code, name) in bound {
            assert_eq!(key_name(code), Some(name), "{code:?}");
        }
        assert_eq!(key_name(Code::KeyQ), None);
        assert_eq!(key_name(Code::F1), None);
    }

    /// The chord of a key press carries the modifiers the shortcut table expects.
    #[test]
    fn a_chord_carries_the_modifiers() {
        let plain = chord(Code::Space, Modifiers::empty()).expect("the space bar is bound");
        assert_eq!(
            plain,
            Chord {
                code: KeyName::Space,
                ctrl_or_cmd: false,
                shift: false
            }
        );
        let shifted = chord(Code::KeyZ, Modifiers::SHIFT).expect("Z is bound");
        assert!(shifted.shift && !shifted.ctrl_or_cmd);
        let with_modifier = chord(Code::KeyS, Modifiers::CTRL).expect("S is bound");
        assert!(with_modifier.ctrl_or_cmd && !with_modifier.shift);
        assert_eq!(
            chord(Code::KeyQ, Modifiers::CTRL),
            None,
            "a key the app does not bind is no chord"
        );
    }
}
