# Task 27 — The 30 Hz pump

> Task 27 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 23, Task 26 · **Can run in parallel with:** none · **Shared files (append conflicts possible):** none

Everything that has to happen regularly on the main thread, as one headless, testable struct. The
window's timer (Task 28) calls `Pump::tick` about 30 times a second and renders the model afterwards.

One tick, in this order (each step is cheap and non-blocking — Review Focus 9):
1. drain job results → `Command::JobUpdate` (via `Runtime::drain_jobs`);
2. `Command::PollEngine` → notices (device lost/recovered, xruns, plugin restarts);
3. read telemetry (peaks, playhead, health) → `AppModel::apply_telemetry`;
4. every 5th second of a *dirty* project: `Command::Autosave` (the session ignores it when clean);
5. every second: write `status.json` (Task 23) and record engine health on the metrics port;
6. `apply` every produced event to the `AppModel`.

The pump also owns the *user command path*: `Pump::run(command)` executes a command, applies its events
to the model and turns an `AppError` into an error status line — the single place views send commands
through, so no view repeats error handling.

**Files:**
- Create: `apps/desktop/src/pump.rs`
- Modify: `apps/desktop/src/lib.rs`, `apps/desktop/src/bootstrap.rs` (exposes what the pump needs),
  `apps/desktop/src/model/mod.rs` (`set_status` becomes `pub`), `apps/desktop/Cargo.toml`
  (`infamous-adapter-mcp` becomes a dependency)

**Interfaces:**
- Consumes: `Runtime` (Task 25), `AppModel` (Task 26), `AppStatus`/`write_status` (Task 23).
- Produces (`infamous_desktop::pump`):
  - `Clock` trait `{ fn now(&self) -> Instant; fn unix_ms(&self) -> i64 }`, `SystemClock`, and in tests `ManualClock`.
  - `Pump::new(runtime: Runtime, model: AppModel, clock: Box<dyn Clock>) -> Self`.
  - `Pump::tick(&mut self)`, `Pump::run(&mut self, Command) -> bool` (true on success), `Pump::model(&self) -> &AppModel`,
    `Pump::model_mut(&mut self)`, `Pump::runtime(&self) -> &Runtime`, `Pump::into_runtime(self) -> Runtime`.
  - Constants `AUTOSAVE_EVERY: Duration = 5 s`, `STATUS_EVERY: Duration = 1 s`.

- [x] **Step 1: Write the failing tests**

`pump.rs`, tests only (headless runtime with the fake backend; a `ManualClock` whose `advance` moves
both `now` and `unix_ms`):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::bootstrap::{Options, build};
    use crate::paths::Paths;
    use infamous_adapter_mcp::{StatusReading, read_status};
    use infamous_application::{JobFailure, JobKind, JobSpec};
    use infamous_domain::{AppSettings, ProjectName, StemId};
    use infamous_units::SampleRate;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    /// A clock the test moves by hand.
    #[derive(Clone)]
    struct ManualClock {
        start: Instant,
        offset: Rc<Cell<Duration>>,
    }

    impl ManualClock {
        fn new() -> Self {
            Self {
                start: Instant::now(),
                offset: Rc::default(),
            }
        }

        fn advance(&self, by: Duration) {
            self.offset.set(self.offset.get() + by);
        }
    }

    impl Clock for ManualClock {
        fn now(&self) -> Instant {
            self.start + self.offset.get()
        }

        fn unix_ms(&self) -> i64 {
            1_760_000_000_000 + i64::try_from(self.offset.get().as_millis()).unwrap()
        }
    }

    /// A pump over a fake audio device, with the clock the test moves.
    fn pump(root: &std::path::Path) -> (Pump, ManualClock) {
        let rt = build(Options {
            paths: Paths::under(root),
            fake_audio: true,
            allow_third_party_override: None,
        })
        .unwrap();
        let clock = ManualClock::new();
        (
            Pump::new(
                rt,
                AppModel::new(AppSettings::default()),
                Box::new(clock.clone()),
            ),
            clock,
        )
    }

    /// Opens a project named "Song" in the pump.
    fn new_project(p: &mut Pump, root: &std::path::Path) {
        std::fs::create_dir_all(root.join("projects")).unwrap();
        assert!(p.run(Command::NewProject {
            name: ProjectName::new("Song").unwrap(),
            parent: root.join("projects"),
            sample_rate: SampleRate(48_000),
        }));
    }

    #[test]
    fn a_user_command_updates_the_model_and_a_failure_becomes_a_status_line() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, _) = pump(root.path());
        new_project(&mut p, root.path());
        assert_eq!(p.model().project.as_ref().unwrap().name, "Song");
        assert!(p.run(Command::SaveProject), "saving a fresh project works");
        assert!(!p.run(Command::RemoveStem(StemId(9))));
        assert_eq!(
            p.model().status.as_ref().unwrap().severity,
            crate::model::Severity::Error
        );
    }

    #[test]
    fn a_tick_applies_telemetry_to_the_model() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, _) = pump(root.path());
        new_project(&mut p, root.path());
        p.tick();
        assert_eq!(p.model().health.unwrap().sample_rate, SampleRate(48_000));
    }

    #[test]
    fn autosave_runs_only_after_five_seconds_and_only_when_dirty() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, clock) = pump(root.path());
        new_project(&mut p, root.path());
        let autosave = root.path().join("projects/Song.infamous/autosave");
        clock.advance(Duration::from_secs(6));
        p.tick();
        assert!(!autosave.exists(), "a clean project is not autosaved");
        assert!(p.run(Command::SetSafetyLimiter(false)));
        p.tick();
        assert!(
            !autosave.exists(),
            "the first tick after an edit only starts the timer"
        );
        clock.advance(Duration::from_secs(4));
        p.tick();
        assert!(!autosave.exists());
        clock.advance(Duration::from_secs(2));
        p.tick();
        assert!(autosave.join("project.json").exists());
    }

    #[test]
    fn the_status_file_is_rewritten_about_once_a_second() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, clock) = pump(root.path());
        new_project(&mut p, root.path());
        let path = p.runtime().paths.status_file.clone();
        p.tick();
        let first = match read_status(&path, clock.unix_ms()) {
            StatusReading::Seen {
                status, running, ..
            } => {
                assert!(running);
                status
            }
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(first.project.as_ref().unwrap().name, "Song");
        assert_eq!(first.pid, std::process::id());
        clock.advance(Duration::from_millis(300));
        p.tick();
        let StatusReading::Seen { status: same, .. } = read_status(&path, clock.unix_ms()) else {
            panic!("the status file is missing")
        };
        assert_eq!(
            same.written_at_unix_ms, first.written_at_unix_ms,
            "not rewritten within the second"
        );
        clock.advance(Duration::from_millis(800));
        p.tick();
        let StatusReading::Seen { status: later, .. } = read_status(&path, clock.unix_ms()) else {
            panic!("the status file is missing")
        };
        assert!(later.written_at_unix_ms > first.written_at_unix_ms);
    }

    #[test]
    fn a_tick_without_a_project_still_works() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, _) = pump(root.path());
        p.tick();
        p.tick();
        assert!(p.model().project.is_none());
    }

    /// The heartbeat must never wait for a job: the meters and the playhead keep moving
    /// while a slow job runs.
    #[test]
    fn a_slow_job_does_not_stall_the_pump() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, _) = pump(root.path());
        new_project(&mut p, root.path());

        // A job that really is slow: it sits on its worker thread for two seconds.
        let finished = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&finished);
        p.runtime().submit_job(JobSpec {
            kind: JobKind::IMPORT_STEM,
            label: "Slow job".into(),
            run: Box::new(move |context| {
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline {
                    if context.cancel().is_cancelled() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                flag.store(true, Ordering::SeqCst);
                Err(JobFailure("the slow job gave up".into()))
            }),
        });

        let start = Instant::now();
        for _ in 0..50 {
            p.tick();
        }
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "50 ticks took {:?}",
            start.elapsed()
        );
        assert!(
            !finished.load(Ordering::SeqCst),
            "the job was still running: the pump waited for it"
        );
    }

    #[test]
    fn job_results_reach_the_model_through_the_pump() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, _) = pump(root.path());
        new_project(&mut p, root.path());
        assert!(p.run(Command::ImportStems(vec![root.path().join("missing.wav")])));
        assert_eq!(p.model().jobs.len(), 1, "the job started");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !p.model().jobs.is_empty() && Instant::now() < deadline {
            p.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(p.model().jobs.is_empty());
        assert_eq!(
            p.model().status.as_ref().unwrap().severity,
            crate::model::Severity::Error
        );
    }
}
```

- [x] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features pump`
  (FAIL: compile — `cannot find type Pump`, `cannot find type Clock`, `cannot find value Instant`).

- [x] **Step 3: Implement**

```rust
//! The main-thread heartbeat: jobs, engine notices, telemetry, autosave and the status file.
//!
//! Everything that has to happen regularly happens here, on the thread that owns the
//! window. One tick does, in this order:
//!
//! 1. take the results of the jobs that finished ([`Runtime::drain_jobs`]);
//! 2. ask the engine what happened (`Command::PollEngine`);
//! 3. read the telemetry (the meters, the playhead, the health) and apply it;
//! 4. autosave the project when it has been dirty for five seconds;
//! 5. write the status snapshot the diagnostics server reads;
//! 6. apply every event the tick produced to the model.
//!
//! **Nothing in a tick waits.** The pump never blocks on a job, on a channel, on a file or
//! on the engine: the jobs run on worker threads and the pump only takes what has already
//! arrived. The meters and the playhead keep moving while a job runs (spec S12, review
//! focus 9).
//!
//! The pump also owns the *user command path*: [`Pump::run`] executes a command, applies
//! the events to the model and turns an error into a status line. It is the single place
//! the views send commands through, so no view repeats the error handling.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use infamous_adapter_mcp::{AppStatus, EngineStatus, JobStatus, ProjectStatus, write_status};
use infamous_application::{Command, EngineTelemetry, Event};

use crate::bootstrap::Runtime;
use crate::model::{AppModel, Severity};

/// How often a dirty project is autosaved.
pub const AUTOSAVE_EVERY: Duration = Duration::from_secs(5);
/// How often the status file is rewritten.
pub const STATUS_EVERY: Duration = Duration::from_secs(1);

/// The time source the pump runs its timers on.
///
/// It is injected, so a test can decide when a second has passed: the pump never reads
/// the clock of the machine itself.
pub trait Clock {
    /// A monotonic instant.
    fn now(&self) -> Instant;
    /// Wall-clock time in Unix milliseconds.
    fn unix_ms(&self) -> i64;
}

/// The real clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn unix_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
            })
    }
}

/// Owns the runtime and the model and keeps them in step.
pub struct Pump {
    /// The application, the engine and the jobs.
    runtime: Runtime,
    /// What the window shows.
    model: AppModel,
    /// The clock the timers run on.
    clock: Box<dyn Clock>,
    /// When the open project became dirty; `None` while it is clean.
    dirty_since: Option<Instant>,
    /// When the last autosave was written.
    last_autosave: Option<Instant>,
    /// When the status file was last written.
    last_status: Option<Instant>,
    /// Whether the last write of the status file failed.
    status_failed: bool,
}
```

The tick and the user command path:

```rust
    /// One tick of the heartbeat.
    ///
    /// Nothing here waits for a job, a channel, a file or the engine: the tick takes what
    /// has already arrived and goes on.
    pub fn tick(&mut self) {
        let now = self.clock.now();
        let mut events = Vec::new();

        // 1. the results of the jobs that finished.
        events.extend(self.runtime.drain_jobs());

        // 2. what happened inside the engine since the last tick.
        match self.runtime.execute(Command::PollEngine) {
            Ok(produced) => events.extend(produced),
            Err(error) => tracing::warn!(%error, "the engine could not be polled"),
        }

        // 3. the meters, the playhead and the health.
        let snapshot = self.runtime.telemetry.snapshot();
        self.model.apply_telemetry(&snapshot);
        self.runtime.record_health(&snapshot);

        // 4. the autosave of a project that has been dirty for long enough.
        self.autosave(now, &mut events);

        // 5. the status snapshot the diagnostics server reads.
        self.publish_status(now);

        // 6. everything the tick produced reaches the model.
        self.apply_all(&events);
    }

    /// Runs a command and applies what it produced to the model.
    ///
    /// This is the single place the views send commands through: a failed command becomes
    /// an error in the status line, so no view has to handle the error itself. The result
    /// is `true` when the command succeeded.
    pub fn run(&mut self, command: Command) -> bool {
        match self.runtime.execute(command) {
            Ok(events) => {
                self.apply_all(&events);
                true
            }
            Err(error) => {
                self.model.set_status(Severity::Error, error.to_string());
                false
            }
        }
    }
```

Autosave rule: when `model.project.dirty` becomes true remember `dirty_since = Some(now)` (if none);
when `now - dirty_since >= AUTOSAVE_EVERY` and `now - last_autosave >= AUTOSAVE_EVERY` (or none) →
`Command::Autosave`, set `last_autosave`; when the project is clean or absent clear `dirty_since`
(and `last_autosave`, so the next dirty period starts its own timer). (The test sequence above fixes
the behaviour: the first tick after an edit starts the timer; 4 s later nothing; 6 s later the
autosave exists.) An autosave failure sets a **Warning** status line ("Autosave failed: …") and
retries at the next interval.

`tick` builds the `AppStatus` from the model: project name, stem count, dirty, path; `engine` from
`model.health`; `jobs` from `model.jobs`; `pid = std::process::id()`;
`app_version = env!("CARGO_PKG_VERSION")`; write failures are logged with `tracing::warn!` once per
failure streak, never shown. Record engine health on the metrics port: `bootstrap` exposes
`Runtime::record_health(&TelemetrySnapshot)` that forwards `snapshot.health` to the `OtelMetrics` it
built (Task 25 did **not** keep one in `Runtime`; the field and the method are added there).

- [x] **Step 4: Run to verify it passes** — `cargo test -p infamous-desktop --no-default-features` —
  Expected: all pass (35 unit tests, 3 headless tests, 1 doc test).

- [x] **Step 5: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): the 30 Hz pump for jobs, notices, telemetry, autosave and the status file"
```

## What the code said (deviations from the plan above)

1. **`Runtime::drain_jobs` returns `Vec<Event>`** and runs `Command::JobUpdate` itself, so the pump
   only has to apply the events it returns. The plan's "drain job results → `Command::JobUpdate`" is
   therefore already done by the runtime.
2. **The telemetry handle is `EngineTelemetryHandle`**: the snapshot needs the `EngineTelemetry` trait
   in scope, and `Runtime::telemetry` is a public field.
3. **`Runtime` had no metrics port.** Task 25 built the `OtelMetrics` inline in `assemble` and moved
   it into the `MetricsMiddleware`. The runtime now keeps a clone (`Runtime::metrics`) and the new
   `Runtime::record_health(&TelemetrySnapshot)` records the engine's health on it.
4. **`Runtime::submit_job(&self, JobSpec) -> JobId` was added** so a test can start a job that really
   sleeps on a worker thread. The plan's `a_slow_job_does_not_stall_the_pump` imported a file that
   does not exist: that job fails at once and is *not* slow, so it proved nothing about the pump
   waiting. The test now runs a two-second job on the real worker pool and asserts that 50 ticks
   finish in well under a second **and** that the job was still running when they finished.
5. **`AppModel::set_status` is now `pub`**, as the plan asks.
6. **`infamous-adapter-mcp` was not a dependency of `apps/desktop`**; it is one now (the status
   snapshot is written by the pump).
7. **The autosave does not go through `Pump::run`.** The plan wants a failed autosave to be a
   *Warning* ("Autosave failed: …"), but `run` turns every `AppError` into an *Error* line. The
   autosave therefore executes `Command::Autosave` itself and applies its events.
8. **`EngineStatus` has no `plugin_failures` field** (Task 23's snapshot); the pump fills the fields
   that exist.
9. **`Command::PollEngine` never fails** — it answers with an empty event list when the engine has
   nothing to report, and with `Event::EngineNotices` otherwise.
10. **The autosave lands in `<project>/autosave/project.json`** (Task 17's `FolderRepository`), which
    is the path the test looks at.
