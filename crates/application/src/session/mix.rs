//! Loading a graph and changing a stem's mixer state.

use infamous_domain::{GraphSpec, Project, StemId, StemMix};

use super::{SessionHandler, port};
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;

impl<E: AudioEngine> SessionHandler<E> {
    /// `LoadGraph`: plays `spec` as an unsaved project.
    pub(super) fn load_graph(&mut self, spec: &GraphSpec) -> Result<Vec<Event>, AppError> {
        // A graph replaces the open project: unsaved changes are never thrown away.
        if self.is_dirty() {
            return Err(AppError::UnsavedChanges);
        }
        spec.validate()?;
        // The project is built first: `Project::from_graph` refuses an invalid graph, and a
        // refused graph must not reach the engine.
        let project = Project::from_graph(spec)?;
        // A graph replaces the open project, so the running graph belongs to the project
        // that was open before. The engine must let go of it — and with it of the plugin
        // instances that belong to it — before the new graph is loaded: the slot and stem
        // ids are per-project counters, so the two graphs collide, and the new graph would
        // keep the plugin instances of the old one.
        self.engine.forget_graph().map_err(port)?;
        self.engine.load(spec).map_err(port)?;
        // A new graph is a new starting point: the steps of the old one are forgotten, and
        // an open gesture with them. The history that could undo the removal of a stem is
        // gone now, so the files of the stems that were taken out may go: the project that
        // is open now is left behind.
        self.history.clear();
        let stale = self.stale_audio();
        let root = self.path.clone();
        self.forget_audio(&stale, root.as_deref());
        // A graph has no folder: the folder that was open is released, and the project is
        // anonymous from now on, so it is never dirty.
        self.release_folder();
        self.project = Some(project);
        // The jobs that are running belong to the project that was open before: their
        // results are dropped, so a late import cannot add a stem to this graph. The epoch
        // is the only guard: the running jobs are forgotten when the next job starts.
        self.epoch += 1;
        self.peaks_requested.clear();
        // The graph is a new project with new id counters: the old project's file-name
        // claims must not find a region in it, and the file names its running imports
        // copy belong to jobs whose results the epoch already drops.
        self.legacy_region_stems.clear();
        self.import_files.clear();
        Ok(vec![Event::GraphLoaded {
            stems: spec.stems.len(),
        }])
    }

    /// Applies `change` to a stem's mix: validate, tell the engine, then commit.
    pub(super) fn update_mix(
        &mut self,
        stem: StemId,
        change: impl FnOnce(&mut StemMix),
    ) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let project = self.project.as_mut().ok_or(AppError::NoProject)?;
        let mut mix = project.stem(stem).ok_or(AppError::UnknownStem(stem))?.mix;
        change(&mut mix);
        Project::check_mix(stem, &mix)?;
        self.engine.set_mix(stem, &mix).map_err(port)?;
        project.set_mix(stem, mix)?;
        // The borrow of the project ends here: the history is written after the edit is in.
        let events = vec![Event::MixChanged { stem, mix }];
        Ok(self.commit_edit(before, events))
    }
}
