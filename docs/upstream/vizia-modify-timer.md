# Vizia 0.4.0: `Context::modify_timer` busy-loops with two running timers

**Draft — not filed.** Nothing has been opened upstream; this is a report ready for the user's
go-ahead.

## Affected version

- `vizia_core` 0.4.0 (as pinned by this workspace: `vizia_core = { version = "=0.4.0" }`).

## Where

- `vizia_core-0.4.0/src/context/mod.rs:743–754` — `Context::modify_timer`.

```rust
pub fn modify_timer(&mut self, timer: Timer, timer_function: impl Fn(&mut TimerState)) {
    while let Some(next_timer_state) = self.running_timers.peek() {
        if next_timer_state.id == timer {
            let mut timer_state = self.running_timers.pop().unwrap();
            (timer_function)(&mut timer_state);
            self.running_timers.push(timer_state);
            return;
        }
    }
    // ... pending-timer fallback
}
```

`running_timers` is a `BinaryHeap`. The loop peeks the head and only pops when the head is the
requested timer. When the head is a *different* running timer, nothing is popped or pushed, so the
loop never makes progress: a busy loop on one core at 100 % CPU.

## Reproduction

The Task 0 probe (a throw-away crate depending on `vizia_core =0.4.0`, `default-features = false`,
built headless the way `crates/ui-kit/src/gui/testing.rs` does):

1. Build a headless `Context::default()`.
2. `add_timer` twice (`t1`, `t2`) with no-op callbacks.
3. `start_timer(t1)`; let time pass.
4. `start_timer(t2)` — `start_timer` ends in `modify_timer(t2, …)`, and the heap head is `t1`.

Observed: the process never returns; `timeout 3 cargo run` exits 124 (confirmed by running it —
see the Task 0 record in `docs/superpowers/plans/2026-10-19-ui-kit-followups/api-inventory.md`,
row V3).

## Impact for this workspace

`infamous-ui-kit`'s `start_sync` starts one sync timer per window. Before the guard added in this
task, calling `start_sync` twice — or any other code (the app, sub-project 4's autosave / level
polling / animation) using `add_timer`/`start_timer` — hit exactly this path and hung the window at
100 % CPU. The kit now keeps one timer per window and schedules everything else through its own
tick scheduler (`crates/ui-kit/src/gui/sync.rs`), but the upstream bug is what makes that rule
necessary.

## Proposed fix

Pop/skip the head before testing it, so the scan always makes progress — one line:

```rust
while let Some(next_timer_state) = self.running_timers.peek() {
    if next_timer_state.id == timer {
        …
    }
    // move the non-matching head aside so the loop can continue
}
```

For example, collect the popped non-matching states into a local `Vec`, and push them back
afterwards; or iterate `self.running_timers` without the heap invariant if the order does not
matter to the caller. The pending-timer fallback below the loop stays as it is.
