# Task 4 — Jobs: `JobContext::status`, `JobEvent::Status`, `Event::JobStatus`

> Task 4 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 1, 3, 5 · **Shared files:** **A** (`job_ports.rs`,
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

In `crates/adapters/jobs/src/runner.rs`'s tests (follow the neighbouring tests' fake spec):

```rust
#[test]
fn a_job_can_say_what_it_is_doing() {
    let runner = /* the same construction the neighbouring tests use */;
    let id = runner.submit(JobSpec::new(JobKind::IMPORT_STEM, "Import", move |context| {
        context.status("Downloading model 34 %");
        context.report(0.5);
        Ok(Vec::new())
    }));
    let events: Vec<_> = runner.poll();
    assert!(matches!(&events[0], JobEvent::Status { id: got, text } if *got == id && text == "Downloading model 34 %"));
    assert!(matches!(&events[1], JobEvent::Progress { .. }));
}
```

In `crates/application/src/session/import.rs`'s tests (the existing job-event tests are the model):

```rust
#[test]
fn a_status_event_reaches_the_view_and_is_not_terminal() {
    // Submit a job whose run calls `context.status("Verifying model")` and then returns four
    // imported stems; drain it through `Command::JobUpdate` and assert:
    //   - `Event::JobStatus { id, text: "Verifying model" }` is emitted before `JobFinished`;
    //   - the job is not removed from `in_flight` by the Status event;
    //   - the import path still treats the job as in flight for the retention check.
}
```

Write it against the file's existing helpers (`job_update`, `finish`, the recording fake importer);
do not invent a new harness.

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
        progress: Box<dyn Fn(f32) + Send + Sync>,
        status: Box<dyn Fn(&str) + Send + Sync>,
    ) -> Self { Self { cancel, progress, status } }

    /// Emits one status line.
    pub fn status(&self, text: &str) { (self.status)(text); }
}
```

`event.rs`:

```rust
/// What a job is doing right now.
JobStatus { id: JobId, text: String },
```

`adapters/jobs/src/runner.rs`: build the third closure beside the progress one —
`let status = { let events = Arc::clone(&events); move |text: &str| { let _ = events.send(JobEvent::Status { id, text: text.to_owned() }); } };`
match the runner's existing progress closure exactly (same channel, same `id` capture). Then
`JobContext::new(cancel, progress, status)`.

`session/import.rs` — all three:

```rust
// 1. the job-id extraction
JobEvent::Status { id, .. } => *id,

// 2. the event mapping
JobEvent::Status { id, text } => Event::JobStatus { id, text },

// 3. the import_files retention check: a status is not terminal
matches!(event, JobEvent::Progress { .. } | JobEvent::Status { .. })
```

`fakes.rs`: the fake runner's sink becomes `Arc<Mutex<Vec<JobEvent>>>` (or `std::sync::mpsc`), and
its closure captures the `Arc`. The status closure's `Send + Sync` bound is why `Rc<RefCell<_>>`
stops compiling — do not relax the port's bounds for the fake.

The runner tests' `terminal()` helper:

```rust
fn terminal(event: &JobEvent) -> bool {
    !matches!(event, JobEvent::Progress { .. } | JobEvent::Status { .. })
}
```

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-jobs && cargo test -p infamous-application`; expect PASS. Grep to prove no match was missed: `rg "JobEvent::(Progress|Finished|Failed|Cancelled)" crates/ apps/ -n` — every `match` on `JobEvent` must show the `Status` arm.

- [ ] **Step 5: Commit**

```bash
git add crates/application/src crates/adapters/jobs/src
git commit -m "feat(jobs): a job can report what it is doing"
```
