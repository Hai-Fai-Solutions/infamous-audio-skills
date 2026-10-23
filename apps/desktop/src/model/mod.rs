//! What the window shows: the view state, updated only from events.
//!
//! The model is a plain struct with no Vizia in it: the views (Tasks 28–35) wrap its fields
//! in Vizia signals. Every rule about *what is shown* is decided here and tested here,
//! headless.
//!
//! The model is a pure function of the events the application emits: it never talks to a
//! port and never sends a command. `apply` takes one event, `apply_telemetry` takes one
//! snapshot of the engine's numbers, and everything else is read from the fields.
//!
//! Two events rebuild the stem and chain sections, because they carry a whole project:
//! `ProjectOpened` and `ProjectChanged`. Every other event updates one part in place.

mod editor;
mod project;
mod status;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use infamous_application::{
    EffectParam, EngineHealth, EngineNotice, Event, ImportReport, JobId, JobKind, LogRecord,
    LogSettings, Peak, PluginInfo, PluginOrigin, PluginStatus, TelemetrySnapshot,
};
use infamous_domain::{AppSettings, CacheKey, Project, Region, RegionId, SlotId, StemId};
use infamous_dsp::PeakPyramid;

use self::editor::region_view;
pub use editor::RegionView;
pub use project::{
    MasterView, ProjectView, SlotView, StemView, StripKey, TransportView, slot_title, slot_view,
};
pub use status::{Severity, StatusLine};

/// A job that is running.
#[derive(Debug, Clone, PartialEq)]
pub struct JobView {
    /// The job.
    pub id: JobId,
    /// What kind of job it is.
    pub kind: JobKind,
    /// What the user sees while it runs.
    pub label: String,
    /// How far it is, 0…1.
    pub fraction: f32,
}

/// What the undo and redo buttons can do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HistoryView {
    /// Whether an undo would do something.
    pub can_undo: bool,
    /// Whether a redo would do something.
    pub can_redo: bool,
}

/// Everything the window shows.
#[derive(Debug, Clone)]
pub struct AppModel {
    /// The open project, if there is one.
    pub project: Option<ProjectView>,
    /// The stems of the open project, in id order.
    pub stems: Vec<StemView>,
    /// The master section.
    pub master: MasterView,
    /// The transport.
    pub transport: TransportView,
    /// The jobs that are running.
    pub jobs: Vec<JobView>,
    /// The plugins the catalog knows.
    pub plugins: Vec<PluginInfo>,
    /// What the undo and redo buttons can do.
    pub history: HistoryView,
    /// The one line at the bottom of the window.
    pub status: Option<StatusLine>,
    /// The health of the engine, as the last snapshot reported it.
    pub health: Option<EngineHealth>,
    /// The settings the app runs with.
    pub settings: AppSettings,
    /// The stem the user picked.
    pub selected_stem: Option<StemId>,
    /// The effect slot the user picked.
    pub selected_slot: Option<SlotId>,
    /// The region the user picked.
    pub selected_region: Option<RegionId>,
    /// Whether a text field of the window has the keyboard right now.
    ///
    /// While it does, the app-level shortcuts stand down (review focus 7: typing a
    /// name must not play the song — Space types, Delete deletes, Ctrl+Z belongs to
    /// the field). The window keeps this in step with the field's focus report **and**
    /// clears it itself when the focused field entity disappears: a field destroyed
    /// while focused never reports focus loss, so the suspension must not outlive the
    /// field that asked for it (round-3 review).
    pub text_focus: bool,
    /// An autosave that is newer than the stored project, waiting to be taken.
    pub recovery_offer: Option<PathBuf>,
    /// What the last import of an old project carried over, and what it left behind.
    pub legacy_report: Option<(PathBuf, ImportReport)>,
    /// The parameters of the effects, as the engine last reported them.
    pub effect_params: BTreeMap<SlotId, Vec<EffectParam>>,
    /// The log records of the last query.
    pub logs: Vec<LogRecord>,
    /// The log settings the app runs with.
    pub log_settings: Option<LogSettings>,
    /// The strips of the mixer: one per stem.
    ///
    /// They are the **structure** of the mixer: they change when a stem is added,
    /// removed, renamed, becomes ready or gets an effect — and not when a fader moves
    /// or when a snapshot of the engine's numbers arrives.
    pub strips: Vec<StripKey>,
    /// How many times the strips were rebuilt.
    ///
    /// The heartbeat runs thirty times a second, and the mixer rebuilds its strips when
    /// this changes: a counter is the cheapest way to see that the rebuilds really
    /// follow the structure.
    pub strips_rebuilds: u64,
    /// The regions of the open project, in the order the project lists them.
    ///
    /// They are rebuilt from **every** project an event carries, so a rebuild, an undo
    /// and a legacy import all show the regions the project holds.
    pub regions: Vec<RegionView>,
    /// The waveform peaks of the open project, keyed by [`CacheKey`].
    ///
    /// The key is the **cache entry**, not the stem: an undo that brings a stem back
    /// finds its waveform at once, without a new job (review focus 1). The entries live
    /// for the whole open project and are forgotten when it closes or another opens.
    pub waveforms: HashMap<CacheKey, Arc<PeakPyramid>>,
    /// The cache entries whose peaks job failed; they show no waveform until it is
    /// built again.
    pub waveform_failed: HashSet<CacheKey>,
}

impl AppModel {
    /// A model with the given settings and nothing else.
    pub fn new(settings: AppSettings) -> Self {
        Self {
            project: None,
            stems: Vec::new(),
            master: MasterView::default(),
            transport: TransportView::default(),
            jobs: Vec::new(),
            plugins: Vec::new(),
            history: HistoryView::default(),
            status: None,
            health: None,
            settings,
            selected_stem: None,
            selected_slot: None,
            recovery_offer: None,
            legacy_report: None,
            effect_params: BTreeMap::new(),
            logs: Vec::new(),
            log_settings: None,
            strips: Vec::new(),
            strips_rebuilds: 0,
            regions: Vec::new(),
            waveforms: HashMap::new(),
            waveform_failed: HashSet::new(),
            selected_region: None,
            text_focus: false,
        }
    }

    /// Applies one event.
    ///
    /// Nothing here can fail: an event about a stem, a slot or a job that the window does
    /// not know is ignored, never a panic. The user must not see a crash because a job of a
    /// project that was closed in the meantime reported back.
    pub fn apply(&mut self, event: &Event) {
        match event {
            Event::ProjectOpened {
                project,
                path,
                read_only,
            } => {
                self.reset_project_state();
                self.project = Some(ProjectView {
                    name: project.name().as_str().to_owned(),
                    path: Some(path.clone()),
                    read_only: *read_only,
                    dirty: false,
                });
                self.rebuild(project);
            }
            Event::ProjectChanged(project) => self.rebuild(project),
            Event::ProjectClosed => self.reset_project_state(),
            Event::PluginsListed(list) | Event::PluginsRescanned(list) => {
                self.plugins = list.clone();
                self.retitle_slots();
            }
            Event::PluginInstalled(id) => {
                if let Some(info) = self.plugins.iter_mut().find(|p| p.id == *id) {
                    // An installed plugin is not enabled yet.
                    info.status = PluginStatus::Disabled;
                }
                self.retitle_slots();
            }
            Event::PluginUninstalled(id) => {
                if let Some(at) = self.plugins.iter().position(|p| p.id == *id) {
                    match self.plugins[at].origin {
                        // A first-party plugin ships with the app: it is available again.
                        PluginOrigin::FirstParty => {
                            self.plugins[at].status = PluginStatus::Available
                        }
                        // A third-party plugin is simply gone.
                        PluginOrigin::ThirdParty => {
                            self.plugins.remove(at);
                        }
                    }
                }
                self.retitle_slots();
            }
            Event::PluginEnabledChanged { id, enabled } => {
                if let Some(info) = self.plugins.iter_mut().find(|p| p.id == *id) {
                    info.status = if *enabled {
                        PluginStatus::Enabled
                    } else {
                        PluginStatus::Disabled
                    };
                }
                self.retitle_slots();
            }
            Event::MixChanged { stem, mix } => {
                if let Some(view) = self.stems.iter_mut().find(|s| s.id == *stem) {
                    view.mix = *mix;
                }
            }
            Event::StemRenamed { stem, name } => {
                if let Some(view) = self.stems.iter_mut().find(|s| s.id == *stem) {
                    view.name = name.clone();
                }
            }
            Event::StemReady { stem } => {
                if let Some(view) = self.stems.iter_mut().find(|s| s.id == *stem) {
                    view.ready = true;
                }
            }
            Event::StemUnavailable { stem, reason } => {
                let name = self
                    .stems
                    .iter()
                    .find(|s| s.id == *stem)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| format!("stem {}", stem.0));
                if let Some(view) = self.stems.iter_mut().find(|s| s.id == *stem) {
                    view.ready = false;
                }
                self.set_status(
                    Severity::Warning,
                    format!("{name} is not available: {reason}"),
                );
            }
            Event::StemRemoved(stem) => self.forget_stem(*stem),
            Event::EffectRemoved(slot) => self.forget_slot(*slot),
            Event::EffectBypassChanged { slot, bypassed } => self.set_bypassed(*slot, *bypassed),
            Event::EffectParamsReported { slot, params } => {
                self.effect_params.insert(*slot, params.clone());
            }
            Event::EffectParamChanged { slot, param } => {
                let entry = self.effect_params.entry(*slot).or_default();
                match entry.iter_mut().find(|p| p.id == param.id) {
                    Some(existing) => *existing = param.clone(),
                    None => entry.push(param.clone()),
                }
            }
            Event::DirtyChanged(dirty) => {
                if let Some(view) = self.project.as_mut() {
                    view.dirty = *dirty;
                }
            }
            Event::HistoryChanged { can_undo, can_redo } => {
                self.history = HistoryView {
                    can_undo: *can_undo,
                    can_redo: *can_redo,
                };
            }
            Event::Played => self.transport.playing = true,
            Event::Paused => self.transport.playing = false,
            Event::Sought(position) => self.transport.position = *position,
            Event::LoopChanged(region) => self.transport.loop_region = *region,
            Event::SafetyLimiterChanged(on) => self.master.safety_limiter = *on,
            Event::EngineHealthReported(health) => self.health = Some(*health),
            Event::EngineNotices(notices) => {
                for notice in notices {
                    self.notice(notice);
                }
            }
            Event::RecoveryAvailable { path } => self.recovery_offer = Some(path.clone()),
            Event::ProjectSaved { path } => {
                if let Some(view) = self.project.as_mut() {
                    view.path = Some(path.clone());
                }
                self.set_status(Severity::Info, format!("Saved {}", file_name(path)));
            }
            Event::LegacyReport { source, report } => {
                self.legacy_report = Some((source.clone(), report.clone()));
            }
            Event::SettingsReported(settings) => self.settings = (**settings).clone(),
            Event::SettingsChanged { settings, warnings } => {
                self.settings = (**settings).clone();
                if !warnings.is_empty() {
                    let text = warnings
                        .iter()
                        .map(|w| format!("{}: {}", w.field, w.message))
                        .collect::<Vec<_>>()
                        .join("; ");
                    self.set_status(
                        Severity::Warning,
                        format!("Some settings were replaced by their default: {text}"),
                    );
                }
            }
            Event::JobStarted { id, kind, label } => {
                self.jobs.retain(|job| job.id != *id);
                self.jobs.push(JobView {
                    id: *id,
                    kind: *kind,
                    label: label.clone(),
                    fraction: 0.0,
                });
            }
            Event::JobProgress { id, fraction } => {
                if let Some(job) = self.jobs.iter_mut().find(|job| job.id == *id) {
                    job.fraction = fraction.clamp(0.0, 1.0);
                }
            }
            Event::JobFinished(id) | Event::JobCancelled(id) => {
                self.jobs.retain(|job| job.id != *id);
            }
            Event::JobFailed { id, label, message } => {
                self.jobs.retain(|job| job.id != *id);
                self.set_status(Severity::Error, format!("{label} failed: {message}"));
            }
            Event::ExportFinished { path, outcome } => {
                let text = match outcome.integrated_lufs {
                    Some(lufs) => format!(
                        "Exported {} ({:.1} LUFS, true peak {:.1} dBFS)",
                        file_name(path),
                        lufs,
                        outcome.true_peak_db
                    ),
                    None => format!(
                        "Exported {} (true peak {:.1} dBFS)",
                        file_name(path),
                        outcome.true_peak_db
                    ),
                };
                self.set_status(Severity::Info, text);
            }
            Event::LogSettingsReported(settings) | Event::LogSettingsChanged(settings) => {
                self.log_settings = Some(settings.clone());
            }
            Event::LogsQueried(result) => self.logs = result.records.clone(),
            Event::RegionAdded(id) => self.selected_region = Some(*id),
            Event::RegionsChanged(regions) => self.set_regions(regions),
            Event::PeaksReady { key, peaks } => {
                self.waveform_failed.remove(key);
                self.waveforms.insert(key.clone(), Arc::clone(peaks));
            }
            Event::PeaksFailed { key, .. } => {
                self.waveform_failed.insert(key.clone());
            }
            Event::RegionExported { paths, .. } => {
                let folder = paths
                    .first()
                    .and_then(|path| path.parent())
                    .map_or_else(String::new, |folder| folder.display().to_string());
                let count = paths.len();
                self.set_status(
                    Severity::Info,
                    format!(
                        "Exported {count} file{} to {folder}",
                        if count == 1 { "" } else { "s" }
                    ),
                );
            }
            // The events that carry nothing the window shows: the graph was loaded (the
            // stems come from the project), an effect was added or moved (the rebuild that
            // follows carries them), a stem was added (the rebuild carries it) and the
            // autosave was written (the dirty flag says what is not saved yet).
            _ => {}
        }
        // The structure of the mixer may have changed with this event: the strips are
        // rebuilt when it did, and not when it did not.
        self.refresh_strips();
    }

    /// Rebuilds the strips of the mixer, when the structure of the project changed.
    ///
    /// The comparison is free of allocations: the strips are only rebuilt when they
    /// really changed, so the heartbeat does no per-stem work when nothing happened.
    fn refresh_strips(&mut self) {
        if self.strips_match_stems() {
            return;
        }
        self.strips = self
            .stems
            .iter()
            .map(|stem| StripKey {
                id: stem.id,
                name: stem.name.clone(),
                ready: stem.ready,
                inserts: stem.insert_slots.clone(),
            })
            .collect();
        self.strips_rebuilds += 1;
    }

    /// Whether the strips of the mixer are the ones the stems ask for.
    fn strips_match_stems(&self) -> bool {
        self.stems.len() == self.strips.len()
            && self
                .stems
                .iter()
                .zip(self.strips.iter())
                .all(|(stem, strip)| {
                    stem.id == strip.id
                        && stem.name == strip.name
                        && stem.ready == strip.ready
                        && stem.insert_slots == strip.inserts
                })
    }

    /// Applies one telemetry snapshot: the meters, the playhead and the health.
    pub fn apply_telemetry(&mut self, snapshot: &TelemetrySnapshot) {
        self.health = Some(snapshot.health);
        self.transport.playing = snapshot.health.playing;
        self.transport.position = snapshot.health.position;
        self.master.peak = snapshot.master;
        for stem in &mut self.stems {
            stem.peak = snapshot
                .stems
                .iter()
                .find(|(id, _)| *id == stem.id)
                .map(|(_, peak)| *peak)
                .unwrap_or_default();
        }
    }

    /// Picks the stem the user selected, or none.
    pub fn select_stem(&mut self, stem: Option<StemId>) {
        self.selected_stem = stem;
    }

    /// Picks the effect slot the user selected, or none.
    pub fn select_slot(&mut self, slot: Option<SlotId>) {
        self.selected_slot = slot;
    }

    /// Picks the region the user selected, or none.
    pub fn select_region(&mut self, region: Option<RegionId>) {
        self.selected_region = region;
    }

    /// The region the timeline selected, as the window shows it.
    ///
    /// The strip under the lanes and its messages are about this region; with no
    /// selection there is none.
    pub fn selected_region_view(&self) -> Option<&RegionView> {
        let selected = self.selected_region?;
        self.regions.iter().find(|region| region.id == selected)
    }

    /// Gives the keyboard to a text field, or takes it back.
    ///
    /// The window calls this from the field's focus report **and** from its own
    /// check: a field destroyed while focused never reports focus loss (Vizia queues
    /// the `FocusOut` at the entity it is detaching, and the report is dropped with
    /// it — round-3 review), so the window clears the suspension itself when the
    /// keyboard is no longer on the field that claimed it.
    pub fn set_text_focus(&mut self, text_focus: bool) {
        self.text_focus = text_focus;
    }

    /// Clears the status line.
    pub fn dismiss_status(&mut self) {
        self.status = None;
    }

    /// Takes the recovery offer, if there is one.
    pub fn take_recovery_offer(&mut self) -> Option<PathBuf> {
        self.recovery_offer.take()
    }

    /// Puts a line in the status bar.
    pub fn set_status(&mut self, severity: Severity, text: String) {
        self.status = Some(StatusLine { severity, text });
    }

    /// Builds the stem, chain and region sections from a project.
    ///
    /// The peaks of the stems and of the master bus are kept: a rebuild is not a new
    /// measurement. The **waveforms** are kept too — they are keyed by cache entry, so
    /// an undo that brings a stem back finds its waveform at once. The selections
    /// survive as long as their targets are still there.
    fn rebuild(&mut self, project: &Project) {
        let peaks: BTreeMap<StemId, Peak> =
            self.stems.iter().map(|stem| (stem.id, stem.peak)).collect();
        let master_peak = self.master.peak;
        let (stems, master_slots) = {
            let plugins = &self.plugins;
            let stems = project
                .stems()
                .iter()
                .map(|stem| StemView {
                    id: stem.id,
                    name: stem.name.clone(),
                    mix: stem.mix,
                    ready: stem.prepared.is_some(),
                    cache_key: stem.prepared.as_ref().map(|prepared| prepared.key.clone()),
                    peak: peaks.get(&stem.id).copied().unwrap_or_default(),
                    input_slots: stem
                        .input_slots
                        .iter()
                        .map(|slot| slot_view(slot, plugins))
                        .collect(),
                    insert_slots: stem
                        .insert_slots
                        .iter()
                        .map(|slot| slot_view(slot, plugins))
                        .collect(),
                })
                .collect();
            let master_slots = project
                .master()
                .slots
                .iter()
                .map(|slot| slot_view(slot, plugins))
                .collect();
            (stems, master_slots)
        };
        let length = project.graph().length();
        let sample_rate = project.sample_rate();
        let loop_region = project.loop_region();
        let name = project.name().as_str().to_owned();

        self.stems = stems;
        self.master = MasterView {
            safety_limiter: project.master().safety_limiter,
            slots: master_slots,
            peak: master_peak,
        };
        self.transport.length = length;
        self.transport.sample_rate = sample_rate;
        self.transport.loop_region = loop_region;
        if self.project.is_none() {
            // A project that arrives without being opened still has a name.
            self.project = Some(ProjectView {
                name: name.clone(),
                path: None,
                read_only: false,
                dirty: false,
            });
        }
        if let Some(view) = self.project.as_mut() {
            view.name = name;
        }

        // The regions come from every project an event carries: a rebuild (of the opened
        // project, of an edit, of an undo — and of a legacy import, which announces the
        // regions it placed with a `ProjectChanged`) rebuilds the list.
        self.set_regions(project.regions());

        // The selection stays as long as its target is still there.
        let stem_is_gone = self
            .selected_stem
            .is_some_and(|id| !self.stems.iter().any(|stem| stem.id == id));
        if stem_is_gone {
            self.selected_stem = None;
        }
        let slot_is_gone = self.selected_slot.is_some_and(|id| !self.slot_exists(id));
        if slot_is_gone {
            self.selected_slot = None;
        }
        // The parameters of a slot that is gone are gone too.
        let known = self.slot_ids();
        self.effect_params.retain(|slot, _| known.contains(slot));
    }

    /// Rebuilds the region list from the ones `regions` carries.
    ///
    /// The selection survives while its region is in the new list: `RegionAdded` selects
    /// the region and the `RegionsChanged` that follows carries it, and a region that
    /// leaves the list is not selected any more.
    fn set_regions(&mut self, regions: &[Region]) {
        self.regions = regions.iter().map(region_view).collect();
        let selection_is_gone = self
            .selected_region
            .is_some_and(|id| !regions.iter().any(|region| region.id == id));
        if selection_is_gone {
            self.selected_region = None;
        }
    }

    /// Forgets everything that belongs to the project that was closed.
    fn reset_project_state(&mut self) {
        let sample_rate = self.transport.sample_rate;
        self.project = None;
        self.stems.clear();
        self.master = MasterView::default();
        self.transport = TransportView {
            sample_rate,
            ..TransportView::default()
        };
        self.selected_stem = None;
        self.selected_slot = None;
        self.selected_region = None;
        self.regions.clear();
        // The waveforms belong to the closed project's cache entries: the next project
        // may use the same keys for other audio, so they must not leak into it.
        self.waveforms.clear();
        self.waveform_failed.clear();
        self.effect_params.clear();
        self.history = HistoryView::default();
    }

    /// Names every slot again, after the plugin list changed.
    fn retitle_slots(&mut self) {
        let plugins = &self.plugins;
        for stem in &mut self.stems {
            for slot in stem
                .input_slots
                .iter_mut()
                .chain(stem.insert_slots.iter_mut())
            {
                let (title, missing) = slot_title(&slot.kind, plugins);
                slot.title = title;
                slot.missing = missing;
            }
        }
        for slot in &mut self.master.slots {
            let (title, missing) = slot_title(&slot.kind, plugins);
            slot.title = title;
            slot.missing = missing;
        }
    }

    /// Whether a slot is in the project that is open.
    fn slot_exists(&self, id: SlotId) -> bool {
        self.stems.iter().any(|stem| {
            stem.input_slots
                .iter()
                .chain(stem.insert_slots.iter())
                .any(|slot| slot.id == id)
        }) || self.master.slots.iter().any(|slot| slot.id == id)
    }

    /// Every slot of the project that is open.
    fn slot_ids(&self) -> Vec<SlotId> {
        let mut ids: Vec<SlotId> = self
            .stems
            .iter()
            .flat_map(|stem| {
                stem.input_slots
                    .iter()
                    .chain(stem.insert_slots.iter())
                    .map(|slot| slot.id)
            })
            .collect();
        ids.extend(self.master.slots.iter().map(|slot| slot.id));
        ids
    }

    /// Bypasses or engages a slot.
    fn set_bypassed(&mut self, id: SlotId, bypassed: bool) {
        for stem in &mut self.stems {
            for slot in stem
                .input_slots
                .iter_mut()
                .chain(stem.insert_slots.iter_mut())
            {
                if slot.id == id {
                    slot.bypassed = bypassed;
                }
            }
        }
        for slot in &mut self.master.slots {
            if slot.id == id {
                slot.bypassed = bypassed;
            }
        }
    }

    /// Takes a slot out of the view: it is gone, and so are its parameters.
    fn forget_slot(&mut self, id: SlotId) {
        self.effect_params.remove(&id);
        if self.selected_slot == Some(id) {
            self.selected_slot = None;
        }
        for stem in &mut self.stems {
            stem.input_slots.retain(|slot| slot.id != id);
            stem.insert_slots.retain(|slot| slot.id != id);
        }
        self.master.slots.retain(|slot| slot.id != id);
    }

    /// Takes a stem out of the view: it is gone, and so are its slots.
    fn forget_stem(&mut self, id: StemId) {
        let slots: Vec<SlotId> = self
            .stems
            .iter()
            .find(|stem| stem.id == id)
            .map(|stem| {
                stem.input_slots
                    .iter()
                    .chain(stem.insert_slots.iter())
                    .map(|slot| slot.id)
                    .collect()
            })
            .unwrap_or_default();
        for slot in slots {
            self.effect_params.remove(&slot);
        }
        self.stems.retain(|stem| stem.id != id);
        if self.selected_stem == Some(id) {
            self.selected_stem = None;
        }
    }

    /// Turns one engine notice into a status line.
    fn notice(&mut self, notice: &EngineNotice) {
        let (severity, text) = match notice {
            EngineNotice::DeviceLost => (
                Severity::Warning,
                "Audio device lost; trying the default device".to_owned(),
            ),
            EngineNotice::DeviceRecovered {
                sample_rate,
                resampling,
            } => {
                let text = if *resampling {
                    format!("Audio is back ({sample_rate} Hz, resampling)")
                } else {
                    format!("Audio is back ({sample_rate} Hz)")
                };
                (Severity::Info, text)
            }
            EngineNotice::RecoveryFailed(why) => {
                (Severity::Error, format!("No audio device: {why}"))
            }
            EngineNotice::UnderrunsIncreased(count) => {
                (Severity::Warning, format!("Audio underruns ({count})"))
            }
            EngineNotice::SourceReadErrors(count) => {
                (Severity::Warning, format!("Audio read errors ({count})"))
            }
            EngineNotice::XrunsIncreased(count) => (
                Severity::Warning,
                format!("Audio dropouts ({count}); try a larger buffer in Settings"),
            ),
            EngineNotice::PluginStateChanged { slot } => (
                Severity::Warning,
                format!("Plugin in slot {} changed its state", slot.0),
            ),
            EngineNotice::PluginRestarted { slot } => (
                Severity::Warning,
                format!("Plugin in slot {} was restarted", slot.0),
            ),
            EngineNotice::PluginRestartFailed { slot, reason } => (
                Severity::Warning,
                format!("Plugin in slot {} could not be restarted: {reason}", slot.0),
            ),
            EngineNotice::PluginProcessFailures { slot, count } => (
                Severity::Warning,
                format!("Plugin in slot {} failed {count} times", slot.0),
            ),
        };
        self.set_status(severity, text);
    }
}

/// The name of a file, without its folder.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{
        EffectParam, EngineHealth, EngineNotice, ImportReport, JobId, JobKind, LogLevel,
        LogQueryResult, LogRecord, PluginOrigin, PluginStatus, SkippedItem,
    };
    use infamous_domain::{
        CacheKey, ChainSection, ChainTarget, EffectKind, PluginId, PreparedStem, Project,
        ProjectName, RegionColour, RegionId, RegionSpan, StemId, StemMix, StemSource,
    };
    use infamous_units::{Db, FrameCount, SampleRate};
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn compressor_info(status: PluginStatus) -> PluginInfo {
        PluginInfo {
            id: PluginId("com.hai-fai.infamous.compressor".into()),
            name: "Compressor".into(),
            vendor: "Hai-Fai".into(),
            version: "0.11.0".into(),
            description: None,
            features: vec![],
            origin: PluginOrigin::FirstParty,
            status,
            update_available: None,
        }
    }

    /// Two stems (one ready), a compressor on the first, a gain on the master.
    fn project() -> Project {
        let mut p = Project::new(ProjectName::new("Song").unwrap(), SampleRate(48_000));
        let a = p.add_stem("kick".into(), StemSource::default()).unwrap();
        p.add_stem("bass".into(), StemSource::default()).unwrap();
        p.set_prepared(
            a,
            PreparedStem {
                key: infamous_domain::CacheKey("k".into()),
                channels: infamous_domain::Channels::Stereo,
                frames: FrameCount(96_000),
            },
        )
        .unwrap();
        p.add_slot(
            ChainTarget::Stem(a, ChainSection::Insert),
            EffectKind("clap:com.hai-fai.infamous.compressor".into()),
            None,
        )
        .unwrap();
        p.add_slot(ChainTarget::Master, EffectKind("gain".into()), None)
            .unwrap();
        p
    }

    fn opened(model: &mut AppModel) {
        model.apply(&Event::PluginsListed(vec![compressor_info(
            PluginStatus::Enabled,
        )]));
        model.apply(&Event::ProjectOpened {
            project: Box::new(project()),
            path: PathBuf::from("/m/Song.infamous"),
            read_only: false,
        });
    }

    #[test]
    fn opening_a_project_builds_the_stems_chains_and_transport() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        let pv = m.project.as_ref().unwrap();
        assert_eq!(
            (pv.name.as_str(), pv.read_only, pv.dirty),
            ("Song", false, false)
        );
        assert_eq!(
            m.stems
                .iter()
                .map(|s| (s.name.as_str(), s.ready))
                .collect::<Vec<_>>(),
            [("kick", true), ("bass", false)]
        );
        assert_eq!(m.stems[0].insert_slots[0].title, "Compressor");
        assert!(!m.stems[0].insert_slots[0].missing);
        assert_eq!(m.master.slots[0].title, "gain");
        assert_eq!(m.transport.length, FrameCount(96_000));
        assert_eq!(m.transport.sample_rate, SampleRate(48_000));
        assert!(m.master.safety_limiter);
    }

    #[test]
    fn a_plugin_that_is_not_enabled_is_shown_as_missing_with_its_id() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::PluginsListed(vec![compressor_info(
            PluginStatus::Disabled,
        )]));
        m.apply(&Event::ProjectOpened {
            project: Box::new(project()),
            path: PathBuf::from("/m"),
            read_only: false,
        });
        assert!(m.stems[0].insert_slots[0].missing);
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectOpened {
            project: Box::new(project()),
            path: PathBuf::from("/m"),
            read_only: false,
        });
        assert!(
            m.stems[0].insert_slots[0].missing,
            "unknown plugins are missing too"
        );
        assert_eq!(
            m.stems[0].insert_slots[0].title,
            "com.hai-fai.infamous.compressor"
        );
    }

    #[test]
    fn enabling_a_plugin_later_repairs_the_titles() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectOpened {
            project: Box::new(project()),
            path: PathBuf::from("/m"),
            read_only: false,
        });
        m.apply(&Event::PluginsListed(vec![compressor_info(
            PluginStatus::Enabled,
        )]));
        assert!(!m.stems[0].insert_slots[0].missing);
        assert_eq!(m.stems[0].insert_slots[0].title, "Compressor");
    }

    #[test]
    fn mix_events_update_in_place_and_the_selection_survives_a_rebuild() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        m.select_stem(Some(StemId(1)));
        m.apply(&Event::MixChanged {
            stem: StemId(1),
            mix: StemMix {
                fader: Db(-6.0),
                ..StemMix::default()
            },
        });
        assert_eq!(m.stems[0].mix.fader, Db(-6.0));
        m.apply(&Event::ProjectChanged(Box::new(project())));
        assert_eq!(m.selected_stem, Some(StemId(1)));
        let mut smaller = project();
        smaller.remove_stem(StemId(1)).unwrap();
        m.apply(&Event::ProjectChanged(Box::new(smaller)));
        assert_eq!(m.selected_stem, None, "the selected stem is gone");
    }

    #[test]
    fn dirty_history_and_transport_events_update_their_parts() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        m.apply(&Event::DirtyChanged(true));
        m.apply(&Event::HistoryChanged {
            can_undo: true,
            can_redo: false,
        });
        m.apply(&Event::Played);
        m.apply(&Event::Sought(FrameCount(480)));
        assert!(m.project.as_ref().unwrap().dirty);
        assert!(m.history.can_undo && !m.history.can_redo);
        assert!(m.transport.playing);
        assert_eq!(m.transport.position, FrameCount(480));
        m.apply(&Event::Paused);
        assert!(!m.transport.playing);
    }

    #[test]
    fn closing_the_project_clears_everything_that_belongs_to_it() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        m.select_stem(Some(StemId(1)));
        m.apply(&Event::ProjectClosed);
        assert!(m.project.is_none() && m.stems.is_empty() && m.selected_stem.is_none());
        assert!(m.master.slots.is_empty());
        assert_eq!(m.transport.length, FrameCount(0));
    }

    #[test]
    fn job_events_track_running_jobs_and_failures_become_an_error_line() {
        let mut m = AppModel::new(AppSettings::default());
        let id = JobId(3);
        m.apply(&Event::JobStarted {
            id,
            kind: JobKind::IMPORT_STEM,
            label: "Import kick.wav".into(),
        });
        m.apply(&Event::JobProgress { id, fraction: 0.5 });
        assert_eq!(m.jobs.len(), 1);
        assert_eq!(m.jobs[0].fraction, 0.5);
        m.apply(&Event::JobFailed {
            id,
            label: "Import kick.wav".into(),
            message: "unsupported format".into(),
        });
        assert!(m.jobs.is_empty());
        let status = m.status.as_ref().unwrap();
        assert_eq!(status.severity, Severity::Error);
        assert!(
            status.text.contains("Import kick.wav") && status.text.contains("unsupported format")
        );
        m.dismiss_status();
        assert!(m.status.is_none());
        m.apply(&Event::JobStarted {
            id: JobId(4),
            kind: JobKind::IMPORT_STEM,
            label: "x".into(),
        });
        m.apply(&Event::JobFinished(JobId(4)));
        assert!(m.jobs.is_empty());
        m.apply(&Event::JobStarted {
            id: JobId(5),
            kind: JobKind::IMPORT_STEM,
            label: "y".into(),
        });
        m.apply(&Event::JobCancelled(JobId(5)));
        assert!(m.jobs.is_empty());
    }

    #[test]
    fn telemetry_updates_peaks_the_playhead_and_health() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        let health = EngineHealth {
            dsp_load: 0.4,
            xruns: 0,
            underruns: 0,
            read_errors: 0,
            plugin_failures: 0,
            sample_rate: SampleRate(48_000),
            buffer_frames: 256,
            resampling: false,
            playing: true,
            position: FrameCount(9_600),
        };
        m.apply_telemetry(&TelemetrySnapshot {
            health,
            master: Peak {
                left: 0.5,
                right: 0.4,
            },
            stems: vec![
                (
                    StemId(1),
                    Peak {
                        left: 0.2,
                        right: 0.2,
                    },
                ),
                (
                    StemId(99),
                    Peak {
                        left: 1.0,
                        right: 1.0,
                    },
                ),
            ],
        });
        assert_eq!(
            m.stems[0].peak,
            Peak {
                left: 0.2,
                right: 0.2
            }
        );
        assert_eq!(
            m.stems[1].peak,
            Peak::default(),
            "no sample for stem 2 means silence"
        );
        assert_eq!(m.master.peak.left, 0.5);
        assert_eq!(m.transport.position, FrameCount(9_600));
        assert!(m.transport.playing);
        assert_eq!(m.health.unwrap().dsp_load, 0.4);
    }

    #[test]
    fn engine_notices_become_status_lines() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::EngineNotices(vec![EngineNotice::DeviceLost]));
        assert_eq!(m.status.as_ref().unwrap().severity, Severity::Warning);
        m.apply(&Event::EngineNotices(vec![EngineNotice::RecoveryFailed(
            "no device".into(),
        )]));
        let s = m.status.as_ref().unwrap();
        assert_eq!(s.severity, Severity::Error);
        assert!(s.text.contains("no device"));
        m.apply(&Event::EngineNotices(vec![EngineNotice::DeviceRecovered {
            sample_rate: 44_100,
            resampling: true,
        }]));
        assert_eq!(m.status.as_ref().unwrap().severity, Severity::Info);
    }

    #[test]
    fn recovery_and_legacy_report_are_kept_until_taken() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::RecoveryAvailable {
            path: PathBuf::from("/m/Song.infamous"),
        });
        assert_eq!(
            m.take_recovery_offer(),
            Some(PathBuf::from("/m/Song.infamous"))
        );
        assert_eq!(m.take_recovery_offer(), None);
        let report = ImportReport {
            carried: vec!["a.wav".into()],
            skipped: vec![SkippedItem {
                item: "beats.json".into(),
                reason: "later".into(),
            }],
        };
        m.apply(&Event::LegacyReport {
            source: PathBuf::from("/old"),
            report: report.clone(),
        });
        assert_eq!(m.legacy_report, Some((PathBuf::from("/old"), report)));
    }

    #[test]
    fn settings_plugins_and_effect_parameters_are_stored() {
        let mut m = AppModel::new(AppSettings::default());
        let mut s = AppSettings::default();
        s.ui.light_theme = true;
        m.apply(&Event::SettingsChanged {
            settings: Box::new(s.clone()),
            warnings: vec![],
        });
        assert_eq!(m.settings, s);
        let param = EffectParam {
            id: 1,
            name: "Threshold".into(),
            module: String::new(),
            min: -60.0,
            max: 0.0,
            default: -18.0,
            value: -18.0,
            text: "-18 dB".into(),
            stepped: false,
        };
        m.apply(&Event::EffectParamsReported {
            slot: SlotId(1),
            params: vec![param.clone()],
        });
        let moved = EffectParam {
            value: -30.0,
            ..param.clone()
        };
        m.apply(&Event::EffectParamChanged {
            slot: SlotId(1),
            param: moved.clone(),
        });
        assert_eq!(m.effect_params[&SlotId(1)], vec![moved]);
    }

    #[test]
    fn removing_a_slot_forgets_its_parameters_and_selection() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        m.select_slot(Some(SlotId(1)));
        m.effect_params.insert(SlotId(1), vec![]);
        let mut p = project();
        p.remove_slot(SlotId(1)).unwrap();
        m.apply(&Event::ProjectChanged(Box::new(p)));
        assert_eq!(m.selected_slot, None);
        assert!(!m.effect_params.contains_key(&SlotId(1)));
    }

    #[test]
    fn an_export_and_a_save_leave_a_confirmation() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ExportFinished {
            path: PathBuf::from("/out/mix.wav"),
            outcome: infamous_application::RenderOutcome {
                frames: FrameCount(48_000),
                integrated_lufs: Some(-23.0),
                true_peak_db: -1.0,
                gain_db: -2.5,
            },
        });
        let s = m.status.as_ref().unwrap();
        assert_eq!(s.severity, Severity::Info);
        assert!(
            s.text.contains("mix.wav") && s.text.contains("-23.0"),
            "{}",
            s.text
        );
        m.apply(&Event::ProjectSaved {
            path: PathBuf::from("/m/Song.infamous"),
        });
        assert!(m.status.as_ref().unwrap().text.contains("Saved"));
    }

    // --- the rules the plan does not spell out ---------------------------

    #[test]
    fn a_stem_that_is_not_in_the_project_changes_nothing() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        m.apply(&Event::MixChanged {
            stem: StemId(99),
            mix: StemMix {
                fader: Db(-12.0),
                ..StemMix::default()
            },
        });
        assert_eq!(m.stems.len(), 2);
        assert_eq!(
            m.stems[0].mix.fader,
            Db(0.0),
            "the mix of another stem is not touched"
        );
    }

    #[test]
    fn a_slot_that_is_not_in_the_project_changes_nothing() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        m.apply(&Event::EffectBypassChanged {
            slot: SlotId(99),
            bypassed: true,
        });
        assert!(!m.stems[0].insert_slots[0].bypassed);
        assert!(!m.master.slots[0].bypassed);
    }

    #[test]
    fn a_job_that_was_never_started_is_ignored() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::JobProgress {
            id: JobId(7),
            fraction: 0.5,
        });
        assert!(m.jobs.is_empty());
        m.apply(&Event::JobFinished(JobId(7)));
        m.apply(&Event::JobCancelled(JobId(7)));
        assert!(m.jobs.is_empty());
        m.apply(&Event::JobFailed {
            id: JobId(7),
            label: "Import x.wav".into(),
            message: "gone".into(),
        });
        assert!(m.jobs.is_empty());
        assert_eq!(m.status.as_ref().unwrap().severity, Severity::Error);
    }

    #[test]
    fn the_selected_slot_survives_a_rebuild_as_long_as_it_exists() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        m.select_slot(Some(SlotId(1)));
        m.apply(&Event::ProjectChanged(Box::new(project())));
        assert_eq!(m.selected_slot, Some(SlotId(1)));
    }

    #[test]
    fn a_renamed_stem_a_ready_stem_and_an_unusable_stem_are_shown() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        m.apply(&Event::StemRenamed {
            stem: StemId(1),
            name: "Kick".into(),
        });
        assert_eq!(m.stems[0].name, "Kick");
        m.apply(&Event::StemReady { stem: StemId(2) });
        assert!(m.stems[1].ready);
        m.apply(&Event::StemUnavailable {
            stem: StemId(1),
            reason: "the file is broken".into(),
        });
        assert!(!m.stems[0].ready);
        let s = m.status.as_ref().unwrap();
        assert_eq!(s.severity, Severity::Warning);
        assert!(s.text.contains("the file is broken"), "{}", s.text);
    }

    #[test]
    fn enabling_and_disabling_a_plugin_changes_what_the_slots_show() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::PluginsListed(vec![compressor_info(
            PluginStatus::Disabled,
        )]));
        m.apply(&Event::ProjectOpened {
            project: Box::new(project()),
            path: PathBuf::from("/m"),
            read_only: false,
        });
        assert!(m.stems[0].insert_slots[0].missing);
        let id = PluginId("com.hai-fai.infamous.compressor".into());
        m.apply(&Event::PluginEnabledChanged {
            id: id.clone(),
            enabled: true,
        });
        assert!(!m.stems[0].insert_slots[0].missing);
        assert_eq!(m.stems[0].insert_slots[0].title, "Compressor");
        m.apply(&Event::PluginEnabledChanged {
            id: id.clone(),
            enabled: false,
        });
        assert!(m.stems[0].insert_slots[0].missing);
        m.apply(&Event::PluginUninstalled(id));
        assert!(
            m.stems[0].insert_slots[0].missing,
            "an uninstalled plugin is missing"
        );
    }

    #[test]
    fn the_meters_survive_a_rebuild() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        let health = EngineHealth {
            dsp_load: 0.1,
            xruns: 0,
            underruns: 0,
            read_errors: 0,
            plugin_failures: 0,
            sample_rate: SampleRate(48_000),
            buffer_frames: 256,
            resampling: false,
            playing: false,
            position: FrameCount(0),
        };
        m.apply_telemetry(&TelemetrySnapshot {
            health,
            master: Peak {
                left: 0.5,
                right: 0.5,
            },
            stems: vec![(
                StemId(1),
                Peak {
                    left: 0.25,
                    right: 0.25,
                },
            )],
        });
        m.apply(&Event::ProjectChanged(Box::new(project())));
        assert_eq!(
            m.stems[0].peak,
            Peak {
                left: 0.25,
                right: 0.25
            }
        );
        assert_eq!(m.master.peak.left, 0.5);
    }

    #[test]
    fn the_log_events_are_kept() {
        let mut m = AppModel::new(AppSettings::default());
        let settings = infamous_application::LogSettings::with_directory(PathBuf::from("/logs"));
        m.apply(&Event::LogSettingsReported(settings.clone()));
        assert_eq!(m.log_settings, Some(settings));
        let record = LogRecord {
            timestamp_unix_ms: 7,
            level: LogLevel::Warn,
            target: "infamous_application".into(),
            message: "a job failed".into(),
            command_id: None,
            session_id: None,
            fields: Default::default(),
        };
        m.apply(&Event::LogsQueried(LogQueryResult {
            records: vec![record.clone()],
            skipped_lines: 0,
            truncated: false,
        }));
        assert_eq!(m.logs, vec![record]);
    }

    #[test]
    fn settings_that_were_replaced_become_a_warning_line() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::SettingsChanged {
            settings: Box::new(AppSettings::default()),
            warnings: vec![infamous_domain::SettingsWarning {
                field: "audio.buffer_frames",
                message: "not an offered buffer size".into(),
            }],
        });
        let s = m.status.as_ref().unwrap();
        assert_eq!(s.severity, Severity::Warning);
        assert!(s.text.contains("audio.buffer_frames"), "{}", s.text);
    }

    #[test]
    fn a_slot_title_is_the_plugin_name_or_the_bare_id() {
        let plugins = vec![compressor_info(PluginStatus::Enabled)];
        assert_eq!(slot_title("gain", &plugins), ("gain".to_owned(), false));
        assert_eq!(
            slot_title("clap:com.hai-fai.infamous.compressor", &plugins),
            ("Compressor".to_owned(), false)
        );
        assert_eq!(
            slot_title("clap:com.example.other", &plugins),
            ("com.example.other".to_owned(), true)
        );
    }

    /// **The strips of the mixer are rebuilt only when the structure changes.**
    ///
    /// The heartbeat runs thirty times a second. A fader that moves, a snapshot of the
    /// engine's numbers and a notice from the engine do not change the *structure* of
    /// the mixer, so they must not rebuild its strips: the mixer would rebuild every
    /// strip of a big project thirty times a second, and the window would be drawn
    /// again for nothing.
    #[test]
    fn the_strips_are_rebuilt_only_when_the_structure_changes() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        assert_eq!(m.stems.len(), 2, "the project of the test has two stems");
        assert_eq!(m.strips.len(), 2, "every stem has a strip");
        assert_eq!(m.strips[0].name, "kick");
        assert!(m.strips[0].ready, "the first stem is ready");
        assert_eq!(
            m.strips[0].inserts.len(),
            1,
            "the compressor is on the first stem"
        );
        let rebuilds = m.strips_rebuilds;

        // A fader that moves: the mixer does not change.
        m.apply(&Event::MixChanged {
            stem: StemId(1),
            mix: StemMix {
                fader: Db(-3.0),
                ..StemMix::default()
            },
        });
        assert_eq!(
            m.strips_rebuilds, rebuilds,
            "a fader move does not rebuild the strips"
        );

        // A snapshot of the engine's numbers: the meters move, the mixer does not.
        m.apply_telemetry(&TelemetrySnapshot {
            health: EngineHealth {
                dsp_load: 0.4,
                xruns: 0,
                underruns: 0,
                read_errors: 0,
                plugin_failures: 0,
                sample_rate: SampleRate(48_000),
                buffer_frames: 256,
                resampling: false,
                playing: true,
                position: FrameCount(9_600),
            },
            master: Peak {
                left: 0.5,
                right: 0.4,
            },
            stems: vec![(
                StemId(1),
                Peak {
                    left: 0.2,
                    right: 0.2,
                },
            )],
        });
        assert_eq!(
            m.strips_rebuilds, rebuilds,
            "the telemetry does not rebuild the strips"
        );
        assert_eq!(
            m.stems[0].peak,
            Peak {
                left: 0.2,
                right: 0.2
            },
            "the telemetry is still applied to the model"
        );

        // A notice from the engine: the status line changes, the mixer does not.
        m.apply(&Event::EngineNotices(vec![]));
        assert_eq!(
            m.strips_rebuilds, rebuilds,
            "a notice does not rebuild the strips"
        );

        // A stem that is renamed: the mixer changes.
        m.apply(&Event::StemRenamed {
            stem: StemId(1),
            name: "Kick".into(),
        });
        assert_ne!(
            m.strips_rebuilds, rebuilds,
            "a renamed stem rebuilds the strips"
        );
        assert_eq!(m.strips[0].name, "Kick");
    }

    /// **The strips follow the stems that become ready.**
    ///
    /// A stem that is still being prepared shows its name and nothing else: when its
    /// audio is ready, its strip grows the controls, and the mixer has to be rebuilt.
    #[test]
    fn a_stem_that_becomes_ready_rebuilds_its_strip() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectOpened {
            project: Box::new(project()),
            path: PathBuf::from("/m/Song.infamous"),
            read_only: false,
        });
        let rebuilds = m.strips_rebuilds;
        assert!(!m.strips[1].ready, "the second stem is not ready yet");
        m.apply(&Event::StemReady { stem: StemId(2) });
        assert_ne!(
            m.strips_rebuilds, rebuilds,
            "a stem that becomes ready rebuilds its strip"
        );
        assert!(m.strips[1].ready);
    }

    // --- the editor tab: regions and waveforms ---------------------------

    /// `RegionAdded` selects the new region, and the `RegionsChanged` that follows keeps
    /// the selection because the region is in the list; a region that leaves the list is
    /// not selected any more. The view carries every field of the domain region: a
    /// swapped span, a wrong colour index or a dropped `looping`/`stems` must fail here
    /// (the round-10 review: this is the only place `region_view` sees a real `Region`).
    #[test]
    fn regions_follow_the_events_and_a_new_region_is_selected() {
        let mut m = AppModel::new(AppSettings::default());
        let mut p = project();
        let id = p
            .add_region(RegionSpan::new(FrameCount(0), FrameCount(10)).unwrap())
            .unwrap();
        // Non-default fields, so a swapped or dropped mapping cannot pass by accident.
        p.rename_region(id, "Chorus").unwrap();
        p.set_region_colour(id, RegionColour::new(5).unwrap())
            .unwrap();
        p.set_region_looping(id, true).unwrap();
        p.set_region_stems(id, BTreeSet::from([StemId(1)])).unwrap();
        m.apply(&Event::RegionAdded(id));
        m.apply(&Event::RegionsChanged(p.regions().to_vec()));
        assert_eq!(m.regions.len(), 1);
        assert_eq!(m.selected_region, Some(id));
        let view = &m.regions[0];
        assert_eq!(
            (
                view.id,
                view.name.as_str(),
                view.colour,
                view.start,
                view.end,
                view.looping
            ),
            (id, "Chorus", 5, FrameCount(0), FrameCount(10), true),
            "region_view maps every field of the domain region"
        );
        assert_eq!(
            view.stems,
            BTreeSet::from([StemId(1)]),
            "the stems the region renders come over too"
        );
        m.apply(&Event::RegionsChanged(Vec::new()));
        assert_eq!(
            m.selected_region, None,
            "a removed region is not selected any more"
        );
    }

    /// The review note of round 8: a legacy import places its regions before any audio is
    /// carried over, and when no audio is carried at all the `ProjectChanged` of the
    /// placement is the only announcement the window ever sees — the model must show the
    /// regions from it.
    #[test]
    fn a_rebuild_takes_the_regions_from_the_project() {
        let mut m = AppModel::new(AppSettings::default());
        let mut p = project();
        p.add_region(RegionSpan::new(FrameCount(0), FrameCount(10)).unwrap())
            .unwrap();
        m.apply(&Event::ProjectChanged(Box::new(p)));
        assert_eq!(m.regions.len(), 1);
    }

    /// **Review focus 1:** the waveforms are keyed by `CacheKey`, not by `StemId`, and a
    /// project rebuild does not touch them — not even when the project holds no stem with
    /// that key any more. That is the real scenario (the round-10 review: a prune to the
    /// keys the current project references would pass the old test but break this one):
    /// an undo removes the prepared stem, no stem holds the key, and when the undo is
    /// taken back the stem returns **without** a new `PeaksReady` — `request_peaks`
    /// de-dupes per epoch (`crates/application/src/session/peaks.rs`), so the retained
    /// map is the only source of the waveform. Closing the project forgets them.
    #[test]
    fn peaks_survive_a_project_rebuild() {
        let mut m = AppModel::new(AppSettings::default());
        let key = CacheKey("k".into());
        let peaks = Arc::new(infamous_dsp::PeakBuilder::new(1).finish());
        m.apply(&Event::PeaksReady {
            key: key.clone(),
            peaks,
        });
        // The prepared stem leaves the project (an undo removed it): no stem holds the
        // key any more, and the rebuild must keep the waveform anyway.
        let mut without = project();
        without.remove_stem(StemId(1)).unwrap();
        m.apply(&Event::ProjectChanged(Box::new(without)));
        assert!(
            m.waveforms.contains_key(&key),
            "no stem holds the key any more; the waveform must survive the rebuild"
        );
        // The undo is taken back: the stem returns, still without a new PeaksReady.
        m.apply(&Event::ProjectChanged(Box::new(project())));
        assert!(m.waveforms.contains_key(&key));
        m.apply(&Event::ProjectClosed);
        assert!(m.waveforms.is_empty(), "closing forgets them");
    }

    #[test]
    fn a_failed_waveform_is_remembered_until_it_is_ready() {
        let mut m = AppModel::new(AppSettings::default());
        let key = CacheKey("k".into());
        m.apply(&Event::PeaksFailed {
            key: key.clone(),
            reason: "disk".into(),
        });
        assert!(m.waveform_failed.contains(&key));
        m.apply(&Event::PeaksReady {
            key: key.clone(),
            peaks: Arc::new(infamous_dsp::PeakBuilder::new(1).finish()),
        });
        assert!(!m.waveform_failed.contains(&key));
    }

    #[test]
    fn a_finished_region_export_says_where_the_files_are() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::RegionExported {
            region: RegionId(1),
            paths: vec![
                PathBuf::from("/p/exports/a.wav"),
                PathBuf::from("/p/exports/b.wav"),
            ],
        });
        let status = m.status.unwrap();
        assert!(status.text.contains("2 files") && status.text.contains("exports"));
    }

    /// The stem's cache key is what its waveform is looked up by; it exists exactly while
    /// the stem is prepared (which is when it is ready).
    #[test]
    fn a_stem_view_knows_its_cache_key() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectChanged(Box::new(project())));
        assert!(m.stems.iter().all(|s| s.cache_key.is_some() == s.ready));
    }
}
