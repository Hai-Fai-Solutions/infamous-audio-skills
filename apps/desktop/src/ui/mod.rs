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

pub mod bottom;
pub mod editor;
pub mod legacy;
pub mod mixer;
pub mod plugins;
pub mod projects;
pub mod rack;
pub mod region_export;
pub mod region_strip;
pub mod settings;
pub mod state;
pub mod statusbar;
pub mod toolbar;
pub mod transport;
pub mod widgets;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use infamous_adapter_legacy_import::legacy_projects_dir;
use infamous_application::{Command, Event as AppEvent};
use infamous_domain::{PluginId, RegionId, SlotId, StemId};
use infamous_ui_kit::gui;
use infamous_ui_kit::theme::ThemeId;
use infamous_units::FrameCount;
use vizia::prelude::*;

use crate::bootstrap::Runtime;
use crate::close_policy::{self, CloseDecision};
use crate::controls::{Control, Controls};
use crate::dialogs::{Dialogs, NativeDialogs};
use crate::editor::{BottomTab, Gesture};
use crate::flows::{self, DropBatcher, Guarded, NewProjectDraft, PendingAction, UnsavedChoice};
use crate::legacy::LegacyDraft;
use crate::model::{AppModel, Severity};
use crate::options::Cli;
use crate::plugin_rows::{PluginAction, PluginClick, plugin_click};
use crate::pump::{Pump, SystemClock};
use crate::rack::{EffectChoice, RackTarget, SlotRow};
use crate::region_strip::{RegionExportDraft, StripMsg, strip_command};
use crate::shortcuts::{self, Chord, KeyName, UiAction};

use state::{LegacyReportView, RackPanel, Signals, Ui};

/// The stylesheet of the shell.
///
/// It is compiled into the binary, so the window looks the same wherever the app is
/// started from. The colours are the ui-kit's tokens and nothing else (decision U13).
const SHELL_CSS: &str = include_str!("../../assets/shell.css");

/// How long the window waits for another dropped file before it imports the batch.
///
/// A drop of twenty files is one command, not twenty (spec section 4).
const DROP_IDLE: Duration = Duration::from_millis(100);

/// How many ticks pass between two runs of the slow half of the heartbeat.
///
/// The heartbeat ticks thirty times a second, so the slow half runs about every two
/// seconds. It is where the recovery of a lost device happens: opening a device takes
/// as long as the device needs, and the 30 Hz tick must never wait for that (spec S12).
const MAINTENANCE_EVERY: u32 = 60;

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
    /// The report of the last import of an old project.
    Report,
    /// The confirmation of unsaved work.
    ConfirmUnsaved,
    /// The recovery of a newer autosave.
    Recovery,
    /// The export dialog of the selected region (spec section 6): kind,
    /// repetitions and format, run with the export settings.
    RegionExport,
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
    /// Show one tab of the bottom area (spec W5): the tab buttons ask for it.
    ShowTab(BottomTab),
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
    /// The name in the New-project panel changed.
    DraftName(String),
    /// The New-project panel wants the folder the project is created in.
    ChooseProjectFolder,
    /// The New-project panel's Create button was pressed.
    CreateProject,
    /// The Open-project panel wants a project folder.
    ChooseProjectToOpen,
    /// Open the project at this folder.
    OpenProject(PathBuf),
    /// The user answered the question about the unsaved changes.
    UnsavedChoice(UnsavedChoice),
    /// Recover the newer autosave.
    Recover,
    /// Keep the saved version and drop the offer.
    KeepSavedVersion,
    /// Open the project that another instance holds open, read-only.
    OpenReadOnly,
    /// Refuse the read-only offer.
    DismissReadOnly,
    /// The import panel wants the old project folder.
    ChooseLegacySource,
    /// The import panel wants the folder the new project is created in.
    ChooseLegacyParent,
    /// The import panel's Import button was pressed.
    ImportLegacy,
    /// The user wants to see the report of the last import.
    OpenLegacyReport,
    /// The report of the last import is dismissed.
    DismissLegacyReport,
    /// The settings screen wants the settings that were edited.
    ApplySettings,
    /// The settings screen is closed without applying anything.
    CancelSettings,
    /// The name of the audio device changed.
    DeviceName(String),
    /// The settings screen wants the folder the projects are created in.
    ChooseProjectsFolder,
    /// The Editor tab's own controls ask for something (zoom, fit, follow, lane
    /// height, the wheel, the lanes area's width, a click on a waveform).
    Editor(editor::EditorMsg),
    /// The region strip's controls ask for something about the selected region
    /// (rename, colour, loop flag, loop playback, a stem toggle, delete, and the
    /// export dialog, which opens itself).
    RegionStrip(StripMsg),
    /// The export dialog's Export button: run this draft (spec section 6).
    ExportRegion(RegionExportDraft),
}

/// Opens the window and runs the app until the window is closed.
///
/// The runtime stays on the main thread: it owns the engine, whose plugin instances
/// belong to that thread for their whole life (spec S5).
pub fn launch(runtime: Runtime, cli: &Cli, home: &Path) -> anyhow::Result<()> {
    let mut settings = runtime.settings.clone();
    let notices = runtime.startup_notices.clone();
    // The command line wins over the stored setting: the user asked for this theme
    // now. The setting follows it, so that the settings screen shows the theme the
    // window really uses.
    if cli.light {
        settings.ui.light_theme = true;
    }
    let theme = if settings.ui.light_theme {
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
    let ui = Ui::new(pump, dialogs, home.to_path_buf());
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
    // The catalogue's plugins: the rack offers the enabled ones, so the model must
    // know them from the start and not only after the plugin manager has been
    // opened.
    ui.list_plugins();
    let (status_entity, transport_entity) = build_tree(cx, &signals, ui);
    // The files that were dropped on the window: they are batched, so a drop of twenty
    // files is one command.
    let drops = Rc::new(RefCell::new(DropBatcher::new(DROP_IDLE)));
    let shell = Shell {
        ui: ui.clone(),
        signals,
        status_entity,
        transport_entity,
        pending_project: Rc::new(RefCell::new(project)),
        title: Rc::new(RefCell::new(String::new())),
        drops: Rc::clone(&drops),
        ticks: Rc::new(Cell::new(0)),
        status_classes: Rc::new(Cell::new((false, false, false))),
        transport_idle: Rc::new(Cell::new(None)),
    };

    // The root model: the keyboard shortcuts and the close request.
    cx.with_current(Entity::root(), |cx| {
        Root {
            ui: ui.clone(),
            signals,
            drops,
            text_field: Rc::new(Cell::new(Entity::null())),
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

/// The window's tree: the toolbar, the top area, the bottom area and the status bar.
///
/// The top area holds the transport and the mixer; the bottom area holds the Editor
/// and Rack tabs (spec W5). The splitter between the two areas is fixed in v1 — the
/// bottom area takes 45 % of the height, at least 220 px (follow-up G7 makes it
/// draggable). The transport's own view lives in [`transport`].
fn build_tree(cx: &mut Context, signals: &Signals, ui: &Ui) -> (Entity, Entity) {
    let status_entity = Rc::new(Cell::new(Entity::null()));
    let capture = Rc::clone(&status_entity);
    let transport_entity = Rc::new(Cell::new(Entity::null()));
    let capture_transport = Rc::clone(&transport_entity);
    let signals = *signals;
    let ui = ui.clone();
    // The settings screen is over the shell, so it needs its own handle.
    let settings_ui = ui.clone();

    gui::column(cx, move |cx| {
        toolbar::build(cx, signals);
        let top_ui = ui.clone();
        gui::row(cx, move |cx| {
            capture_transport.set(transport::build(cx, signals, top_ui.clone()).entity());
            mixer::build(cx, signals, top_ui.clone()).class("shell-region");
        })
        .class("shell-top");
        bottom::build(cx, signals, ui.clone()).class("shell-bottom");
        capture.set(statusbar::build(cx, signals));
    })
    .class("shell-window")
    .width(Stretch(1.0))
    .height(Stretch(1.0));

    // The screens that are over the shell: they are children of the window's root, so
    // that they cover the whole window.
    plugins::build(cx, signals);
    projects::build(cx, signals);
    legacy::build(cx, signals);
    settings::build(cx, signals, settings_ui);
    region_export::build(cx, signals);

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
    /// The files that were dropped on the window.
    drops: Rc<RefCell<DropBatcher>>,
    /// How many ticks the window has drawn; the slow half of the heartbeat runs on it.
    ticks: Rc<Cell<u32>>,
    /// The classes the status line carries, as they were last set.
    ///
    /// A class that is set again and again asks for a style pass, and a style pass
    /// draws the window again: the heartbeat must not do that thirty times a second.
    status_classes: Rc<Cell<(bool, bool, bool)>>,
    /// Whether the transport was dimmed the last time the heartbeat looked at it.
    transport_idle: Rc<Cell<Option<bool>>>,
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
        // The slow half of the heartbeat: the recovery of a lost device opens the device
        // again, which takes as long as the device needs. It must not run in the 30 Hz
        // tick, so it runs every few seconds instead.
        let ticks = self.ticks.get() + 1;
        self.ticks.set(ticks);
        if ticks.is_multiple_of(MAINTENANCE_EVERY) {
            self.ui.maintenance();
        }
        // The files that were dropped on the window are imported as one batch, when no
        // new file arrived for a moment.
        if let Some(files) = self.drops.borrow_mut().take_ready(Instant::now())
            && let Some(command) = flows::import_command(files)
        {
            self.ui.send(command);
        }
        // The heartbeat changes the views, so the window must be redrawn: without the
        // redraw the new state stays on the screen's old picture until the user does
        // something, and the rack's "+ effect" button would never appear.
        if self.refresh(cx) {
            cx.needs_redraw();
        }
    }

    /// Writes the model into the signals the views read.
    ///
    /// Answers whether anything really changed: the heartbeat runs thirty times a
    /// second, and the window is only redrawn when there is something new to show.
    fn refresh(&self, cx: &mut EventContext) -> bool {
        let mut changed = false;
        // An autosave that is newer than the stored project is taken out of the model and
        // kept in a signal: the panel shows it until the user decides.
        if let Some(path) = self.ui.take_recovery_offer() {
            self.signals.recovery.set(Some(path));
            if self.signals.screen.get() == Screen::None {
                self.signals.screen.set(Screen::Recovery);
            }
            changed = true;
        }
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
            strips_rebuilds,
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
            // parameters of the slot the user picked. The header is the rule of
            // `crate::rack`, so the window and the tests read the same thing.
            let target = crate::rack::rack_target(model);
            let rack_header = crate::rack::rack_header(model);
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
                model.strips_rebuilds,
                model.selected_stem,
                rack_header,
                rack_rows,
                model.selected_slot,
                rack_panel,
                crate::plugin_rows::plugin_rows(model),
                model.settings.plugins.allow_third_party,
            )
        });

        // Everything below is written **only when it really changed**.
        //
        // The heartbeat runs thirty times a second, and a signal that is written every
        // time rebuilds the view that reads it: the label of the status line is laid
        // out again and the window is drawn again for nothing. The work of the window
        // has to follow what changed, not the clock.
        changed |= set_if_changed(&self.signals.status, status);
        changed |= set_if_changed(&self.signals.has_status, has_status);
        changed |= set_if_changed(&self.signals.severity, severity.to_owned());
        changed |= set_if_changed(&self.signals.jobs, jobs);
        changed |= set_if_changed(&self.signals.dsp, dsp);
        changed |= set_if_changed(&self.signals.project, project);
        changed |= set_if_changed(&self.signals.controls, controls);
        // The playhead: it moves while the transport plays, and it stands still when
        // nothing plays.
        changed |= set_if_changed(&self.signals.transport_time, transport_time);
        changed |= set_if_changed(&self.signals.transport_playing, transport_playing); // The strips of the mixer are written only when the structure of the project
        // really changed: the mixer rebuilds its strips when the list changes, and the
        // heartbeat runs 30 times a second. The model counts the rebuilds, so the
        // window does not even look at the strips when nothing changed.
        if self.signals.strips_rebuilds.get() != strips_rebuilds {
            let strips = self.ui.with_model(|model| model.strips.clone());
            self.signals.strips.set(strips);
            self.signals.strips_rebuilds.set(strips_rebuilds);
        }
        set_if_changed(&self.signals.selected_stem, selected_stem);
        // The rack's own lists are written only when they really changed: the rack
        // rebuilds its rows and its panel when they do, and a drag must not replace the
        // widget under the pointer.
        set_if_changed(&self.signals.rack_header, rack_header);
        set_if_changed(&self.signals.rack_rows, rack_rows);
        set_if_changed(&self.signals.rack_selected, rack_selected);
        set_if_changed(&self.signals.rack_panel, rack_panel);
        // Which of the bottom area's tabs is open. It is the editor's own decision —
        // a tab button or a stem's effects in the mixer changed it — and the views
        // read it from the signal (spec W5).
        set_if_changed(&self.signals.bottom_tab, self.ui.editor().tab);
        // The editor's own state: the viewport is synced with the model and the width
        // the lanes area reported (`EditorMsg::Width` went into the editor state), and
        // everything the timeline draws comes back as signals.
        let width = self.ui.editor().width_px();
        let (viewport, lanes, region_labels, playhead, loop_range, lane_px, follow, rate) =
            self.ui.with_model(|model| {
                self.ui.editor().sync(model, width);
                let viewport = self.ui.editor().viewport;
                let lane_px = self.ui.editor().lane.px();
                let follow = self.ui.editor().follow;
                (
                    viewport,
                    crate::editor::lane_views(model),
                    crate::editor::region_labels(model),
                    model.transport.position.0,
                    model
                        .transport
                        .loop_region
                        .map(|loop_region| (loop_region.start().0, loop_region.end().0)),
                    lane_px,
                    follow,
                    model.transport.sample_rate.0,
                )
            });
        changed |= set_if_changed(&self.signals.viewport, viewport);
        changed |= set_if_changed(&self.signals.lanes, lanes);
        changed |= set_if_changed(&self.signals.region_labels, region_labels);
        // The region the strip under the lanes shows: written only when the selection
        // or the region itself really changed (the strip binds to it).
        let selected_region = self
            .ui
            .with_model(|model| model.selected_region_view().cloned());
        changed |= set_if_changed(&self.signals.selected_region, selected_region);
        changed |= set_if_changed(&self.signals.playhead, playhead);
        changed |= set_if_changed(&self.signals.loop_range, loop_range);
        changed |= set_if_changed(&self.signals.lane_px, lane_px);
        changed |= set_if_changed(&self.signals.follow, follow);
        changed |= set_if_changed(&self.signals.rate, rate);
        // The plugin list is written only when it really changed: the panel rebuilds
        // its rows when it does, and the heartbeat runs 30 times a second.
        set_if_changed(&self.signals.plugin_rows, plugin_rows);
        set_if_changed(&self.signals.allow_third_party, allow_third_party);
        // The recent projects of the settings, and the live message under the name field
        // of the New-project panel.
        let recents = self.ui.with_model(flows::recent_projects);
        set_if_changed(&self.signals.recents, recents);
        // The report of the last import of an old project. It stays in the model until
        // the user dismisses it, and the status bar offers it for as long as it is
        // there. The signal is written only when the report really changed, so the
        // panel is not rebuilt on every tick.
        let report = self.ui.with_model(|model| {
            model
                .legacy_report
                .as_ref()
                .map(|(source, report)| LegacyReportView::of(source, report))
        });
        let has_report = report.is_some();
        set_if_changed(&self.signals.legacy_report, report);
        set_if_changed(&self.signals.has_legacy_report, has_report);
        // What the settings screen shows about its draft: the note about the settings
        // that need a restart and the folder the projects are created in. It is
        // written only when it really changed, so the panel's texts are rewritten when
        // the user edits something and not thirty times a second.
        let settings = self.ui.settings_view();
        if self.signals.settings.get() != settings {
            self.signals.settings.set(settings);
            changed = true;
        }
        let name_error = NewProjectDraft {
            name: self.signals.draft_name.get(),
            parent: self.signals.draft_parent.get(),
            rate_index: self.signals.draft_rate.get(),
        }
        .name_error()
        .unwrap_or_default();
        set_if_changed(&self.signals.name_error, name_error);

        // The colour of the status line follows the severity.
        self.set_severity_classes(cx, severity);

        // The transport is idle exactly when it is not enabled: the model says there
        // is nothing to play.
        self.set_transport_idle(cx, !controls.get(Control::Transport));

        // The title of the window follows the project.
        let mut last = self.title.borrow_mut();
        if *last != title {
            *last = title.clone();
            changed = true;
            cx.emit(WindowEvent::SetTitle(title));
        }
        changed
    }

    /// Sets the classes of the status line, but only when the severity really moved.
    ///
    /// `toggle_class` marks the view for a style pass whether the class changed or
    /// not, and a style pass lays the whole window out again and draws it again. The
    /// heartbeat runs thirty times a second, so the classes are only touched when the
    /// severity really moved: an idle window must not be drawn again for nothing.
    fn set_severity_classes(&self, cx: &mut EventContext, severity: &str) {
        let classes = (
            severity == "info",
            severity == "warning",
            severity == "error",
        );
        if self.status_classes.get() == classes {
            return;
        }
        self.status_classes.set(classes);
        cx.with_current(self.status_entity, |cx| {
            cx.toggle_class("info", classes.0);
            cx.toggle_class("warning", classes.1);
            cx.toggle_class("error", classes.2);
        });
    }

    /// Dims the transport when there is nothing to play, but only when that changed.
    ///
    /// The same rule as the status line's classes: `toggle_class` asks for a style
    /// pass, and a style pass draws the window again.
    fn set_transport_idle(&self, cx: &mut EventContext, idle: bool) {
        if self.transport_idle.get() == Some(idle) {
            return;
        }
        self.transport_idle.set(Some(idle));
        cx.with_current(self.transport_entity, |cx| {
            cx.toggle_class("transport-idle", idle);
        });
    }
}

/// The window's root model: the keyboard shortcuts, the close request and the actions
/// the views send.
struct Root {
    /// The running app.
    ui: Ui,
    /// The signals the views read and the root writes.
    signals: Signals,
    /// The files that were dropped on the window.
    drops: Rc<RefCell<DropBatcher>>,
    /// The entity that claimed the keyboard for a text field, if one did.
    ///
    /// A field destroyed while focused never reports focus loss — Vizia queues the
    /// `FocusOut` at the entity it is detaching, and the report is dropped with it
    /// (round-3 review) — so the window compares this with the entity that has the
    /// keyboard now and releases the shortcuts when they differ.
    text_field: Rc<Cell<Entity>>,
}

impl Root {
    /// The action the key press means, if any.
    ///
    /// While a text field has the keyboard the model says so (`text_focus`) and no
    /// chord acts — review focus 7: typing a name must not play the song.
    fn action_for(&self, code: Code, modifiers: Modifiers) -> Option<UiAction> {
        let chord = chord(code, modifiers)?;
        self.ui
            .with_model(|model| shortcuts::action_for(chord, model))
    }

    /// Runs an action that may throw the open project away.
    ///
    /// The unsaved changes are asked about first: the user may lose work otherwise. The
    /// rule is the one of the close policy (`crate::close_policy`), so the window asks the
    /// same question in the same places.
    fn guarded(&self, action: PendingAction) {
        match self.ui.with_model(|model| flows::guard(model, action)) {
            Guarded::Proceed(action) => self.perform(action),
            Guarded::Ask(action) => {
                self.signals.pending.set(Some(action));
                self.signals.screen.set(Screen::ConfirmUnsaved);
            }
        }
    }

    /// Carries out the action that waited for an answer.
    fn perform(&self, action: PendingAction) {
        match action {
            PendingAction::New(command) => {
                if self.ui.send(command) {
                    self.signals.screen.set(Screen::None);
                }
            }
            PendingAction::Open(command) => {
                let path = match &command {
                    Command::OpenProject { path, .. } => Some(path.clone()),
                    _ => None,
                };
                if self.ui.send(command) {
                    self.signals.locked.set(None);
                    self.signals.screen.set(Screen::None);
                } else if let Some(path) = path
                    && let Some(error) = self.ui.last_error()
                    && flows::offers_read_only(&error)
                {
                    // Another instance holds the project open: the user may read it
                    // anyway, but not write it. The panel that offers it is the open
                    // panel, so the window shows it.
                    self.signals.locked.set(Some(path));
                    self.signals.screen.set(Screen::OpenProject);
                }
            }
            PendingAction::Legacy(command) => {
                if self.ui.send(command) {
                    self.signals.screen.set(Screen::None);
                } else {
                    // The import failed: the panel stays open, so the user may fix the
                    // choice and try again. The error is on the status line.
                    self.signals.screen.set(Screen::Legacy);
                }
            }
            // The window closes for real: the caller emits the close request.
            PendingAction::Quit => {}
        }
    }

    /// The user answered the question about the unsaved changes.
    ///
    /// Returns whether the window should close for real.
    fn answer(&self, choice: UnsavedChoice) -> bool {
        let Some(pending) = self.signals.pending.get() else {
            return false;
        };
        let Some(steps) = flows::unsaved_steps(choice) else {
            // Cancel: nothing happens at all, and the panel goes away.
            self.signals.pending.set(None);
            self.signals.screen.set(Screen::None);
            return false;
        };
        for step in steps {
            if !self.ui.send(step) {
                // The save failed: the project is still open and still unsaved. The panel
                // stays, so the user may try again or throw the changes away.
                return false;
            }
        }
        self.signals.pending.set(None);
        match pending {
            PendingAction::Quit => true,
            other => {
                self.perform(other);
                false
            }
        }
    }

    /// Creates the project the New-project panel describes.
    fn create_project(&self) {
        let draft = NewProjectDraft {
            name: self.signals.draft_name.get(),
            parent: self.signals.draft_parent.get(),
            rate_index: self.signals.draft_rate.get(),
        };
        match draft.finish(&|path: &Path| path.exists()) {
            Ok(command) => {
                self.signals.form_error.set(String::new());
                self.guarded(PendingAction::New(command));
            }
            Err(error) => {
                self.signals.form_error.set(error.to_string());
            }
        }
    }

    /// What the import panel says right now.
    fn legacy_draft(&self) -> LegacyDraft {
        LegacyDraft {
            source: self.signals.legacy_source.get(),
            parent: self.signals.legacy_parent.get(),
            rate_index: self.signals.legacy_rate.get(),
        }
    }

    /// Imports the old project the import panel describes.
    ///
    /// The unsaved changes of the open project are asked about first: the import opens
    /// a new project, which would throw the open one away.
    fn import_legacy(&self) {
        match self.legacy_draft().finish() {
            Ok(command) => {
                self.signals.form_error.set(String::new());
                self.guarded(PendingAction::Legacy(command));
            }
            Err(error) => {
                self.signals.form_error.set(error.to_string());
            }
        }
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

    /// What the Editor tab's own controls ask for: zoom, fit, follow, the lane height,
    /// the wheel, the lanes area's width and a click on a waveform.
    ///
    /// Every message lands in [`editor::EditorState`] — the editor's own headless
    /// state — except the waveform click, which becomes a seek through the viewport
    /// the state holds.
    fn editor_msg(&self, msg: editor::EditorMsg, modifiers: &Modifiers) {
        match msg {
            editor::EditorMsg::ZoomIn => self.ui.editor().zoom_centre(editor::ZOOM_STEP),
            editor::EditorMsg::ZoomOut => self.ui.editor().zoom_centre(1.0 / editor::ZOOM_STEP),
            editor::EditorMsg::Fit => self.ui.editor().viewport.fit(),
            editor::EditorMsg::ToggleFollow => self.ui.editor().toggle_follow(),
            editor::EditorMsg::Lane(lane) => self.ui.editor().lane = lane,
            editor::EditorMsg::Wheel { dx, dy, at_px } => {
                let action = crate::editor::wheel_action(
                    dx,
                    dy,
                    ctrl_or_cmd(modifiers),
                    modifiers.shift(),
                    at_px,
                );
                self.ui.editor().apply_wheel(action);
            }
            editor::EditorMsg::Width(px) => self.ui.editor().note_width(px),
            editor::EditorMsg::SeekAt(px) => {
                let frame = self.ui.editor().viewport.frame_at(px);
                self.ui.send(Command::Seek(FrameCount(frame)));
            }
        }
    }

    /// What the region strip asks for.
    ///
    /// The export dialog opens itself (a dialog is not a command); everything else is
    /// a command about the selected region, decided headlessly in
    /// [`crate::region_strip::strip_command`].
    fn region_strip(&self, msg: &StripMsg) {
        if matches!(msg, StripMsg::OpenExport) {
            let draft = self.ui.with_model(|model| {
                let region = model.selected_region_view()?;
                Some(RegionExportDraft::for_region(
                    region,
                    &model.settings.export,
                ))
            });
            if let Some(draft) = draft {
                // The draft first: the dialog's panel is built from it when the
                // screen signal changes.
                self.signals.region_export.set(Some(draft));
                self.signals.screen.set(Screen::RegionExport);
            }
            return;
        }
        let command = self.ui.with_model(|model| {
            let region = model.selected_region_view()?;
            let stems: Vec<StemId> = model.strips.iter().map(|strip| strip.id).collect();
            strip_command(msg, region, &stems)
        });
        if let Some(command) = command {
            self.ui.send(command);
        }
    }

    /// Whether a text field still has the keyboard (round-3 review note).
    ///
    /// A field destroyed while focused never reports focus loss, so the window
    /// notices it itself: the entity that claimed the keyboard is not the one that
    /// has it now, and the suspension ends here instead of lasting forever.
    fn release_stale_text_focus(&self, cx: &EventContext) {
        if self.ui.with_model(|model| model.text_focus) && self.text_field.get() != cx.focused() {
            self.ui.set_text_focus(false);
            self.text_field.set(Entity::null());
        }
    }

    /// A text field took (`focused`) or lost the keyboard.
    ///
    /// Taking it remembers the entity the report is about — the field's text box, the
    /// one the check above compares with.
    fn note_text_focus(&self, cx: &EventContext, focused: bool) {
        if focused {
            self.text_field.set(cx.focused());
            self.ui.set_text_focus(true);
        } else {
            self.ui.set_text_focus(false);
            self.text_field.set(Entity::null());
        }
    }
}

impl Model for Root {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        // A text field that disappears while it has the keyboard never reports focus
        // loss — Vizia queues the `FocusOut` at the entity it is detaching, and the
        // report is dropped with it (round-3 review note). So before anything else,
        // the window checks that the keyboard is still on the field that claimed it
        // and releases the shortcuts when it is not: the strip or the lanes rebuilt,
        // the selected region changed, a rename closed its field.
        self.release_stale_text_focus(cx);
        // The modifiers are read before the event is mapped: the mapping closure cannot
        // borrow the context.
        let modifiers = *cx.modifiers();
        // The window closes for real only when the user said so; the mapping closure
        // cannot emit the close request, so it says so here.
        let mut close_now = false;
        // The theme the settings screen wants: the mapping closure cannot emit the
        // theme event, so it says so here.
        let mut theme: Option<ThemeId> = None;
        // What a text field reported about the keyboard (review focus 7). It is only
        // *collected* here and applied after the maps: a mapping closure cannot borrow
        // the context, and noting who holds it reads the focus through it.
        let mut text_focus: Option<bool> = None;

        // A dialog of the platform takes the keyboard with it: the button that
        // opened it must not stay focused, or the next Space press would open the
        // dialog again and the import would run a second time.
        let mut opened_a_dialog = false;
        event.map(|shell_event: &ShellEvent, _| match shell_event {
            ShellEvent::Action(action) => {
                opened_a_dialog = action.opens_a_dialog();
                run_action(&self.ui, &self.signals, action.clone());
            }
            ShellEvent::DismissStatus => self.ui.dismiss_status(),
            ShellEvent::SelectStem(stem) => {
                // Picking a stem's effects (the `M ▾` control, or the strip's name)
                // shows the Rack tab: its chain is that stem's now (spec W5).
                self.ui.editor().stem_selected();
                self.ui.select_stem(*stem);
            }
            ShellEvent::ShowTab(tab) => self.ui.editor().show(*tab),
            ShellEvent::Editor(msg) => self.editor_msg(*msg, &modifiers),
            ShellEvent::RegionStrip(msg) => self.region_strip(msg),
            ShellEvent::ExportRegion(draft) => {
                // The dialog runs the draft with the export settings and closes: the
                // command's own events (or its error on the status line) say the rest.
                let command = self
                    .ui
                    .with_model(|model| draft.request(&model.settings.export));
                self.ui.send(command);
                self.signals.screen.set(Screen::None);
            }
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
                self.signals.pending.set(None);
                self.signals.locked.set(None);
            }
            ShellEvent::RescanPlugins => {
                self.ui.send(Command::RescanPlugins);
            }
            ShellEvent::PluginAction(id, action) => {
                self.plugin_action(id.clone(), *action);
            }
            ShellEvent::DraftName(text) => {
                self.signals.draft_name.set(text.clone());
            }
            ShellEvent::ChooseProjectFolder => {
                opened_a_dialog = true;
                let start = self
                    .ui
                    .with_model(|model| model.settings.projects_dir.clone());
                if let Some(folder) = self
                    .ui
                    .dialogs()
                    .pick_folder("Project location", start.as_deref())
                {
                    self.signals.draft_parent.set(Some(folder));
                }
            }
            ShellEvent::CreateProject => {
                self.create_project();
            }
            ShellEvent::ChooseProjectToOpen => {
                opened_a_dialog = true;
                let start = self.ui.with_model(projects_dir);
                if let Some(folder) = self
                    .ui
                    .dialogs()
                    .pick_folder("Open a project", start.as_deref())
                {
                    self.guarded(PendingAction::Open(flows::open_project_command(
                        folder, false,
                    )));
                }
            }
            ShellEvent::OpenProject(path) => {
                self.guarded(PendingAction::Open(flows::open_project_command(
                    path.clone(),
                    false,
                )));
            }
            ShellEvent::UnsavedChoice(choice) => {
                close_now = self.answer(*choice);
            }
            ShellEvent::Recover => {
                if let Some(path) = self.signals.recovery.get() {
                    self.signals.recovery.set(None);
                    self.signals.screen.set(Screen::None);
                    // The project was just opened clean, so there is nothing to ask
                    // about.
                    self.ui.send(Command::OpenRecovered { path });
                }
            }
            ShellEvent::KeepSavedVersion => {
                // The unsaved work is thrown away: the autosave that holds it goes with
                // it, so the offer of the recovery does not come back on every open.
                self.ui.send(flows::discard_autosave_command());
                self.signals.recovery.set(None);
                self.signals.screen.set(Screen::None);
            }
            ShellEvent::OpenReadOnly => {
                if let Some(path) = self.signals.locked.get() {
                    self.guarded(PendingAction::Open(flows::open_project_command(path, true)));
                }
            }
            ShellEvent::DismissReadOnly => {
                self.signals.locked.set(None);
            }
            ShellEvent::ChooseLegacySource => {
                opened_a_dialog = true;
                // The chooser starts in the folder the old Python version kept its
                // projects in.
                let start = legacy_projects_dir(self.ui.home());
                if let Some(folder) = self.ui.dialogs().pick_folder("Old project", Some(&start)) {
                    self.signals.legacy_source.set(Some(folder));
                }
            }
            ShellEvent::ChooseLegacyParent => {
                opened_a_dialog = true;
                // The chooser starts in the projects folder of the settings, or in the
                // home folder of the user.
                let settings_dir = self
                    .ui
                    .with_model(|model| model.settings.projects_dir.clone());
                let start = self
                    .legacy_draft()
                    .suggested_parent(settings_dir.as_deref(), self.ui.home());
                if let Some(folder) = self
                    .ui
                    .dialogs()
                    .pick_folder("New project location", Some(&start))
                {
                    self.signals.legacy_parent.set(Some(folder));
                }
            }
            ShellEvent::ImportLegacy => {
                self.import_legacy();
            }
            ShellEvent::OpenLegacyReport => {
                if self.ui.with_model(|model| model.legacy_report.is_some()) {
                    self.signals.screen.set(Screen::Report);
                }
            }
            ShellEvent::DismissLegacyReport => {
                self.ui.dismiss_legacy_report();
                self.signals.screen.set(Screen::None);
            }
            ShellEvent::ApplySettings => {
                // The whole draft goes to the application: the settings handler writes
                // it to the settings file and says which values it had to replace.
                if let Some(draft) = self.ui.settings_draft() {
                    let command = draft.borrow().command();
                    self.ui.send(command);
                }
                self.ui.end_settings();
                self.signals.screen.set(Screen::None);
            }
            ShellEvent::CancelSettings => {
                // The light/dark switch takes effect at once, so cancelling has to put
                // the theme back.
                let light = self.ui.theme_at_open();
                self.ui.set_theme_light(light);
                theme = Some(if light { ThemeId::Light } else { ThemeId::Dark });
                self.ui.end_settings();
                self.signals.screen.set(Screen::None);
            }
            ShellEvent::DeviceName(name) => {
                if let Some(draft) = self.ui.settings_draft() {
                    draft.borrow_mut().set_device(name);
                }
            }
            ShellEvent::ChooseProjectsFolder => {
                opened_a_dialog = true;
                // The chooser starts in the folder the settings name, or in the home
                // folder of the user.
                let start = self
                    .ui
                    .with_model(|model| model.settings.projects_dir.clone());
                if let Some(folder) = self
                    .ui
                    .dialogs()
                    .pick_folder("Projects folder", start.as_deref())
                    && let Some(draft) = self.ui.settings_draft()
                {
                    draft.borrow_mut().set_projects_dir(Some(folder));
                }
            }
        });

        // The theme the window shows is the one the settings screen switched to.
        event.map(|theme_event: &gui::ThemeEvent, _| {
            if let gui::ThemeEvent::Select(theme) = theme_event {
                self.ui.set_theme_light(*theme == ThemeId::Light);
            }
        });

        // A text field that has the keyboard says so: the app-level shortcuts must
        // not act while the user types (review focus 7). The ui-kit's `TextField`
        // reports it as its own `TextFieldFocus` — it consumes the `TextEvent` of
        // the box inside it — and a plain `Textbox` as the bubbling `TextEvent`
        // itself; the two never arrive for the same field.
        event.map(|focus: &gui::TextFieldFocus, _| text_focus = Some(focus.0));
        event.map(|text_event: &TextEvent, _| match text_event {
            TextEvent::StartEdit => text_focus = Some(true),
            TextEvent::EndEdit => text_focus = Some(false),
            _ => {}
        });

        // The timeline's gestures: the ruler and the region bar emit them upward and
        // this is where they become commands (the round-4 review note: Task 18 owns
        // `Gesture::try_from`, Task 20 — this handler — owns `TimelineEvent →
        // Command`). A click selects first, then every command the gesture asks for is
        // sent in order; the region a create drag added is noted back into the editor
        // so the drags that follow resize *that* region.
        event.map(|timeline: &gui::TimelineEvent, _| {
            if let gui::TimelineEvent::RegionClicked(key) = timeline {
                self.ui.select_region(Some(RegionId(*key)));
            }
            let Ok(gesture) = Gesture::try_from(timeline.clone()) else {
                return;
            };
            let commands = self
                .ui
                .with_model(|model| self.ui.editor().commands_for(gesture, model));
            for command in commands {
                let adds = matches!(command, Command::AddRegion { .. });
                if self.ui.send(command)
                    && adds
                    && let Some(id) = self.ui.with_model(|model| model.selected_region)
                {
                    self.ui.editor().note_event(&AppEvent::RegionAdded(id));
                }
            }
        });

        event.map(|window_event: &WindowEvent, meta| {
            if let WindowEvent::KeyDown(code, _) = window_event
                && self.signals.screen.get() == Screen::None
                && let Some(action) = self.action_for(*code, modifiers)
            {
                run_action(&self.ui, &self.signals, action);
            }
            if let WindowEvent::Drop(DropData::File(path)) = window_event {
                // The files of a drop are batched: the heartbeat imports them as one
                // command when no new file arrived for a moment.
                self.drops.borrow_mut().push(path.clone(), Instant::now());
            }
            if let WindowEvent::WindowClose = window_event {
                // The close policy decides what the window does. `CloseNow` closes; the
                // two asking decisions keep the window open and ask the user first.
                let decision = self.ui.with_model(close_policy::decide);
                match decision {
                    CloseDecision::CloseNow => {}
                    CloseDecision::AskSaveOrDiscard => {
                        meta.consume();
                        self.signals.pending.set(Some(PendingAction::Quit));
                        self.signals.screen.set(Screen::ConfirmUnsaved);
                    }
                    CloseDecision::AskJobsRunning => {
                        meta.consume();
                        self.ui.set_status(
                            Severity::Warning,
                            "Wait for the running jobs to finish, then close the window again.",
                        );
                    }
                }
            }
        });

        // The field's report, applied now that the context is free again.
        if let Some(focused) = text_focus {
            self.note_text_focus(cx, focused);
        }

        if opened_a_dialog {
            // The focus goes back to the window itself: no button stays focused, so
            // no key press can re-run the action that opened the dialog.
            cx.with_current(Entity::root(), |cx| cx.focus());
        }

        if close_now {
            // The window closes for real: the project is saved or closed already, so the
            // close policy lets it go this time.
            cx.emit(WindowEvent::WindowClose);
        }

        if let Some(theme) = theme {
            // The theme is a class on the window's root: the kit's theme manager puts
            // it there as soon as it hears the event.
            cx.emit(gui::ThemeEvent::Select(theme));
        }
    }
}

/// Writes `value` into `signal`, but only when it really changed.
///
/// The heartbeat runs thirty times a second, and `Signal::set` has no equality
/// short-circuit: a signal that is written every time rebuilds the view that reads
/// it — the label is laid out again and the window is drawn again — for a value that
/// did not move. The work of the window has to follow what changed, not the clock.
///
/// Returns whether the signal was written.
fn set_if_changed<T: PartialEq + Clone + 'static>(signal: &Signal<T>, value: T) -> bool {
    if signal.get() != value {
        signal.set(value);
        true
    } else {
        false
    }
}

/// Where the file chooser starts: the folder of the open project, or the setting.
fn projects_dir(model: &AppModel) -> Option<PathBuf> {
    model
        .project
        .as_ref()
        .and_then(|project| project.path.as_ref())
        .and_then(|path| path.parent())
        .map(Path::to_path_buf)
        .or_else(|| model.settings.projects_dir.clone())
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
        UiAction::OpenProject => {
            // The panel holds the folder chooser and the recent list.
            signals.locked.set(None);
            signals.screen.set(Screen::OpenProject);
        }
        UiAction::ImportStems => import_stems(ui),
        UiAction::ExportMix => export_mix(ui),
        // The flows that arrive with the project and plugin screens.
        UiAction::NewProject => {
            // The panel holds the name, the folder and the sample rate.
            signals.form_error.set(String::new());
            signals.name_error.set(String::new());
            signals.screen.set(Screen::NewProject);
        }
        UiAction::OpenPlugins => {
            // The panel is over the shell, and the list is asked for once: the catalog
            // answers with the plugins it knows.
            signals.screen.set(Screen::Plugins);
            signals.plugin_confirm.set(None);
            ui.send(Command::ListPlugins);
        }
        UiAction::OpenSettings => {
            // The panel edits a draft of the settings and applies it when the user
            // says so.
            signals.screen.set(Screen::Settings);
        }
        UiAction::OpenLegacyImport => {
            // The panel holds the old project, the destination and the sample rate.
            signals.form_error.set(String::new());
            signals.screen.set(Screen::Legacy);
        }
    }
}

/// Asks for audio files and imports them into the open project.
fn import_stems(ui: &Ui) {
    let files = ui.dialogs().pick_files("Import audio", None);
    let Some(command) = flows::import_command(files) else {
        return;
    };
    ui.send(command);
}

/// Asks where the mix should be written and renders it there.
///
/// The name the chooser suggests is the name of the project, and the export defaults are
/// the ones of the settings.
fn export_mix(ui: &Ui) {
    let (suggested, start) = ui.with_model(|model| {
        let start = model
            .project
            .as_ref()
            .and_then(|project| project.path.as_ref())
            .map(|path| path.join("exports"));
        (flows::suggested_export_name(model), start)
    });
    let Some(path) = ui
        .dialogs()
        .save_file("Export the mix", &suggested, start.as_deref())
    else {
        return;
    };
    let Some(command) = ui.with_model(|model| flows::export_command(model, path)) else {
        return;
    };
    ui.send(command);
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
        Code::Comma => Some(KeyName::Comma),
        Code::Delete => Some(KeyName::Delete),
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
            (Code::Comma, KeyName::Comma),
            (Code::Delete, KeyName::Delete),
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

#[cfg(all(test, feature = "gui-tests"))]
mod gui_tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::cell::Cell;
    use std::rc::Rc;

    use infamous_ui_kit::gui::testing::Harness;

    use super::*;

    /// **The heartbeat writes a signal only when the value really changed.**
    ///
    /// `Signal::set` has no equality short-circuit: a signal that is written every
    /// time rebuilds the view that reads it — the label is laid out again and the
    /// window is drawn again — for a value that did not move. The heartbeat runs
    /// thirty times a second, so this is the difference between an idle window that
    /// costs nothing and one that burns a core.
    #[test]
    fn a_signal_that_did_not_change_is_not_written_again() {
        let mut harness = Harness::new();
        let signal = Signal::new("idle".to_owned());
        let rebuilds = Rc::new(Cell::new(0));
        let counter = Rc::clone(&rebuilds);
        Binding::new(harness.cx(), signal, move |cx| {
            counter.set(counter.get() + 1);
            Label::new(cx, signal.get());
        });
        assert_eq!(rebuilds.get(), 1, "the binding is built once");

        // Thirty heartbeats that change nothing.
        for _ in 0..30 {
            assert!(
                !set_if_changed(&signal, "idle".to_owned()),
                "a value that did not change is not written again"
            );
        }
        harness.sync();
        assert_eq!(
            rebuilds.get(),
            1,
            "the view is not rebuilt for a value that did not change"
        );

        // A value that really changed.
        assert!(
            set_if_changed(&signal, "playing".to_owned()),
            "a value that changed is written"
        );
        harness.sync();
        assert_eq!(
            rebuilds.get(),
            2,
            "the view is rebuilt when the value changed"
        );
    }

    /// The app the root talks to: a fake audio device and no project yet.
    fn app(root: &std::path::Path) -> Ui {
        let runtime = match crate::bootstrap::build(crate::bootstrap::Options {
            paths: crate::paths::Paths::under(root),
            fake_audio: true,
            allow_third_party_override: None,
            writer: None,
        }) {
            Ok(runtime) => runtime,
            Err(error) => panic!("the app builds: {error}"),
        };
        Ui::new(
            Pump::new(
                runtime,
                AppModel::new(Default::default()),
                Box::new(SystemClock),
            ),
            std::rc::Rc::new(crate::dialogs::NativeDialogs::new()),
            root.to_path_buf(),
        )
    }

    /// A 440 Hz stereo tone as a WAV file: the fixture the imports of the region
    /// strip's glue need (`hound` is the workspace's test WAV writer, the same one
    /// `tests/headless.rs` builds its tones with).
    fn tone(path: &std::path::Path, rate: u32, frames: u32) {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for n in 0..frames {
            let v = ((2.0 * std::f32::consts::PI * 440.0 * n as f32 / rate as f32).sin()
                * 0.5
                * 32_767.0) as i16;
            writer.write_sample(v).unwrap();
            writer.write_sample(v).unwrap();
        }
        writer.finalize().unwrap();
    }

    /// A project with **two imported stems** — the fixture the region strip's glue
    /// needs (the join over `model.selected_region_view` and `model.strips`). The
    /// imports run as the real jobs they are; nothing here waits on the model
    /// directly, only on the heartbeat that carries the results.
    fn a_project_with_two_stems(root: &std::path::Path) -> Ui {
        let ui = app(root);
        let projects = root.join("projects");
        std::fs::create_dir_all(&projects).unwrap();
        assert!(ui.send(Command::NewProject {
            name: infamous_domain::ProjectName::new("Song").unwrap(),
            parent: projects,
            sample_rate: infamous_units::SampleRate(48_000),
        }));
        std::fs::create_dir_all(root.join("in")).unwrap();
        let kick = root.join("in/kick.wav");
        let snare = root.join("in/snare.wav");
        // Half a second each: the region the tests drag (0…24 000) reaches exactly the
        // project's end, which is as far as `Project::add_region` lets a region go.
        tone(&kick, 48_000, 24_000);
        tone(&snare, 48_000, 24_000);
        assert!(ui.send(Command::ImportStems(vec![kick, snare])));
        let deadline = Instant::now() + Duration::from_secs(10);
        while ui.with_model(|model| model.stems.len()) < 2 {
            assert!(
                Instant::now() < deadline,
                "the import did not produce two stems: {:?}",
                ui.with_model(|model| model.stems.clone())
            );
            ui.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        ui
    }

    /// A region over `start…end` with the selection, through the Root's own
    /// `TimelineEvent` handler (the same gesture the round-10 review test walks).
    fn a_selected_region(
        harness: &mut Harness,
        ui: &Ui,
        start: u64,
        end: u64,
    ) -> infamous_domain::RegionId {
        harness.send(Entity::root(), gui::TimelineEvent::RegionGestureBegin);
        harness.send(
            Entity::root(),
            gui::TimelineEvent::RegionDrag(infamous_ui_kit::timeline::DragOutcome::Create {
                start,
                end,
            }),
        );
        harness.send(Entity::root(), gui::TimelineEvent::RegionGestureEnd);
        ui.with_model(|model| {
            model
                .selected_region_view()
                .expect("the new region is the selected one")
                .id
        })
    }

    /// A harness with the root model built on the window's root entity.
    ///
    /// `pub(super)` so the panels' own suites (`ui::mixer`, …) can build the same root:
    /// a field only reports focus through it, so a test that asserts `model.text_focus`
    /// has to run under the real [`Root`].
    pub(super) fn rooted(harness: &mut Harness, ui: &Ui) -> Signals {
        let signals = Signals::new();
        let drops = Rc::new(RefCell::new(DropBatcher::new(DROP_IDLE)));
        harness.cx().with_current(Entity::root(), |cx| {
            Root {
                ui: ui.clone(),
                signals,
                drops,
                text_field: Rc::new(Cell::new(Entity::null())),
            }
            .build(cx);
        });
        signals
    }

    /// Every entity in the subtree of `entity` that carries `class`.
    fn with_class(harness: &mut Harness, entity: Entity, class: &str) -> Vec<Entity> {
        EventContext::new_with_current(harness.cx(), entity).get_entities_by_class(class)
    }

    /// **A cancelled drag through the Root's `TimelineEvent` handler records no undo
    /// step** (round-10 review note): the two halves — `TimelineEvent → [BeginGesture,
    /// CancelGesture]` in `editor.rs` and the history side in the application — are
    /// glued by this handler, and only this test walks the glue with a real pump. The
    /// contrast (a drag that ends normally *is* one step) makes the assertion mean
    /// something.
    #[test]
    fn a_cancelled_drag_through_the_root_records_no_undo_step() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = Harness::new();
        let ui = app(root.path());
        let projects = root.path().join("projects");
        std::fs::create_dir_all(&projects).unwrap();
        assert!(ui.send(Command::NewProject {
            name: infamous_domain::ProjectName::new("Song").unwrap(),
            parent: projects,
            sample_rate: infamous_units::SampleRate(48_000),
        }));
        let _signals = rooted(&mut harness, &ui);

        // A drag that ends normally records one step and one region.
        harness.send(Entity::root(), gui::TimelineEvent::RegionGestureBegin);
        harness.send(
            Entity::root(),
            gui::TimelineEvent::RegionDrag(infamous_ui_kit::timeline::DragOutcome::Create {
                start: 0,
                end: 24_000,
            }),
        );
        harness.send(Entity::root(), gui::TimelineEvent::RegionGestureEnd);
        assert!(
            ui.with_model(|model| model.history.can_undo),
            "the committed drag is one undo step"
        );
        assert_eq!(ui.with_model(|model| model.regions.len()), 1);
        ui.send(Command::Undo);
        let before = ui.with_model(|model| (model.history, model.regions.len()));

        // The same drag, cancelled mid-way: the history and the regions stay as they
        // were — no undo step, no region.
        harness.send(Entity::root(), gui::TimelineEvent::RegionGestureBegin);
        harness.send(
            Entity::root(),
            gui::TimelineEvent::RegionDrag(infamous_ui_kit::timeline::DragOutcome::Create {
                start: 100,
                end: 200,
            }),
        );
        harness.send(Entity::root(), gui::TimelineEvent::RegionGestureCancel);
        let after = ui.with_model(|model| (model.history, model.regions.len()));
        assert_eq!(
            before, after,
            "a cancelled drag leaves the undo history and the regions unchanged"
        );
    }

    /// **Picking a stem reaches the Rack tab through the heartbeat** (round-11 review
    /// note): `SelectStem` → `EditorState::stem_selected()` → `Shell::refresh` writes
    /// `bottom_tab`, the signal the bottom area's `Binding` reads. Breaking any link
    /// of that chain now fails here instead of hiding behind the disconnected pieces.
    #[test]
    fn picking_a_stem_opens_the_rack_tab_through_the_heartbeat() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = Harness::new();
        let ui = app(root.path());
        let signals = rooted(&mut harness, &ui);
        assert_eq!(signals.bottom_tab.get(), BottomTab::Editor);

        harness.send(Entity::root(), ShellEvent::SelectStem(StemId(1)));
        assert_eq!(
            ui.editor().tab,
            BottomTab::Rack,
            "the root opened the Rack tab"
        );

        // The heartbeat writes what the editor decided into the signal the Binding
        // reads. The status and transport entities the refresh would also touch were
        // never built here, so the classes it would set are preset.
        let shell = Shell {
            ui: ui.clone(),
            signals,
            status_entity: Entity::null(),
            transport_entity: Entity::null(),
            pending_project: Rc::new(RefCell::new(None)),
            title: Rc::new(RefCell::new(String::new())),
            drops: Rc::new(RefCell::new(DropBatcher::new(DROP_IDLE))),
            ticks: Rc::new(Cell::new(0)),
            status_classes: Rc::new(Cell::new((true, false, false))),
            transport_idle: Rc::new(Cell::new(Some(true))),
        };
        let mut cx = EventContext::new(harness.cx());
        shell.refresh(&mut cx);
        assert_eq!(
            signals.bottom_tab.get(),
            BottomTab::Rack,
            "the heartbeat wrote the tab the bottom area's Binding reads"
        );
    }

    /// **Round-3 review + review focus 7, through the real Root: a text field
    /// destroyed while focused never reports focus loss, so the window must release
    /// the keyboard itself.** While the field is there, Delete only types (the
    /// headless half is `shortcuts::tests::shortcuts_are_suspended_while_a_field_has_focus`);
    /// once the field is gone the same chord removes the selected region again (the
    /// headless half is `shortcuts::tests::taking_the_focused_field_away_releases_the_shortcuts`).
    #[test]
    fn a_focused_field_that_disappears_releases_the_shortcuts() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = Harness::new();
        let ui = app(root.path());
        let projects = root.path().join("projects");
        std::fs::create_dir_all(&projects).unwrap();
        assert!(ui.send(Command::NewProject {
            name: infamous_domain::ProjectName::new("Song").unwrap(),
            parent: projects,
            sample_rate: infamous_units::SampleRate(48_000),
        }));
        let _signals = rooted(&mut harness, &ui);
        // A region with the selection, so Delete has something to remove.
        harness.send(Entity::root(), gui::TimelineEvent::RegionGestureBegin);
        harness.send(
            Entity::root(),
            gui::TimelineEvent::RegionDrag(infamous_ui_kit::timeline::DragOutcome::Create {
                start: 0,
                end: 24_000,
            }),
        );
        harness.send(Entity::root(), gui::TimelineEvent::RegionGestureEnd);
        assert_eq!(ui.with_model(|model| model.regions.len()), 1);

        // A text field, clicked to the keyboard.
        let field =
            infamous_ui_kit::gui::TextField::new(harness.cx(), Signal::new("Verse".to_owned()), 64)
                .entity();
        harness.set_bounds(field, BoundingBox::from_min_max(0.0, 0.0, 200.0, 24.0));
        harness.click_at(10.0, 12.0);
        assert!(
            ui.with_model(|model| model.text_focus),
            "the field claimed the keyboard, so the shortcuts stand down"
        );

        // Delete with the field on the keyboard: it types, it does not remove.
        harness.send(Entity::root(), WindowEvent::KeyDown(Code::Delete, None));
        assert_eq!(
            ui.with_model(|model| model.regions.len()),
            1,
            "Delete while typing must not remove the region"
        );

        // The field disappears **while focused** — no focus-loss report arrives.
        harness.cx().remove(field);
        harness.send(Entity::root(), WindowEvent::MouseMove(0.0, 0.0));
        assert!(
            !ui.with_model(|model| model.text_focus),
            "the field that had the keyboard is gone: the suspension ends with it"
        );

        // The same chord acts again.
        harness.send(Entity::root(), WindowEvent::KeyDown(Code::Delete, None));
        assert_eq!(
            ui.with_model(|model| model.regions.len()),
            0,
            "Delete removes the selected region once the field is gone"
        );
    }

    /// **A rename committed with Enter through the real Root gives every shortcut
    /// back** (round-12 review): the field takes the keyboard the moment the
    /// double-click opens it
    /// (`editor::tests::a_lane_name_double_click_opens_the_rename_field_focused`), so
    /// Space and Delete stand down; the commit destroys the focused field, which
    /// never reports focus loss — the root itself releases the suspension when it
    /// sees the keyboard on an entity that is not the field that claimed it, and
    /// Delete removes the selected region again. (The headless half is
    /// `shortcuts::tests::taking_the_focused_field_away_releases_the_shortcuts`.)
    #[test]
    fn a_rename_committed_with_enter_gives_the_shortcuts_back() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = Harness::new();
        let ui = app(root.path());
        let projects = root.path().join("projects");
        std::fs::create_dir_all(&projects).unwrap();
        assert!(ui.send(Command::NewProject {
            name: infamous_domain::ProjectName::new("Song").unwrap(),
            parent: projects,
            sample_rate: infamous_units::SampleRate(48_000),
        }));
        let signals = rooted(&mut harness, &ui);
        // A region with the selection, so Delete has something to remove.
        harness.send(Entity::root(), gui::TimelineEvent::RegionGestureBegin);
        harness.send(
            Entity::root(),
            gui::TimelineEvent::RegionDrag(infamous_ui_kit::timeline::DragOutcome::Create {
                start: 0,
                end: 24_000,
            }),
        );
        harness.send(Entity::root(), gui::TimelineEvent::RegionGestureEnd);
        assert_eq!(ui.with_model(|model| model.regions.len()), 1);
        // One lane to rename: the panel is the real one, over the root's own signals.
        signals.lanes.set(vec![crate::editor::LaneView {
            stem: StemId(1),
            name: "stem 0".to_owned(),
            audible: true,
            wave: crate::editor::LaneWave::Preparing,
        }]);
        let panel = editor::build(harness.cx(), signals, ui.clone()).entity();

        // The double-click opens the rename field and hands it the keyboard.
        let name = with_class(&mut harness, panel, "lane-name");
        assert_eq!(name.len(), 1, "the lane shows its name as a label");
        harness.set_bounds(name[0], BoundingBox::from_min_max(0.0, 26.0, 120.0, 90.0));
        harness.click_at(60.0, 50.0);
        harness.click_at(60.0, 50.0);
        assert_eq!(
            with_class(&mut harness, panel, "lane-rename").len(),
            1,
            "the double-click opened the rename field"
        );
        assert!(
            ui.with_model(|model| model.text_focus),
            "the field that opened has the keyboard: the shortcuts stand down"
        );

        // Delete belongs to the field: it must not remove the region.
        harness.send(Entity::root(), WindowEvent::KeyDown(Code::Delete, None));
        assert_eq!(
            ui.with_model(|model| model.regions.len()),
            1,
            "Delete while renaming must not remove the region"
        );

        // The commit: the field closes and the rename goes out.
        harness.route(WindowEvent::CharInput('X'));
        harness.route(WindowEvent::KeyDown(Code::Enter, None));
        harness.sync();
        assert!(
            with_class(&mut harness, panel, "lane-rename").is_empty(),
            "the commit closed the field"
        );

        // The field that had the keyboard is gone and never reported the loss: the
        // next event through the root releases the suspension, and chords act again.
        harness.send(Entity::root(), WindowEvent::MouseMove(0.0, 0.0));
        assert!(
            !ui.with_model(|model| model.text_focus),
            "the field that had the keyboard is gone: the suspension ends with it"
        );
        harness.send(Entity::root(), WindowEvent::KeyDown(Code::Delete, None));
        assert_eq!(
            ui.with_model(|model| model.regions.len()),
            0,
            "Delete removes the selected region once the rename is committed"
        );
    }

    /// **The editor messages reach the viewport and the transport through the Root**
    /// (round-12 review): the panel only emits `ShellEvent::Editor(EditorMsg)` — the
    /// wheel carries the modifiers the root reads (Ctrl zooms, plain scrolls), the
    /// waveform click becomes a seek through the viewport the root's editor state
    /// holds — and without this test the two halves of that chain were never glued
    /// (the same hole round 10 condemned for the `TimelineEvent` chain). The panel's
    /// own half is
    /// `editor::tests::the_wheel_scrolls_the_timeline_and_the_shifted_wheel_scrolls_the_lanes`.
    #[test]
    fn the_editor_messages_reach_the_viewport_and_the_transport_through_the_root() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = Harness::new();
        let ui = app(root.path());
        let projects = root.path().join("projects");
        std::fs::create_dir_all(&projects).unwrap();
        assert!(ui.send(Command::NewProject {
            name: infamous_domain::ProjectName::new("Song").unwrap(),
            parent: projects,
            sample_rate: infamous_units::SampleRate(48_000),
        }));
        let _signals = rooted(&mut harness, &ui);

        // A timeline the viewport can move: fitted to 480 000 frames over 800 px, so
        // one pixel is 600 frames and a zoom leaves room to scroll.
        {
            let mut editor = ui.editor();
            editor.viewport.set_total(480_000);
            editor.viewport.set_width(800.0);
            editor.viewport.fit();
        }
        assert_eq!(ui.editor().viewport.frames_per_px(), 600.0);

        // A Ctrl notch zooms instead of scrolling — the root reads the modifiers and
        // zooms around the pointer (400 px into the timeline).
        *harness.backend.modifiers() = Modifiers::CTRL;
        harness.send(
            Entity::root(),
            ShellEvent::Editor(editor::EditorMsg::Wheel {
                dx: 0.0,
                dy: 1.0,
                at_px: 400.0,
            }),
        );
        *harness.backend.modifiers() = Modifiers::empty();
        {
            let viewport = ui.editor().viewport;
            assert_eq!(
                viewport.frames_per_px(),
                600.0 / 1.25,
                "the Ctrl notch zoomed in by one step"
            );
            assert_eq!(
                viewport.start(),
                240_000.0 - 400.0 * (600.0 / 1.25),
                "the zoom kept the pointer's frame at the pointer"
            );
        }

        // A plain notch scrolls the timeline by one notch (60 px) at the pointer.
        harness.send(
            Entity::root(),
            ShellEvent::Editor(editor::EditorMsg::Wheel {
                dx: 0.0,
                dy: -1.0,
                at_px: 400.0,
            }),
        );
        assert_eq!(
            ui.editor().viewport.start(),
            48_000.0 + 60.0 * 480.0,
            "one notch scrolls 60 px of timeline"
        );

        // A click on a waveform becomes a seek at the frame the viewport maps the px
        // to — and the transport goes there.
        harness.send(
            Entity::root(),
            ShellEvent::Editor(editor::EditorMsg::SeekAt(380.0)),
        );
        assert_eq!(
            ui.with_model(|model| model.transport.position),
            FrameCount(ui.editor().viewport.frame_at(380.0)),
            "the click's pixel became a seek through the viewport"
        );
    }

    /// **The Root turns the region strip's messages into commands about the model**
    /// (round-13 review): [`Root::region_strip`] — the join over
    /// `model.selected_region_view` and `model.strips` — was glued and reached the
    /// pump in **no test at all**, `Command::RenameRegion` most of all. The messages
    /// act on the *region* and leave the stems of the project alone; a stem's own
    /// rename (the mixer's `rename_commit`) is the mirror and leaves the regions
    /// alone.
    #[test]
    fn the_region_strips_messages_reach_the_pump_through_the_root() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = Harness::new();
        let ui = a_project_with_two_stems(root.path());
        let _signals = rooted(&mut harness, &ui);
        let region = a_selected_region(&mut harness, &ui, 0, 24_000);
        let stems: Vec<StemId> =
            ui.with_model(|model| model.stems.iter().map(|stem| stem.id).collect());
        assert_eq!(stems.len(), 2, "the fixture has two stems");
        let first_name = ui.with_model(|model| model.stems[0].name.clone());

        // A stem's toggle in the strip: the region's own stem set, through the pump.
        harness.send(
            Entity::root(),
            ShellEvent::RegionStrip(StripMsg::ToggleStem(stems[0])),
        );
        assert_eq!(
            ui.with_model(|model| model.regions[0].stems.clone()),
            std::collections::BTreeSet::from([stems[1]]),
            "the toggle reached the pump: the region heard exactly the other stem"
        );
        assert_eq!(
            ui.with_model(|model| model.stems[0].name.clone()),
            first_name,
            "the toggle leaves the stem names alone"
        );

        // The rename: the region's name changes and no stem's does.
        harness.send(
            Entity::root(),
            ShellEvent::RegionStrip(StripMsg::Rename("X".to_owned())),
        );
        assert_eq!(
            ui.with_model(|model| model.regions[0].id),
            region,
            "the renamed region is the selected one"
        );
        assert_eq!(
            ui.with_model(|model| model.regions[0].name.clone()),
            "X",
            "the rename reached the pump"
        );
        assert_eq!(
            ui.with_model(|model| model.stems[0].name.clone()),
            first_name,
            "a region rename leaves the stem names alone"
        );

        // The mirror: a stem's rename (the mixer's own commit closure) leaves the
        // regions alone.
        harness.send(
            Entity::root(),
            ShellEvent::Action(UiAction::Run(Command::RenameStem {
                stem: stems[0],
                name: "kick".to_owned(),
            })),
        );
        assert_eq!(
            ui.with_model(|model| model.stems[0].name.clone()),
            "kick",
            "the stem rename reached the pump"
        );
        assert_eq!(
            ui.with_model(|model| model.regions[0].name.clone()),
            "X",
            "a stem rename leaves the region names alone"
        );
    }

    /// **The strip's `Export…` opens the dialog on a draft of the selected region**
    /// (round-13 review): the draft is written into the signal **before** the screen,
    /// so the dialog's panel — built when the screen signal changes — finds it there.
    #[test]
    fn the_exports_button_opens_the_dialog_on_a_draft_of_the_selected_region() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = Harness::new();
        let ui = a_project_with_two_stems(root.path());
        let signals = rooted(&mut harness, &ui);
        let region = a_selected_region(&mut harness, &ui, 0, 24_000);

        harness.send(
            Entity::root(),
            ShellEvent::RegionStrip(StripMsg::OpenExport),
        );

        let draft = signals
            .region_export
            .get()
            .expect("the strip wrote the draft the dialog is built from");
        assert_eq!(
            draft,
            ui.with_model(|model| RegionExportDraft::for_region(
                model
                    .selected_region_view()
                    .expect("the region is still selected"),
                &model.settings.export,
            )),
            "the draft is the dialog's start for the selected region and the settings"
        );
        assert_eq!(draft.region, region, "the draft is about that region");
        assert_eq!(
            signals.screen.get(),
            Screen::RegionExport,
            "the dialog opens over the draft"
        );
    }

    /// **The dialog's draft runs the export and closes the screen** (round-13
    /// review): `ShellEvent::ExportRegion` → `draft.request(&model.settings.export)`
    /// → the pump → the render job, and the screen goes with it. The dialog's own
    /// half — that Export sends the draft it holds — is
    /// `region_export::tests::the_dialog_sends_its_draft_and_cancel_closes_the_screen`.
    #[test]
    fn the_export_dialogs_draft_runs_the_export_and_closes_the_screen() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = Harness::new();
        let ui = a_project_with_two_stems(root.path());
        let signals = rooted(&mut harness, &ui);
        a_selected_region(&mut harness, &ui, 0, 24_000);

        // The dialog, opened by the strip with a draft of its own: two repetitions of
        // the half-second region, so the render is exactly one second long.
        let draft = ui.with_model(|model| RegionExportDraft {
            repetitions: 2,
            ..RegionExportDraft::for_region(
                model
                    .selected_region_view()
                    .expect("the region is selected"),
                &model.settings.export,
            )
        });
        signals.region_export.set(Some(draft));
        signals.screen.set(Screen::RegionExport);

        harness.send(Entity::root(), ShellEvent::ExportRegion(draft));
        assert_eq!(
            signals.screen.get(),
            Screen::None,
            "the export closes the screen it came from"
        );

        // The render happens on a worker thread; the heartbeat takes its result.
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ui.with_model(|model| {
            model
                .status
                .as_ref()
                .is_some_and(|status| status.text.starts_with("Exported"))
        }) {
            assert!(
                Instant::now() < deadline,
                "the export never finished: {:?}",
                ui.with_model(|model| model.status.clone())
            );
            ui.tick();
            std::thread::sleep(Duration::from_millis(5));
        }

        // The command ran: one mixdown of 2 × 24 000 frames is in the project's
        // exports folder.
        let exports = root.path().join("projects/Song.infamous/exports");
        let files: Vec<std::path::PathBuf> = std::fs::read_dir(&exports)
            .unwrap_or_else(|error| panic!("no exports folder at {}: {error}", exports.display()))
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1, "one file: {files:?}");
        let reader = hound::WavReader::open(&files[0]).unwrap();
        assert!(
            (i64::from(reader.duration()) - 48_000).abs() < 100,
            "{} frames — two repetitions of the region",
            reader.duration()
        );
    }

    /// **A plain `Textbox` reports its keyboard through the bubbling `TextEvent`**
    /// (review focus 7's other half): the ui-kit's `TextField` answers as its own
    /// `TextFieldFocus`, but the window's own fields — the project name
    /// (`ui/projects.rs`) and the audio device (`ui/settings.rs`) — are raw
    /// `Textbox`es, and the Root listens for both reports so the shortcuts stand
    /// down for either.
    #[test]
    fn a_plain_textbox_under_the_root_reports_the_keyboard() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = Harness::new();
        let ui = app(root.path());
        let _signals = rooted(&mut harness, &ui);

        let field = Textbox::new(harness.cx(), Signal::new("Song".to_owned())).entity();
        harness.set_bounds(field, BoundingBox::from_min_max(0.0, 0.0, 200.0, 24.0));
        harness.click_at(10.0, 12.0);
        assert!(
            ui.with_model(|model| model.text_focus),
            "the plain Textbox started editing: the shortcuts stand down for it too"
        );
    }

    /// **A modal screen open and no field focused must swallow the app's chords**
    /// (follow-up G11): `action_for` only consults `model.text_focus`, so with a
    /// settings/export/confirm panel up and no field active a Space press would play
    /// or pause. The Root's key arm now asks `signals.screen == Screen::None` first.
    /// `Delete` is used here because its effect is synchronous; `Space` would need the
    /// audio thread's `Event::Played`, which is not what this guard is about.
    #[test]
    fn chords_are_suspended_while_a_modal_screen_is_open() {
        let root = tempfile::tempdir().unwrap();
        let mut harness = Harness::new();
        let ui = a_project_with_two_stems(root.path());
        let signals = rooted(&mut harness, &ui);
        let region = a_selected_region(&mut harness, &ui, 0, 12_000);
        assert_eq!(
            ui.with_model(|model| model.selected_region),
            Some(region),
            "the region is selected so Delete has a target"
        );

        signals.screen.set(Screen::Settings);
        harness.send(Entity::root(), WindowEvent::KeyDown(Code::Delete, None));
        assert_eq!(
            ui.with_model(|model| model.regions.len()),
            1,
            "Delete with a modal screen open must not remove the region"
        );

        // With the screen closed, Delete removes the selected region as usual.
        signals.screen.set(Screen::None);
        harness.send(Entity::root(), WindowEvent::KeyDown(Code::Delete, None));
        assert!(
            ui.with_model(|model| model.regions.is_empty()),
            "Delete with no screen open removes the selected region"
        );
    }
}
