//! The status snapshot the running app writes for the diagnostics server to read.

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// After this long without a rewrite the app is assumed not to be running.
pub const STALE_AFTER_MS: i64 = 5_000;
const MAX_STATUS_BYTES: u64 = 1 << 20;

/// The project that is open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectStatus {
    /// Project name.
    pub name: String,
    /// Number of stems.
    pub stems: usize,
    /// Unsaved changes.
    pub dirty: bool,
    /// Project folder.
    pub path: Option<String>,
}

/// The engine's health.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineStatus {
    /// Share of the callback budget in use.
    pub dsp_load: f32,
    /// Callbacks over budget.
    pub xruns: u64,
    /// Reader underruns.
    pub underruns: u64,
    /// Failed source reads.
    pub read_errors: u64,
    /// Engine sample rate.
    pub sample_rate: u32,
    /// Device buffer in frames.
    pub buffer_frames: u32,
    /// Output resampler in use.
    pub resampling: bool,
    /// Transport playing.
    pub playing: bool,
    /// Heard position in frames.
    pub position_frames: u64,
}

/// A running background job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobStatus {
    /// Job id.
    pub id: u64,
    /// What it does.
    pub label: String,
    /// Progress 0…1.
    pub fraction: f32,
}

/// Everything the app publishes about itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppStatus {
    /// When it was written (Unix milliseconds).
    pub written_at_unix_ms: i64,
    /// Process id of the app.
    pub pid: u32,
    /// App version.
    pub app_version: String,
    /// The open project.
    pub project: Option<ProjectStatus>,
    /// Engine health.
    pub engine: Option<EngineStatus>,
    /// Running jobs.
    pub jobs: Vec<JobStatus>,
}

/// What reading the snapshot found.
#[derive(Debug, Clone, PartialEq)]
pub enum StatusReading {
    /// No file: the app never ran here.
    Missing,
    /// The file exists but cannot be used.
    Unreadable(String),
    /// A snapshot.
    Seen {
        /// The snapshot.
        status: AppStatus,
        /// Milliseconds since it was written (never negative).
        age_ms: i64,
        /// Written recently enough to assume the app is running.
        running: bool,
    },
}

/// Writes the snapshot atomically (temporary file, then rename).
///
/// The floats are made readable first: `serde_json` writes a non-finite float as `null`,
/// which the reader would reject, and a progress value outside 0…1 is clamped.
pub fn write_status(path: &Path, status: &AppStatus) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes = serde_json::to_vec_pretty(&readable(status)).map_err(std::io::Error::other)?;
    let mut name = path
        .file_name()
        .map(std::ffi::OsString::from)
        .unwrap_or_default();
    name.push(format!(".tmp-{}", std::process::id()));
    let temp = path.with_file_name(name);
    let result = (|| {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// A copy of the status whose floats the reader can always read back.
fn readable(status: &AppStatus) -> AppStatus {
    let mut out = status.clone();
    if let Some(engine) = out.engine.as_mut()
        && !engine.dsp_load.is_finite()
    {
        engine.dsp_load = 0.0;
    }
    for job in &mut out.jobs {
        job.fraction = if job.fraction.is_finite() {
            job.fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    out
}

/// Reads the snapshot and classifies its age.
pub fn read_status(path: &Path, now_unix_ms: i64) -> StatusReading {
    let bytes = match std::fs::File::open(path) {
        Ok(file) => {
            use std::io::Read;
            let mut bytes = Vec::new();
            if let Err(e) = file.take(MAX_STATUS_BYTES).read_to_end(&mut bytes) {
                return StatusReading::Unreadable(e.to_string());
            }
            bytes
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return StatusReading::Missing,
        Err(e) => return StatusReading::Unreadable(e.to_string()),
    };
    match serde_json::from_slice::<AppStatus>(&bytes) {
        Ok(status) => {
            // The subtraction saturates: a hostile timestamp must not overflow.
            let age_ms = now_unix_ms.saturating_sub(status.written_at_unix_ms).max(0);
            StatusReading::Seen {
                running: age_ms <= STALE_AFTER_MS,
                age_ms,
                status,
            }
        }
        Err(e) => StatusReading::Unreadable(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(at: i64) -> AppStatus {
        AppStatus {
            written_at_unix_ms: at,
            pid: 42,
            app_version: "0.11.0".into(),
            project: Some(ProjectStatus {
                name: "Song".into(),
                stems: 3,
                dirty: true,
                path: Some("/m/Song.infamous".into()),
            }),
            engine: Some(EngineStatus {
                dsp_load: 0.12,
                xruns: 1,
                underruns: 0,
                read_errors: 0,
                sample_rate: 48_000,
                buffer_frames: 256,
                resampling: false,
                playing: true,
                position_frames: 96_000,
            }),
            jobs: vec![JobStatus {
                id: 7,
                label: "Import kick.wav".into(),
                fraction: 0.5,
            }],
        }
    }

    #[test]
    fn a_written_status_is_read_back_and_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.json");
        write_status(&path, &status(10_000)).unwrap();
        match read_status(&path, 11_000) {
            StatusReading::Seen {
                status: s,
                age_ms,
                running,
            } => {
                assert_eq!(s, status(10_000));
                assert_eq!(age_ms, 1_000);
                assert!(running);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn an_old_status_means_the_app_is_not_running_but_the_last_values_remain() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.json");
        write_status(&path, &status(10_000)).unwrap();
        match read_status(&path, 10_000 + STALE_AFTER_MS + 1) {
            StatusReading::Seen {
                running, status: s, ..
            } => {
                assert!(!running);
                assert_eq!(s.pid, 42);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn a_clock_that_runs_backwards_gives_age_zero_not_a_negative_age() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.json");
        write_status(&path, &status(10_000)).unwrap();
        assert!(matches!(
            read_status(&path, 5_000),
            StatusReading::Seen {
                age_ms: 0,
                running: true,
                ..
            }
        ));
    }

    #[test]
    fn a_hostile_timestamp_does_not_overflow_the_age() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.json");
        for hostile in [i64::MIN, i64::MAX] {
            write_status(&path, &status(hostile)).unwrap();
            match read_status(&path, 10_000) {
                StatusReading::Seen { age_ms, .. } => assert!(age_ms >= 0, "{hostile}: {age_ms}"),
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    #[test]
    fn a_status_with_numbers_the_reader_cannot_parse_is_written_so_that_it_can_be_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.json");
        let mut written = status(10_000);
        written.engine.as_mut().unwrap().dsp_load = f32::NAN;
        written.jobs[0].fraction = 2.5;
        written.jobs.push(JobStatus {
            id: 8,
            label: "Export".into(),
            fraction: f32::INFINITY,
        });
        write_status(&path, &written).unwrap();
        match read_status(&path, 11_000) {
            StatusReading::Seen { status: read, .. } => {
                assert_eq!(read.engine.unwrap().dsp_load, 0.0);
                assert_eq!(read.jobs[0].fraction, 1.0);
                assert_eq!(read.jobs[1].fraction, 0.0);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn a_missing_file_and_a_damaged_file_are_distinguished() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.json");
        assert_eq!(read_status(&path, 1), StatusReading::Missing);
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(matches!(
            read_status(&path, 1),
            StatusReading::Unreadable(_)
        ));
    }

    #[test]
    fn writing_leaves_no_temporary_file_and_creates_the_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state/infamous-audio/status.json");
        write_status(&path, &status(1)).unwrap();
        write_status(&path, &status(2)).unwrap();
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["status.json"]);
    }
}
