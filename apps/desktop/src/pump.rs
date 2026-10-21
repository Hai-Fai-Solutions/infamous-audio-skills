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
//! 6. report the writes that failed;
//! 7. apply every event the tick produced to the model.
//!
//! **Nothing in a tick waits.** The pump never blocks on a job, on a channel, on a file or
//! on the engine: the jobs run on worker threads and the pump only takes what has already
//! arrived. The meters and the playhead keep moving while a job runs (spec S12, review
//! focus 9). The files are no exception: the tick only *arms* the autosave and the status
//! write, and the writer thread carries them out — an `fsync` on a slow disk takes as long
//! as it takes. The engine is asked what happened, but it is not asked to *do* anything
//! that takes time: the recovery of a lost device belongs to [`Pump::maintenance`], which
//! the window calls at a lower rate.
//!
//! The pump also owns the *user command path*: [`Pump::run`] executes a command, applies
//! the events to the model and turns an error into a status line. It is the single place
//! the views send commands through, so no view repeats the error handling.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use infamous_adapter_mcp::{AppStatus, EngineStatus, JobStatus, ProjectStatus};
use infamous_application::{AppError, Command, EngineTelemetry, Event};

use crate::bootstrap::Runtime;
use crate::model::{AppModel, Severity};
use crate::writer::{STATUS_WRITE, StatusWrite};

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
    /// The error of the last command that failed.
    last_error: Option<AppError>,
}

impl Pump {
    /// A pump over the given runtime and model.
    ///
    /// The pump asks the application for the plugin catalogue right away: the model
    /// must know which plugins exist **before the first frame**, because the rack
    /// offers the plugins that are enabled — a user who starts the app must be able to
    /// add the compressor without opening the plugin manager first.
    pub fn new(runtime: Runtime, model: AppModel, clock: Box<dyn Clock>) -> Self {
        let mut pump = Self {
            runtime,
            model,
            clock,
            dirty_since: None,
            last_autosave: None,
            last_status: None,
            last_error: None,
        };
        // The catalogue is asked for once, here: the answer reaches the model through
        // the same path as every other command.
        pump.run(Command::ListPlugins);
        pump
    }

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
        //    A device that was lost is only reported here: the recovery of the device
        //    belongs to `maintenance`, which runs at a lower rate.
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

        // 6. the writes that failed since the last tick.
        self.report_write_failures();

        // 7. everything the tick produced reaches the model.
        self.apply_all(&events);
    }

    /// Asks the catalogue for the plugins it knows.
    ///
    /// The rack offers the enabled plugins, so the model must know them from the start
    /// and not only after the plugin manager has been opened: without this list the rack
    /// offers nothing and no effect can be added at all.
    pub fn list_plugins(&mut self) -> bool {
        self.run(Command::ListPlugins)
    }

    /// Runs a command and applies what it produced to the model.
    ///
    /// This is the single place the views send commands through: a failed command becomes
    /// an error in the status line, so no view has to handle the error itself. The result
    /// is `true` when the command succeeded.
    pub fn run(&mut self, command: Command) -> bool {
        self.run_with_events(command).is_some()
    }

    /// The slow half of the heartbeat.
    ///
    /// Everything here may take as long as it needs, which is why it is **not** part of
    /// the 30 Hz tick: the recovery of a lost device opens the device again and builds
    /// the plugin instances again, and a device can take seconds to open. The window
    /// calls this at a lower rate than it ticks.
    ///
    /// The recovery is built on the thread that owns the engine — the main thread — so
    /// that the plugin instances belong to it for their whole life (spec S5).
    pub fn maintenance(&mut self) {
        match self.runtime.execute(Command::RecoverDevice) {
            Ok(produced) => self.apply_all(&produced),
            Err(error) => tracing::warn!(%error, "the device could not be recovered"),
        }
    }

    /// Runs a command, applies what it produced to the model and hands the events back.
    ///
    /// A view that has to know what a command did — the rack, which looks for the slot a
    /// new effect got — uses this; everything else uses [`Pump::run`]. A command that
    /// fails produces no events and becomes an error in the status line, exactly as
    /// [`Pump::run`] does.
    pub fn run_with_events(&mut self, command: Command) -> Option<Vec<Event>> {
        match self.runtime.execute(command) {
            Ok(events) => {
                self.last_error = None;
                self.apply_all(&events);
                Some(events)
            }
            Err(error) => {
                self.last_error = Some(error.clone());
                self.model.set_status(Severity::Error, error.to_string());
                None
            }
        }
    }

    /// The error of the last command that failed.
    ///
    /// The status line shows the error too, but a view that has to *act* on it — the open
    /// panel, which offers "open read-only" when the project is locked — needs the error
    /// itself. The next command that succeeds clears it.
    pub fn last_error(&self) -> Option<&AppError> {
        self.last_error.as_ref()
    }

    /// The model the window shows.
    pub fn model(&self) -> &AppModel {
        &self.model
    }

    /// The model the window shows, to be changed.
    pub fn model_mut(&mut self) -> &mut AppModel {
        &mut self.model
    }

    /// The runtime the pump drives.
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// The runtime, for the window that takes the pump apart when it closes.
    pub fn into_runtime(self) -> Runtime {
        self.runtime
    }

    /// Writes the autosave copy of the open project, when it is due.
    ///
    /// The timer starts in the tick that sees the project become dirty, so an edit is
    /// never autosaved in the same tick. A failed autosave is a warning, not an error:
    /// the unsaved work is still there, and the next interval tries again.
    fn autosave(&mut self, now: Instant, events: &mut Vec<Event>) {
        let dirty = self
            .model
            .project
            .as_ref()
            .is_some_and(|project| project.dirty);
        if !dirty {
            // A clean project has nothing to autosave, and the next dirty period starts
            // its own timer.
            self.dirty_since = None;
            self.last_autosave = None;
            return;
        }
        let Some(since) = self.dirty_since else {
            // The project became dirty in this tick: the timer starts now.
            self.dirty_since = Some(now);
            return;
        };
        if now.saturating_duration_since(since) < AUTOSAVE_EVERY {
            return;
        }
        if self
            .last_autosave
            .is_some_and(|last| now.saturating_duration_since(last) < AUTOSAVE_EVERY)
        {
            return;
        }
        self.last_autosave = Some(now);
        match self.runtime.execute(Command::Autosave) {
            Ok(produced) => events.extend(produced),
            Err(error) => {
                self.model
                    .set_status(Severity::Warning, format!("Autosave failed: {error}"));
            }
        }
    }

    /// Writes the status snapshot, about once a second.
    ///
    /// The snapshot is only **armed** here: the write itself — the `fsync` and the
    /// rename — is carried out by the writer thread. A slow disk must not stop the
    /// window from repainting (spec S12).
    ///
    /// A failure is reported by the writer and shown the next time the tick runs; the
    /// status file is for the diagnostics server, not for the user, so its failures are
    /// only logged.
    fn publish_status(&mut self, now: Instant) {
        if self
            .last_status
            .is_some_and(|last| now.saturating_duration_since(last) < STATUS_EVERY)
        {
            return;
        }
        self.last_status = Some(now);
        let status = self.status_snapshot();
        let path = self.runtime.paths.status_file.clone();
        self.runtime
            .writer()
            .enqueue(Box::new(StatusWrite::new(path, status)));
    }

    /// Reports the writes that failed.
    ///
    /// A write is carried out by the writer thread, so its failure is only known after
    /// the tick that armed it. The autosave is worth a word in the status line; the
    /// status file is not: it is for the diagnostics server.
    fn report_write_failures(&mut self) {
        for failure in self.runtime.writer().take_failures() {
            if failure.label == STATUS_WRITE {
                tracing::warn!(reason = %failure.reason, "the status file could not be written");
                continue;
            }
            self.model.set_status(
                Severity::Warning,
                format!("{} failed: {}", failure.label, failure.reason),
            );
        }
    }

    /// The snapshot the diagnostics server reads.
    fn status_snapshot(&self) -> AppStatus {
        AppStatus {
            written_at_unix_ms: self.clock.unix_ms(),
            pid: std::process::id(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            project: self.model.project.as_ref().map(|project| ProjectStatus {
                name: project.name.clone(),
                stems: self.model.stems.len(),
                dirty: project.dirty,
                path: project.path.as_ref().map(|path| path.display().to_string()),
            }),
            engine: self.model.health.as_ref().map(|health| EngineStatus {
                dsp_load: health.dsp_load,
                xruns: health.xruns,
                underruns: health.underruns,
                read_errors: health.read_errors,
                sample_rate: health.sample_rate.0,
                buffer_frames: health.buffer_frames,
                resampling: health.resampling,
                playing: health.playing,
                position_frames: health.position.0,
            }),
            jobs: self
                .model
                .jobs
                .iter()
                .map(|job| JobStatus {
                    id: job.id.0,
                    label: job.label.clone(),
                    fraction: job.fraction,
                })
                .collect(),
        }
    }

    /// Applies events to the model.
    fn apply_all(&mut self, events: &[Event]) {
        for event in events {
            self.model.apply(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bootstrap::{Options, build};
    use crate::paths::Paths;
    use infamous_adapter_mcp::{StatusReading, read_status};
    use infamous_application::{JobFailure, JobKind, JobSpec, PreparedWrite, WriteQueue};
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

    /// A writer whose disk is slow: a write takes `delay`.
    ///
    /// The write is carried out on a thread of its own, like the real writer does: the
    /// point of the test is that the *caller* does not wait for it.
    struct SlowWriter {
        /// How long a write takes.
        delay: Duration,
        /// The labels of the writes that were handed over.
        written: Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl SlowWriter {
        fn new(delay: Duration) -> Self {
            Self {
                delay,
                written: Arc::new(std::sync::Mutex::new(Vec::new())),
            }
        }

        /// The labels of the writes that were handed over.
        fn written(&self) -> Vec<String> {
            self.written.lock().unwrap().clone()
        }
    }

    impl WriteQueue for SlowWriter {
        fn enqueue(&self, mut write: Box<dyn PreparedWrite>) {
            self.written.lock().unwrap().push(write.label().to_owned());
            let delay = self.delay;
            std::thread::spawn(move || {
                std::thread::sleep(delay);
                let _ = write.carry_out();
            });
        }
    }

    /// A pump over a fake audio device, with the clock the test moves.
    fn pump(root: &std::path::Path) -> (Pump, ManualClock) {
        pump_with_writer(root, None)
    }

    /// A pump over a fake audio device that writes its files through `writer`.
    fn pump_with_writer(
        root: &std::path::Path,
        writer: Option<Arc<dyn WriteQueue>>,
    ) -> (Pump, ManualClock) {
        let rt = build(Options {
            paths: Paths::under(root),
            fake_audio: true,
            allow_third_party_override: None,
            writer,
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
    fn a_command_that_succeeds_reports_what_it_produced() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, _) = pump(root.path());
        new_project(&mut p, root.path());
        let events = p
            .run_with_events(Command::SetSafetyLimiter(false))
            .expect("the command succeeded");
        assert!(
            events.contains(&Event::SafetyLimiterChanged(false)),
            "the events of the command come back: {events:?}"
        );
    }

    #[test]
    fn a_command_that_fails_reports_nothing_and_becomes_a_status_line() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, _) = pump(root.path());
        new_project(&mut p, root.path());
        assert!(p.run_with_events(Command::RemoveStem(StemId(9))).is_none());
        assert_eq!(
            p.model().status.as_ref().unwrap().severity,
            crate::model::Severity::Error
        );
    }

    /// The error of the failed command is kept until the next command succeeds, so a view
    /// can act on it (the open panel offers "open read-only" for a locked project).
    #[test]
    fn the_error_of_the_last_failed_command_is_kept_until_the_next_success() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, _) = pump(root.path());
        new_project(&mut p, root.path());
        assert!(!p.run(Command::RemoveStem(StemId(9))));
        assert!(
            matches!(p.last_error(), Some(AppError::UnknownStem(StemId(9)))),
            "{:?}",
            p.last_error()
        );
        assert!(p.run(Command::SaveProject));
        assert_eq!(p.last_error(), None);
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
        // The write is carried out by the writer thread, so the file is a moment behind
        // the tick that armed it.
        wait_for_file(&autosave.join("project.json"));
    }

    #[test]
    fn the_status_file_is_rewritten_about_once_a_second() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, clock) = pump(root.path());
        new_project(&mut p, root.path());
        let path = p.runtime().paths.status_file.clone();
        p.tick();
        // The write is carried out by the writer thread, so the file is a moment behind
        // the tick that armed it.
        let first = read_fresh_status(&path, i64::MIN, clock.unix_ms());
        assert!(first.written_at_unix_ms > 0);
        let StatusReading::Seen { running, .. } = read_status(&path, clock.unix_ms()) else {
            panic!("the status file is missing")
        };
        assert!(running, "the app does not look alive in the status file");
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
        let later = read_fresh_status(&path, first.written_at_unix_ms, clock.unix_ms());
        assert!(later.written_at_unix_ms > first.written_at_unix_ms);
    }

    /// Waits until the file is there.
    ///
    /// The writes of the app are carried out by the writer thread, so a file is a
    /// moment behind the tick that armed the write.
    fn wait_for_file(path: &std::path::Path) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !path.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(path.exists(), "{} was not written", path.display());
    }

    /// Reads the status file once it holds a snapshot that is newer than `after`.
    fn read_fresh_status(
        path: &std::path::Path,
        after: i64,
        now: i64,
    ) -> infamous_adapter_mcp::AppStatus {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let StatusReading::Seen { status, .. } = read_status(path, now)
                && status.written_at_unix_ms > after
            {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "the status file was not written: {path:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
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

    /// The heartbeat must not wait for the engine.
    ///
    /// A device that was lost is opened again by the recovery, and opening a device
    /// takes as long as the device needs. The recovery belongs to the slow half of the
    /// heartbeat, not to the tick: the tick keeps the meters and the playhead moving.
    #[test]
    fn a_lost_device_does_not_stall_the_tick() {
        let root = tempfile::tempdir().unwrap();
        let (mut p, _) = pump(root.path());
        new_project(&mut p, root.path());
        let backend = p
            .runtime()
            .fake_backend
            .clone()
            .expect("the app runs on a fake device");
        // The device disappears, and opening it again takes two seconds.
        backend.lose_device();
        backend.slow_next_open(Duration::from_secs(2));

        let start = Instant::now();
        p.tick();
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_secs(1),
            "the tick waited for the device: {elapsed:?}"
        );

        // The recovery still happens — in the slow half of the heartbeat.
        let opened = backend.opened_requests().len();
        p.maintenance();
        assert_eq!(
            backend.opened_requests().len(),
            opened + 1,
            "the device was not opened again"
        );
        assert!(
            p.model()
                .status
                .as_ref()
                .is_some_and(|status| status.text.contains("Audio is back")),
            "the recovery did not reach the model: {:?}",
            p.model().status
        );
    }

    /// The heartbeat must not wait for a file.
    ///
    /// The status file and the autosave copy of the project end in an `fsync`, and an
    /// `fsync` on a slow or network file system takes hundreds of milliseconds. A tick
    /// that waits for it stops the window: the meters and the playhead freeze and no
    /// input is processed.
    ///
    /// The writer of the test is slow: it takes two seconds for a write. The tick must
    /// hand the write over and go on.
    #[test]
    fn a_slow_disk_does_not_stall_the_tick() {
        let root = tempfile::tempdir().unwrap();
        let writer = Arc::new(SlowWriter::new(Duration::from_secs(2)));
        let (mut p, _) = pump_with_writer(root.path(), Some(writer.clone()));
        new_project(&mut p, root.path());

        let start = Instant::now();
        p.tick();
        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_secs(1),
            "the tick waited for the disk: {elapsed:?}"
        );
        assert!(
            writer.written().iter().any(|label| label == STATUS_WRITE),
            "the tick did not hand the status write to the writer: {:?}",
            writer.written()
        );
    }

    /// The autosave is written every five seconds, and the write is handed to the
    /// writer: the tick does not wait for the disk.
    #[test]
    fn the_autosave_is_handed_to_the_writer() {
        let root = tempfile::tempdir().unwrap();
        let writer = Arc::new(SlowWriter::new(Duration::from_millis(10)));
        let (mut p, clock) = pump_with_writer(root.path(), Some(writer.clone()));
        new_project(&mut p, root.path());
        assert!(p.run(Command::SetSafetyLimiter(false)));
        clock.advance(Duration::from_secs(6));
        p.tick();
        clock.advance(Duration::from_secs(6));
        p.tick();
        assert!(
            writer.written().iter().any(|label| label == "Autosave"),
            "the autosave was not handed to the writer: {:?}",
            writer.written()
        );
    }
}
