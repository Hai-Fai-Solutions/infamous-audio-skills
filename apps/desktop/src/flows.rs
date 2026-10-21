//! Headless flows for projects, import and export.
//!
//! The rules of this module are the rules of the buttons that start or end a session of
//! work: the new project's name, the guard in front of everything that would throw unsaved
//! work away, the recent list, the import of dropped files and the export of the mix.
//! They are plain Rust, so they are tested without a window.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use infamous_application::{AppError, Command, ExportRequest, StorageError};
use infamous_domain::ProjectName;
use infamous_units::SampleRate;

use crate::model::AppModel;

/// The sample rates the New dialog offers.
pub const RATES: [u32; 3] = [44_100, 48_000, 96_000];

/// Why a draft cannot become a project.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DraftError {
    /// The name is not a valid project name.
    #[error("{0}")]
    BadName(String),
    /// No folder was chosen for the project.
    #[error("choose a folder for the project")]
    NoFolder,
    /// Something is already there.
    #[error("{0:?} already exists; choose another name or folder")]
    TargetExists(PathBuf),
}

/// The New-project form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProjectDraft {
    /// The name the user typed.
    pub name: String,
    /// The folder the project folder is created in.
    pub parent: Option<PathBuf>,
    /// Which of [`RATES`] the project runs at.
    pub rate_index: usize,
}

impl Default for NewProjectDraft {
    fn default() -> Self {
        Self {
            name: String::new(),
            parent: None,
            rate_index: 1,
        }
    }
}

impl NewProjectDraft {
    /// The live message under the name field, if the name is not valid (empty is not an
    /// error yet).
    pub fn name_error(&self) -> Option<String> {
        if self.name.is_empty() {
            None
        } else {
            ProjectName::new(&self.name)
                .err()
                .map(|error| error.to_string())
        }
    }

    /// The command, or the first problem.
    pub fn finish(&self, exists: &dyn Fn(&Path) -> bool) -> Result<Command, DraftError> {
        let name =
            ProjectName::new(&self.name).map_err(|error| DraftError::BadName(error.to_string()))?;
        let parent = self.parent.clone().ok_or(DraftError::NoFolder)?;
        let target = parent.join(name.folder_name());
        if exists(&target) {
            return Err(DraftError::TargetExists(target));
        }
        let rate = RATES.get(self.rate_index).copied().unwrap_or(48_000);
        Ok(Command::NewProject {
            name,
            parent,
            sample_rate: SampleRate(rate),
        })
    }
}

/// `OpenProject`.
pub fn open_project_command(path: PathBuf, read_only: bool) -> Command {
    Command::OpenProject { path, read_only }
}

/// The command that throws the autosave away: the user keeps the saved version.
///
/// The autosave holds the work that was not saved. When the user throws that work away,
/// the autosave must not be offered for recovery again on the next open.
pub fn discard_autosave_command() -> Command {
    Command::DiscardAutosave
}

/// Whether a failed open should offer "open read-only".
pub fn offers_read_only(error: &AppError) -> bool {
    matches!(error, AppError::Storage(StorageError::Locked { .. }))
}

/// What the user wanted to do when unsaved changes got in the way.
#[derive(Debug, Clone, PartialEq)]
pub enum PendingAction {
    /// Create a project.
    New(Command),
    /// Open a project.
    Open(Command),
    /// Import an old project.
    Legacy(Command),
    /// Close the window.
    Quit,
}

/// The answer to "you have unsaved changes".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedChoice {
    /// Save the project first.
    Save,
    /// Throw the changes away.
    Discard,
    /// Stay where we are.
    Cancel,
}

/// The commands that clear the way, or `None` to stay where we are.
pub fn unsaved_steps(choice: UnsavedChoice) -> Option<Vec<Command>> {
    match choice {
        UnsavedChoice::Save => Some(vec![Command::SaveProject]),
        UnsavedChoice::Discard => Some(vec![Command::CloseProject {
            discard_changes: true,
        }]),
        UnsavedChoice::Cancel => None,
    }
}

/// Whether to run `action` or ask first.
#[derive(Debug, Clone, PartialEq)]
pub enum Guarded {
    /// Nothing would be lost: go ahead.
    Proceed(PendingAction),
    /// The project has unsaved changes: ask first.
    Ask(PendingAction),
}

/// `Ask` exactly when the open project has unsaved changes.
///
/// This is the same rule the close policy uses ([`crate::close_policy`]): a project with
/// unsaved changes is worth more to the user than the action that would replace it.
pub fn guard(model: &AppModel, action: PendingAction) -> Guarded {
    if model.project.as_ref().is_some_and(|project| project.dirty) {
        Guarded::Ask(action)
    } else {
        Guarded::Proceed(action)
    }
}

/// Recently opened projects, newest first.
pub fn recent_projects(model: &AppModel) -> Vec<PathBuf> {
    model.settings.recent_projects.clone()
}

/// `ImportStems`, or `None` when nothing was chosen.
pub fn import_command(files: Vec<PathBuf>) -> Option<Command> {
    (!files.is_empty()).then_some(Command::ImportStems(files))
}

/// Collects dropped files until no new one has arrived for `idle`.
///
/// A drop of twenty files is one command, not twenty: the window collects the files and
/// sends them when the drop is over.
#[derive(Debug)]
pub struct DropBatcher {
    /// How long the batch waits for another file.
    idle: Duration,
    /// The files of the batch so far.
    files: Vec<PathBuf>,
    /// When the last file arrived.
    last: Option<Instant>,
}

impl DropBatcher {
    /// A batcher that waits `idle` after the last file.
    pub fn new(idle: Duration) -> Self {
        Self {
            idle,
            files: Vec::new(),
            last: None,
        }
    }

    /// Adds a file to the batch.
    pub fn push(&mut self, path: PathBuf, now: Instant) {
        self.files.push(path);
        self.last = Some(now);
    }

    /// The batch, when no new file arrived for `idle`.
    pub fn take_ready(&mut self, now: Instant) -> Option<Vec<PathBuf>> {
        let last = self.last?;
        if now.duration_since(last) >= self.idle {
            self.last = None;
            Some(std::mem::take(&mut self.files))
        } else {
            None
        }
    }
}

/// `<project>.wav`.
pub fn suggested_export_name(model: &AppModel) -> String {
    model.project.as_ref().map_or_else(
        || "mix.wav".to_owned(),
        |project| format!("{}.wav", project.name),
    )
}

/// `ExportMix` for `chosen`, with the export defaults from the settings.
pub fn export_command(model: &AppModel, chosen: PathBuf) -> Option<Command> {
    model.project.as_ref()?;
    let is_wav = chosen
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"));
    let path = if is_wav {
        chosen
    } else {
        let mut name = chosen.into_os_string();
        name.push(".wav");
        PathBuf::from(name)
    };
    let export = &model.settings.export;
    Some(Command::ExportMix(Box::new(ExportRequest {
        path,
        format: export.format,
        mode: export.mode,
        target_lufs: export.target_lufs,
        ceiling_db: export.ceiling_db,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{AppError, Event, StorageError};
    use infamous_domain::{Project, ProjectName};
    use infamous_units::SampleRate;
    use std::time::{Duration, Instant};

    fn draft(name: &str, parent: Option<&str>) -> NewProjectDraft {
        NewProjectDraft {
            name: name.into(),
            parent: parent.map(PathBuf::from),
            rate_index: 1,
        }
    }

    fn never(_: &Path) -> bool {
        false
    }

    #[test]
    fn a_valid_draft_becomes_a_new_project_command() {
        let command = draft("My Song", Some("/music")).finish(&never).unwrap();
        assert_eq!(
            command,
            Command::NewProject {
                name: ProjectName::new("My Song").unwrap(),
                parent: PathBuf::from("/music"),
                sample_rate: SampleRate(48_000)
            }
        );
        let mut hi = draft("S", Some("/m"));
        hi.rate_index = 2;
        assert!(matches!(
            hi.finish(&never),
            Ok(Command::NewProject {
                sample_rate: SampleRate(96_000),
                ..
            })
        ));
    }

    #[test]
    fn problems_are_reported_in_words() {
        assert!(matches!(
            draft("", Some("/m")).finish(&never),
            Err(DraftError::BadName(_))
        ));
        assert!(matches!(
            draft("a/b", Some("/m")).finish(&never),
            Err(DraftError::BadName(_))
        ));
        assert_eq!(draft("S", None).finish(&never), Err(DraftError::NoFolder));
        assert_eq!(
            draft("S", Some("/m")).finish(&|p| p == Path::new("/m/S.infamous")),
            Err(DraftError::TargetExists(PathBuf::from("/m/S.infamous")))
        );
        assert!(draft("a/b", None).name_error().unwrap().contains('/'));
        assert_eq!(draft("fine name", None).name_error(), None);
        assert!(
            DraftError::TargetExists(PathBuf::from("/m/S.infamous"))
                .to_string()
                .contains("already exists")
        );
    }

    #[test]
    fn an_out_of_range_rate_index_falls_back_to_48k() {
        let mut d = draft("S", Some("/m"));
        d.rate_index = 99;
        assert!(matches!(
            d.finish(&never),
            Ok(Command::NewProject {
                sample_rate: SampleRate(48_000),
                ..
            })
        ));
    }

    fn dirty_model(dirty: bool) -> AppModel {
        let mut m = AppModel::new(Default::default());
        let p = Project::new(ProjectName::new("S").unwrap(), SampleRate(48_000));
        m.apply(&Event::ProjectOpened {
            project: Box::new(p),
            path: PathBuf::from("/m/S.infamous"),
            read_only: false,
        });
        m.apply(&Event::DirtyChanged(dirty));
        m
    }

    #[test]
    fn unsaved_work_is_asked_about_before_anything_replaces_it() {
        assert_eq!(
            guard(&dirty_model(true), PendingAction::Quit),
            Guarded::Ask(PendingAction::Quit)
        );
        assert_eq!(
            guard(&dirty_model(false), PendingAction::Quit),
            Guarded::Proceed(PendingAction::Quit)
        );
        assert_eq!(
            guard(&AppModel::new(Default::default()), PendingAction::Quit),
            Guarded::Proceed(PendingAction::Quit)
        );
    }

    #[test]
    fn the_three_answers_map_to_steps() {
        assert_eq!(
            unsaved_steps(UnsavedChoice::Save),
            Some(vec![Command::SaveProject])
        );
        assert_eq!(
            unsaved_steps(UnsavedChoice::Discard),
            Some(vec![Command::CloseProject {
                discard_changes: true
            }])
        );
        assert_eq!(unsaved_steps(UnsavedChoice::Cancel), None);
    }

    #[test]
    fn keeping_the_saved_version_throws_the_autosave_away() {
        // The offer of the recovery comes back on every open as long as the autosave is
        // there: keeping the saved version removes it.
        assert_eq!(discard_autosave_command(), Command::DiscardAutosave);
    }

    #[test]
    fn opening_read_only_is_offered_only_for_a_locked_project() {
        assert_eq!(
            open_project_command(PathBuf::from("/m/S.infamous"), true),
            Command::OpenProject {
                path: PathBuf::from("/m/S.infamous"),
                read_only: true
            }
        );
        assert!(offers_read_only(&AppError::Storage(StorageError::Locked {
            path: PathBuf::from("/m")
        })));
        assert!(!offers_read_only(&AppError::Storage(
            StorageError::NotFound {
                path: PathBuf::from("/m")
            }
        )));
        assert!(!offers_read_only(&AppError::UnsavedChanges));
    }

    #[test]
    fn recents_come_from_the_settings_in_order() {
        let mut m = AppModel::new(Default::default());
        let s = infamous_domain::AppSettings {
            recent_projects: vec![PathBuf::from("/b.infamous"), PathBuf::from("/a.infamous")],
            ..Default::default()
        };
        m.apply(&Event::SettingsChanged {
            settings: Box::new(s),
            warnings: vec![],
        });
        assert_eq!(
            recent_projects(&m),
            [PathBuf::from("/b.infamous"), PathBuf::from("/a.infamous")]
        );
    }

    #[test]
    fn import_needs_files_and_drops_are_batched_until_idle() {
        assert_eq!(import_command(vec![]), None);
        assert_eq!(
            import_command(vec![PathBuf::from("/a.wav")]),
            Some(Command::ImportStems(vec![PathBuf::from("/a.wav")]))
        );
        let t0 = Instant::now();
        let mut b = DropBatcher::new(Duration::from_millis(100));
        b.push(PathBuf::from("/a.wav"), t0);
        b.push(PathBuf::from("/b.wav"), t0 + Duration::from_millis(60));
        assert_eq!(
            b.take_ready(t0 + Duration::from_millis(120)),
            None,
            "still within the idle window of the last drop"
        );
        assert_eq!(
            b.take_ready(t0 + Duration::from_millis(170)),
            Some(vec![PathBuf::from("/a.wav"), PathBuf::from("/b.wav")])
        );
        assert_eq!(
            b.take_ready(t0 + Duration::from_secs(5)),
            None,
            "a batch is delivered once"
        );
    }

    #[test]
    fn export_uses_the_settings_and_fixes_the_extension() {
        let mut m = dirty_model(false);
        let mut s = infamous_domain::AppSettings::default();
        s.export.mode = infamous_domain::ExportMode::Peak;
        s.export.format = infamous_domain::ExportFormat::Pcm24;
        m.apply(&Event::SettingsChanged {
            settings: Box::new(s),
            warnings: vec![],
        });
        match export_command(&m, PathBuf::from("/out/mix")).unwrap() {
            Command::ExportMix(r) => {
                assert_eq!(r.path, PathBuf::from("/out/mix.wav"));
                assert_eq!(r.mode, infamous_domain::ExportMode::Peak);
                assert_eq!(r.format, infamous_domain::ExportFormat::Pcm24);
                assert_eq!((r.target_lufs, r.ceiling_db), (-23.0, -1.0));
            }
            other => panic!("unexpected {other:?}"),
        }
        match export_command(&m, PathBuf::from("/out/MIX.WAV")).unwrap() {
            Command::ExportMix(r) => assert_eq!(r.path, PathBuf::from("/out/MIX.WAV")),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            export_command(
                &AppModel::new(Default::default()),
                PathBuf::from("/o/x.wav")
            ),
            None
        );
        assert_eq!(suggested_export_name(&m), "S.wav");
        assert_eq!(
            suggested_export_name(&AppModel::new(Default::default())),
            "mix.wav"
        );
    }
}
