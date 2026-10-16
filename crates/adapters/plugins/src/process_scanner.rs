//! Scans a bundle in a helper process, so a plugin that crashes or hangs while loading cannot
//! take the application down.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::scanner::{BundleScanner, ScanError, ScannedPlugin, parse_report};

/// How long a scan may take before the helper is killed.
pub const DEFAULT_SCAN_TIMEOUT: Duration = Duration::from_secs(10);

/// Runs `<program> <leading args> <bundle>` and reads the JSON report from its standard output.
#[derive(Debug, Clone)]
pub struct ProcessScanner {
    program: PathBuf,
    leading_args: Vec<OsString>,
    timeout: Duration,
}

impl ProcessScanner {
    /// A scanner that runs the helper binary `program` (`infamous-plugin-scan`).
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            leading_args: Vec::new(),
            timeout: DEFAULT_SCAN_TIMEOUT,
        }
    }

    /// Arguments placed before the bundle path.
    pub fn with_leading_args(mut self, args: Vec<OsString>) -> Self {
        self.leading_args = args;
        self
    }

    /// Replaces the time limit.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

/// Reads a pipe to its end on its own thread, so a chatty helper never blocks on a full pipe.
fn drain(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    })
}

fn last_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .rfind(|l| !l.trim().is_empty())
        .unwrap_or("no message")
        .to_owned()
}

impl BundleScanner for ProcessScanner {
    fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError> {
        let mut child = Command::new(&self.program)
            .args(&self.leading_args)
            .arg(bundle)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| ScanError(format!("cannot start {}: {e}", self.program.display())))?;
        let stdout = child.stdout.take().map(drain);
        let stderr = child.stderr.take().map(drain);
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() >= self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ScanError(format!(
                        "the scan took longer than {} s and was stopped",
                        self.timeout.as_secs_f32()
                    )));
                }
                Ok(None) => thread::sleep(Duration::from_millis(5)),
                Err(e) => return Err(ScanError(format!("cannot wait for the scan: {e}"))),
            }
        };
        let out = stdout.and_then(|h| h.join().ok()).unwrap_or_default();
        let err = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
        if !status.success() {
            return Err(ScanError(format!(
                "the scan failed ({status}): {}",
                last_line(&err)
            )));
        }
        parse_report(&out)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A scanner whose "helper" is `sh -c <script> sh <bundle>`.
    fn shell(script: &str) -> ProcessScanner {
        ProcessScanner::new("sh").with_leading_args(vec!["-c".into(), script.into(), "sh".into()])
    }

    #[test]
    fn a_good_report_is_parsed() {
        let scanner = shell(
            r#"echo '{"schema":1,"plugins":[{"id":"a","name":"A","vendor":"","version":"1",
"description":null,"features":[]}]}'"#,
        );
        let plugins = scanner.scan(Path::new("x.clap")).unwrap();
        assert_eq!(plugins[0].id, "a");
    }

    #[test]
    fn the_bundle_path_is_the_last_argument() {
        let scanner = shell(
            r#"printf '{"schema":1,"plugins":[{"id":"%s","name":"","vendor":"","version":"",
"description":null,"features":[]}]}' "$1""#,
        );
        let plugins = scanner.scan(Path::new("bundle.clap")).unwrap();
        assert_eq!(plugins[0].id, "bundle.clap");
    }

    #[test]
    fn a_failing_helper_reports_its_last_stderr_line() {
        let scanner = shell("echo first >&2; echo cannot load it >&2; exit 1");
        let error = scanner.scan(Path::new("x.clap")).unwrap_err();
        assert!(error.0.contains("cannot load it"), "{error}");
    }

    #[test]
    fn a_crashing_helper_is_an_error_not_a_crash() {
        let scanner = shell("kill -SEGV $$");
        let error = scanner.scan(Path::new("x.clap")).unwrap_err();
        assert!(error.0.contains("the scan failed"), "{error}");
    }

    #[test]
    fn a_hanging_helper_is_killed_after_the_timeout() {
        let scanner = shell("sleep 30").with_timeout(Duration::from_millis(200));
        let started = Instant::now();
        let error = scanner.scan(Path::new("x.clap")).unwrap_err();
        assert!(error.0.contains("longer than"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_missing_program_is_an_error() {
        let scanner = ProcessScanner::new("/nonexistent/helper");
        assert!(scanner.scan(Path::new("x.clap")).is_err());
    }

    #[test]
    fn noisy_stderr_does_not_block_the_helper() {
        let scanner = shell(r#"head -c 300000 /dev/zero >&2; echo '{"schema":1,"plugins":[]}'"#);
        assert_eq!(scanner.scan(Path::new("x.clap")).unwrap(), vec![]);
    }
}
