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
- Modify: `apps/desktop/src/lib.rs`, `apps/desktop/src/bootstrap.rs` (exposes what the pump needs)

**Interfaces:**
- Consumes: `Runtime` (Task 25), `AppModel` (Task 26), `AppStatus`/`write_status` (Task 23).
- Produces (`infamous_desktop::pump`):
  - `Clock` trait `{ fn now(&self) -> Instant; fn unix_ms(&self) -> i64 }`, `SystemClock`, and in tests `ManualClock`.
  - `Pump::new(runtime: Runtime, model: AppModel, clock: Box<dyn Clock>) -> Self`.
  - `Pump::tick(&mut self)`, `Pump::run(&mut self, Command) -> bool` (true on success), `Pump::model(&self) -> &AppModel`,
    `Pump::model_mut(&mut self)`, `Pump::runtime(&self) -> &Runtime`, `Pump::into_runtime(self) -> Runtime`.
  - Constants `AUTOSAVE_EVERY: Duration = 5 s`, `STATUS_EVERY: Duration = 1 s`.

- [ ] **Step 1: Write the failing tests**

`pump.rs`, tests only (headless runtime with the fake backend; a `ManualClock` whose `advance` moves
both `now` and `unix_ms`):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::bootstrap::{Options, build};
    use crate::paths::Paths;
    use infamous_adapter_mcp::{StatusReading, read_status};
    use infamous_domain::{AppSettings, ProjectName};
    use infamous_units::SampleRate;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    #[derive(Clone)]
    struct ManualClock { start: Instant, offset: Rc<Cell<Duration>> }
    impl ManualClock {
        fn new() -> Self { Self { start: Instant::now(), offset: Rc::default() } }
        fn advance(&self, by: Duration) { self.offset.set(self.offset.get() + by); }
    }
    impl Clock for ManualClock {
        fn now(&self) -> Instant { self.start + self.offset.get() }
        fn unix_ms(&self) -> i64 { 1_760_000_000_000 + i64::try_from(self.offset.get().as_millis()).unwrap() }
    }

    fn pump(root: &std::path::Path) -> (Pump, ManualClock) {
        let rt = build(Options { paths: Paths::under(root), fake_audio: true, allow_third_party_override: None }).unwrap();
        let clock = ManualClock::new();
        (Pump::new(rt, AppModel::new(AppSettings::default()), Box::new(clock.clone())), clock)
    }

    fn new_project(p: &mut Pump, root: &std::path::Path) {
        std::fs::create_dir_all(root.join("projects")).unwrap();
        assert!(p.run(Command::NewProject { name: ProjectName::new("Song").unwrap(), parent: root.join("projects"), sample_rate: SampleRate(48_000) }));
    }

    #[test]
    fn a_user_command_updates_the_model_and_a_failure_becomes_a_status_line() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, _) = pump(root.path());
        new_project(&mut p, root.path());
        assert_eq!(p.model().project.as_ref().unwrap().name, "Song");
        assert!(p.run(Command::SaveProject), "saving a fresh project works");
        assert!(!p.run(Command::RemoveStem(infamous_domain::StemId(9))));
        assert_eq!(p.model().status.as_ref().unwrap().severity, crate::model::Severity::Error);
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
        assert!(!autosave.exists(), "the first tick after an edit only starts the timer");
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
            StatusReading::Seen { status, running, .. } => { assert!(running); status }
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(first.project.as_ref().unwrap().name, "Song");
        assert_eq!(first.pid, std::process::id());
        clock.advance(Duration::from_millis(300));
        p.tick();
        let StatusReading::Seen { status: same, .. } = read_status(&path, clock.unix_ms()) else { panic!() };
        assert_eq!(same.written_at_unix_ms, first.written_at_unix_ms, "not rewritten within the second");
        clock.advance(Duration::from_millis(800));
        p.tick();
        let StatusReading::Seen { status: later, .. } = read_status(&path, clock.unix_ms()) else { panic!() };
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

    #[test]
    fn a_slow_job_does_not_stall_the_pump() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, _) = pump(root.path());
        new_project(&mut p, root.path());
        // a source that does not exist: the job fails quickly, but even a slow one must not block `tick`
        assert!(p.run(Command::ImportStems(vec![root.path().join("missing.wav")])));
        let start = Instant::now();
        for _ in 0..50 {
            p.tick();
        }
        assert!(start.elapsed() < Duration::from_secs(2), "50 ticks took {:?}", start.elapsed());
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
        assert_eq!(p.model().status.as_ref().unwrap().severity, crate::model::Severity::Error);
    }
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features pump` (FAIL: compile).

- [ ] **Step 3: Implement**

```rust
//! The main-thread heartbeat: jobs, engine notices, telemetry, autosave and the status file.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use infamous_adapter_mcp::{AppStatus, EngineStatus, JobStatus, ProjectStatus, write_status};
use infamous_application::{Command, Event};

use crate::bootstrap::Runtime;
use crate::model::{AppModel, Severity};

/// How often a dirty project is autosaved.
pub const AUTOSAVE_EVERY: Duration = Duration::from_secs(5);
/// How often the status file is rewritten.
pub const STATUS_EVERY: Duration = Duration::from_secs(1);

/// Time source, replaceable in tests.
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
    fn now(&self) -> Instant { Instant::now() }
    fn unix_ms(&self) -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }
}

/// Owns the runtime and the model and keeps them in step.
pub struct Pump {
    runtime: Runtime,
    model: AppModel,
    clock: Box<dyn Clock>,
    dirty_since: Option<Instant>,
    last_autosave: Option<Instant>,
    last_status: Option<Instant>,
}
```

Implement `tick` per the list above. Autosave rule: when `model.project.dirty` becomes true remember
`dirty_since = Some(now)` (if none); when `now - dirty_since >= AUTOSAVE_EVERY` and
`now - last_autosave >= AUTOSAVE_EVERY` (or none) → `run(Command::Autosave)`, set `last_autosave`; when
the project is clean or absent clear `dirty_since`. (The test sequence above fixes the behaviour: the
first tick after an edit starts the timer; 4 s later nothing; 6 s later the autosave exists.) An autosave
failure sets a Warning status line ("Autosave failed: …") and retries at the next interval. `run`:

```rust
    pub fn run(&mut self, command: Command) -> bool {
        match self.runtime.execute(command) {
            Ok(events) => { self.apply_all(&events); true }
            Err(error) => { self.model.set_status(Severity::Error, error.to_string()); false }
        }
    }
```

(make `AppModel::set_status` `pub`). `tick` builds the `AppStatus` from the model: project name, stem
count, dirty, path; `engine` from `model.health`; `jobs` from `model.jobs`; `pid = std::process::id()`;
`app_version = env!("CARGO_PKG_VERSION")`; write failures are logged with `tracing::warn!` once per
failure streak, never shown. Record engine health on the metrics port: `bootstrap` exposes
`Runtime::record_health(&TelemetrySnapshot)` that forwards `snapshot.health` to the `OtelMetrics` it
built (Task 25 keeps one in `Runtime`; add the field and method there).

- [ ] **Step 4: Run to verify it passes** — `cargo test -p infamous-desktop --no-default-features` — Expected: all pass.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): the 30 Hz pump for jobs, notices, telemetry, autosave and the status file"
```
