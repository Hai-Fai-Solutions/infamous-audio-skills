//! A writer that can switch log directories at runtime and falls back to stderr.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::fmt::MakeWriter;

/// File name prefix: files are `infamous.YYYY-MM-DD.jsonl`.
pub const FILE_PREFIX: &str = "infamous";
/// File name suffix.
pub const FILE_SUFFIX: &str = "jsonl";

/// Where log output currently goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoggingStatus {
    /// Writing daily files in this directory.
    Writing(PathBuf),
    /// Files could not be opened; output goes to stderr.
    Degraded {
        /// Why the files could not be opened.
        reason: String,
    },
}

enum Target {
    File {
        writer: NonBlocking,
        _guard: WorkerGuard,
    },
    Stderr,
}

/// Shared, switchable destination for log lines.
#[derive(Clone)]
pub struct SwitchableWriter {
    target: Arc<Mutex<Target>>,
}

impl SwitchableWriter {
    /// Writer for `directory`; degrades to stderr if the directory is unusable.
    pub fn open(directory: &Path, retention_days: u32) -> (Self, LoggingStatus) {
        let writer = Self {
            target: Arc::new(Mutex::new(Target::Stderr)),
        };
        let status = writer.switch_to(directory, retention_days);
        (writer, status)
    }

    /// Moves output to `directory`; the previous file is flushed and closed.
    pub fn switch_to(&self, directory: &Path, retention_days: u32) -> LoggingStatus {
        match open_files(directory, retention_days) {
            Ok((writer, guard)) => {
                *self.lock() = Target::File {
                    writer,
                    _guard: guard,
                };
                LoggingStatus::Writing(directory.to_path_buf())
            }
            Err(reason) => {
                *self.lock() = Target::Stderr;
                LoggingStatus::Degraded { reason }
            }
        }
    }

    /// Flushes and closes the file; later output goes to stderr.
    pub fn close(&self) {
        *self.lock() = Target::Stderr;
    }

    fn lock(&self) -> MutexGuard<'_, Target> {
        self.target.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn open_files(directory: &Path, retention_days: u32) -> Result<(NonBlocking, WorkerGuard), String> {
    std::fs::create_dir_all(directory)
        .map_err(|e| format!("cannot create {}: {e}", directory.display()))?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(FILE_PREFIX)
        .filename_suffix(FILE_SUFFIX)
        .max_log_files(retention_days as usize)
        .build(directory)
        .map_err(|e| format!("cannot open log files in {}: {e}", directory.display()))?;
    Ok(tracing_appender::non_blocking(appender))
}

impl<'a> MakeWriter<'a> for SwitchableWriter {
    type Writer = Box<dyn Write + 'a>;

    fn make_writer(&'a self) -> Self::Writer {
        match &*self.lock() {
            Target::File { writer, .. } => Box::new(writer.clone()),
            Target::Stderr => Box::new(std::io::stderr()),
        }
    }
}
