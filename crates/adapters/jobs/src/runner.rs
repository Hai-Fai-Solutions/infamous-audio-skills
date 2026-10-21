//! The worker pool: a fixed number of OS threads that run the session's background jobs.
//!
//! The pool is deliberately dumb. It owns a queue of [`JobSpec`]s, hands them to its workers in
//! submission order, and reports what happened as [`JobEvent`]s. It knows nothing about the
//! session: a job owns everything it needs, so the pool never sees the application (which lives
//! on the main thread and is not `Send`).
//!
//! Three things make the pool safe to use from the main thread:
//!
//! * every method of [`JobRunner`] is non-blocking, and `poll` takes the events out of the pool
//!   and forgets them, so the pool keeps no history and never grows;
//! * a job that panics is caught inside its worker, so the worker survives and the job is
//!   reported as [`JobEvent::Failed`];
//! * dropping the pool cancels every job, wakes the workers and joins them, so no thread is left
//!   behind.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use infamous_application::{
    CancelToken, JobContext, JobEvent, JobFailure, JobId, JobRunner, JobSpec,
};

/// The percent that means "this job has not reported progress yet".
const NOTHING_REPORTED: u8 = u8::MAX;

/// A job waiting for a worker.
struct Queued {
    /// Its id.
    id: JobId,
    /// What to run.
    spec: JobSpec,
    /// How it is stopped.
    token: CancelToken,
}

/// What the workers share.
struct Shared {
    /// The jobs that have not started yet, in submission order.
    queue: Mutex<VecDeque<Queued>>,
    /// Woken when a job arrives or when the pool shuts down.
    wake: Condvar,
    /// The cancel token of every job that has not finished yet.
    tokens: Mutex<HashMap<JobId, CancelToken>>,
    /// Set when the pool is dropped.
    shutdown: AtomicBool,
    /// Called by a worker between its check of [`Shared::shutdown`] and its wait.
    ///
    /// Only the tests set it: it lets a test stop a worker in the window in which a
    /// wake-up can be lost, which is otherwise a matter of luck. It is `None` in the
    /// running app, and the branch it guards is never taken there.
    before_wait: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// A mutex that ignores poisoning: a panicking job must not take the pool down with it.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs the jobs the session submits on a fixed pool of OS threads.
///
/// The pool starts [`ThreadJobRunner::default_workers`] workers unless another number is asked
/// for. Jobs start in submission order, and up to `workers` of them run at the same time.
pub struct ThreadJobRunner {
    /// What the workers share.
    shared: Arc<Shared>,
    /// The id of the next job.
    next_id: AtomicU64,
    /// The events the workers produced; `Receiver` is not `Sync`, and the runner is used through
    /// `&self`.
    events: Mutex<Receiver<JobEvent>>,
    /// The worker threads, joined when the pool is dropped.
    workers: Vec<JoinHandle<()>>,
}

impl ThreadJobRunner {
    /// A pool of `workers` threads (at least one).
    pub fn new(workers: usize) -> Self {
        Self::build(workers, None)
    }

    /// The number of workers a pool gets by default: one per core, but one.
    pub fn default_workers() -> usize {
        std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).max(1))
    }

    /// A pool of `workers` threads whose workers call `before_wait` before every wait.
    ///
    /// The hook exists for the tests: it lets a test stop a worker in the window
    /// between its check of the shutdown flag and its wait — the window in which a
    /// wake-up can be lost. It is `None` in the running app.
    #[cfg(test)]
    fn with_before_wait(workers: usize, before_wait: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::build(workers, Some(before_wait))
    }

    /// Starts the pool and its workers.
    fn build(workers: usize, before_wait: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            tokens: Mutex::new(HashMap::new()),
            shutdown: AtomicBool::new(false),
            before_wait,
        });
        let (tx, rx) = mpsc::channel::<JobEvent>();
        let mut handles = Vec::new();
        for n in 0..workers.max(1) {
            let shared = Arc::clone(&shared);
            let tx = tx.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("infamous-job-{n}"))
                .spawn(move || worker(&shared, &tx));
            match spawned {
                Ok(handle) => handles.push(handle),
                Err(error) => tracing::error!(worker = n, %error, "cannot start a job worker"),
            }
        }
        Self {
            shared,
            next_id: AtomicU64::new(1),
            events: Mutex::new(rx),
            workers: handles,
        }
    }
}

/// The worker loop: take the next job, run it, report what happened, until the pool shuts down.
fn worker(shared: &Shared, tx: &Sender<JobEvent>) {
    loop {
        let job = {
            let mut queue = locked(&shared.queue);
            loop {
                if let Some(job) = queue.pop_front() {
                    break Some(job);
                }
                if shared.shutdown.load(Ordering::Relaxed) {
                    break None;
                }
                // The tests can stop the worker here: this is the window in which a
                // wake-up can be lost, because the flag has been checked and the wait
                // has not started yet.
                if let Some(before_wait) = &shared.before_wait {
                    before_wait();
                }
                queue = shared
                    .wake
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        let Some(Queued { id, spec, token }) = job else {
            return;
        };
        // A job that was cancelled before it started never runs.
        let event = if token.is_cancelled() {
            JobEvent::Cancelled { id }
        } else {
            run(id, spec, &token, tx)
        };
        locked(&shared.tokens).remove(&id);
        if tx.send(event).is_err() {
            // The pool is gone; nobody can hear the event any more.
            return;
        }
    }
}

/// Runs one job and turns what it did into one event.
fn run(id: JobId, spec: JobSpec, token: &CancelToken, tx: &Sender<JobEvent>) -> JobEvent {
    let last = Arc::new(AtomicU8::new(NOTHING_REPORTED));
    let progress_tx = tx.clone();
    let context = JobContext::new(token.clone(), move |fraction| {
        // The progress is reported as a whole percent, and only when that percent changes: a
        // decoder that reports every chunk must not flood the UI.
        let percent = (fraction * 100.0).round() as u8;
        if percent != last.swap(percent, Ordering::Relaxed) {
            let _ = progress_tx.send(JobEvent::Progress {
                id,
                fraction: f32::from(percent) / 100.0,
            });
        }
    });
    let work = spec.run;
    match catch_unwind(AssertUnwindSafe(|| work(&context))) {
        Ok(Ok(output)) => JobEvent::Finished { id, output },
        // A job that was asked to stop and then failed was cancelled, not broken.
        Ok(Err(_)) if token.is_cancelled() => JobEvent::Cancelled { id },
        Ok(Err(JobFailure(message))) => JobEvent::Failed { id, message },
        Err(payload) => JobEvent::Failed {
            id,
            message: format!("the job panicked: {}", panic_text(payload)),
        },
    }
}

/// The text of a panic, whatever it was thrown with.
fn panic_text(payload: Box<dyn Any + Send>) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown cause".to_owned())
}

impl JobRunner for ThreadJobRunner {
    /// Hands the job to a worker and returns its id.
    fn submit(&self, spec: JobSpec) -> JobId {
        let id = JobId(self.next_id.fetch_add(1, Ordering::Relaxed));
        let token = CancelToken::new();
        // The queue is locked before the tokens, so the locks are always taken in the
        // same order — the drop of the pool takes them in the same order too.
        {
            let mut queue = locked(&self.shared.queue);
            locked(&self.shared.tokens).insert(id, token.clone());
            queue.push_back(Queued { id, spec, token });
        }
        self.shared.wake.notify_one();
        id
    }

    /// Asks the job to stop. A job that has not started yet never runs; a running job sees the
    /// cancellation through its [`JobContext`].
    fn cancel(&self, id: JobId) {
        if let Some(token) = locked(&self.shared.tokens).get(&id) {
            token.cancel();
        }
    }

    /// Takes the events that arrived since the last call. It never waits.
    fn poll(&self) -> Vec<JobEvent> {
        locked(&self.events).try_iter().collect()
    }
}

impl Drop for ThreadJobRunner {
    /// Cancels every job, wakes the workers and joins them: no thread is left behind.
    fn drop(&mut self) {
        // The queue lock is taken **before** the flag is set and the workers are woken.
        //
        // A worker checks the shutdown flag and only then waits for a job, and it holds
        // the queue lock in between. A drop that sets the flag and wakes the workers
        // without taking that lock can wake nobody: the worker is not waiting yet, the
        // notification is gone by the time it starts to wait, and it waits for ever.
        // The join below would then never return, and the app would hang on exit.
        //
        // With the lock taken first, the drop waits for the worker to reach its wait,
        // and the wake-up it sends is heard.
        {
            let _queue = locked(&self.shared.queue);
            self.shared.shutdown.store(true, Ordering::Relaxed);
            self.shared.wake.notify_all();
        }
        for token in locked(&self.shared.tokens).values() {
            token.cancel();
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::fakes::FakeStemImporter;
    use infamous_application::{JobKind, JobOutput};
    use infamous_domain::StemId;
    use std::sync::Barrier;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    fn output() -> JobOutput {
        JobOutput::StemPrepared {
            stem: StemId(1),
            prepared: FakeStemImporter::prepared("x"),
        }
    }

    fn spec(
        label: &str,
        run: impl FnOnce(&JobContext) -> Result<JobOutput, JobFailure> + Send + 'static,
    ) -> JobSpec {
        JobSpec {
            kind: JobKind::PREPARE_STEM,
            label: label.into(),
            run: Box::new(run),
        }
    }

    /// Polls until `done` accepts the events collected so far, or five seconds pass.
    fn collect(runner: &ThreadJobRunner, done: impl Fn(&[JobEvent]) -> bool) -> Vec<JobEvent> {
        let mut all = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            all.extend(runner.poll());
            if done(&all) {
                return all;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("timed out; saw {all:?}");
    }

    fn terminal(events: &[JobEvent]) -> usize {
        events
            .iter()
            .filter(|e| !matches!(e, JobEvent::Progress { .. }))
            .count()
    }

    #[test]
    fn a_job_runs_and_reports_its_output() {
        let runner = ThreadJobRunner::new(1);
        let id = runner.submit(spec("a", |_| Ok(output())));
        let events = collect(&runner, |e| terminal(e) == 1);
        assert_eq!(
            events,
            vec![JobEvent::Finished {
                id,
                output: output()
            }]
        );
    }

    #[test]
    fn jobs_start_in_submission_order() {
        let runner = ThreadJobRunner::new(1);
        let order = Arc::new(Mutex::new(Vec::new()));
        let ids: Vec<_> = (0..5)
            .map(|n| {
                let order = Arc::clone(&order);
                runner.submit(spec("j", move |_| {
                    order.lock().unwrap().push(n);
                    Ok(output())
                }))
            })
            .collect();
        collect(&runner, |e| terminal(e) == 5);
        assert_eq!(*order.lock().unwrap(), vec![0, 1, 2, 3, 4]);
        assert!(ids.windows(2).all(|w| w[0] < w[1]), "ids ascend");
    }

    #[test]
    fn two_workers_run_two_jobs_at_the_same_time() {
        let runner = ThreadJobRunner::new(2);
        let barrier = Arc::new(Barrier::new(2));
        for _ in 0..2 {
            let barrier = Arc::clone(&barrier);
            runner.submit(spec("j", move |_| {
                barrier.wait(); // both must be inside at once or this never returns
                Ok(output())
            }));
        }
        collect(&runner, |e| terminal(e) == 2);
    }

    #[test]
    fn failures_carry_their_message() {
        let runner = ThreadJobRunner::new(1);
        let id = runner.submit(spec("a", |_| Err(JobFailure("no such codec".into()))));
        let events = collect(&runner, |e| terminal(e) == 1);
        assert_eq!(
            events,
            vec![JobEvent::Failed {
                id,
                message: "no such codec".into()
            }]
        );
    }

    #[test]
    fn a_panicking_job_fails_without_killing_its_worker() {
        let runner = ThreadJobRunner::new(1);
        let bad = runner.submit(spec("bad", |_| panic!("boom")));
        let good = runner.submit(spec("good", |_| Ok(output())));
        let events = collect(&runner, |e| terminal(e) == 2);
        assert!(
            matches!(&events[0], JobEvent::Failed { id, message } if *id == bad && message.contains("boom")),
            "{events:?}"
        );
        assert!(matches!(&events[1], JobEvent::Finished { id, .. } if *id == good));
    }

    #[test]
    fn progress_is_throttled_to_whole_percent_steps() {
        let runner = ThreadJobRunner::new(1);
        let id = runner.submit(spec("a", |ctx| {
            for i in 0..=1000 {
                ctx.report(i as f32 / 1000.0);
            }
            Ok(output())
        }));
        let events = collect(&runner, |e| terminal(e) == 1);
        let progress: Vec<f32> = events
            .iter()
            .filter_map(|e| match e {
                JobEvent::Progress { id: i, fraction } if *i == id => Some(*fraction),
                _ => None,
            })
            .collect();
        assert!(progress.len() <= 101, "{} progress events", progress.len());
        assert!(progress.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(progress.last().copied(), Some(1.0));
    }

    #[test]
    fn a_job_cancelled_before_it_starts_never_runs() {
        let runner = ThreadJobRunner::new(1);
        let gate = Arc::new(Barrier::new(2));
        let blocker = Arc::clone(&gate);
        runner.submit(spec("blocker", move |_| {
            blocker.wait();
            Ok(output())
        }));
        let ran = Arc::new(AtomicUsize::new(0));
        let flag = Arc::clone(&ran);
        let queued = runner.submit(spec("queued", move |_| {
            flag.fetch_add(1, Ordering::SeqCst);
            Ok(output())
        }));
        runner.cancel(queued);
        gate.wait();
        let events = collect(&runner, |e| terminal(e) == 2);
        assert!(events.contains(&JobEvent::Cancelled { id: queued }));
        assert_eq!(ran.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_running_job_sees_the_cancellation() {
        let runner = ThreadJobRunner::new(1);
        let started = Arc::new(Barrier::new(2));
        let signal = Arc::clone(&started);
        let id = runner.submit(spec("loop", move |ctx| {
            signal.wait();
            while !ctx.cancel().is_cancelled() {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(JobFailure("stopped".into()))
        }));
        started.wait();
        runner.cancel(id);
        let events = collect(&runner, |e| terminal(e) == 1);
        assert_eq!(events, vec![JobEvent::Cancelled { id }]);
    }

    /// A job that was cancelled but did its work anyway is `Finished`: the work is done, and the
    /// session decides what to do with it.
    #[test]
    fn a_job_that_finishes_after_cancellation_is_finished() {
        let runner = ThreadJobRunner::new(1);
        let started = Arc::new(Barrier::new(2));
        let signal = Arc::clone(&started);
        let id = runner.submit(spec("loop", move |ctx| {
            signal.wait();
            while !ctx.cancel().is_cancelled() {
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(output())
        }));
        started.wait();
        runner.cancel(id);
        let events = collect(&runner, |e| terminal(e) == 1);
        assert_eq!(
            events,
            vec![JobEvent::Finished {
                id,
                output: output()
            }]
        );
    }

    #[test]
    fn poll_does_not_block_when_nothing_happened() {
        let runner = ThreadJobRunner::new(1);
        let start = Instant::now();
        assert!(runner.poll().is_empty());
        assert!(start.elapsed() < Duration::from_millis(50));
    }

    /// The runner keeps no history: what was polled is gone.
    #[test]
    fn polling_twice_does_not_repeat_the_events() {
        let runner = ThreadJobRunner::new(1);
        runner.submit(spec("a", |_| Ok(output())));
        let events = collect(&runner, |e| terminal(e) == 1);
        assert_eq!(events.len(), 1);
        assert!(runner.poll().is_empty());
    }

    #[test]
    fn dropping_the_runner_stops_a_job_that_waits_for_cancellation() {
        let runner = ThreadJobRunner::new(1);
        let started = Arc::new(Barrier::new(2));
        let signal = Arc::clone(&started);
        runner.submit(spec("loop", move |ctx| {
            signal.wait();
            while !ctx.cancel().is_cancelled() {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(JobFailure("stopped".into()))
        }));
        started.wait();
        let start = Instant::now();
        drop(runner); // must cancel and join, not hang
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    /// An idle worker must be woken when the pool is dropped.
    ///
    /// The worker waits for a job; the drop wakes it. If the wake-up is lost, the
    /// worker waits for ever and the drop never returns: the app hangs on exit.
    #[test]
    fn dropping_a_runner_with_an_idle_worker_returns() {
        for _ in 0..200 {
            let runner = ThreadJobRunner::new(1);
            // The worker needs a moment to reach its wait.
            std::thread::sleep(Duration::from_millis(1));
            let start = Instant::now();
            drop(runner);
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "the drop of a pool with an idle worker took {:?}",
                start.elapsed()
            );
        }
    }

    /// The wake-up of the drop must not be lost.
    ///
    /// The worker checks the shutdown flag and *then* waits; between the two it holds
    /// the queue lock. A drop that sets the flag and wakes the workers without taking
    /// that lock can wake nobody: the worker is not waiting yet, and the notification
    /// is gone when it starts to wait. It then waits for ever, and the drop — which
    /// joins the worker — never returns.
    ///
    /// The hook stops the worker in exactly that window, so the race is not a matter of
    /// luck.
    #[test]
    fn dropping_the_runner_while_a_worker_is_about_to_wait_does_not_hang() {
        let (reached_tx, reached_rx) = mpsc::channel::<()>();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release = Mutex::new(Some(release_rx));
        let runner = ThreadJobRunner::with_before_wait(
            1,
            Arc::new(move || {
                reached_tx.send(()).expect("the test is still waiting");
                // The worker stays in the window until the test lets it go.
                let guard = release.lock().unwrap_or_else(PoisonError::into_inner);
                let receiver = guard.as_ref().expect("the worker is released once");
                receiver.recv().expect("the test releases the worker");
            }),
        );
        // The worker has checked the flag and has not started to wait yet.
        reached_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the worker reached its wait");

        let dropped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&dropped);
        // The handle is not joined: when the wake-up is lost the drop never returns,
        // and the test must not wait for it.
        let _dropper = std::thread::spawn(move || {
            drop(runner);
            flag.store(true, Ordering::SeqCst);
        });

        // The drop has the time to set the flag and to wake the workers — while the
        // worker is in the window and hears nothing.
        std::thread::sleep(Duration::from_millis(200));
        // Now the worker goes into its wait.
        release_tx.send(()).expect("the worker is waiting");

        let deadline = Instant::now() + Duration::from_secs(5);
        while !dropped.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            dropped.load(Ordering::SeqCst),
            "the drop never returned: the wake-up of the idle worker was lost"
        );
    }

    #[test]
    fn zero_workers_is_treated_as_one() {
        let runner = ThreadJobRunner::new(0);
        runner.submit(spec("a", |_| Ok(output())));
        collect(&runner, |e| terminal(e) == 1);
        assert!(ThreadJobRunner::default_workers() >= 1);
    }
}
