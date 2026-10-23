//! State shared by all views: the pump (commands + model), the dialogs and the signals.
//!
//! The views never touch the pump: they send a command through [`Ui`] and read the
//! model through the signals. The heartbeat (the window's 30 Hz ticker) writes the
//! model into the signals, so a view never has to know that a pump exists.

use std::cell::{Cell, RefCell, RefMut};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use infamous_application::{AppError, Command, Event, ImportReport, Peak};
use infamous_domain::{AppSettings, RegionId, SlotId, StemId, StemMix};
use vizia::prelude::Signal;

use crate::bindings::{SessionIo, StripKey};
use crate::controls::Controls;
use crate::dialogs::Dialogs;
use crate::editor::{BottomTab, EditorState};
use crate::flows::PendingAction;
use crate::legacy::ReportLine;
use crate::model::{AppModel, Severity};
use crate::plugin_rows::{PluginConfirm, PluginRow};
use crate::pump::Pump;
use crate::rack::{EffectChoice, EffectIo, RackTarget, SlotRow};
use crate::settings_draft::{SettingsDraft, restart_notice};

use super::Screen;

/// Cloneable handle to the running app.
#[derive(Clone)]
pub struct Ui {
    pump: Rc<RefCell<Pump>>,
    dialogs: Rc<dyn Dialogs>,
    home: PathBuf,
    /// The settings the app **started** with.
    ///
    /// They are what the next start would use, so they are what a setting that only
    /// takes effect at a restart is compared with. They never change while the app
    /// runs.
    started_with: AppSettings,
    /// The settings being edited, while the settings screen is open.
    draft: Rc<RefCell<Option<Rc<RefCell<SettingsDraft>>>>>,
    /// The theme the window shows: the light one or the dark one.
    theme_light: Rc<Cell<bool>>,
    /// The theme the window showed when the settings screen opened.
    ///
    /// Cancel goes back to it: the light/dark switch takes effect at once, so it has
    /// to be undone when the user throws the draft away.
    theme_at_open: Rc<Cell<bool>>,
    /// What the Editor tab decides: the viewport, the lane height, the follow mode and
    /// which of the bottom area's tabs is open (spec W5).
    ///
    /// The window's views share it like they share the dialogs: it belongs to the
    /// window, not to the model, so it lives beside the pump and not inside it.
    editor: Rc<RefCell<EditorState>>,
}

impl Ui {
    /// A handle over the given pump and dialogs.
    ///
    /// The pump stays on the thread that built it: the engine's plugin instances belong
    /// to that thread for their whole life (spec S5).
    ///
    /// `home` is the home folder of the user: the projects of the old Python version
    /// live in it, so the window knows where the import of an old project starts.
    pub fn new(pump: Pump, dialogs: Rc<dyn Dialogs>, home: PathBuf) -> Self {
        // The settings the app started with are the ones the model runs with: the
        // composition root loaded and sanitized them before the window opened.
        let started_with = pump.model().settings.clone();
        let theme_light = started_with.ui.light_theme;
        Self {
            pump: Rc::new(RefCell::new(pump)),
            dialogs,
            home,
            started_with,
            draft: Rc::new(RefCell::new(None)),
            theme_light: Rc::new(Cell::new(theme_light)),
            theme_at_open: Rc::new(Cell::new(theme_light)),
            editor: Rc::new(RefCell::new(EditorState::new())),
        }
    }

    /// The Editor tab's own state: the viewport, the lane height, the follow mode and
    /// which of the bottom area's tabs is open (spec W5).
    ///
    /// The window's views and the root model share it: a tab button or a stem's
    /// effects in the mixer change it, and the heartbeat writes the open tab into
    /// [`Signals::bottom_tab`].
    pub fn editor(&self) -> RefMut<'_, EditorState> {
        self.editor.borrow_mut()
    }

    /// The settings the app started with.
    pub fn started_with(&self) -> &AppSettings {
        &self.started_with
    }

    /// Starts a new draft of the settings and remembers it.
    ///
    /// The draft is a copy of the settings the app runs with, so the settings screen
    /// always opens on what the app really uses.
    pub fn begin_settings(&self) -> Rc<RefCell<SettingsDraft>> {
        let settings = self.with_model(|model| model.settings.clone());
        let draft = Rc::new(RefCell::new(SettingsDraft::from(settings)));
        *self.draft.borrow_mut() = Some(draft.clone());
        // The theme the window shows now is the one Cancel goes back to.
        self.theme_at_open.set(self.theme_light.get());
        draft
    }

    /// The draft being edited, if the settings screen is open.
    pub fn settings_draft(&self) -> Option<Rc<RefCell<SettingsDraft>>> {
        self.draft.borrow().clone()
    }

    /// Throws the draft away: the settings screen is closed.
    pub fn end_settings(&self) {
        *self.draft.borrow_mut() = None;
    }

    /// The theme the window shows.
    pub fn theme_light(&self) -> bool {
        self.theme_light.get()
    }

    /// Remembers the theme the window shows.
    pub fn set_theme_light(&self, light: bool) {
        self.theme_light.set(light);
    }

    /// The theme the window showed when the settings screen opened.
    pub fn theme_at_open(&self) -> bool {
        self.theme_at_open.get()
    }

    /// What the settings screen shows about the draft.
    pub fn settings_view(&self) -> SettingsView {
        let Some(draft) = self.settings_draft() else {
            return SettingsView::default();
        };
        let draft = draft.borrow();
        SettingsView {
            restart_notice: restart_notice(&draft, &self.started_with),
            projects_dir: draft.settings().projects_dir.clone(),
        }
    }

    /// The home folder of the user.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Asks the catalogue for the plugins it knows.
    ///
    /// The model must know the plugins from the start: the rack offers the enabled
    /// ones, and without this list the rack offers nothing and no effect can be
    /// added at all. The plugin manager asks for the list again when it opens, so a
    /// plugin that is enabled or installed later is offered as well.
    pub fn list_plugins(&self) {
        self.pump.borrow_mut().list_plugins();
    }

    /// Sends a command; errors become the status line. Returns whether it succeeded.
    ///
    /// A project that was opened or created is **remembered in the recent list** here and
    /// nowhere else: the events of the command say which project it was, so no panel has
    /// to repeat itself.
    pub fn send(&self, command: Command) -> bool {
        let events = {
            let mut pump = self.pump.borrow_mut();
            pump.run_with_events(command)
        };
        let Some(events) = events else {
            return false;
        };
        for event in &events {
            if let Event::ProjectOpened { path, .. } = event {
                let mut pump = self.pump.borrow_mut();
                pump.run(Command::NoteRecentProject(path.clone()));
            }
        }
        true
    }

    /// The error of the last command that failed.
    pub fn last_error(&self) -> Option<AppError> {
        self.pump.borrow().last_error().cloned()
    }

    /// Takes the recovery offer out of the model, if there is one.
    ///
    /// The offer is taken exactly once: the panel that shows it keeps it in a signal, and
    /// the model does not offer it again.
    pub fn take_recovery_offer(&self) -> Option<PathBuf> {
        self.pump.borrow_mut().model_mut().take_recovery_offer()
    }

    /// Reads the model.
    pub fn with_model<T>(&self, read: impl FnOnce(&AppModel) -> T) -> T {
        read(self.pump.borrow().model())
    }

    /// One heartbeat.
    pub fn tick(&self) {
        self.pump.borrow_mut().tick();
    }

    /// The slow half of the heartbeat.
    ///
    /// It may take as long as it needs — the recovery of a lost device opens the device
    /// again — which is why it is not part of the 30 Hz tick.
    pub fn maintenance(&self) {
        self.pump.borrow_mut().maintenance();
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

    /// Forgets the report of the last import of an old project.
    ///
    /// The report stays in the model until the user dismisses it: the status bar
    /// offers it for as long as it is there.
    pub fn dismiss_legacy_report(&self) {
        self.pump.borrow_mut().model_mut().legacy_report = None;
    }

    /// Picks the stem the user selected.
    ///
    /// The rack shows the chain of the selected stem, so the slot that was picked belongs
    /// to another chain now: the selection of the slot is dropped with it.
    pub fn select_stem(&self, stem: StemId) {
        let mut pump = self.pump.borrow_mut();
        let model = pump.model_mut();
        model.select_stem(Some(stem));
        model.select_slot(None);
    }

    /// Picks the region the user clicked in the timeline.
    ///
    /// The selection is the model's (the region bar draws it, and Delete acts on it);
    /// the timeline's clicks arrive at the window's root as `TimelineEvent`s and land
    /// here.
    pub fn select_region(&self, region: Option<RegionId>) {
        self.pump.borrow_mut().model_mut().select_region(region);
    }

    /// Gives the keyboard of the window to a text field, or takes it back.
    ///
    /// While a field has it the app-level shortcuts stand down (review focus 7:
    /// typing a name must not play the song), and the window clears it itself when
    /// the focused field disappears (round 3: a field destroyed while focused never
    /// reports focus loss). See [`AppModel::set_text_focus`].
    pub fn set_text_focus(&self, text_focus: bool) {
        self.pump
            .borrow_mut()
            .model_mut()
            .set_text_focus(text_focus);
    }

    /// Picks the effect slot the user selected and asks for its parameters.
    ///
    /// The answer lands in the model's `effect_params`; a slot the engine cannot answer
    /// for leaves the panel empty and says so on the status line.
    pub fn select_slot(&self, slot: SlotId) {
        self.pump.borrow_mut().model_mut().select_slot(Some(slot));
        self.send(Command::GetEffectParams(slot));
    }

    /// Adds an effect to the rack's chain, picks it and asks for its parameters.
    ///
    /// The command's events say which slot the new effect got; that slot is the one the
    /// user wants to see, so it is picked and its parameters are asked for.
    pub fn add_effect(&self, target: RackTarget, choice: &EffectChoice) {
        let command = crate::rack::add_effect(target, choice);
        let Some(events) = self.pump.borrow_mut().run_with_events(command) else {
            return;
        };
        let Some(slot) = events.iter().find_map(|event| match event {
            Event::EffectAdded { slot, .. } => Some(*slot),
            _ => None,
        }) else {
            return;
        };
        self.select_slot(slot);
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
            // The stems are in id order, so the stem is found by bisection: a project
            // with many stems would otherwise cost a scan per widget and per tick.
            let at = model
                .stems
                .binary_search_by_key(&stem, |view| view.id)
                .ok()?;
            Some(model.stems[at].mix)
        })
    }

    fn peak_of(&self, stem: StemId) -> Peak {
        self.with_model(|model| {
            let at = model.stems.binary_search_by_key(&stem, |view| view.id).ok();
            at.map(|at| model.stems[at].peak).unwrap_or_default()
        })
    }

    fn master_peak(&self) -> Peak {
        self.with_model(|model| model.master.peak)
    }

    fn limiter_on(&self) -> bool {
        self.with_model(|model| model.master.safety_limiter)
    }
}

/// The rack's bindings talk to the running app through this handle.
///
/// The window's [`Ui`] is the one implementation: it reads the model and sends the
/// commands, so a binding never touches a port.
impl EffectIo for Ui {
    fn send(&self, command: Command) -> bool {
        Ui::send(self, command)
    }

    fn param_value(&self, slot: SlotId, id: u32) -> Option<f64> {
        self.with_model(|model| {
            model
                .effect_params
                .get(&slot)?
                .iter()
                .find(|param| param.id == id)
                .map(|param| param.value)
        })
    }
}

/// What the rack's header shows.
///
/// The type lives in [`crate::rack`], next to the rule that fills it: the header is a
/// pure function of the model, so the window and the tests read the same thing.
pub use crate::rack::RackHeader;

/// What the rack's parameter panel shows.
///
/// The panel is rebuilt when this changes — when another slot is picked or when the
/// plugin's list of parameters changes. A parameter that only *moves* does not rebuild
/// it, so a drag never replaces the widget under the pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RackPanel {
    /// The slot whose parameters are shown.
    pub slot: SlotId,
    /// What the slot is called.
    pub title: String,
    /// Whether the plugin is missing: not installed, not enabled or unknown.
    pub missing: bool,
    /// The ids of the parameters, in the plugin's order.
    pub ids: Vec<u32>,
}

/// What the report of the last import of an old project says.
///
/// The report is built once, when the import is over, and the panel reads it from
/// here: the views never hold the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyReportView {
    /// The old project folder that was read.
    pub source: PathBuf,
    /// The one-line summary of the report.
    pub summary: String,
    /// The lines of the report: the files that came along and the items that stayed.
    pub lines: Vec<ReportLine>,
}

impl LegacyReportView {
    /// The view of the report the model holds.
    pub fn of(source: &Path, report: &ImportReport) -> Self {
        Self {
            source: source.to_path_buf(),
            summary: crate::legacy::report_summary(report),
            lines: crate::legacy::report_lines(report),
        }
    }
}

/// What the settings screen shows about the draft.
///
/// The heartbeat writes it into a signal, so the texts of the panel follow the draft
/// without the panel holding it: the draft is a plain value, not a signal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SettingsView {
    /// The line about the settings that only take effect at the next start.
    pub restart_notice: String,
    /// Where the new and open dialogs start.
    pub projects_dir: Option<PathBuf>,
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
    /// How many times the model rebuilt the strips.
    ///
    /// The window watches this number instead of the list itself: the list of the
    /// strips is per-stem data, and the heartbeat must not touch it when nothing
    /// changed.
    pub strips_rebuilds: Signal<u64>,
    /// The stem the user picked; the mixer marks that strip as selected.
    pub selected_stem: Signal<Option<StemId>>,
    /// The rack's header: the chain it shows and the effects that may be added to it.
    pub rack_header: Signal<RackHeader>,
    /// The rack's rows: one per slot of the chain it shows.
    pub rack_rows: Signal<Vec<SlotRow>>,
    /// The slot the user picked; the rack marks that row as selected.
    pub rack_selected: Signal<Option<SlotId>>,
    /// What the rack's parameter panel shows.
    pub rack_panel: Signal<Option<RackPanel>>,
    /// Which tab of the bottom area is open (spec W5).
    ///
    /// Written by the heartbeat from [`crate::editor::EditorState::tab`]: the tab
    /// buttons and a stem's effects in the mixer change the editor's own state, and
    /// the views read it from here.
    pub bottom_tab: Signal<BottomTab>,
    /// The screen the window shows over the shell.
    ///
    /// The shell itself is [`Screen::None`]; the other screens are the modal panels
    /// inside the window (spec section 4).
    pub screen: Signal<Screen>,
    /// The plugins the plugin manager lists, one row per plugin.
    ///
    /// The list changes only when the catalog or the open project changes, so the
    /// panel rebuilds its rows when the list really changed and not on every tick.
    pub plugin_rows: Signal<Vec<PluginRow>>,
    /// The plugin action that waits for a second click, if there is one.
    pub plugin_confirm: Signal<Option<PluginConfirm>>,
    /// Whether third-party plugins may be listed at all.
    pub allow_third_party: Signal<bool>,
    /// The name the user typed in the New-project panel.
    pub draft_name: Signal<String>,
    /// The folder the new project is created in.
    pub draft_parent: Signal<Option<PathBuf>>,
    /// Which of the sample rates the New-project panel offers is chosen.
    pub draft_rate: Signal<usize>,
    /// The live message under the name field: empty when the name is fine.
    pub name_error: Signal<String>,
    /// The message of the last refusal of the New-project panel.
    pub form_error: Signal<String>,
    /// The action that waits for an answer about the unsaved changes.
    pub pending: Signal<Option<PendingAction>>,
    /// The recently opened projects, newest first.
    pub recents: Signal<Vec<PathBuf>>,
    /// The autosave that may be recovered, if the app found one.
    pub recovery: Signal<Option<PathBuf>>,
    /// The project that is locked by another instance and may be opened read-only.
    pub locked: Signal<Option<PathBuf>>,
    /// The old project folder the import panel reads.
    pub legacy_source: Signal<Option<PathBuf>>,
    /// The folder the new project of the import panel is created in.
    pub legacy_parent: Signal<Option<PathBuf>>,
    /// Which of the sample rates the import panel offers is chosen.
    pub legacy_rate: Signal<usize>,
    /// The report of the last import of an old project, if there is one.
    pub legacy_report: Signal<Option<LegacyReportView>>,
    /// Whether there is a report of an old import to look at.
    pub has_legacy_report: Signal<bool>,
    /// What the settings screen shows about the draft.
    ///
    /// It changes only when the draft really changes, so the panel's texts are
    /// rewritten when the user edits something and not thirty times a second.
    pub settings: Signal<SettingsView>,
    /// The region the strip under the lanes shows: the timeline's selection.
    ///
    /// Written by the heartbeat from
    /// [`crate::model::AppModel::selected_region_view`]: the strip binds to it, and
    /// without a selection it is `None` and no strip is built at all.
    pub selected_region: Signal<Option<crate::model::RegionView>>,
    /// The draft the region export dialog opens on.
    ///
    /// The strip's `Export…` writes it (before the screen), the dialog's panel reads
    /// it when the screen opens, and the panel's buttons send it back to the window.
    pub region_export: Signal<Option<crate::region_strip::RegionExportDraft>>,
    /// Which part of the project the timeline shows (the Editor tab's viewport).
    ///
    /// Written by the heartbeat from [`crate::editor::EditorState::viewport`]; the
    /// ruler, the region bar, the waveforms and the playhead all read it, so one
    /// zoom or scroll moves the whole timeline together.
    pub viewport: Signal<infamous_ui_kit::timeline::Viewport>,
    /// One lane per stem: the name, whether it is heard and its waveform's state.
    ///
    /// Written by the heartbeat from [`crate::editor::lane_views`]; the lanes area
    /// rebuilds its rows when the list really changed.
    pub lanes: Signal<Vec<crate::editor::LaneView>>,
    /// The regions as the region bar draws them.
    ///
    /// Written by the heartbeat from [`crate::editor::region_labels`].
    pub region_labels: Signal<Vec<infamous_ui_kit::gui::RegionLabel>>,
    /// The playhead's position in frames.
    pub playhead: Signal<u64>,
    /// The transport's loop, if there is one, as its frame span.
    pub loop_range: Signal<Option<(u64, u64)>>,
    /// How tall every lane is, in logical pixels ([`crate::editor::LaneHeight::px`]).
    pub lane_px: Signal<f32>,
    /// Whether the view pages along with the playhead while the transport plays.
    pub follow: Signal<bool>,
    /// The project's sample rate: the ruler's labels are seconds, and only the rate
    /// turns frames into them. The ruler is rebuilt when it changes.
    pub rate: Signal<u32>,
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
            strips_rebuilds: Signal::new(0),
            selected_stem: Signal::new(None),
            rack_header: Signal::new(RackHeader {
                target: RackTarget::Master,
                title: "Master".to_owned(),
                effects: Vec::new(),
            }),
            rack_rows: Signal::new(Vec::new()),
            rack_selected: Signal::new(None),
            rack_panel: Signal::new(None),
            bottom_tab: Signal::new(BottomTab::Editor),
            screen: Signal::new(Screen::None),
            plugin_rows: Signal::new(Vec::new()),
            plugin_confirm: Signal::new(None),
            allow_third_party: Signal::new(false),
            draft_name: Signal::new(String::new()),
            draft_parent: Signal::new(None),
            draft_rate: Signal::new(1),
            name_error: Signal::new(String::new()),
            form_error: Signal::new(String::new()),
            pending: Signal::new(None),
            recents: Signal::new(Vec::new()),
            recovery: Signal::new(None),
            locked: Signal::new(None),
            legacy_source: Signal::new(None),
            legacy_parent: Signal::new(None),
            legacy_rate: Signal::new(1),
            legacy_report: Signal::new(None),
            has_legacy_report: Signal::new(false),
            settings: Signal::new(SettingsView::default()),
            selected_region: Signal::new(None),
            region_export: Signal::new(None),
            // The timeline: a viewport that holds one frame until the first heartbeat
            // syncs it, no lanes, no regions, no playhead, normal lane height, follow
            // on, and the rate the model's transport starts with.
            viewport: Signal::new(infamous_ui_kit::timeline::Viewport::new(
                1,
                1.0,
                f64::from(infamous_dsp::PEAK_BASE_FRAMES),
            )),
            lanes: Signal::new(Vec::new()),
            region_labels: Signal::new(Vec::new()),
            playhead: Signal::new(0),
            loop_range: Signal::new(None),
            lane_px: Signal::new(crate::editor::LaneHeight::Normal.px()),
            follow: Signal::new(true),
            rate: Signal::new(48_000),
        }
    }
}

impl Default for Signals {
    fn default() -> Self {
        Self::new()
    }
}
