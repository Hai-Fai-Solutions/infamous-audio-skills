# Task 26 — `AppModel`: what the UI shows, updated only from events

> Task 26 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 25 · **Can run in parallel with:** none · **Shared files (append conflicts possible):** none

Spec S17. A plain struct (no Vizia) holding everything the window renders, with two entry points:
`apply(&Event)` for command results and `apply_telemetry(&TelemetrySnapshot)` for the 30 Hz data.
Views (Tasks 28–35) wrap fields of it in Vizia signals; every rule about *what is shown* is tested here,
headless. The model never talks to a port and never sends a command.

How state arrives: `ProjectOpened` and `ProjectChanged` carry a whole `Project` and **rebuild**
the stem and chain sections (Tasks 7, 8, 11 emit `ProjectChanged` after every structural edit and after
undo/redo). Small events update in place: `MixChanged`, `EffectParamChanged`, `HistoryChanged`,
`DirtyChanged`, `Played`/`Paused`/`Sought`, `LoopChanged`, `SafetyLimiterChanged`, job events, plugin
events, settings events, engine notices. Selection survives a rebuild while its target exists.

**Files:**
- Create: `apps/desktop/src/model/{mod.rs,project.rs,status.rs}`
- Modify: `apps/desktop/src/lib.rs` (one line: `pub mod model;`)

**Interfaces:**
- Consumes: `Event` and its payload types, `TelemetrySnapshot`, `Peak`, `Project`, `PluginInfo`,
  `AppSettings`, `ImportReport` (Tasks 3–15).
- Produces (`infamous_desktop::model`):
  - `AppModel::new(settings: AppSettings) -> Self`, `apply(&mut self, &Event)`,
    `apply_telemetry(&mut self, &TelemetrySnapshot)`, `select_stem(&mut self, Option<StemId>)`,
    `select_slot(&mut self, Option<SlotId>)`, `dismiss_status(&mut self)`,
    `take_recovery_offer(&mut self) -> Option<PathBuf>`.
  - public fields: `project: Option<ProjectView>`, `stems: Vec<StemView>`, `master: MasterView`,
    `transport: TransportView`, `jobs: Vec<JobView>`, `plugins: Vec<PluginInfo>`,
    `history: HistoryView { can_undo, can_redo }`, `status: Option<StatusLine>`,
    `health: Option<EngineHealth>`, `settings: AppSettings`, `selected_stem`, `selected_slot`,
    `recovery_offer: Option<PathBuf>`, `legacy_report: Option<(PathBuf, ImportReport)>`,
    `effect_params: BTreeMap<SlotId, Vec<EffectParam>>`, and — **not in the plan** —
    `logs: Vec<LogRecord>` and `log_settings: Option<LogSettings>` (the log events of the
    application have no other home; see "What the plan did not know" below).
  - `ProjectView { name: String, path: Option<PathBuf>, read_only: bool, dirty: bool }`;
    `StemView { id, name, mix: StemMix, ready: bool, peak: Peak, input_slots: Vec<SlotView>, insert_slots: Vec<SlotView> }`;
    `SlotView { id: SlotId, kind: String, title: String, bypassed: bool, missing: bool }`;
    `MasterView { safety_limiter: bool, slots: Vec<SlotView>, peak: Peak }`;
    `TransportView { playing: bool, position: FrameCount, length: FrameCount, loop_region: Option<LoopRegion>, sample_rate: SampleRate }`;
    `JobView { id: JobId, kind: JobKind, label: String, fraction: f32 }`;
    `StatusLine { severity: Severity, text: String }`, `Severity::{Info, Warning, Error}`.
  - `pub fn slot_title(kind: &str, plugins: &[PluginInfo]) -> (String, bool)`: title and whether the plugin
    is missing — a `clap:` kind is *missing* unless the plugin list has that id with status `Enabled`; the
    title is the plugin's name, or the bare id when unknown; a built-in kind's title is the kind itself.
  - `pub fn slot_view(slot: &EffectSlot, plugins: &[PluginInfo]) -> SlotView`: one slot of a chain,
    as the window shows it.

The model is built without the `gui` feature: `cargo test -p infamous-desktop --no-default-features model`
builds and runs it (the crate's `gui` feature is still empty, as Task 25 left it).

- [ ] **Step 1: Write the failing tests**

`model/mod.rs` with only this test module (declare the submodules as empty files first so it
compiles):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{
        EffectParam, EngineHealth, EngineNotice, ImportReport, JobId, JobKind, LogLevel,
        LogQueryResult, LogRecord, PluginOrigin, PluginStatus, SkippedItem,
    };
    use infamous_domain::{
        ChainSection, ChainTarget, EffectKind, PluginId, PreparedStem, Project, ProjectName,
        StemMix, StemSource,
    };
    use infamous_units::{Db, FrameCount, SampleRate};
    use std::path::PathBuf;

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
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features model`
(FAIL: `cannot find type 'AppModel' in this scope` — the model does not exist yet).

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

`model/project.rs`:

```rust
//! What the window shows about the open project.
//!
//! These are plain data: the views (Tasks 28–35) wrap them in Vizia signals. Nothing here
//! talks to a port or sends a command; the model builds them from the events the
//! application emits.

use std::path::PathBuf;

use infamous_application::{Peak, PluginInfo, PluginStatus};
use infamous_domain::{CLAP_KIND_PREFIX, EffectSlot, LoopRegion, SlotId, StemId, StemMix};
use infamous_units::{FrameCount, SampleRate};

/// The open project, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectView {
    /// The project's name.
    pub name: String,
    /// The folder it lives in; `None` while it is only in memory.
    pub path: Option<PathBuf>,
    /// Whether the folder may not be written.
    pub read_only: bool,
    /// Whether the project has changes that are not saved yet.
    pub dirty: bool,
}

/// One stem, as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct StemView {
    /// The stem.
    pub id: StemId,
    /// Its name.
    pub name: String,
    /// Its mixer state.
    pub mix: StemMix,
    /// Whether its audio is decoded and ready to play.
    pub ready: bool,
    /// Its peak since the last snapshot.
    pub peak: Peak,
    /// The effects before the inserts.
    pub input_slots: Vec<SlotView>,
    /// The insert effects.
    pub insert_slots: Vec<SlotView>,
}

/// One effect slot, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotView {
    /// The slot.
    pub id: SlotId,
    /// The effect it holds, as the project spells it (`gain`, `clap:<plugin id>`).
    pub kind: String,
    /// What the slot is called: the plugin's name, or the kind itself.
    pub title: String,
    /// Whether the effect is skipped.
    pub bypassed: bool,
    /// Whether the plugin is missing: not installed, not enabled, or unknown.
    pub missing: bool,
}

/// The master section, as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct MasterView {
    /// Whether the true-peak safety limiter is active.
    pub safety_limiter: bool,
    /// The master chain.
    pub slots: Vec<SlotView>,
    /// The peak of the master bus since the last snapshot.
    pub peak: Peak,
}

impl Default for MasterView {
    fn default() -> Self {
        Self {
            safety_limiter: true,
            slots: Vec::new(),
            peak: Peak::default(),
        }
    }
}

/// The transport, as the window shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportView {
    /// Whether the transport is playing.
    pub playing: bool,
    /// The position being heard.
    pub position: FrameCount,
    /// The length of the longest prepared stem.
    pub length: FrameCount,
    /// The loop region, if there is one.
    pub loop_region: Option<LoopRegion>,
    /// The rate the project runs at.
    pub sample_rate: SampleRate,
}

impl Default for TransportView {
    fn default() -> Self {
        Self {
            playing: false,
            position: FrameCount(0),
            length: FrameCount(0),
            loop_region: None,
            sample_rate: SampleRate(48_000),
        }
    }
}

/// What a slot is called, and whether its plugin is missing.
///
/// A built-in kind (`gain`) is called by its own name and is never missing. A plugin kind
/// (`clap:<plugin id>`) is called by the plugin's name when the catalog knows the plugin and
/// it is enabled; otherwise it is missing, and it is called by the bare plugin id when the
/// catalog does not know it at all.
pub fn slot_title(kind: &str, plugins: &[PluginInfo]) -> (String, bool) {
    let Some(id) = kind.strip_prefix(CLAP_KIND_PREFIX) else {
        return (kind.to_owned(), false);
    };
    match plugins.iter().find(|p| p.id.0 == id) {
        Some(info) => (info.name.clone(), info.status != PluginStatus::Enabled),
        None => (id.to_owned(), true),
    }
}

/// What the window shows for one effect slot.
pub fn slot_view(slot: &EffectSlot, plugins: &[PluginInfo]) -> SlotView {
    let (title, missing) = slot_title(&slot.kind.0, plugins);
    SlotView {
        id: slot.id,
        kind: slot.kind.0.clone(),
        title,
        bypassed: slot.bypassed,
        missing,
    }
}
```

`model/mod.rs` — `AppModel` and `apply`. The `match` ends with `_ => {}` so new events from later
tasks need no change here; the events that carry nothing the window shows (`EffectAdded`,
`EffectMoved`, `StemAdded`, `GraphLoaded`, `Autosaved`) fall into that arm, because the
`ProjectChanged` that follows them carries the structure they describe.

```rust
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

mod project;
mod status;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use infamous_application::{
    EffectParam, EngineHealth, EngineNotice, Event, ImportReport, JobId, JobKind, LogRecord,
    LogSettings, Peak, PluginInfo, PluginOrigin, PluginStatus, TelemetrySnapshot,
};
use infamous_domain::{AppSettings, Project, SlotId, StemId};

pub use project::{
    MasterView, ProjectView, SlotView, StemView, TransportView, slot_title, slot_view,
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
            // The events that carry nothing the window shows: the graph was loaded (the
            // stems come from the project), an effect was added or moved (the rebuild that
            // follows carries them), a stem was added (the rebuild carries it) and the
            // autosave was written (the dirty flag says what is not saved yet).
            _ => {}
        }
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

    /// Clears the status line.
    pub fn dismiss_status(&mut self) {
        self.status = None;
    }

    /// Takes the recovery offer, if there is one.
    pub fn take_recovery_offer(&mut self) -> Option<PathBuf> {
        self.recovery_offer.take()
    }

    /// Puts a line in the status bar.
    fn set_status(&mut self, severity: Severity, text: String) {
        self.status = Some(StatusLine { severity, text });
    }

    /// Builds the stem and chain sections from a project.
    ///
    /// The peaks of the stems and of the master bus are kept: a rebuild is not a new
    /// measurement. The selection survives as long as its target is still there.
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

- [ ] **Step 4: Run to verify it passes** — `cargo test -p infamous-desktop --no-default-features model`
— Expected: **23 passed** (the 13 of the plan and 10 more for the rules the plan does not spell out).

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): AppModel, the event-driven view state"
```

## What the plan did not know (the plan was wrong; the code is the authority)

The plan was written against an older `Event` enum and an older API. The code above is what the
model really does; the differences are:

1. **`Event` has grown.** The plan lists a handful of events; `crates/application/src/event.rs` has
   many more. Every one of them is handled, and the ones the plan does not mention are:
   - `PluginInstalled` / `PluginUninstalled` / `PluginEnabledChanged`: the plugin's state in
     `self.plugins` (`Enabled`/`Disabled`/`Available`) and then every slot is named again. An
     installed plugin is installed but **not** enabled (`Disabled`), an uninstalled first-party
     plugin is `Available` again and an uninstalled third-party plugin leaves the list.
   - `StemRenamed`, `StemReady`, `StemUnavailable`, `StemRemoved`: the stem in place.
     `StemUnavailable` also leaves a warning line ("<stem> is not available: <reason>").
   - `EffectRemoved`: the slot leaves the view, its parameters are forgotten and the selection of
     that slot is dropped. `EffectBypassChanged` sets the bypass flag of the slot in place.
   - `LogSettingsReported`, `LogSettingsChanged`, `LogsQueried`: the plan's field list has no
     place for the log state, so the model grew two fields for it: `log_settings: Option<LogSettings>`
     and `logs: Vec<LogRecord>` (the logs window of Task 33 reads them).
   - `SettingsChanged` with warnings leaves a warning line that names every replaced value.
   - `ProjectSaved` also updates the path of the open project and says "Saved <file>".
   - `EffectAdded`, `EffectMoved`, `StemAdded`, `GraphLoaded` and `Autosaved` show nothing: the
     `ProjectChanged` that follows an edit carries the structure, and the dirty flag says what is
     not saved yet. They fall into the `_` arm.
2. **`Project::graph()` holds the prepared stems only.** The stem list shows every stem of the
   project (`Project::stems()`), ready or not; `transport.length` is the length of the longest
   *prepared* stem, because an unprepared stem has no length yet.
3. **`SampleRate` has no `Default`**, so `TransportView` has a hand-written one (48 kHz).
4. **The plugin prefix is `infamous_domain::CLAP_KIND_PREFIX`**, not the literal `"clap:"`.
5. **`ProjectChanged` without an open project** builds one (the event carries the whole project,
   so the name is known; the path is not). `ProjectOpened` and `ProjectClosed` clear everything
   that belongs to the project, including the history flags and the parameters of the slots.
6. **The plan's 13 tests are 23 now.** The ten extra ones cover the rules the plan leaves to the
   reader: an event about a stem, a slot or a job that the window does not know changes nothing
   (the model never panics), the selection of a slot survives a rebuild, a renamed/ready/unusable
   stem is shown, the plugin events change what the slots show, the meters survive a rebuild, the
   log events are kept, replaced settings leave a warning line and `slot_title` is what it says.
