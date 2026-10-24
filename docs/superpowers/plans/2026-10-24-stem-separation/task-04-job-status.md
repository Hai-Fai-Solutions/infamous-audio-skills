# Task 4 — Jobs: `JobContext::status`, `JobEvent::Status`, `Event::JobStatus`

> Task 4 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 2 · **Shared files:** **A** (`job_ports.rs`,
> `event.rs`, `fakes.rs`, `session/import.rs`), `adapters/jobs/src/runner.rs`

Spec section 3. A general capability, not a separation special case: any job can say *what* it is
doing while its fraction moves. Three plumbing points that are easy to miss and cause silent
breakage: the **three** exhaustive `JobEvent` matches in `session/import.rs`, the fake runner's
storage type (the status closure must be `Send + Sync`), and the runner tests' `terminal()` helper.

**Files:**
- Modify: `crates/application/src/job_ports.rs` (`JobEvent`, `JobContext`)
- Modify: `crates/application/src/event.rs`
- Modify: `crates/application/src/session/import.rs` (three matches)
- Modify: `crates/application/src/fakes.rs` (the fake runner's sink)
- Modify: `crates/adapters/jobs/src/runner.rs` (`JobContext::new`, the send, `terminal()`)
- Modify: `crates/adapters/jobs/src/runner.rs` tests

**Interfaces:**
- `JobEvent::Status { id: JobId, text: String }`
- `Event::JobStatus { id: JobId, text: String }`
- `JobContext::new(cancel: CancelToken, progress: …, status: …)`; `JobContext::status(&self, text: &str)`

- [ ] **Step 1: Write the failing tests**

In `crates/adapters/jobs/src/runner.rs`'s tests, using the file's own `spec()`/`collect()` helpers
(`runner.rs:283`, `runner.rs:298`):

```rust
#[test]
fn a_job_can_say_what_it_is_doing() {
    let runner = ThreadJobRunner::new(1);
    let id = runner.submit(spec("download", |context| {
        context.status("Downloading model 34 %");
        context.report(0.5);
        Ok(output())
    }));
    let events = collect(&runner, |e| terminal(e) == 1);
    assert!(matches!(&events[0], JobEvent::Status { id: got, text }
        if *got == id && text == "Downloading model 34 %"));
    assert!(events.iter().any(|e| matches!(e, JobEvent::Progress { .. })));
    assert!(matches!(events.last(), Some(JobEvent::Finished { .. })));
}
```

In `crates/application/src/session/mod.rs`'s tests (the file has the `run(h, Command::JobUpdate(..))`
helpers at `mod.rs:448` and `mod.rs:2061`; `import.rs` has **no** test module):

```rust
#[test]
fn a_status_event_reaches_the_view_and_is_not_terminal() {
    // Submit a job whose run calls `context.status("Verifying model")` and then returns
    // `JobOutput::StemImported(..)`; drain it with `run(&mut h, Command::JobUpdate(..))` and assert:
    //   - `Event::JobStatus { id, text: "Verifying model" }` is emitted before `JobFinished`;
    //   - the job stays in `in_flight` after the Status event (a second `JobUpdate` with the
    //     Finished event still finds it);
    //   - the import path still applies the stem.
}
```

Write it against the file's existing helpers (`job_update`, the recording fake importer); do not
invent a new harness.

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-adapter-jobs a_job_can_say` and `cargo test -p infamous-application a_status_event`; FAIL to compile (`no method status`, `no variant JobStatus`).

- [ ] **Step 3: Implement**

`job_ports.rs`:

```rust
pub enum JobEvent {
    // … the existing variants …
    /// What the job is doing right now ("Downloading model 34 %"). Never terminal.
    Status { id: JobId, text: String },
}

pub struct JobContext {
    cancel: CancelToken,
    progress: Box<dyn Fn(f32) + Send + Sync>,
    status: Box<dyn Fn(&str) + Send + Sync>,
}

impl JobContext {
    pub fn new(
        cancel: CancelToken,
        progress: impl Fn(f32) + Send + Sync + 'static,
        status: impl Fn(&str) + Send + Sync + 'static,
    ) -> Self {
        Self { cancel, progress: Box::new(progress), status: Box::new(status) }
    }

    /// Emits one status line.
    pub fn status(&self, text: &str) { (self.status)(text); }
}
```

The fields stay `Box<dyn Fn(…) + Send + Sync>`; the parameters stay `impl` so both existing call
sites (`adapters/jobs/src/runner.rs:178` and the fake runner, `application/src/fakes.rs:1408`) only
gain one argument — the fake's third closure is `move |text: &str| { /* push to the same Vec */ }`.

`event.rs`:

```rust
/// What a job is doing right now.
JobStatus { id: JobId, text: String },
```

`adapters/jobs/src/runner.rs`: build the third closure beside the progress one —
`let status = { let events = Arc::clone(&events); move |text: &str| { let _ = events.send(JobEvent::Status { id, text: text.to_owned() }); } };`
match the runner's existing progress closure exactly (same channel, same `id` capture). Then
`JobContext::new(cancel, progress, status)`.

`session/import.rs` — exactly three places:

```rust
// 1. the id extraction (import.rs:244), an or-pattern
JobEvent::Progress { id, .. }
| JobEvent::Status { id, .. }
| JobEvent::Finished { id, .. }
| JobEvent::Failed { id, .. }
| JobEvent::Cancelled { id } => *id,

// 2. the "still in flight" check (import.rs:269): a status must not take the import's
//    claim with it
let file = if matches!(event, JobEvent::Progress { .. } | JobEvent::Status { .. }) {

// 3. the main match (import.rs:275), first arm
JobEvent::Status { id, text } => Ok(vec![Event::JobStatus { id: *id, text: text.clone() }]),
```

`fakes.rs`: the fake runner's sink becomes `Arc<Mutex<Vec<JobEvent>>>` (or `std::sync::mpsc`), and
its closure captures the `Arc`. The status closure's `Send + Sync` bound is why `Rc<RefCell<_>>`
stops compiling — do not relax the port's bounds for the fake.

The runner tests' `terminal()` helper keeps its signature (`fn terminal(events: &[JobEvent]) -> usize`,
`runner.rs:310`) — only its predicate changes:

```rust
fn terminal(events: &[JobEvent]) -> usize {
    events
        .iter()
        .filter(|e| !matches!(e, JobEvent::Progress { .. } | JobEvent::Status { .. }))
        .count()
}
```

Every existing call site (`terminal(e) == N`) keeps working: a status is now one more non-terminal
event, which is what they all mean.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-jobs && cargo test -p infamous-application`; expect PASS. Prove no match was missed by compiling `session` (it is exhaustive): `rg "JobEvent::Progress" crates/ apps/ -n` shows the three places above; `apps/desktop`'s `Event` match has a wildcard and needs nothing.

- [ ] **Step 5: Commit**

```bash
git add crates/application/src crates/adapters/jobs/src
git commit -m "feat(jobs): a job can report what it is doing"
```
