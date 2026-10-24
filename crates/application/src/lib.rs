//! Application layer: use cases, the command layer, middleware and ports.
//!
//! Everything a user (or later the MCP interface) does enters as a [`Command`]. See the
//! architecture spec, sections 2 and 3.

mod app;
mod command;
mod diagnostics;
mod diagnostics_handler;
mod engine_ports;
mod error;
mod event;
mod health;
mod history;
mod job_ports;
mod legacy_ports;
mod middleware;
mod peak_ports;
mod pipeline;
mod plugin_handler;
mod plugin_ports;
mod ports;
mod prepare_source;
mod render_mix;
mod router;
mod session;
mod settings_handler;
mod settings_ports;
mod source_ports;
mod storage_ports;
mod telemetry_ports;

#[cfg(any(test, feature = "fakes"))]
pub mod fakes;

pub use app::Application;
pub use command::{
    Command, CommandId, CommandTarget, ExportRequest, MAX_REPETITIONS, RegionExportKind,
    RegionExportRequest,
};
pub use diagnostics::{
    LogLevel, LogQuery, LogQueryResult, LogRecord, LogSettings, QueryError, SettingsError,
};
pub use diagnostics_handler::DiagnosticsHandler;
pub use engine_ports::{
    AudioEngine, EffectParam, EngineHealth, LoadedEffect, OfflineRenderer, RenderRequest,
    RenderSink,
};
pub use error::AppError;
pub use event::Event;
pub use health::report_engine_health;
pub use job_ports::{
    ExportJob, ImportRequest, ImportedStem, JobContext, JobEvent, JobFailure, JobId, JobKind,
    JobOutput, JobRun, JobRunner, JobSpec, MixExporter, StemImporter,
};
pub use legacy_ports::{ImportReport, LegacyPlan, LegacyRegion, LegacyScanner, SkippedItem};
pub use middleware::{MetricsMiddleware, TracingMiddleware};
pub use peak_ports::PeakStore;
pub use pipeline::{CommandHandler, Middleware, Next, Pipeline};
pub use plugin_handler::PluginHandler;
pub use plugin_ports::{
    LocateError, PluginCatalog, PluginInfo, PluginLocation, PluginLocator, PluginOrigin,
    PluginStatus,
};
pub use ports::{Clock, LogControl, LogStore, Metrics, Outcome, PortError};
pub use prepare_source::{PrepareError, PrepareSource, PreparedSource, cache_key};
pub use render_mix::{
    OutputFile, OutputFileFactory, OutputFormat, RenderError, RenderMix, RenderMixRequest,
    RenderOutcome, RenderPhase,
};
pub use router::RouterHandler;
pub use session::SessionHandler;
pub use settings_handler::SettingsHandler;
pub use settings_ports::SettingsRepository;
pub use source_ports::{
    AudioDecoder, CacheWriter, CancelToken, ContentHash, DecodeStream, DecodedInfo, Resampler,
    ResamplerFactory, SourceCache, SourceInfo, SourceOpener, SourceReader,
};
pub use storage_ports::{
    CacheLocation, OpenMode, OpenedProject, PreparedWrite, ProjectRepository, StorageError,
    WriteFailure, WriteQueue, export_slug,
};
pub use telemetry_ports::{EngineNotice, EngineTelemetry, Peak, TelemetrySnapshot};
