# Task 6 — I3: honour a plugin's `request_flush`

> Task 6 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** 1, 2, 3, 4, 5, 10 · **Shared files (append conflicts possible):** `crates/adapters/engine/src/clap/{host,effect}.rs` (Task 7 edits `effect.rs`' `process`, a different function)
> **Gates sub-project 4:** no

**The gap (review I3).** CLAP's `params.request_flush` is how a plugin says "I have parameter output events
(value changes from my own GUI, a preset load, a modulation) but no `process` call is coming, please run a
flush". `HostParamsImplShared::request_flush` is an empty function (`clap/host.rs:~49`). While the transport is
paused or syncing the engine runs no audio through the plugin and calls only `ClapEffect::flush_params`, which
returns early unless the *host* has queued changes (`take_changes`). A plugin-initiated change made while
paused therefore never reaches the host: `state_dirty` is never set, the engine never reports
`PluginStateChanged`, and the change is lost at the next project save.

The block-granular automation part of I3 is decided (D10) and out of scope; the architecture overview's wording
is fixed in Task 24.

**The fix.** `request_flush` sets a new atomic flag `Flags.flush`. `flush_params` also flushes when that flag is
set (consuming it), with an empty input-event list if the host has nothing queued; whatever the plugin emits
sets `state_dirty` exactly as `process` does. A running `process` already gives the plugin its chance to
output, so a successful `run` clears the flag. Atomics only: nothing new allocates or locks on the audio thread.

**Limit of the tests.** Neither plugin in this repo has an editor, and `nice-plug` calls `request_flush` only
from a GUI-context parameter change (`wrapper/clap/wrapper.rs:883`, see `api-inventory.md` V5), so no test
plugin can trigger it. The tests cover the flag and the decision; the integration is covered by the existing
`flushing_changes_while_not_processing_never_allocates` (the flush path still allocates nothing) and by the
manual check in the last step.

**Files:**
- Modify: `crates/adapters/engine/src/clap/host.rs:~49` (`Flags.flush`, `request_flush`, test)
- Modify: `crates/adapters/engine/src/clap/effect.rs:~96-100, ~118-125, ~237-262` (`flush_wanted`, `flush_params`, `run`)
- Test: both files, `mod tests`

**Interfaces:**
- Consumes: `Flags`, `HostShared`, `HostParamsImplShared`.
- Produces: `Flags.flush: AtomicBool` (`pub`, `pub(super)` struct like its siblings); private `ClapEffect::flush_wanted(waiting: bool, flags: &Flags) -> bool`.

- [ ] **Step 1: Write the failing tests**

In `host.rs` add a test module at the end of the file:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    /// Review finding I3: a plugin's request for a parameter flush used to vanish.
    #[test]
    fn request_flush_raises_the_flag_for_the_audio_thread() {
        let flags = Arc::new(Flags::default());
        let shared = HostShared {
            flags: Arc::clone(&flags),
        };
        assert!(!flags.flush.load(Ordering::Acquire));
        shared.request_flush();
        assert!(flags.flush.load(Ordering::Acquire));
    }
}
```

In `effect.rs` `mod tests` add:

```rust
    /// The flush decision: queued host changes flush as before; a plugin's own request flushes
    /// even with nothing queued, and is consumed so it flushes once.
    #[test]
    fn a_flush_runs_for_waiting_changes_or_for_the_plugins_own_request() {
        let flags = Flags::default();
        assert!(!ClapEffect::flush_wanted(false, &flags), "nothing to do");
        assert!(ClapEffect::flush_wanted(true, &flags), "queued host changes");

        flags.flush.store(true, Ordering::Release);
        assert!(ClapEffect::flush_wanted(false, &flags), "the plugin asked");
        assert!(
            !ClapEffect::flush_wanted(false, &flags),
            "a request is answered once"
        );

        // A request is consumed even when host changes are waiting at the same time.
        flags.flush.store(true, Ordering::Release);
        assert!(ClapEffect::flush_wanted(true, &flags));
        assert!(!flags.flush.load(Ordering::Acquire));
    }
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-adapter-engine --lib clap::`
Expected: FAIL to compile — `no field flush on type Flags`, `no function flush_wanted`. If it compiles, the
flag already exists: STOP.

- [ ] **Step 3: Implement**

`host.rs`: in `Flags` after `state_dirty`:

```rust
    /// The plugin asked for a parameter flush (`request_flush`): it has parameter output events
    /// but expects no `process` call. Consumed by `ClapEffect::flush_params`.
    pub flush: AtomicBool,
```

```rust
impl HostParamsImplShared for HostShared {
    fn request_flush(&self) {
        // Answered by the audio thread: `process` gives the plugin its output opportunity
        // every block, and `ClapEffect::flush_params` runs a flush while the engine is paused.
        self.flags.flush.store(true, Ordering::Release);
    }
}
```

`effect.rs`: add to `impl ClapEffect` next to `take_changes`:

```rust
    /// Whether a flush has to run now: host changes are waiting, or the plugin asked for one.
    /// The request is consumed either way, so it is answered exactly once. Atomics only.
    fn flush_wanted(waiting: bool, flags: &Flags) -> bool {
        let asked = flags.flush.swap(false, Ordering::AcqRel);
        waiting || asked
    }
```

and in `flush_params` replace

```rust
        if !Self::take_changes(&mut self.changes, &mut self.events_in, &self.flags) {
            return;
        }
```

with

```rust
        let waiting = Self::take_changes(&mut self.changes, &mut self.events_in, &self.flags);
        if !Self::flush_wanted(waiting, &self.flags) {
            return;
        }
```

(the rest — `flush_active` with `self.events_in`, which is empty for a pure plugin request, and the
`state_dirty` store — is already right). In `run`, after the successful `process` call, answer an open
request, because `process` just gave the plugin its chance: replace the trailing
`started.process(...).is_ok()` expression by

```rust
        let ok = started
            .process(
                &input,
                &mut output,
                &InputEvents::from_buffer(&self.events_in),
                &mut OutputEvents::from_buffer(&mut self.events_out),
                steady,
                None,
            )
            .is_ok();
        if ok {
            self.flags.flush.store(false, Ordering::Relaxed);
        }
        ok
```

(This compiles as written: the plan's second pass built it.)

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS, including `flushing_changes_while_not_processing_never_allocates` and
`a_parameter_change_while_stopped_is_delivered_before_it_is_saved`.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/engine
git commit -m "fix(engine): answer a plugin's request for a parameter flush"
```

Manual check (not automatable here, record the result in the ledger note): none of the first-party plugins
can request a flush, so the behaviour is only observable with a third-party plugin that has its own editor
(enable it with `--allow-third-party`, load it paused, move a knob in its editor, expect a
`PluginStateChanged` event). Say "not exercised" if no such plugin is at hand.
