//! One-way import of an old Python project (spec S16).
//!
//! The scanner only looks at the old project. The session then does what a user would do
//! by hand: it creates a new project and imports the audio files through the normal import
//! jobs, so the copying happens in the background, with progress and cancel. The old
//! project is never written to.

use std::path::{Path, PathBuf};

use infamous_units::SampleRate;

use super::SessionHandler;
use crate::command::Command;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;

impl<E: AudioEngine> SessionHandler<E> {
    /// The command that imports an old project.
    pub(super) fn import_legacy(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        let Command::ImportLegacyProject {
            source,
            parent,
            sample_rate,
        } = command
        else {
            return Err(AppError::Port {
                port: "SessionHandler",
                message: format!("not a legacy command: {}", command.kind()),
            });
        };
        self.legacy_import(source, parent, *sample_rate)
    }

    /// Creates the new project from the plan and imports the audio through the normal
    /// import jobs.
    ///
    /// The old project is only read: the scanner's plan names the files, and the import
    /// jobs copy them into the new project folder.
    fn legacy_import(
        &mut self,
        source: &Path,
        parent: &Path,
        rate: SampleRate,
    ) -> Result<Vec<Event>, AppError> {
        // The unsaved changes are refused before the old project is even looked at.
        if self.is_dirty() {
            return Err(AppError::UnsavedChanges);
        }
        let scanner = self.legacy.as_ref().ok_or_else(|| AppError::Port {
            port: "LegacyScanner",
            message: "no legacy importer is configured".into(),
        })?;
        let plan = scanner.scan(source).map_err(|error| AppError::Port {
            port: "LegacyScanner",
            message: error.0,
        })?;
        // The new project is created the way a user would create it: the name comes from
        // the old project, and it is a valid name (the scanner refused the folder
        // otherwise).
        let mut events = self.create_and_install(&plan.name, parent, rate)?;
        if !plan.audio_files.is_empty() {
            // The audio is carried over by the ordinary import jobs: the copying happens
            // in the background, with progress and cancel.
            let files: Vec<PathBuf> = plan.audio_files.clone();
            events.extend(self.handle_import(&Command::ImportStems(files))?);
        }
        events.push(Event::LegacyReport {
            source: source.to_path_buf(),
            report: plan.report,
        });
        Ok(events)
    }
}
