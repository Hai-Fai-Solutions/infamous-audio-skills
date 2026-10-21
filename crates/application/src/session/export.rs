//! Exporting the mix.
//!
//! The export never blocks the session (spec S12): the command takes a snapshot of the
//! graph and hands it to a job, and the result comes back later as a job event.
//!
//! The snapshot holds the live state of the plugins, so the file sounds like what is
//! playing. The job owns its data — a graph, paths and numbers — and nothing of the open
//! project crosses into the worker thread: the exporter builds its own offline engine
//! there, and its plugin instances live and die on that thread.

use infamous_domain::{ExportFormat, ExportMode};
use infamous_dsp::FinalizeMode;
use infamous_units::FrameCount;

use super::SessionHandler;
use crate::command::ExportRequest;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::job_ports::{ExportJob, JobFailure, JobKind, JobOutput, JobSpec};
use crate::render_mix::OutputFormat;

/// The block size the export renders in.
const EXPORT_BLOCK_FRAMES: u32 = 1_024;

impl<E: AudioEngine> SessionHandler<E> {
    /// Renders the mix to a file in the background.
    ///
    /// The graph is snapshotted now, with the live state of the plugins, and the job renders
    /// that snapshot: a project that changes while the export runs does not change the file.
    pub(super) fn export_mix(&mut self, request: &ExportRequest) -> Result<Vec<Event>, AppError> {
        let exporter = self.exporter.clone().ok_or(AppError::Port {
            port: "MixExporter",
            message: "no exporter is configured".into(),
        })?;
        let mut project = self.project.clone().ok_or(AppError::NoProject)?;
        // The live state of the plugins is captured first: the file holds what is audible.
        self.capture_states(&mut project);
        let spec = project.graph();
        let end = spec.length();
        if end == FrameCount(0) {
            return Err(AppError::NothingToExport);
        }
        let job = ExportJob {
            spec,
            cache_dir: self.repository.cache_dir()?,
            start: FrameCount(0),
            end,
            path: request.path.clone(),
            format: match request.format {
                ExportFormat::Float32 => OutputFormat::Float32,
                ExportFormat::Pcm24 => OutputFormat::Pcm24,
            },
            mode: match request.mode {
                ExportMode::Loudness => FinalizeMode::Loudness,
                ExportMode::Peak => FinalizeMode::Peak,
            },
            target_lufs: request.target_lufs,
            ceiling_db: request.ceiling_db,
            block_frames: EXPORT_BLOCK_FRAMES,
            loop_region: None,
        };
        let path = request.path.clone();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("mix")
            .to_owned();
        // The job owns everything it needs: the session never crosses into the worker
        // thread.
        let spec = JobSpec {
            kind: JobKind::EXPORT_MIX,
            label: format!("Export {name}"),
            run: Box::new(move |ctx| {
                exporter
                    .export(&job, ctx.cancel(), &mut |f| ctx.report(f))
                    .map(|outcome| JobOutput::Exported { path, outcome })
                    .map_err(|e| JobFailure(e.to_string()))
            }),
        };
        Ok(vec![self.start(spec)?])
    }
}
