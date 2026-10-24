//! Ports for background jobs: what a job runner offers, and what a stem importer does.
//!
//! A job runs on a worker thread, so everything it sees must be owned and `Send`: the
//! application itself never crosses into a job. The session hands the job the data it needs
//! (paths, a cancel token) and gets the result back as a [`JobEvent`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use infamous_domain::{CacheKey, GraphSpec, LoopRegion, RegionId, StemId};
use infamous_dsp::{FinalizeMode, PeakPyramid};
use infamous_units::{FrameCount, SampleRate};

use crate::prepare_source::{PrepareError, PreparedSource};
use crate::render_mix::{OutputFormat, RenderError, RenderOutcome};
use crate::source_ports::CancelToken;

/// Identifies one job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JobId(pub u64);

/// What kind of job it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct JobKind(pub &'static str);

impl JobKind {
    /// Importing a file into the project's `audio/` folder.
    pub const IMPORT_STEM: JobKind = JobKind("import-stem");
    /// Decoding and caching the audio of a stem.
    pub const PREPARE_STEM: JobKind = JobKind("prepare-stem");
    /// Rendering the mix to a file.
    pub const EXPORT_MIX: JobKind = JobKind("export-mix");
    /// Rendering one region to one file (mixdown) or to one file per stem.
    pub const EXPORT_REGION: JobKind = JobKind("export-region");
    /// Building the waveform peaks of a cache entry.
    pub const PEAKS: JobKind = JobKind("peaks");
}

/// What a running job can see: its cancel token and a way to report progress.
pub struct JobContext {
    cancel: CancelToken,
    progress: Box<dyn Fn(f32) + Send + Sync>,
}

impl JobContext {
    /// A context reporting through `progress`.
    pub fn new(cancel: CancelToken, progress: impl Fn(f32) + Send + Sync + 'static) -> Self {
        Self {
            cancel,
            progress: Box::new(progress),
        }
    }

    /// Cooperative cancellation.
    pub fn cancel(&self) -> &CancelToken {
        &self.cancel
    }

    /// Reports progress as a fraction; clamped to 0…1.
    pub fn report(&self, fraction: f32) {
        (self.progress)(fraction.clamp(0.0, 1.0));
    }
}

/// Why a job failed; the job left nothing behind.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct JobFailure(pub String);

/// What a finished job produced.
#[derive(Debug, Clone, PartialEq)]
pub enum JobOutput {
    /// A stem was imported into the project folder.
    StemImported(ImportedStem),
    /// A stem's audio was decoded and cached.
    StemPrepared {
        /// The stem the audio belongs to.
        stem: StemId,
        /// The cache entry that holds it.
        prepared: PreparedSource,
    },
    /// The mix was rendered to a file.
    Exported {
        /// The file that was written.
        path: PathBuf,
        /// What the render measured.
        outcome: RenderOutcome,
    },
    /// A region was rendered to one file (mixdown) or one file per stem.
    RegionExported {
        /// The region that was exported.
        region: RegionId,
        /// The files that were written.
        paths: Vec<PathBuf>,
    },
    /// The waveform peaks of a cache entry were built.
    Peaks {
        /// The cache entry the peaks belong to; keyed by it, so an undo that brings a stem
        /// back finds its peaks again.
        key: CacheKey,
        /// The peaks, built in the job thread.
        peaks: Arc<PeakPyramid>,
    },
}

/// The work of a job.
///
/// It runs on a worker thread, so it owns everything it needs (`Send`); the session is
/// never part of it.
pub type JobRun = Box<dyn FnOnce(&JobContext) -> Result<JobOutput, JobFailure> + Send>;

/// One job: what it is, what the user sees, and the work itself.
pub struct JobSpec {
    /// What kind of job it is.
    pub kind: JobKind,
    /// What the user sees while it runs.
    pub label: String,
    /// The work.
    pub run: JobRun,
}

/// What a job reports while it runs and when it is done.
#[derive(Debug, Clone, PartialEq)]
pub enum JobEvent {
    /// The job made progress.
    Progress {
        /// The job.
        id: JobId,
        /// How far it is, 0…1.
        fraction: f32,
    },
    /// The job finished successfully.
    Finished {
        /// The job.
        id: JobId,
        /// What it produced.
        output: JobOutput,
    },
    /// The job failed.
    Failed {
        /// The job.
        id: JobId,
        /// Why it failed.
        message: String,
    },
    /// The job was cancelled.
    Cancelled {
        /// The job.
        id: JobId,
    },
}

/// Runs the jobs the session submits.
///
/// Every method is non-blocking: the session is on the main thread, and the pump must never
/// wait for a job (spec S12).
pub trait JobRunner {
    /// Hands the job to a worker thread and returns its id.
    fn submit(&self, spec: JobSpec) -> JobId;

    /// Asks the job to stop.
    fn cancel(&self, id: JobId);

    /// Takes the events that arrived since the last call.
    fn poll(&self) -> Vec<JobEvent>;
}

/// What an import job needs to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRequest {
    /// The file to import.
    pub source: PathBuf,
    /// The project's `audio/` folder; the file is copied in here.
    pub audio_dir: PathBuf,
    /// The project's `cache/` folder; the prepared audio is written in here.
    pub cache_dir: PathBuf,
    /// The rate the audio is prepared at.
    pub rate: SampleRate,
}

/// A stem that was imported into the project folder.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedStem {
    /// The copied file, relative to the project folder (`audio/kick.wav`).
    pub audio_file: String,
    /// The content hash of that file.
    pub content_hash: String,
    /// The name the stem gets in the project.
    pub display_name: String,
    /// The prepared audio.
    pub prepared: PreparedSource,
}

/// What an export job renders.
///
/// The job owns its data: the graph it renders, the folders it reads and writes and the
/// numbers it finalises with. Nothing of the open project crosses into the worker thread,
/// so the export can never see a project that changes while it runs.
#[derive(Debug, Clone)]
pub struct ExportJob {
    /// The graph to render, as it stood when the export was asked for.
    pub spec: GraphSpec,
    /// The project's `cache/` folder; the prepared audio is read from here.
    pub cache_dir: PathBuf,
    /// First frame (inclusive).
    pub start: FrameCount,
    /// End frame (exclusive).
    pub end: FrameCount,
    /// The file to write.
    pub path: PathBuf,
    /// The file format.
    pub format: OutputFormat,
    /// How the mix is finalised.
    pub mode: FinalizeMode,
    /// The loudness target in LUFS (loudness mode).
    pub target_lufs: f64,
    /// The true-peak ceiling in dBFS.
    pub ceiling_db: f64,
    /// The processing block size.
    pub block_frames: u32,
    /// Loop the voices over this region; `None` plays straight through.
    pub loop_region: Option<LoopRegion>,
    /// Whether the final file is created exclusively, claiming the name when the render
    /// starts.
    ///
    /// `ProjectRepository::export_path` only holds a name free at hand-out time: between
    /// the hand-out and the publish rename a file can appear at the path, and a `rename`
    /// would silently clobber it. An exclusive claim makes that race fail the export
    /// naming the path instead. Region exports set this; a plain mix export overwrites
    /// the path the user chose in the save dialog.
    pub create_exclusive: bool,
}

/// Renders the mix to a file.
///
/// The exporter runs on a worker thread, so it is `Send + Sync`. It builds its own offline
/// engine inside the job: the plugin instances of the export live and die on the worker
/// thread and are never shared with the live engine.
pub trait MixExporter: Send + Sync {
    /// Renders `job` to its file and says what the render measured.
    fn export(
        &self,
        job: &ExportJob,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<RenderOutcome, RenderError>;

    /// Removes a file this exporter wrote, after a later file of the same job failed.
    /// A failure to remove is logged by the adapter, not returned.
    fn discard(&self, path: &Path);
}

/// Imports a file into a project folder and prepares its audio.
///
/// The importer owns the file it copies: when it fails, it removes what it copied (the
/// session never removes a file it does not know).
pub trait StemImporter: Send + Sync {
    /// Copies `request.source` into the project folder and prepares it.
    fn import(
        &self,
        request: &ImportRequest,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<ImportedStem, PrepareError>;

    /// Prepares the audio of a file that is already in the project folder.
    fn prepare(
        &self,
        audio_file: &Path,
        cache_dir: &Path,
        rate: SampleRate,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PreparedSource, PrepareError>;
}
