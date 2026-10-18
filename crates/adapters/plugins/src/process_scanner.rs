//! Scans a bundle in a helper process, so a plugin that crashes or hangs while loading cannot
//! take the application down.

use std::ffi::OsString;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::scanner::{BundleScanner, ScanError, ScannedPlugin, parse_report};

/// How long a scan may take before the helper is killed.
pub const DEFAULT_SCAN_TIMEOUT: Duration = Duration::from_secs(10);

/// How much a helper may print before its output counts as hostile. A `.clap` bundle
/// runs code in the helper; without this cap it could stream forever and force the
/// parent to allocate without bound. Reports are a few kilobytes at most.
const MAX_REPORT_BYTES: usize = 8 * 1024 * 1024;

/// How often the scanner re-checks a deadline it is waiting on.
const POLL_INTERVAL: Duration = Duration::from_millis(5);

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

/// What one drain thread read: the bytes up to the cap, and whether there were more.
#[derive(Debug, Default)]
struct Drained {
    bytes: Vec<u8>,
    overflow: bool,
}

/// Reads a pipe to its end on its own thread, so a chatty helper never blocks on a full
/// pipe. Reading continues past [`MAX_REPORT_BYTES`] (the extra is dropped), so a
/// flooding helper can still finish and be killed; only the storage is capped, and
/// overflowing it turns the scan into an error.
fn drain(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<Drained> {
    thread::spawn(move || {
        let mut drained = Drained::default();
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    let room = MAX_REPORT_BYTES.saturating_sub(drained.bytes.len());
                    let kept = read.min(room);
                    drained.bytes.extend_from_slice(&chunk[..kept]);
                    drained.overflow |= kept < read;
                }
            }
        }
        drained
    })
}

fn last_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .rfind(|l| !l.trim().is_empty())
        .unwrap_or("no message")
        .to_owned()
}

/// Joins a drain thread, but only until `deadline`: the pipe reaches EOF only when every
/// write end is closed, and a bundle that `fork()`ed keeps one open in a descendant.
/// `None` means EOF never came in time.
fn join_until(handle: thread::JoinHandle<Drained>, deadline: Instant) -> Option<Drained> {
    while !handle.is_finished() && Instant::now() < deadline {
        thread::sleep(POLL_INTERVAL);
    }
    if handle.is_finished() {
        Some(handle.join().unwrap_or_default())
    } else {
        None
    }
}

/// True once the helper has exited. On Unix this **does not reap it**: `waitid` with `WNOWAIT`
/// reports the exit and leaves the zombie in place, so the helper's pid cannot be handed to
/// another process while the group it leads is still to be killed (review finding M4). The
/// caller reaps with `child.wait()` after `kill_group`.
#[cfg(unix)]
fn has_exited(child: &mut Child) -> std::io::Result<bool> {
    use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};

    let pid = i32::try_from(child.id())
        .ok()
        .and_then(Pid::from_raw)
        .ok_or_else(|| std::io::Error::other("the helper has no valid process id"))?;
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    waitid(WaitId::Pid(pid), options)
        .map(|status| status.is_some())
        .map_err(std::io::Error::from)
}

/// Without process groups there is no pid-reuse hazard to avoid: `try_wait` is enough.
#[cfg(not(unix))]
fn has_exited(child: &mut Child) -> std::io::Result<bool> {
    child.try_wait().map(|status| status.is_some())
}

/// Kills every process in the process group `pgid`.
///
/// `scan` puts the helper in its own process group, so the group reaches everything the
/// bundle forked. The group id is captured when the helper is spawned — it must not be
/// resolved from the child later: the helper is reaped only after this kill, but the
/// group id is the only handle on its descendants once it is. `rustix`'s API is
/// safe; this crate forbids `unsafe`.
#[cfg(unix)]
fn kill_group(pgid: u32) {
    if let Some(pid) = i32::try_from(pgid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
}

#[cfg(not(unix))]
fn kill_group(_pgid: u32) {}

/// Stops the helper for good: kills its whole process group (so descendants that
/// outlived it or inherited the pipes die too) and reaps it. The group id was captured
/// at spawn, so this works whatever the child's state is. Every error path leaves
/// through here, so a failed scan never leaks a child process.
fn stop(child: &mut Child, pgid: u32) {
    kill_group(pgid);
    let _ = child.kill();
    let _ = child.wait();
}

fn timed_out(timeout: Duration, what: &str) -> ScanError {
    ScanError(format!(
        "the scan took longer than {} s ({what}) and was stopped",
        timeout.as_secs_f32()
    ))
}

impl BundleScanner for ProcessScanner {
    fn scan(&self, bundle: &Path) -> Result<Vec<ScannedPlugin>, ScanError> {
        let mut command = Command::new(&self.program);
        command
            .args(&self.leading_args)
            .arg(bundle)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // A bundle runs arbitrary code in the helper (its constructor runs at load
        // time); a private process group lets `stop` kill anything it forks.
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command
            .spawn()
            .map_err(|e| ScanError(format!("cannot start {}: {e}", self.program.display())))?;
        // Captured while the helper is certainly alive: `process_group(0)` made it its
        // own group leader, so its pid *is* the group id. Every later exit path — the
        // helper reaped, its descendants still running — kills this group.
        let pgid = child.id();
        let stdout = child.stdout.take().map(drain);
        let stderr = child.stderr.take().map(drain);
        let deadline = Instant::now() + self.timeout;
        loop {
            match has_exited(&mut child) {
                Ok(true) => break,
                Ok(false) if Instant::now() >= deadline => {
                    stop(&mut child, pgid);
                    return Err(timed_out(self.timeout, "the helper did not exit"));
                }
                Ok(false) => thread::sleep(POLL_INTERVAL),
                Err(e) => {
                    stop(&mut child, pgid);
                    return Err(ScanError(format!("cannot wait for the scan: {e}")));
                }
            }
        }
        // The helper is gone, but a forked descendant may still hold the pipes open:
        // joining without a deadline would block until every write end closes.
        let out = match stdout {
            Some(handle) => join_until(handle, deadline),
            None => Some(Drained::default()),
        };
        let err = match stderr {
            Some(handle) => join_until(handle, deadline),
            None => Some(Drained::default()),
        };
        let (Some(out), Some(err)) = (out, err) else {
            stop(&mut child, pgid);
            return Err(timed_out(
                self.timeout,
                "a forked descendant kept its output open",
            ));
        };
        // The pipes are fully drained (or we already gave up above). Kill the helper's
        // group before judging the outcome: on the success and the non-zero-exit paths
        // no `stop` call follows, and a descendant that did not hold the pipes — a
        // daemon the bundle forked before exiting cleanly — would outlive the scan.
        kill_group(pgid);
        let status = match child.wait() {
            Ok(status) => status,
            Err(e) => return Err(ScanError(format!("cannot collect the scan result: {e}"))),
        };
        if out.overflow || err.overflow {
            stop(&mut child, pgid);
            return Err(ScanError(format!(
                "the helper printed more than {MAX_REPORT_BYTES} bytes and was stopped"
            )));
        }
        if !status.success() {
            return Err(ScanError(format!(
                "the scan failed ({status}): {}",
                last_line(&err.bytes)
            )));
        }
        parse_report(&out.bytes)
    }
}

#[cfg(all(test, unix))]
mod tests {
    // Test helpers (not `#[test]` fns) parse the helper's output, so the unwrap-family
    // lints are allowed here as they are in the other test modules.
    #![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

    use super::*;

    /// A scanner whose "helper" is `sh -c <script> sh <bundle>`.
    fn shell(script: &str) -> ProcessScanner {
        ProcessScanner::new("sh").with_leading_args(vec!["-c".into(), script.into(), "sh".into()])
    }

    /// Review finding M4: exit detection must leave the helper unreaped, so its pid stays
    /// reserved until the group has been killed. `waitid(…NOWAIT)` again after `has_exited`
    /// still finds the zombie; a reaping probe would give ECHILD here.
    #[test]
    fn the_group_is_killed_while_the_leader_is_still_unreaped() {
        use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};

        let mut child = Command::new("sh")
            .args(["-c", "exit 3"])
            .spawn()
            .expect("spawn sh");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !has_exited(&mut child).expect("probe the child") {
            assert!(Instant::now() < deadline, "sh never exited");
            thread::sleep(POLL_INTERVAL);
        }

        let pid = Pid::from_raw(i32::try_from(child.id()).expect("pid fits"))
            .expect("a child has a valid pid");
        let still_there = waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
        );
        assert!(
            matches!(still_there, Ok(Some(_))),
            "the probe reaped the child; its pid could be reused before the group is killed: {still_there:?}"
        );
        // And the status is still there to collect.
        assert_eq!(child.wait().expect("wait").code(), Some(3));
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
    fn a_forked_grandchild_holding_the_pipes_does_not_hang_the_scan() {
        // The helper prints its report and exits 0, but a forked grandchild inherits the
        // write ends of stdout/stderr and keeps them open, so the parent's drain never
        // sees EOF. The scan must still come back with a timeout error — and the
        // grandchild must not outlive the scan.
        let dir = tempfile::tempdir().expect("temp dir");
        let pidfile = dir.path().join("pid");
        let scanner = shell(&format!(
            "( sleep 30 & echo $! > '{}' )\necho '{{\"schema\":1,\"plugins\":[]}}'",
            pidfile.display()
        ))
        .with_timeout(Duration::from_millis(300));
        let started = Instant::now();
        let error = scanner.scan(Path::new("x.clap")).unwrap_err();
        assert!(error.0.contains("longer than"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_gone(&pidfile);
    }

    /// A helper that forks a descendant which does *not* hold the pipes and then exits
    /// cleanly takes the success path through `scan`, which must still kill the group:
    /// nothing a scanned bundle forked may outlive the scan (D5).
    #[test]
    fn a_forked_descendant_is_killed_when_the_helper_exits_cleanly() {
        let dir = tempfile::tempdir().expect("temp dir");
        let pidfile = dir.path().join("pid");
        // The descendant redirects its own stdout/stderr to /dev/null, so the report's
        // pipes reach EOF and the scan succeeds instead of timing out.
        let scanner = shell(&format!(
            "( sleep 30 >/dev/null 2>&1 & echo $! > '{}' )\necho '{{\"schema\":1,\"plugins\":[]}}'",
            pidfile.display()
        ));
        let plugins = scanner.scan(Path::new("x.clap")).expect("clean scan");
        assert!(plugins.is_empty());
        assert_gone(&pidfile);
    }

    /// Polls until the process recorded in `pidfile` no longer runs.
    fn assert_gone(pidfile: &Path) {
        let pid: i32 = std::fs::read_to_string(pidfile)
            .expect("the helper wrote the pid before its report")
            .trim()
            .parse()
            .expect("a pid");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            // `kill -0` is the portable existence probe; the descendant is orphaned, so
            // its init reaps it shortly after the SIGKILL.
            let alive = Command::new("kill")
                .args(["-0", &pid.to_string()])
                .status()
                .map(|status| status.success())
                .unwrap_or(false);
            if !alive {
                return;
            }
            assert!(Instant::now() < deadline, "process {pid} outlived the scan");
            thread::sleep(Duration::from_millis(20));
        }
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

    #[test]
    fn a_helper_that_prints_more_than_the_cap_is_stopped() {
        let scanner = shell("head -c 9000000 /dev/zero");
        let error = scanner.scan(Path::new("x.clap")).unwrap_err();
        assert!(error.0.contains("printed more than"), "{error}");
    }
}
