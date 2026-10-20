//! The status snapshot the running app writes for the diagnostics server to read.

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// After this long without a rewrite the app is assumed not to be running.
pub const STALE_AFTER_MS: i64 = 5_000;
/// A snapshot may be this far ahead of the reader's clock and still be believed.
///
/// The app and the diagnostics server keep their own clocks, so a little skew is normal;
/// more than this means the timestamp cannot be placed in time at all.
pub const FUTURE_TOLERANCE_MS: i64 = 1_000;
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
    /// The snapshot is dated in the future: it is not believed.
    ///
    /// A timestamp ahead of the clock cannot be an age, and treating it as one (an age
    /// of zero) would claim that an app is running when none is.
    Future {
        /// The snapshot, whose timestamp could not be trusted.
        status: AppStatus,
        /// How far ahead of the clock its timestamp is (always positive).
        ahead_ms: i64,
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
///
/// A snapshot dated in the future (by more than [`FUTURE_TOLERANCE_MS`]) is not believed:
/// its age cannot be computed, and an age of zero would claim that an app is running.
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
            // A timestamp ahead of the clock is not believed: the file may come from
            // another machine with a wrong clock, and an age of zero would claim that an
            // app is running when nothing is.
            let ahead_ms = status.written_at_unix_ms.saturating_sub(now_unix_ms);
            if ahead_ms > FUTURE_TOLERANCE_MS {
                return StatusReading::Future { status, ahead_ms };
            }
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
    fn a_file_dated_in_the_future_is_not_believed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.json");
        // The reviewer's two reproducers: a timestamp a long way ahead, and the largest
        // timestamp there is.
        for written in [1_000_000_000_i64, i64::MAX] {
            write_status(&path, &status(written)).unwrap();
            match read_status(&path, 10_000) {
                StatusReading::Future { ahead_ms, status } => {
                    assert_eq!(ahead_ms, written - 10_000, "{written}");
                    assert_eq!(status.written_at_unix_ms, written);
                }
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    #[test]
    fn a_file_a_little_ahead_of_the_clock_is_still_believed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.json");
        // The app and the reader keep their own clocks; a little skew is normal.
        write_status(&path, &status(10_000 + FUTURE_TOLERANCE_MS)).unwrap();
        assert!(matches!(
            read_status(&path, 10_000),
            StatusReading::Seen {
                age_ms: 0,
                running: true,
                ..
            }
        ));
    }

    #[test]
    fn a_clock_that_runs_backwards_does_not_believe_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.json");
        write_status(&path, &status(10_000)).unwrap();
        // The file is five seconds ahead of the clock: its age is never negative, and
        // the file is not believed to be a running app.
        match read_status(&path, 5_000) {
            StatusReading::Future { ahead_ms, .. } => assert_eq!(ahead_ms, 5_000),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn a_hostile_timestamp_does_not_overflow_the_age() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.json");
        for hostile in [i64::MIN, i64::MAX] {
            write_status(&path, &status(hostile)).unwrap();
            match read_status(&path, 10_000) {
                StatusReading::Seen { age_ms, .. } => assert!(age_ms >= 0, "{hostile}: {age_ms}"),
                StatusReading::Future { ahead_ms, .. } => {
                    assert!(ahead_ms > 0, "{hostile}: {ahead_ms}")
                }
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
