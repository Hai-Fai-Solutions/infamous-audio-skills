//! New, open, save, autosave and close.

use std::path::{Path, PathBuf};

use infamous_domain::{Project, ProjectName};
use infamous_units::SampleRate;

use super::{SessionHandler, port};
use crate::command::Command;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::storage_ports::OpenMode;

impl<E: AudioEngine> SessionHandler<E> {
    /// The commands that open, write and close a project.
    pub(super) fn handle_lifecycle(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::NewProject {
                name,
                parent,
                sample_rate,
            } => self.new_project(name, parent, *sample_rate),
            Command::OpenProject { path, read_only } => self.open_project(path, *read_only, false),
            Command::OpenRecovered { path } => self.open_project(path, false, true),
            Command::SaveProject => self.save_project(),
            Command::CloseProject { discard_changes } => self.close_project(*discard_changes),
            Command::Autosave => self.autosave(),
            Command::DiscardAutosave => self.discard_autosave(),
            other => Err(AppError::Port {
                port: "SessionHandler",
                message: format!("not a lifecycle command: {}", other.kind()),
            }),
        }
    }

    /// Refuses the command when the open project has unsaved changes.
    fn refuse_unsaved(&self) -> Result<(), AppError> {
        if self.is_dirty() {
            Err(AppError::UnsavedChanges)
        } else {
            Ok(())
        }
    }

    /// Creates a project folder and opens the new project.
    fn new_project(
        &mut self,
        name: &ProjectName,
        parent: &Path,
        rate: SampleRate,
    ) -> Result<Vec<Event>, AppError> {
        self.refuse_unsaved()?;
        self.create_and_install(name, parent, rate)
    }

    /// Creates a project folder and opens the new project, without asking about the
    /// unsaved changes of the project that is open.
    ///
    /// The legacy import uses this: it has already refused the command when the open
    /// project had unsaved changes, and it creates the new project the way a user would.
    pub(super) fn create_and_install(
        &mut self,
        name: &ProjectName,
        parent: &Path,
        rate: SampleRate,
    ) -> Result<Vec<Event>, AppError> {
        // The audio of the stems that were removed from the project that is open now is
        // not removed yet: the create may fail, and then that project stays open with its
        // history and with its audio.
        let stale = self.stale_audio();
        let previous = self.path.clone();
        let project = Project::new(name.clone(), rate);
        let path = self.repository.create(parent, &project)?;
        let saved = Some(project.clone());
        let events = self.install(project, path, saved, false)?;
        // The new project is open: the history that could undo the removal of a stem is
        // gone, so the audio of those stems is not needed any more.
        self.forget_audio(&stale, previous.as_deref());
        Ok(events)
    }

    /// Opens a project folder; `recover` opens its autosave copy instead.
    fn open_project(
        &mut self,
        path: &Path,
        read_only: bool,
        recover: bool,
    ) -> Result<Vec<Event>, AppError> {
        self.refuse_unsaved()?;
        // The audio of the stems that were removed from the project that is open now is
        // not removed yet: the open may fail, and then that project stays open with its
        // history and with its audio.
        let stale = self.stale_audio();
        let previous = self.path.clone();
        let mode = if read_only {
            OpenMode::ReadOnly
        } else {
            OpenMode::ReadWrite
        };
        let opened = self.repository.open(path, mode, recover)?;
        // A recovered project was never written: it counts as unsaved.
        let saved = if recover {
            None
        } else {
            Some(opened.project.clone())
        };
        let offer_recovery = opened.autosave_newer && !recover;
        let location = opened.path.clone();
        let mut events = self.install(opened.project, opened.path, saved, opened.read_only)?;
        // The new project is open: the history that could undo the removal of a stem is
        // gone, so the audio of those stems is not needed any more.
        self.forget_audio(&stale, previous.as_deref());
        if offer_recovery {
            events.push(Event::RecoveryAvailable { path: location });
        }
        Ok(events)
    }

    /// Makes `project` the open project: the engine first, then the session's own state.
    ///
    /// The storage is already attached to the new project when this runs, so every failure
    /// below lets go of it again and detaches the session: nothing is left half-attached.
    fn install(
        &mut self,
        project: Project,
        path: PathBuf,
        saved: Option<Project>,
        read_only: bool,
    ) -> Result<Vec<Event>, AppError> {
        // A reader writes nothing: the cache folder of the project is not created, and the
        // engine is told that there is no cache. A read-only open never fails because a
        // cache folder cannot be created.
        let cache = if read_only {
            None
        } else {
            match self.repository.cache_dir() {
                Ok(directory) => Some(directory),
                Err(error) => {
                    // The storage already opened the new project; leave nothing half-attached.
                    self.detach();
                    return Err(error.into());
                }
            }
        };
        self.point_cache(cache);
        // The graph that runs now belongs to the project that was open before, and the slot
        // and stem ids of two projects are per-project counters: they collide. The engine
        // must let go of the running graph — and with it of the plugin instances that
        // belong to the previous project — or the new project would play with the previous
        // project's parameter values and plugin state.
        if let Err(error) = self.engine.forget_graph() {
            // The storage already switched to the new project; leave nothing half-attached.
            self.detach();
            return Err(port(error));
        }
        if let Err(error) = self.engine.load(&project.graph()) {
            // The storage already switched to the new project; leave nothing half-attached.
            self.detach();
            return Err(port(error));
        }
        // The loop region is transport state, not part of the graph: the engine keeps the one
        // it has, so it is only set when the new project wants a different one.
        let previous = self.project.as_ref().and_then(|p| p.loop_region());
        let wanted = project.loop_region();
        if previous != wanted
            && let Err(error) = self.engine.set_loop(wanted)
        {
            tracing::warn!(%error, "the engine did not accept the stored loop region");
        }
        self.history.clear();
        // A new project starts a new epoch: a job that is still running belongs to the
        // project that was open before, and its result is dropped. The epoch is the only
        // guard: the running jobs are forgotten when the next job starts.
        self.epoch += 1;
        self.peaks_requested.clear();
        self.removed_audio.clear();
        self.legacy_region_stems.clear();
        self.import_files.clear();
        self.project = Some(project.clone());
        self.path = Some(path.clone());
        self.saved = saved;
        self.read_only = read_only;
        let mut events = vec![Event::ProjectOpened {
            project: Box::new(project),
            path,
            read_only,
        }];
        // The stems whose audio is not decoded yet are prepared in the background, the same
        // way an import is.
        events.extend(self.prepare_missing_stems());
        Ok(events)
    }

    /// Points the source store at `directory`; `None` when no project is open.
    fn point_cache(&self, directory: Option<PathBuf>) {
        if let Some(cache) = &self.cache {
            cache.use_directory(directory);
        }
    }

    /// Lets go of everything: the storage's hold on the folder, the cache and the project.
    fn detach(&mut self) {
        self.repository.close();
        self.point_cache(None);
        self.project = None;
        self.path = None;
        self.saved = None;
        self.read_only = false;
        self.history.clear();
        // The jobs that are running belong to the project that is closed now; their results
        // are dropped because their epoch is older than the current one.
        self.epoch += 1;
        self.peaks_requested.clear();
        self.removed_audio.clear();
        self.legacy_region_stems.clear();
        self.import_files.clear();
    }

    /// Releases the open folder, if there is one; the project that replaces it has no folder.
    pub(super) fn release_folder(&mut self) {
        if self.path.is_some() {
            self.repository.close();
            self.point_cache(None);
        }
        self.path = None;
        self.saved = None;
        self.read_only = false;
    }

    /// Writes the open project to its folder.
    fn save_project(&mut self) -> Result<Vec<Event>, AppError> {
        let mut project = self.project.clone().ok_or(AppError::NoProject)?;
        let path = self.path.clone().ok_or(AppError::NoProject)?;
        if self.read_only {
            return Err(AppError::ReadOnly);
        }
        // The live state of the plugins is captured first: the file holds what is audible.
        self.capture_states(&mut project);
        self.repository.save(&project)?;
        self.saved = Some(project.clone());
        self.project = Some(project);
        Ok(vec![Event::ProjectSaved { path }])
    }

    /// Writes the autosave copy of the open project; a clean project is not written.
    fn autosave(&mut self) -> Result<Vec<Event>, AppError> {
        if !self.is_dirty() || self.read_only {
            return Ok(Vec::new());
        }
        let mut project = self.project.clone().ok_or(AppError::NoProject)?;
        self.capture_states(&mut project);
        self.repository.autosave(&project)?;
        Ok(vec![Event::Autosaved])
    }

    /// Throws the autosave copy of the open project away.
    ///
    /// The autosave holds the work that was not saved. When the user throws that work
    /// away, the autosave must not be offered for recovery again.
    fn discard_autosave(&mut self) -> Result<Vec<Event>, AppError> {
        self.repository.discard_autosave()?;
        Ok(Vec::new())
    }

    /// Closes the open project; unsaved changes are only thrown away when asked for.
    fn close_project(&mut self, discard_changes: bool) -> Result<Vec<Event>, AppError> {
        if !discard_changes {
            self.refuse_unsaved()?;
        }
        if self.project.is_none() {
            return Ok(Vec::new());
        }
        if let Err(error) = self.engine.pause() {
            tracing::warn!(%error, "could not pause the engine while closing the project");
        }
        if discard_changes && !self.read_only {
            // The work the user threw away must not be offered for recovery again: the
            // autosave that holds it goes with it. When the autosave cannot be removed,
            // the project stays open: the work is not thrown away after all.
            //
            // A reader writes nothing: the autosave of a project that is open read-only
            // stays where it is.
            self.repository.discard_autosave()?;
        }
        // The history that could undo a removal of a stem is gone now, so the audio of the
        // stems that were taken out is removed from the project folder. The storage still
        // holds the project, so the files are removed from the right folder.
        self.history.clear();
        let stale = self.stale_audio();
        let root = self.path.clone();
        self.forget_audio(&stale, root.as_deref());
        self.detach();
        Ok(vec![Event::ProjectClosed])
    }
}
