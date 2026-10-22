//! Gestures, undo and redo.

use infamous_domain::Project;

use super::{SessionHandler, port};
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;

impl<E: AudioEngine> SessionHandler<E> {
    /// Opens a gesture: the edits that follow are one undo step.
    pub(super) fn begin_gesture(&mut self) -> Result<Vec<Event>, AppError> {
        if let Some(project) = self.project.as_ref() {
            self.history.begin_gesture(project);
        }
        Ok(vec![self.history_event()])
    }

    /// Closes the gesture: one step is recorded when the project changed.
    pub(super) fn end_gesture(&mut self) -> Result<Vec<Event>, AppError> {
        if let Some(project) = self.project.as_ref() {
            self.history.end_gesture(project);
        }
        Ok(vec![self.history_event()])
    }

    /// Puts the project back as it was when the gesture began; no step is recorded.
    ///
    /// The restore goes through [`Self::apply_project`], so the engine follows even when the
    /// gesture edited the mix. When the engine refuses the restore the gesture is reopened
    /// with its start snapshot, so an `EndGesture` after it still records the drag.
    pub(super) fn cancel_gesture(&mut self) -> Result<Vec<Event>, AppError> {
        let Some(start) = self.history.cancel_gesture() else {
            return Ok(vec![self.history_event()]);
        };
        if self.project.as_ref() == Some(&start) {
            return Ok(vec![self.history_event()]);
        }
        if let Err(error) = self.apply_project(start.clone()) {
            // The engine refused: keep the gesture open, so EndGesture still records it.
            self.history.begin_gesture(&start);
            return Err(error);
        }
        let mut events = Vec::new();
        events.extend(self.project_changed());
        events.push(self.history_event());
        Ok(events)
    }

    /// Restores the project of the last step.
    pub(super) fn undo(&mut self) -> Result<Vec<Event>, AppError> {
        self.end_open_gesture();
        let Some(target) = self.history.undo_target().cloned() else {
            return Ok(vec![self.history_event()]);
        };
        let replaced = self.apply_project(target)?;
        self.history.commit_undo(replaced);
        // The event carries the project as it stands, not the snapshot the undo took: the
        // state of a plugin is the live one.
        let mut events = Vec::new();
        events.extend(self.project_changed());
        events.push(self.history_event());
        Ok(events)
    }

    /// Restores the project of the last undone step.
    pub(super) fn redo(&mut self) -> Result<Vec<Event>, AppError> {
        self.end_open_gesture();
        let Some(target) = self.history.redo_target().cloned() else {
            return Ok(vec![self.history_event()]);
        };
        let replaced = self.apply_project(target)?;
        self.history.commit_redo(replaced);
        let mut events = Vec::new();
        events.extend(self.project_changed());
        events.push(self.history_event());
        Ok(events)
    }

    /// Closes a gesture that is still open, so it cannot swallow the step an undo makes.
    fn end_open_gesture(&mut self) {
        if let Some(project) = self.project.as_ref() {
            self.history.end_gesture(project);
        }
    }

    /// Makes `next` the project and brings the engine in step; returns the replaced project.
    ///
    /// The engine is asked first: when it refuses the new graph, the project, the history and
    /// the dirty flag are all left as they were. The live state of the plugin effects is
    /// captured before the load, so a chain that is rebuilt starts from the state the plugin
    /// really has, and the parameters of a plugin that stayed alive are restored afterwards.
    /// The id counters only ever grow: an undo installs an older snapshot, and its ids must
    /// not be handed out again.
    pub(super) fn apply_project(&mut self, mut next: Project) -> Result<Project, AppError> {
        let Some(current) = self.project.clone() else {
            return Err(AppError::NoProject);
        };
        next.keep_ids_above(&current);
        self.capture_states(&mut next);
        if let Err(error) = self.engine.load(&next.graph()) {
            // The engine kept its old graph: the project goes back where it was.
            return Err(port(error));
        }
        if current.loop_region() != next.loop_region()
            && let Err(error) = self.engine.set_loop(next.loop_region())
        {
            // The graph is already in; a loop that cannot be set is reported, not fatal.
            tracing::warn!(%error, "the engine did not accept the restored loop region");
        }
        self.sync_params(&current, &next);
        self.project = Some(next);
        Ok(current)
    }
}
