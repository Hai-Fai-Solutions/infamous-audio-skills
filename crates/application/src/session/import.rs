//! Importing stems, preparing them and applying job results.
//!
//! Importing never blocks the session (spec S12): the command submits one job per file and
//! returns, and the result comes back later as a job event. A result that belongs to an
//! older epoch — a project that was closed or replaced in the meantime — is dropped, so a
//! late import can never add a stem to the wrong project.

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use infamous_domain::{CacheKey, PreparedStem, StemId, StemSource};

use super::{InFlight, SessionHandler};
use crate::command::Command;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::job_ports::{
    ImportRequest, ImportedStem, JobEvent, JobFailure, JobId, JobKind, JobOutput, JobRunner,
    JobSpec,
};
use crate::prepare_source::PreparedSource;

/// The label a job carries: what the user sees while it runs.
fn file_label(prefix: &str, path: &Path) -> String {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    format!("{prefix} {name}")
}

/// The prepared audio as the project holds it.
fn prepared_stem(prepared: &PreparedSource) -> PreparedStem {
    PreparedStem {
        key: prepared.key.clone(),
        channels: prepared.info.channels,
        frames: prepared.info.frames,
    }
}

/// Whether `relative` names a file inside the project folder.
///
/// A name that points outside the folder is never removed: the storage checks the
/// containment as well (spec: `resolve_inside`), but the session does not hand such a name
/// to it in the first place.
fn inside_folder(relative: &str) -> bool {
    let path = Path::new(relative);
    !path.is_absolute()
        && !path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

impl<E: AudioEngine> SessionHandler<E> {
    /// The commands that import stems, rename them, remove them and report job results.
    pub(super) fn handle_import(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::ImportStems(paths) => self.import_stems(paths),
            Command::RemoveStem(stem) => self.remove_stem(*stem),
            Command::RenameStem { stem, name } => self.rename_stem(*stem, name),
            Command::JobUpdate(event) => self.job_update(event),
            Command::CancelJob(id) => {
                self.runner()?.cancel(*id);
                Ok(Vec::new())
            }
            other => Err(AppError::Port {
                port: "SessionHandler",
                message: format!("not an import command: {}", other.kind()),
            }),
        }
    }

    /// The runner the jobs go to.
    ///
    /// The sibling modules of the session (the export job) submit their jobs the same way.
    pub(super) fn runner(&self) -> Result<&Rc<dyn JobRunner>, AppError> {
        self.jobs.as_ref().ok_or(AppError::Port {
            port: "JobRunner",
            message: "no job runner is configured".into(),
        })
    }

    /// Hands a job to the runner and remembers it as running.
    pub(super) fn start(&mut self, spec: JobSpec) -> Result<Event, AppError> {
        self.start_for(spec, None, None)
    }

    /// Hands a job to the runner and remembers it as running, which stem it prepares and
    /// which cache entry's peaks it builds.
    ///
    /// The jobs of an older epoch will never report: they are forgotten here.
    pub(super) fn start_for(
        &mut self,
        spec: JobSpec,
        stem: Option<StemId>,
        peaks: Option<CacheKey>,
    ) -> Result<Event, AppError> {
        self.in_flight.retain(|_, info| info.epoch == self.epoch);
        let kind = spec.kind;
        let label = spec.label.clone();
        let id = self.runner()?.submit(spec);
        self.in_flight.insert(
            id,
            InFlight {
                epoch: self.epoch,
                label: label.clone(),
                kind,
                stem,
                peaks,
            },
        );
        Ok(Event::JobStarted { id, kind, label })
    }

    /// Submits one import job per file and returns at once.
    fn import_stems(&mut self, paths: &[PathBuf]) -> Result<Vec<Event>, AppError> {
        let rate = self
            .project
            .as_ref()
            .ok_or(AppError::NoProject)?
            .sample_rate();
        // The folders of the project must be real folders of the project. A refusal is not
        // a silent success: every import fails, and every failure names its file.
        let folders = self
            .repository
            .audio_dir()
            .and_then(|audio| self.repository.cache_dir().map(|cache| (audio, cache)));
        let importer = self.importer.clone().ok_or(AppError::Port {
            port: "StemImporter",
            message: "no importer is configured".into(),
        })?;
        let mut events = Vec::new();
        for source in paths {
            let importer = importer.clone();
            let folders = folders.clone();
            // The old regions ask for their stems by file name (`drums.wav`): remember
            // which file this job copies, so a finished import can fill the stem id into
            // the regions that asked for it.
            let file_name = source
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned);
            let source = source.clone();
            let spec = JobSpec {
                kind: JobKind::IMPORT_STEM,
                label: file_label("Import", &source),
                run: Box::new(move |ctx| {
                    let (audio_dir, cache_dir) = match &folders {
                        Ok(folders) => folders.clone(),
                        // The folders of the project are refused: the import fails and says
                        // why, and the file it would have copied is named.
                        Err(error) => return Err(JobFailure(error.to_string())),
                    };
                    let request = ImportRequest {
                        source: source.clone(),
                        audio_dir,
                        cache_dir,
                        rate,
                    };
                    // The job owns everything it needs: the session never crosses into the
                    // worker thread.
                    importer
                        .import(&request, ctx.cancel(), &mut |f| ctx.report(f))
                        .map(JobOutput::StemImported)
                        .map_err(|e| JobFailure(e.to_string()))
                }),
            };
            let event = self.start(spec)?;
            if let Event::JobStarted { id, .. } = &event
                && let Some(name) = file_name.as_ref()
            {
                self.import_files.insert(*id, name.to_owned());
            }
            events.push(event);
        }
        Ok(events)
    }

    /// Submits a prepare job for every stem that has an audio file but no decoded audio.
    pub(super) fn prepare_missing_stems(&mut self) -> Vec<Event> {
        // A reader writes nothing: the decoded audio is not written anywhere, so the stems
        // of a project that is open read-only stay unprepared.
        if self.read_only {
            return Vec::new();
        }
        let Some(project) = self.project.as_ref() else {
            return Vec::new();
        };
        let rate = project.sample_rate();
        let Ok(cache_dir) = self.repository.cache_dir() else {
            return Vec::new();
        };
        let wanted: Vec<(StemId, String)> = project
            .stems()
            .iter()
            .filter(|s| s.prepared.is_none())
            .filter_map(|s| s.source.audio_file.clone().map(|f| (s.id, f)))
            .collect();
        let (Some(importer), true) = (self.importer.clone(), self.jobs.is_some()) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        for (stem, relative) in wanted {
            let path = match self.repository.resolve_audio(&relative) {
                Ok(path) => path,
                Err(error) => {
                    events.push(Event::StemUnavailable {
                        stem,
                        reason: error.to_string(),
                    });
                    continue;
                }
            };
            let importer = importer.clone();
            let cache_dir = cache_dir.clone();
            let spec = JobSpec {
                kind: JobKind::PREPARE_STEM,
                label: file_label("Prepare", &path),
                run: Box::new(move |ctx| {
                    importer
                        .prepare(&path, &cache_dir, rate, ctx.cancel(), &mut |f| {
                            ctx.report(f)
                        })
                        .map(|prepared| JobOutput::StemPrepared { stem, prepared })
                        .map_err(|e| JobFailure(e.to_string()))
                }),
            };
            match self.start_for(spec, Some(stem), None) {
                Ok(event) => events.push(event),
                Err(error) => events.push(Event::StemUnavailable {
                    stem,
                    reason: error.to_string(),
                }),
            }
        }
        events
    }

    /// Takes a job's report and turns it into events.
    fn job_update(&mut self, event: &JobEvent) -> Result<Vec<Event>, AppError> {
        let id = match event {
            JobEvent::Progress { id, .. }
            | JobEvent::Finished { id, .. }
            | JobEvent::Failed { id, .. }
            | JobEvent::Cancelled { id } => *id,
        };
        let Some(info) = self.in_flight.get(&id) else {
            // A job the session does not know: it belongs to a project that is gone.
            return Ok(Vec::new());
        };
        let (epoch, kind, label, stem, peaks) = (
            info.epoch,
            info.kind,
            info.label.clone(),
            info.stem,
            info.peaks.clone(),
        );
        if epoch != self.epoch {
            // The project was closed or replaced while the job ran: its result belongs to a
            // project that is not open any more.
            self.in_flight.remove(&id);
            return Ok(Vec::new());
        }
        // The file an import job copies: a terminal event takes the claim with it, so
        // failed and cancelled jobs do not leak their entry; a progress report leaves the
        // name for the finish that needs it.
        let file = if matches!(event, JobEvent::Progress { .. }) {
            self.import_files.get(&id).cloned()
        } else {
            self.import_files.remove(&id)
        };
        match event {
            JobEvent::Progress { fraction, .. } => Ok(vec![Event::JobProgress {
                id,
                fraction: *fraction,
            }]),
            JobEvent::Cancelled { .. } => {
                self.in_flight.remove(&id);
                // A cancelled peaks job leaves its key requested for this epoch as well:
                // nothing asks for it again until the project is closed, reopened or
                // replaced (that bumps the epoch and clears the set), so the lane shows
                // "no waveform".
                Ok(vec![Event::JobCancelled(id)])
            }
            JobEvent::Failed { message, .. } => {
                self.in_flight.remove(&id);
                tracing::warn!(job = id.0, kind = kind.0, %message, "a job failed");
                let mut events = vec![Event::JobFailed {
                    id,
                    label,
                    message: message.clone(),
                }];
                if let Some(stem) = stem {
                    // The stem the job was preparing has no audio: the user must see that it
                    // is not playable, and not an empty row in the stem list.
                    events.push(Event::StemUnavailable {
                        stem,
                        reason: message.clone(),
                    });
                }
                if let Some(key) = peaks {
                    // The failure names the cache entry that has no waveform, not the stem.
                    // The key stays requested for this epoch even though the job failed:
                    // nothing calls `request_peaks` again (it runs from `StemAdded` and
                    // `StemReady` only), so the lane shows "no waveform" until the project
                    // is closed, reopened or replaced — that bumps the epoch and clears
                    // the set.
                    events.push(Event::PeaksFailed {
                        key,
                        reason: message.clone(),
                    });
                }
                Ok(events)
            }
            JobEvent::Finished { output, .. } => {
                self.in_flight.remove(&id);
                self.finish(id, &label, output, file.as_deref())
            }
        }
    }

    /// Applies what a finished job produced.
    ///
    /// `file` is the file name an import job copied; it is how the old regions find their
    /// stems (`None` for the jobs that import nothing).
    fn finish(
        &mut self,
        id: JobId,
        label: &str,
        output: &JobOutput,
        file: Option<&str>,
    ) -> Result<Vec<Event>, AppError> {
        match output {
            JobOutput::StemImported(imported) => match self.add_imported(imported, file) {
                Ok(mut events) => {
                    // The stem was added with its prepared audio: its cache entry can show
                    // a waveform now (one job per key, so a duplicate file is not built twice).
                    let stem = events.iter().find_map(|e| match e {
                        Event::StemAdded { stem } => Some(*stem),
                        _ => None,
                    });
                    events.insert(0, Event::JobFinished(id));
                    if let Some(stem) = stem {
                        events.extend(self.request_peaks(stem));
                    }
                    Ok(events)
                }
                Err(error) => Ok(vec![Event::JobFailed {
                    id,
                    label: label.to_owned(),
                    message: error.to_string(),
                }]),
            },
            JobOutput::StemPrepared { stem, prepared } => {
                if self.project.as_ref().and_then(|p| p.stem(*stem)).is_none() {
                    // The stem is gone: there is nothing to prepare it for.
                    return Ok(vec![Event::JobFinished(id)]);
                }
                let applied = match self.project.clone() {
                    Some(mut next) => match next.set_prepared(*stem, prepared_stem(prepared)) {
                        Ok(()) => self.apply_project(next),
                        Err(error) => Err(AppError::from(error)),
                    },
                    None => Err(AppError::NoProject),
                };
                match applied {
                    Ok(_) => {
                        // Preparing is not a user edit: it is not a step in the history.
                        let mut events =
                            vec![Event::JobFinished(id), Event::StemReady { stem: *stem }];
                        events.extend(self.project_changed());
                        // The stem's audio is decoded: its cache entry can show a waveform.
                        events.extend(self.request_peaks(*stem));
                        Ok(events)
                    }
                    Err(error) => {
                        // The preparation could not be applied. The job failed, so it is
                        // reported like every other failed job, and the stem is reported as
                        // unavailable: it stays in the project, but it has no audio.
                        tracing::warn!(
                            job = id.0,
                            stem = stem.0,
                            %error,
                            "could not apply a prepared stem"
                        );
                        Ok(vec![
                            Event::JobFailed {
                                id,
                                label: label.to_owned(),
                                message: error.to_string(),
                            },
                            Event::StemUnavailable {
                                stem: *stem,
                                reason: error.to_string(),
                            },
                        ])
                    }
                }
            }
            JobOutput::Exported { path, outcome } => Ok(vec![
                Event::JobFinished(id),
                Event::ExportFinished {
                    path: path.clone(),
                    outcome: *outcome,
                },
            ]),
            JobOutput::RegionExported { region, paths } => Ok(vec![
                Event::JobFinished(id),
                Event::RegionExported {
                    region: *region,
                    paths: paths.clone(),
                },
            ]),
            JobOutput::Peaks { key, peaks } => Ok(vec![
                Event::JobFinished(id),
                Event::PeaksReady {
                    key: key.clone(),
                    peaks: Arc::clone(peaks),
                },
            ]),
        }
    }

    /// Adds an imported stem to the project; the stem is prepared before it is in the graph.
    ///
    /// When the job copied the file an old region asked for (`file` is that file name), the
    /// new stem joins those regions' sets — in this same edit, so the import and the region
    /// sets are one undo step.
    fn add_imported(
        &mut self,
        imported: &ImportedStem,
        file: Option<&str>,
    ) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::NoProject)?;
        let stem = next.add_stem(
            imported.display_name.clone(),
            StemSource {
                audio_file: Some(imported.audio_file.clone()),
                content_hash: Some(imported.content_hash.clone()),
            },
        )?;
        next.set_prepared(stem, prepared_stem(&imported.prepared))?;
        if let Some(file) = file
            && let Some(wanted) = self.legacy_region_stems.get(file)
        {
            for id in wanted.clone() {
                if let Some(region) = next.region(id) {
                    let mut stems = region.stems.clone();
                    stems.insert(stem);
                    // The set only grows with the stem just added: every id in it is in
                    // the project, so the region never refuses it.
                    let _ = next.set_region_stems(id, stems);
                }
            }
        }
        self.apply_project(next)?;
        let mut events = vec![Event::StemAdded { stem }];
        events.extend(self.project_changed());
        Ok(self.commit_edit(before, events))
    }

    /// Takes a stem out of the project.
    ///
    /// The copied file stays in the project folder: an undo brings the stem back, and its
    /// audio must still be there. The file is removed when the project is left behind and
    /// the undo that could have brought the stem back is gone (see
    /// [`SessionHandler::forget_audio`]).
    fn remove_stem(&mut self, stem: StemId) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::NoProject)?;
        let removed = next.remove_stem(stem)?;
        if let Some(relative) = &removed.source.audio_file {
            self.removed_audio.insert(relative.clone());
        }
        self.apply_project(next)?;
        let mut events = vec![Event::StemRemoved(stem)];
        events.extend(self.project_changed());
        Ok(self.commit_edit(before, events))
    }

    /// Gives a stem another name.
    fn rename_stem(&mut self, stem: StemId, name: &str) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::NoProject)?;
        next.rename_stem(stem, name.to_owned())?;
        self.apply_project(next)?;
        let mut events = vec![Event::StemRenamed {
            stem,
            name: name.to_owned(),
        }];
        events.extend(self.project_changed());
        Ok(self.commit_edit(before, events))
    }

    /// The audio files of the stems that were taken out of the open project and that the
    /// project does not use any more.
    ///
    /// The file of a stem that an undo brought back is not in the list: that stem is
    /// part of the project again.
    ///
    /// The list is only a list: the files are removed when the history that could bring
    /// the stems back is really gone (see [`SessionHandler::forget_audio`]).
    pub(super) fn stale_audio(&self) -> Vec<String> {
        let Some(project) = self.project.as_ref() else {
            return Vec::new();
        };
        let still_used: Vec<&str> = project
            .stems()
            .iter()
            .filter_map(|stem| stem.source.audio_file.as_deref())
            .collect();
        let mut stale = Vec::new();
        for relative in &self.removed_audio {
            if still_used.contains(&relative.as_str()) {
                // An undo brought the stem back: its audio is part of the project again.
                continue;
            }
            if !inside_folder(relative) {
                // A name that points outside the project folder is never removed here. The
                // storage checks the containment again, but such a name is not handed to it.
                tracing::warn!(
                    %relative,
                    "the audio of a removed stem points outside the project folder"
                );
                continue;
            }
            stale.push(relative.clone());
        }
        stale
    }

    /// Removes the audio files of the stems that a project no longer holds.
    ///
    /// The files live in the folder `root`, which is the folder of the project they
    /// belong to. They are only removed when the history that could undo the removal of
    /// the stem is gone: the caller clears the history first.
    pub(super) fn forget_audio(&mut self, files: &[String], root: Option<&Path>) {
        let Some(root) = root else {
            return;
        };
        for relative in files {
            if let Err(error) = self.repository.remove_audio(root, relative) {
                tracing::warn!(%relative, %error, "could not remove the audio of a removed stem");
            }
        }
    }
}
