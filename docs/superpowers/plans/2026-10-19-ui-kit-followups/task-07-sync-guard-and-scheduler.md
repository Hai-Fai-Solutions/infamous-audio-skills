# Task 7 — I7: idempotent `start_sync`, a tick scheduler, an upstream draft

> Task 7 of the ui-kit follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 (V3's verdict) · **Can run in parallel with:** Tasks 5, 6, 8 · **Shared files:** `gui/mod.rs` (**R**, one line)
> **Gates:** Task 18, and sub-project 4's periodic work · **Decision D3:** guard + scheduler + upstream report, no vendoring

**The gap.** `Context::modify_timer` (V3) loops without popping when the head of the timer queue is another
timer, so starting any second timer while one runs busy-loops one core. `start_sync` (`sync.rs:27`) is not
idempotent and cannot see timers the app starts, so calling it twice, or sub-project 4 using any
`add_timer`/`start_timer` (autosave, level polling, animation), hangs the window at 100 % CPU. The kit has
turned an upstream bug into an app-wide rule that only a document states.

**If Task 0 reported "V3 does not hang":** do Steps 1–3 (idempotence and scheduler remain good design),
shrink the docs accordingly, skip Step 5.

**Files:**
- Modify: `crates/ui-kit/src/gui/sync.rs`, `gui/mod.rs` (re-exports)
- Create: `docs/upstream/vizia-modify-timer.md` (a draft — **nothing is filed**)

**Interfaces (Produces):**

```rust
/// Idempotent: a second call in the same window is a no-op. Also installs the scheduler.
pub fn start_sync(cx: &mut Context);
/// Runs closures on sync ticks, so no consumer needs a second Vizia timer.
pub struct Ticker;                                   // a model living on the root, reached through the context
pub type TaskId = u64;
impl Ticker {
    /// Calls `task` roughly every `interval` (rounded up to whole sync ticks, minimum one tick).
    pub fn every(cx: &mut EventContext, interval: Duration, task: impl FnMut(&mut EventContext) + 'static) -> TaskId;
    /// Calls `task` once, after `delay` (rounded up to whole ticks).
    pub fn after(cx: &mut EventContext, delay: Duration, task: impl FnOnce(&mut EventContext) + 'static) -> TaskId;
    pub fn cancel(cx: &mut EventContext, id: TaskId);
}
```

Accuracy is documented as ±`SYNC_INTERVAL` (33 ms); the scheduler is for UI housekeeping, never for audio or
for anything needing wall-clock precision.

- [ ] **Step 1: Write the failing tests** (headless `Harness`; `harness.sync()` delivers one tick)

```rust
#[test] fn calling_start_sync_twice_installs_one_timer() { /* observe via cx's timer table if reachable, else via a counter model that counts timer ticks over N manual advances */ }
#[test] fn every_runs_once_per_interval_in_ticks() { /* interval = 3 ticks: 9 syncs → 3 calls */ }
#[test] fn after_runs_exactly_once() {}
#[test] fn cancel_stops_a_task_even_from_inside_itself() {}
#[test] fn an_interval_shorter_than_a_tick_runs_every_tick() {}
#[test] fn a_task_may_schedule_another_task() {}
```

- [ ] **Step 2: Run — expect FAIL** (compile).

- [ ] **Step 3: Implement.** `start_sync` builds a `SyncMarker` model on the root; if one already exists
(`cx.data::<SyncMarker>()` or the equivalent in this Vizia version) it returns without adding a timer. The
`Ticker` model handles `SyncTick` (it is delivered to the whole subtree, so the model must be a child of the
root or handle the event at the root) and keeps a `Vec<Task>` with remaining-tick counters. No allocation per
tick when idle.

- [ ] **Step 4: Gates**: tests, `--no-default-features` still green (this is gui-only code), clippy, doc.
Update the module doc of `sync.rs`: the one-timer rule and why consumers must use `Ticker`.

- [ ] **Step 5: Draft the upstream report** at `docs/upstream/vizia-modify-timer.md`: version `0.4.0`,
file/lines (from Task 0), a minimal reproduction (the Task 0 probe), the observed busy loop, a proposed
one-line fix (pop/skip the head before peeking). **Do not file it, do not open a PR, do not push.** End your
report with: "upstream draft ready — needs the user's go-ahead to file".

- [ ] **Step 6: Mutation check.** Remove the marker check in `start_sync` → the idempotence test fails.
Restore from the copy.

- [ ] **Step 7: Commit**

```bash
git add crates/ui-kit docs/upstream
git commit -m "feat(ui-kit): idempotent start_sync and a tick scheduler (review I7)"
```
