# Task 20 — `adapters/jobs`: the worker pool

> Task 20 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 11 · **Can run in parallel with:** 12, 21 · **Shared files (append conflicts possible):** root Cargo.toml

`ThreadJobRunner` implements `JobRunner` (Task 11): a fixed pool of OS threads that run `JobSpec`
closures, with cooperative cancellation, throttled progress events, and panic isolation. `poll` never
blocks. Spec S11.

Behaviour contract (each line has a test below):

- FIFO start order; up to `workers` jobs run at once.
- A job cancelled before it starts never runs and yields `Cancelled`.
- A running job sees its `CancelToken`; if it returns `Err` after cancellation the event is
  `Cancelled`, otherwise `Failed`. A job that returns `Ok` after cancellation is `Finished` (the work
  is done; the session decides what to do with it).
- A panicking job yields `Failed { message: "the job panicked: …" }`; the worker survives.
- Progress is reported as integer percent and only when the percent changes (a decoder reporting per
  chunk must not flood the UI).
- Dropping the runner cancels everything, wakes the workers and joins them.
- Worker threads are plain `std::thread`s; lowering their OS priority is out of scope (`std` has no
  portable API).

**Files:**
- Create: `crates/adapters/jobs/Cargo.toml`, `src/lib.rs`, `src/runner.rs`
- Modify: root `Cargo.toml` (member + `infamous-adapter-jobs`)

**Interfaces:**
- Consumes: `JobRunner`, `JobSpec`, `JobId`, `JobEvent`, `JobContext`, `JobFailure`, `JobOutput`,
  `CancelToken` (Task 11 / existing).
- Produces (`infamous_adapter_jobs`): `ThreadJobRunner::new(workers: usize) -> Self` (clamped to at
  least 1), `ThreadJobRunner::default_workers() -> usize` (`available_parallelism − 1`, minimum 1),
  `impl JobRunner for ThreadJobRunner`.

- [ ] **Step 1: Crate skeleton**

`Cargo.toml` like Task 17's (name `infamous-adapter-jobs`, description "Worker pool for background
jobs."), dependencies `infamous-application`, `infamous-domain`? (not needed), `tracing`; dev-dependencies
`infamous-application = { workspace = true, features = ["fakes"] }`, `infamous-domain`. Register the
member and workspace dependency. `lib.rs`: docs, `mod runner; pub use runner::ThreadJobRunner;`.

- [ ] **Step 2: Write the failing tests**

`src/runner.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::fakes::FakeStemImporter;
    use infamous_application::{JobFailure, JobKind, JobOutput};
    use infamous_domain::StemId;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier, Mutex};
    use std::time::{Duration, Instant};

    fn output() -> JobOutput {
        JobOutput::StemPrepared { stem: StemId(1), prepared: FakeStemImporter::prepared("x") }
    }

    fn spec(label: &str, run: impl FnOnce(&JobContext) -> Result<JobOutput, JobFailure> + Send + 'static) -> JobSpec {
        JobSpec { kind: JobKind::PREPARE_STEM, label: label.into(), run: Box::new(run) }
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
        events.iter().filter(|e| !matches!(e, JobEvent::Progress { .. })).count()
    }

    #[test]
    fn a_job_runs_and_reports_its_output() {
        let runner = ThreadJobRunner::new(1);
        let id = runner.submit(spec("a", |_| Ok(output())));
        let events = collect(&runner, |e| terminal(e) == 1);
        assert_eq!(events, vec![JobEvent::Finished { id, output: output() }]);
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
        assert_eq!(events, vec![JobEvent::Failed { id, message: "no such codec".into() }]);
    }

    #[test]
    fn a_panicking_job_fails_without_killing_its_worker() {
        let runner = ThreadJobRunner::new(1);
        let bad = runner.submit(spec("bad", |_| panic!("boom")));
        let good = runner.submit(spec("good", |_| Ok(output())));
        let events = collect(&runner, |e| terminal(e) == 2);
        assert!(matches!(&events[0], JobEvent::Failed { id, message } if *id == bad && message.contains("boom")), "{events:?}");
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
        let progress: Vec<f32> = events.iter().filter_map(|e| match e {
            JobEvent::Progress { id: i, fraction } if *i == id => Some(*fraction),
            _ => None,
        }).collect();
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

    #[test]
    fn poll_does_not_block_when_nothing_happened() {
        let runner = ThreadJobRunner::new(1);
        let start = Instant::now();
        assert!(runner.poll().is_empty());
        assert!(start.elapsed() < Duration::from_millis(50));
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

    #[test]
    fn zero_workers_is_treated_as_one() {
        let runner = ThreadJobRunner::new(0);
        runner.submit(spec("a", |_| Ok(output())));
        collect(&runner, |e| terminal(e) == 1);
        assert!(ThreadJobRunner::default_workers() >= 1);
    }
}
```

- [ ] **Step 3: Run to verify they fail** — `cargo test -p infamous-adapter-jobs` (FAIL: compile).

- [ ] **Step 4: Implement**

```rust
//! A fixed pool of threads running background jobs.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use infamous_application::{CancelToken, JobContext, JobEvent, JobFailure, JobId, JobRunner, JobSpec};

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Queued {
    id: JobId,
    spec: JobSpec,
    token: CancelToken,
}

struct Shared {
    queue: Mutex<VecDeque<Queued>>,
    wake: Condvar,
    tokens: Mutex<HashMap<JobId, CancelToken>>,
    shutdown: Mutex<bool>,
}

/// Runs jobs on `workers` threads.
pub struct ThreadJobRunner {
    shared: Arc<Shared>,
    next_id: AtomicU64,
    events: Mutex<Receiver<JobEvent>>,
    workers: Vec<JoinHandle<()>>,
}

impl ThreadJobRunner {
    /// A pool of `workers` threads (at least one).
    pub fn new(workers: usize) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            tokens: Mutex::new(HashMap::new()),
            shutdown: Mutex::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let workers = (0..workers.max(1))
            .map(|n| {
                let shared = Arc::clone(&shared);
                let tx = tx.clone();
                std::thread::Builder::new()
                    .name(format!("infamous-job-{n}"))
                    .spawn(move || worker(&shared, &tx))
                    .ok()
            })
            .flatten()
            .collect();
        Self { shared, next_id: AtomicU64::new(1), events: Mutex::new(rx), workers }
    }

    /// Cores minus one, but at least one.
    pub fn default_workers() -> usize {
        std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).max(1))
    }
}

fn worker(shared: &Shared, tx: &Sender<JobEvent>) {
    loop {
        let job = {
            let mut queue = locked(&shared.queue);
            loop {
                if let Some(job) = queue.pop_front() {
                    break Some(job);
                }
                if *locked(&shared.shutdown) {
                    break None;
                }
                queue = shared.wake.wait(queue).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let Some(Queued { id, spec, token }) = job else { return };
        let event = if token.is_cancelled() {
            JobEvent::Cancelled { id }
        } else {
            run(id, spec, &token, tx)
        };
        locked(&shared.tokens).remove(&id);
        let _ = tx.send(event);
    }
}

fn run(id: JobId, spec: JobSpec, token: &CancelToken, tx: &Sender<JobEvent>) -> JobEvent {
    let last = Arc::new(AtomicU8::new(0));
    let progress_tx = tx.clone();
    let context = JobContext::new(token.clone(), move |fraction| {
        let percent = (fraction * 100.0).round() as u8;
        if percent > last.load(Ordering::Relaxed) {
            last.store(percent, Ordering::Relaxed);
            let _ = progress_tx.send(JobEvent::Progress { id, fraction: f32::from(percent) / 100.0 });
        }
    });
    let run = spec.run;
    match catch_unwind(AssertUnwindSafe(|| run(&context))) {
        Ok(Ok(output)) => JobEvent::Finished { id, output },
        Ok(Err(JobFailure(_))) if token.is_cancelled() => JobEvent::Cancelled { id },
        Ok(Err(JobFailure(message))) => JobEvent::Failed { id, message },
        Err(panic) => {
            let text = panic
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown cause".into());
            JobEvent::Failed { id, message: format!("the job panicked: {text}") }
        }
    }
}

impl JobRunner for ThreadJobRunner {
    fn submit(&self, spec: JobSpec) -> JobId {
        let id = JobId(self.next_id.fetch_add(1, Ordering::Relaxed));
        let token = CancelToken::new();
        locked(&self.shared.tokens).insert(id, token.clone());
        locked(&self.shared.queue).push_back(Queued { id, spec, token });
        self.shared.wake.notify_one();
        id
    }

    fn cancel(&self, id: JobId) {
        if let Some(token) = locked(&self.shared.tokens).get(&id) {
            token.cancel();
        }
    }

    fn poll(&self) -> Vec<JobEvent> {
        locked(&self.events).try_iter().collect()
    }
}

impl Drop for ThreadJobRunner {
    fn drop(&mut self) {
        *locked(&self.shared.shutdown) = true;
        for token in locked(&self.shared.tokens).values() {
            token.cancel();
        }
        self.shared.wake.notify_all();
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}
```

Notes for the implementer: a job that is still queued when the pool is dropped is reported (to nobody)
as `Cancelled` by the worker loop, because `drop` cancelled its token before waking the workers. The
`panic = "deny"` workspace lint forbids writing `panic!`, but the **test** above uses it inside a
`#[cfg(test)]` module, which `clippy.toml` exempts. `Mutex<Receiver>` is there only because `JobRunner`
takes `&self` and `Receiver` is not `Sync`.

- [ ] **Step 5: Run to verify they pass** — `cargo test -p infamous-adapter-jobs` — Expected: 11 passed; run it five times in a row (`for i in 1 2 3 4 5; cargo test -p infamous-adapter-jobs; end` in fish) to catch flakiness.

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A Cargo.toml Cargo.lock crates/adapters/jobs
git commit -m "feat(jobs): thread pool job runner with cancellation, throttled progress and panic isolation"
```
