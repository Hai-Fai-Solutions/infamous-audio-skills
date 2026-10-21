//! Executes the settings commands.

use infamous_domain::AppSettings;

use crate::command::{Command, CommandId};
use crate::error::AppError;
use crate::event::Event;
use crate::pipeline::CommandHandler;
use crate::ports::PortError;
use crate::settings_ports::SettingsRepository;

/// Owns the current settings; every change is validated, saved, then adopted.
pub struct SettingsHandler<R> {
    repository: R,
    current: AppSettings,
}

fn port(error: PortError) -> AppError {
    AppError::Port {
        port: "SettingsRepository",
        message: error.0,
    }
}

impl<R: SettingsRepository> SettingsHandler<R> {
    /// A handler starting from `initial` (already sanitized by the composition root).
    pub fn new(repository: R, initial: AppSettings) -> Self {
        Self {
            repository,
            current: initial,
        }
    }

    fn adopt(&mut self, wanted: AppSettings) -> Result<Vec<Event>, AppError> {
        let (settings, warnings) = wanted.sanitized();
        self.repository.save(&settings).map_err(port)?;
        self.current = settings.clone();
        Ok(vec![Event::SettingsChanged {
            settings: Box::new(settings),
            warnings,
        }])
    }
}

impl<R: SettingsRepository> CommandHandler for SettingsHandler<R> {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::GetSettings => Ok(vec![Event::SettingsReported(Box::new(
                self.current.clone(),
            ))]),
            Command::SetSettings(settings) => self.adopt((**settings).clone()),
            Command::NoteRecentProject(path) => {
                let mut next = self.current.clone();
                next.note_recent(path.clone());
                self.adopt(next)
            }
            other => Err(AppError::Port {
                port: "SettingsHandler",
                message: format!("not a settings command: {}", other.kind()),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::FakeSettingsRepository;
    use infamous_domain::ExportMode;
    use std::path::PathBuf;

    fn handler() -> (
        SettingsHandler<FakeSettingsRepository>,
        FakeSettingsRepository,
    ) {
        let repo = FakeSettingsRepository::new();
        (
            SettingsHandler::new(repo.clone(), AppSettings::default()),
            repo,
        )
    }

    fn run(
        h: &mut SettingsHandler<FakeSettingsRepository>,
        c: Command,
    ) -> Result<Vec<Event>, AppError> {
        h.handle(CommandId(1), &c)
    }

    #[test]
    fn get_reports_the_current_settings() {
        let (mut h, _) = handler();
        assert_eq!(
            run(&mut h, Command::GetSettings).unwrap(),
            vec![Event::SettingsReported(Box::default())]
        );
    }

    #[test]
    fn set_stores_saves_and_reports() {
        let (mut h, repo) = handler();
        let mut s = AppSettings::default();
        s.export.mode = ExportMode::Peak;
        s.ui.light_theme = true;
        let events = run(&mut h, Command::SetSettings(Box::new(s.clone()))).unwrap();
        assert_eq!(
            events,
            vec![Event::SettingsChanged {
                settings: Box::new(s.clone()),
                warnings: vec![]
            }]
        );
        assert_eq!(repo.saved(), vec![s.clone()]);
        assert_eq!(
            run(&mut h, Command::GetSettings).unwrap(),
            vec![Event::SettingsReported(Box::new(s))]
        );
    }

    #[test]
    fn invalid_values_are_replaced_and_reported() {
        let (mut h, repo) = handler();
        let mut s = AppSettings::default();
        s.audio.buffer_frames = 7;
        let events = run(&mut h, Command::SetSettings(Box::new(s))).unwrap();
        match &events[0] {
            Event::SettingsChanged { settings, warnings } => {
                assert_eq!(settings.audio.buffer_frames, 256);
                assert_eq!(warnings.len(), 1);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(repo.saved()[0].audio.buffer_frames, 256);
    }

    #[test]
    fn a_failed_save_changes_nothing() {
        let (mut h, repo) = handler();
        repo.fail_with("read-only file system");
        let mut s = AppSettings::default();
        s.ui.light_theme = true;
        assert_eq!(
            run(&mut h, Command::SetSettings(Box::new(s))),
            Err(AppError::Port {
                port: "SettingsRepository",
                message: "read-only file system".into()
            })
        );
        assert_eq!(
            run(&mut h, Command::GetSettings).unwrap(),
            vec![Event::SettingsReported(Box::default())]
        );
    }

    #[test]
    fn recent_projects_are_noted_newest_first() {
        let (mut h, repo) = handler();
        run(
            &mut h,
            Command::NoteRecentProject(PathBuf::from("/a.infamous")),
        )
        .unwrap();
        run(
            &mut h,
            Command::NoteRecentProject(PathBuf::from("/b.infamous")),
        )
        .unwrap();
        let saved = repo.saved();
        assert_eq!(
            saved.last().unwrap().recent_projects,
            vec![PathBuf::from("/b.infamous"), PathBuf::from("/a.infamous")]
        );
    }

    #[test]
    fn other_commands_are_not_settings_commands() {
        let (mut h, _) = handler();
        assert!(run(&mut h, Command::Play).is_err());
    }
}
