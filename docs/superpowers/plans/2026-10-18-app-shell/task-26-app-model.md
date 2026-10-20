# Task 26 — `AppModel`: what the UI shows, updated only from events

> Task 26 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 25 · **Can run in parallel with:** none · **Shared files (append conflicts possible):** none

Spec S17. A plain struct (no Vizia) holding everything the window renders, with two entry points:
`apply(&Event)` for command results and `apply_telemetry(&TelemetrySnapshot)` for the 30 Hz data.
Views (Tasks 28–35) wrap fields of it in Vizia signals; every rule about *what is shown* is tested here,
headless. The model never talks to a port and never sends a command.

How state arrives: `ProjectOpened` and `ProjectChanged` carry a whole `Project` and **rebuild** the
stem and chain sections (Tasks 7, 8, 11 emit `ProjectChanged` after every structural edit and after
undo/redo). Small events update in place: `MixChanged`, `EffectParamChanged`, `HistoryChanged`,
`DirtyChanged`, `Played`/`Paused`/`Sought`, `LoopChanged`, `SafetyLimiterChanged`, job events, plugin
events, settings events, engine notices. Selection survives a rebuild while its target exists.

**Files:**
- Create: `apps/desktop/src/model/{mod.rs,project.rs,status.rs}`
- Modify: `apps/desktop/src/lib.rs`

**Interfaces:**
- Consumes: `Event` and its payload types, `TelemetrySnapshot`, `Peak`, `Project`, `PluginInfo`,
  `AppSettings`, `ImportReport` (Tasks 3–15).
- Produces (`infamous_desktop::model`):
  - `AppModel::new(settings: AppSettings) -> Self` (`Default` settings allowed), `apply(&mut self, &Event)`,
    `apply_telemetry(&mut self, &TelemetrySnapshot)`, `select_stem(&mut self, Option<StemId>)`,
    `select_slot(&mut self, Option<SlotId>)`, `dismiss_status(&mut self)`, `take_recovery_offer(&mut self) -> Option<PathBuf>`.
  - public fields: `project: Option<ProjectView>`, `stems: Vec<StemView>`, `master: MasterView`,
    `transport: TransportView`, `jobs: Vec<JobView>`, `plugins: Vec<PluginInfo>`,
    `history: HistoryView { can_undo, can_redo }`, `status: Option<StatusLine>`,
    `health: Option<EngineHealth>`, `settings: AppSettings`, `selected_stem`, `selected_slot`,
    `recovery_offer: Option<PathBuf>`, `legacy_report: Option<(PathBuf, ImportReport)>`,
    `effect_params: BTreeMap<SlotId, Vec<EffectParam>>`.
  - `ProjectView { name: String, path: Option<PathBuf>, read_only: bool, dirty: bool }`;
    `StemView { id, name, mix: StemMix, ready: bool, peak: Peak, input_slots: Vec<SlotView>, insert_slots: Vec<SlotView> }`;
    `SlotView { id: SlotId, kind: String, title: String, bypassed: bool, missing: bool }`;
    `MasterView { safety_limiter: bool, slots: Vec<SlotView>, peak: Peak }`;
    `TransportView { playing: bool, position: FrameCount, length: FrameCount, loop_region: Option<LoopRegion>, sample_rate: SampleRate }`;
    `JobView { id: JobId, kind: JobKind, label: String, fraction: f32 }`;
    `StatusLine { severity: Severity, text: String }`, `Severity::{Info, Warning, Error}`.
  - `fn slot_title(kind: &str, plugins: &[PluginInfo]) -> (String, bool)`: title and whether the plugin
    is missing — a `clap:` kind is *missing* unless the plugin list has that id with status `Enabled`; the
    title is the plugin's name, or the bare id when unknown; a built-in kind's title is the kind itself.

- [ ] **Step 1: Write the failing tests**

`model/mod.rs` with only this test module (declare the submodules as empty files first so it
compiles): 

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{
        EffectParam, EngineHealth, EngineNotice, ImportReport, JobId, JobKind, PluginOrigin, PluginStatus, SkippedItem,
    };
    use infamous_domain::{
        ChainSection, ChainTarget, EffectKind, PluginId, PreparedStem, Project, ProjectName, StemMix, StemSource,
    };
    use infamous_units::{Db, FrameCount, SampleRate};
    use std::path::PathBuf;

    fn compressor_info(status: PluginStatus) -> PluginInfo {
        PluginInfo {
            id: PluginId("com.hai-fai.infamous.compressor".into()), name: "Compressor".into(), vendor: "Hai-Fai".into(),
            version: "0.11.0".into(), description: None, features: vec![], origin: PluginOrigin::FirstParty, status,
            update_available: None,
        }
    }

    /// Two stems (one ready), a compressor on the first, a gain on the master.
    fn project() -> Project {
        let mut p = Project::new(ProjectName::new("Song").unwrap(), SampleRate(48_000));
        let a = p.add_stem("kick".into(), StemSource::default()).unwrap();
        p.add_stem("bass".into(), StemSource::default()).unwrap();
        p.set_prepared(a, PreparedStem { key: infamous_domain::CacheKey("k".into()), channels: infamous_domain::Channels::Stereo, frames: FrameCount(96_000) }).unwrap();
        p.add_slot(ChainTarget::Stem(a, ChainSection::Insert), EffectKind("clap:com.hai-fai.infamous.compressor".into()), None).unwrap();
        p.add_slot(ChainTarget::Master, EffectKind("gain".into()), None).unwrap();
        p
    }

    fn opened(model: &mut AppModel) {
        model.apply(&Event::PluginsListed(vec![compressor_info(PluginStatus::Enabled)]));
        model.apply(&Event::ProjectOpened { project: Box::new(project()), path: PathBuf::from("/m/Song.infamous"), read_only: false });
    }

    #[test]
    fn opening_a_project_builds_the_stems_chains_and_transport() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        let pv = m.project.as_ref().unwrap();
        assert_eq!((pv.name.as_str(), pv.read_only, pv.dirty), ("Song", false, false));
        assert_eq!(m.stems.iter().map(|s| (s.name.as_str(), s.ready)).collect::<Vec<_>>(), [("kick", true), ("bass", false)]);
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
        m.apply(&Event::PluginsListed(vec![compressor_info(PluginStatus::Disabled)]));
        m.apply(&Event::ProjectOpened { project: Box::new(project()), path: PathBuf::from("/m"), read_only: false });
        assert!(m.stems[0].insert_slots[0].missing);
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectOpened { project: Box::new(project()), path: PathBuf::from("/m"), read_only: false });
        assert!(m.stems[0].insert_slots[0].missing, "unknown plugins are missing too");
        assert_eq!(m.stems[0].insert_slots[0].title, "com.hai-fai.infamous.compressor");
    }

    #[test]
    fn enabling_a_plugin_later_repairs_the_titles() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectOpened { project: Box::new(project()), path: PathBuf::from("/m"), read_only: false });
        m.apply(&Event::PluginsListed(vec![compressor_info(PluginStatus::Enabled)]));
        assert!(!m.stems[0].insert_slots[0].missing);
        assert_eq!(m.stems[0].insert_slots[0].title, "Compressor");
    }

    #[test]
    fn mix_events_update_in_place_and_the_selection_survives_a_rebuild() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        m.select_stem(Some(StemId(1)));
        m.apply(&Event::MixChanged { stem: StemId(1), mix: StemMix { fader: Db(-6.0), ..StemMix::default() } });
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
        m.apply(&Event::HistoryChanged { can_undo: true, can_redo: false });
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
        m.apply(&Event::JobStarted { id, kind: JobKind::IMPORT_STEM, label: "Import kick.wav".into() });
        m.apply(&Event::JobProgress { id, fraction: 0.5 });
        assert_eq!(m.jobs.len(), 1);
        assert_eq!(m.jobs[0].fraction, 0.5);
        m.apply(&Event::JobFailed { id, label: "Import kick.wav".into(), message: "unsupported format".into() });
        assert!(m.jobs.is_empty());
        let status = m.status.as_ref().unwrap();
        assert_eq!(status.severity, Severity::Error);
        assert!(status.text.contains("Import kick.wav") && status.text.contains("unsupported format"));
        m.dismiss_status();
        assert!(m.status.is_none());
        m.apply(&Event::JobStarted { id: JobId(4), kind: JobKind::IMPORT_STEM, label: "x".into() });
        m.apply(&Event::JobFinished(JobId(4)));
        assert!(m.jobs.is_empty());
        m.apply(&Event::JobStarted { id: JobId(5), kind: JobKind::IMPORT_STEM, label: "y".into() });
        m.apply(&Event::JobCancelled(JobId(5)));
        assert!(m.jobs.is_empty());
    }

    #[test]
    fn telemetry_updates_peaks_the_playhead_and_health() {
        let mut m = AppModel::new(AppSettings::default());
        opened(&mut m);
        let health = EngineHealth {
            dsp_load: 0.4, xruns: 0, underruns: 0, read_errors: 0, plugin_failures: 0,
            sample_rate: SampleRate(48_000),
            buffer_frames: 256, resampling: false, playing: true, position: FrameCount(9_600),
        };
        m.apply_telemetry(&TelemetrySnapshot {
            health, master: Peak { left: 0.5, right: 0.4 },
            stems: vec![(StemId(1), Peak { left: 0.2, right: 0.2 }), (StemId(99), Peak { left: 1.0, right: 1.0 })],
        });
        assert_eq!(m.stems[0].peak, Peak { left: 0.2, right: 0.2 });
        assert_eq!(m.stems[1].peak, Peak::default(), "no sample for stem 2 means silence");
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
        m.apply(&Event::EngineNotices(vec![EngineNotice::RecoveryFailed("no device".into())]));
        let s = m.status.as_ref().unwrap();
        assert_eq!(s.severity, Severity::Error);
        assert!(s.text.contains("no device"));
        m.apply(&Event::EngineNotices(vec![EngineNotice::DeviceRecovered { sample_rate: 44_100, resampling: true }]));
        assert_eq!(m.status.as_ref().unwrap().severity, Severity::Info);
    }

    #[test]
    fn recovery_and_legacy_report_are_kept_until_taken() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::RecoveryAvailable { path: PathBuf::from("/m/Song.infamous") });
        assert_eq!(m.take_recovery_offer(), Some(PathBuf::from("/m/Song.infamous")));
        assert_eq!(m.take_recovery_offer(), None);
        let report = ImportReport { carried: vec!["a.wav".into()], skipped: vec![SkippedItem { item: "beats.json".into(), reason: "later".into() }] };
        m.apply(&Event::LegacyReport { source: PathBuf::from("/old"), report: report.clone() });
        assert_eq!(m.legacy_report, Some((PathBuf::from("/old"), report)));
    }

    #[test]
    fn settings_plugins_and_effect_parameters_are_stored() {
        let mut m = AppModel::new(AppSettings::default());
        let mut s = AppSettings::default();
        s.ui.light_theme = true;
        m.apply(&Event::SettingsChanged { settings: Box::new(s.clone()), warnings: vec![] });
        assert_eq!(m.settings, s);
        let param = EffectParam { id: 1, name: "Threshold".into(), module: String::new(), min: -60.0, max: 0.0, default: -18.0, value: -18.0, text: "-18 dB".into(), stepped: false };
        m.apply(&Event::EffectParamsReported { slot: SlotId(1), params: vec![param.clone()] });
        let moved = EffectParam { value: -30.0, ..param.clone() };
        m.apply(&Event::EffectParamChanged { slot: SlotId(1), param: moved.clone() });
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
            outcome: infamous_application::RenderOutcome { frames: FrameCount(48_000), integrated_lufs: Some(-23.0), true_peak_db: -1.0, gain_db: -2.5 },
        });
        let s = m.status.as_ref().unwrap();
        assert_eq!(s.severity, Severity::Info);
        assert!(s.text.contains("mix.wav") && s.text.contains("-23.0"), "{}", s.text);
        m.apply(&Event::ProjectSaved { path: PathBuf::from("/m/Song.infamous") });
        assert!(m.status.as_ref().unwrap().text.contains("Saved"));
    }
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features model` (FAIL: `AppModel` missing).

- [ ] **Step 3: Implement**

`model/status.rs`:

```rust
//! The one-line status the window shows at the bottom.

/// How serious a status line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Information.
    Info,
    /// Something to look at.
    Warning,
    /// Something failed.
    Error,
}

/// The message in the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLine {
    /// Colour and icon choice.
    pub severity: Severity,
    /// The text.
    pub text: String,
}
```

`model/project.rs`: the view structs listed in the Interfaces block plus
`pub fn slot_title(kind: &str, plugins: &[PluginInfo]) -> (String, bool)`:

```rust
pub fn slot_title(kind: &str, plugins: &[PluginInfo]) -> (String, bool) {
    let Some(id) = kind.strip_prefix("clap:") else {
        return (kind.to_owned(), false);
    };
    match plugins.iter().find(|p| p.id.0 == id) {
        Some(info) => (info.name.clone(), info.status != PluginStatus::Enabled),
        None => (id.to_owned(), true),
    }
}
```

`model/mod.rs` — `AppModel` and `apply`. The shape (complete the arms for every `Event` variant the
tests above and the Interfaces list name; **end the `match` with `_ => {}`** so new events from later
tasks need no change here):

```rust
impl AppModel {
    pub fn apply(&mut self, event: &Event) {
        match event {
            Event::ProjectOpened { project, path, read_only } => {
                self.reset_project_state();
                self.project = Some(ProjectView { name: project.name().as_str().to_owned(), path: Some(path.clone()), read_only: *read_only, dirty: false });
                self.rebuild(project);
            }
            Event::ProjectChanged(project) => self.rebuild(project),
            Event::ProjectClosed => self.reset_project_state(),
            Event::PluginsListed(list) | Event::PluginsRescanned(list) => {
                self.plugins = list.clone();
                self.retitle_slots();
            }
            Event::MixChanged { stem, mix } => {
                if let Some(s) = self.stems.iter_mut().find(|s| s.id == *stem) { s.mix = *mix; }
            }
            Event::DirtyChanged(dirty) => { if let Some(p) = self.project.as_mut() { p.dirty = *dirty; } }
            Event::HistoryChanged { can_undo, can_redo } => self.history = HistoryView { can_undo: *can_undo, can_redo: *can_redo },
            Event::Played => self.transport.playing = true,
            Event::Paused => self.transport.playing = false,
            Event::Sought(position) => self.transport.position = *position,
            Event::LoopChanged(region) => self.transport.loop_region = *region,
            Event::SafetyLimiterChanged(on) => self.master.safety_limiter = *on,
            Event::JobStarted { id, kind, label } => self.jobs.push(JobView { id: *id, kind: *kind, label: label.clone(), fraction: 0.0 }),
            Event::JobProgress { id, fraction } => { /* update */ }
            Event::JobFinished(id) | Event::JobCancelled(id) => self.jobs.retain(|j| j.id != *id),
            Event::JobFailed { id, label, message } => {
                self.jobs.retain(|j| j.id != *id);
                self.set_status(Severity::Error, format!("{label} failed: {message}"));
            }
            Event::EngineNotices(list) => for n in list { self.notice(n); },
            Event::RecoveryAvailable { path } => self.recovery_offer = Some(path.clone()),
            Event::LegacyReport { source, report } => self.legacy_report = Some((source.clone(), report.clone())),
            Event::SettingsReported(s) => self.settings = (**s).clone(),
            Event::SettingsChanged { settings, .. } => self.settings = (**settings).clone(),
            Event::EffectParamsReported { slot, params } => { self.effect_params.insert(*slot, params.clone()); }
            Event::EffectParamChanged { slot, param } => { /* replace the entry with the same id */ }
            Event::ExportFinished { path, outcome } => { /* "Exported <file name> (<lufs> LUFS, true peak <db> dBFS)" */ }
            Event::ProjectSaved { .. } => self.set_status(Severity::Info, "Saved".into()),
            Event::EngineHealthReported(h) => self.health = Some(*h),
            _ => {}
        }
    }
```

`rebuild(&mut self, project: &Project)` replaces `stems`, `master` (limiter + slots, keeping `peak`),
`transport.length` (= `project.graph().length()`), `transport.sample_rate`, `transport.loop_region`,
keeps each stem's previous `peak`, drops `selected_stem`/`selected_slot` whose targets vanished and
removes `effect_params` of vanished slots. `retitle_slots` recomputes `title`/`missing` of every slot
from `self.plugins`. `notice` maps: `DeviceLost` → Warning "Audio device lost; trying the default
device", `DeviceRecovered { sample_rate, resampling }` → Info "Audio is back (<rate> Hz<, resampling>)",
`RecoveryFailed(why)` → Error "No audio device: <why>", `XrunsIncreased(n)` → Warning "Audio dropouts
(<n>); try a larger buffer in Settings", `UnderrunsIncreased`/`SourceReadErrors` → Warning, plugin
notices → Warning "Plugin <slot> …" (keep the text short). The export status uses
`format!("{:.1}", lufs)` so `-23.0` appears literally. `apply_telemetry` sets `health`, `transport.playing`,
`transport.position`, `master.peak`, and each stem's `peak` from the matching entry (default when none).

- [ ] **Step 4: Run to verify it passes** — `cargo test -p infamous-desktop --no-default-features model` — Expected: 13 passed.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): AppModel, the event-driven view state"
```
