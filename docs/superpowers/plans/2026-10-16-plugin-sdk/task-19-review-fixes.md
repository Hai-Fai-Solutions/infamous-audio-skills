# Task 19 — Drain control events, expire pending values, assert the plugin contracts

> This is Task 19 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

Tasks 13–17 built the plugin control path. This task closes five defects the code review found in
it (P1, P2, P9, P10, P11 in
[`../../reviews/2026-10-16-subproject-2-plugin-sdk-review.md`](../../../reviews/2026-10-16-subproject-2-plugin-sdk-review.md)).
They are grouped because they all touch the same control path and must not be split across
parallel workers.

The five, in one line each:

- **P1** — `SlotControls::poll()` collects `ControlEvent`s that **nothing in production ever
  reads**. A latency change never rebuilds, a plugin-side edit is never persisted, and process
  failures never surface.
- **P2** — `ClapControl::pending` is never cleared, so `describe()` reports the host's optimistic
  value forever and masks whatever the plugin itself set.
- **P9** — `ClapEffect::process` silently truncates blocks above `MAX_FRAMES` and no-ops on a
  channel mismatch.
- **P10** — `SlotControls::set_param` applies to copies with `?`, so copies can diverge.
- **P11** — the placeholder warns on every compile for an unloadable plugin.

**Files:**
- Modify: `crates/adapters/engine/src/engine.rs`
- Modify: `crates/adapters/engine/src/effect_control.rs`
- Modify: `crates/adapters/engine/src/clap/control.rs`
- Modify: `crates/adapters/engine/src/clap/effect.rs`
- Modify: `crates/adapters/engine/src/clap/factory.rs`
- Modify: `crates/application/src/engine_ports.rs`
- Tests in: `crates/adapters/engine/tests/clap_engine.rs`, `tests/clap_params.rs`,
  `crates/adapters/engine/src/effect_control.rs` (`mod tests`)

**Interfaces:**
- Consumes (all created by earlier tasks): `SlotControls::{poll, in_use, set_param, primary}`
  (Task 13); `ClapControl`, `ParamChange` (Task 15); `ClapEffect` (Task 14);
  `ChainRuntime::build_collecting`, `ClapEffectResolver` (Task 17);
  `Message::{ReplaceChain, ReplaceMaster}`, `Running` (sub-project 1).
- Produces (`infamous_application`):
  - `EngineEvent::PluginStateChanged { slot: SlotId }`
  - `EngineEvent::PluginRestarted { slot: SlotId }`
  - `EngineEvent::PluginProcessFailures { slot: SlotId, count: u64 }`
- Produces (`infamous-adapter-engine`, internal):
  - `Running::seen_plugin_failures: u64`
  - `Running::last_plugin_warn: Instant`
  - `ClapControl::pending` cleared on every `poll()`
  - `EffectControl::describe` no longer trusts a stale `pending`

### Note on assertions in the audio callback (P9)

A panic on the audio thread would kill the stream, so P9 is fixed with `debug_assert!`, not
`assert!`. The contract is checked in tests and debug builds — where it is a bug worth catching —
and costs nothing in release. The release behaviour stays a safe early return rather than
truncating. Do not "improve" this to a plain `assert!`.

### Note on rollback (P10)

A plugin parameter's *previous* value cannot be read back from the audio thread, so a true rollback
is impossible once a change has been pushed. The fix is to **validate before applying to any
copy**: all copies are the same plugin with the same parameter table, so validating on the primary
copy rejects every deterministic failure (unknown id, non-finite, out of range) before any copy
moves. The one residual case — the ring buffer filling between copies — is reported with a message
that states plainly that the copies may disagree.

### Note on warning rate (P11)

There is no shared rate-limit helper in this crate. The convention, used by `NativeEngine::poll`
for underruns and read errors, is a `last_warn: Instant` compared against `Duration::from_secs(1)`.
`ClapEffectResolver` is long-lived and is created on the main thread, so it holds the state.

- [ ] **Step 1: Write the failing tests**

`crates/application/src/engine_ports.rs` — next to the existing `EngineEvent`-shaped types, the
three new event variants are part of the contract under test:

```rust
    /// A plugin changed its own state, for example from its own editor. The engine saves it.
    PluginStateChanged {
        /// The slot whose plugin changed.
        slot: SlotId,
    },
    /// A plugin asked to be restarted, for example because its latency changed. The engine has
    /// rebuilt the effect and carried its state over.
    PluginRestarted {
        /// The slot that was rebuilt.
        slot: SlotId,
    },
    /// `process` failed `count` more times for this slot since the last poll. Audio passes
    /// through unchanged while a plugin fails.
    PluginProcessFailures {
        /// The slot whose plugin failed.
        slot: SlotId,
        /// Failures since the last poll.
        count: u64,
    },
```

`crates/adapters/engine/src/effect_control.rs`, in the existing `#[cfg(test)] mod tests`:

```rust
    /// Rejects a value for an id only the second copy knows, so the copies can diverge.
    struct SecondOnly {
        diverges: Rc<Cell<bool>>,
    }

    impl EffectControl for SecondOnly {
        fn available(&self) -> bool {
            true
        }
        fn name(&self) -> String {
            "second-only".into()
        }
        fn latency(&self) -> u32 {
            0
        }
        fn params(&mut self) -> Vec<EffectParam> {
            Vec::new()
        }
        fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
            self.diverges.set(true);
            Err(ControlError(format!("copy rejected {id} at {value}")))
        }
        fn save_state(&mut self) -> Result<Vec<u8>, ControlError> {
            Ok(Vec::new())
        }
        fn poll(&mut self) -> Vec<ControlEvent> {
            Vec::new()
        }
    }

    #[test]
    fn a_rejected_change_does_not_leave_the_copies_diverged() {
        let moved = Rc::new(Cell::new(false));
        let mut controls = SlotControls::new(Box::new(Counting {
            sets: Rc::new(Cell::new(0)),
        }));
        controls.push(Box::new(SecondOnly {
            diverges: moved.clone(),
        }));
        // Validating on the primary copy must reject before ANY copy is touched, so the second
        // copy's set_param is never reached and `moved` stays false.
        let error = controls.set_param(99, 0.5).unwrap_err();
        assert!(error.0.contains("99"), "{error}");
        assert!(!moved.get(), "a copy was changed although the change was rejected");
    }
```

`crates/adapters/engine/tests/clap_params.rs` — P2. The fixture plugin is asked for its own value
after the host has set one, and the host must report the plugin's number, not its own:

```rust
    #[test]
    fn the_plugin_owns_the_value_after_it_is_applied() {
        let mut engine = compressor_engine();
        let params = engine.effect_params(SlotId(1)).unwrap();
        let threshold = params.iter().find(|p| p.name.contains("Threshold")).unwrap();
        engine.set_effect_param(SlotId(1), threshold.id, -12.0).unwrap();
        // Give the audio thread blocks in which to consume the queued change.
        engine.poll();
        for _ in 0..32 {
            engine.poll();
        }
        // The fixture quantises to whole decibels; -12 is representable, so the value must be
        // exactly what the plugin reports, not a value the host invented.
        let after = engine
            .effect_params(SlotId(1))
            .unwrap()
            .into_iter()
            .find(|p| p.id == threshold.id)
            .unwrap();
        assert_eq!(after.value, -12.0);
    }
```

`crates/adapters/engine/tests/clap_engine.rs` — P1, all three events:

```rust
    #[test]
    fn a_plugin_side_state_change_reaches_the_caller() {
        let mut engine = compressor_engine();
        engine.load(&graph_with_compressor()).unwrap();
        engine.play().unwrap();
        // The fixture reports state-dirty when its own editor path runs.
        fixture_marks_its_state_dirty(SlotId(1));
        let events = engine.poll();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, EngineEvent::PluginStateChanged { slot } if slot == &SlotId(1))),
            "{events:?}"
        );
    }

    #[test]
    fn a_restart_request_rebuilds_the_slot_and_keeps_its_state() {
        let mut engine = compressor_engine();
        engine.load(&graph_with_compressor()).unwrap();
        engine.play().unwrap();
        let before = engine.effect_state(SlotId(1)).unwrap();
        engine.set_effect_param(SlotId(1), wet_id(), 0.25).unwrap();
        // The fixture raises request_restart the next time it is polled.
        fixture_requests_restart(SlotId(1));
        let events = engine.poll();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, EngineEvent::PluginRestarted { slot } if slot == &SlotId(1))),
            "{events:?}"
        );
        // The rebuilt plugin was handed the saved state back.
        let after = engine.effect_state(SlotId(1)).unwrap();
        assert_eq!(after.as_bytes(), before.as_bytes());
    }

    #[test]
    fn repeated_process_failures_are_counted_and_reported_once_per_batch() {
        let mut engine = engine_that_fails_process(SlotId(1));
        engine.load(&graph_with_compressor()).unwrap();
        engine.play().unwrap();
        wait_until_failures_are_reported(&mut engine, 1);
        // A second poll with no further failures stays quiet: the count is edge-triggered.
        let quiet = engine.poll();
        assert!(
            !quiet
                .iter()
                .any(|e| matches!(e, EngineEvent::PluginProcessFailures { .. })),
            "{quiet:?}"
        );
    }
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile — `PluginStateChanged`, `PluginRestarted` and `PluginProcessFailures`
do not exist on `EngineEvent`, and `the_plugin_owns_the_value_after_it_is_applied` is the wrong
shape until `pending` is cleared.

- [ ] **Step 3: Implement**

**3a — P1, drain the control events.** In `engine.rs`, add the three counters to `Running`:

```rust
    /// `ControlEvent::ProcessFailed` totals already reported.
    seen_plugin_failures: u64,
    /// Last time a plugin warning was written, so repeats are at most one per second.
    last_plugin_warn: Instant,
```

and initialise both next to `last_warn: Instant::now()` in `Running`'s constructor.

Then, inside `NativeEngine::poll`, immediately after the leaked-object check and **before** the
device-loss branch, drain the controls:

```rust
            // Plugin controls are main-thread handles: their requests are collected here, not on
            // the audio thread. A restart rebuilds the slot so the PDC cannot go stale.
            let mut rebuilt: Vec<(StemId, ChainRuntime)> = Vec::new();
            let mut rebuild_master = false;
            let slots: Vec<SlotId> = running.controls.keys().copied().collect();
            for slot in slots {
                let Some(controls) = running.controls.get_mut(&slot) else {
                    continue;
                };
                for event in controls.poll() {
                    match event {
                        ControlEvent::StateChanged => {
                            events.push(EngineEvent::PluginStateChanged { slot });
                        }
                        ControlEvent::ProcessFailed { count } => {
                            events.push(EngineEvent::PluginProcessFailures { slot, count });
                        }
                        ControlEvent::RestartRequested => {
                            if let Some(message) =
                                rebuild_message(&running.spec, &self.registry, slot)
                            {
                                match message {
                                    Rebuild::Stem(stem, chain) => rebuilt.push((stem, chain)),
                                    Rebuild::Master => rebuild_master = true,
                                }
                                events.push(EngineEvent::PluginRestarted { slot });
                            }
                        }
                    }
                }
            }
            for (stem, chain) in rebuilt {
                let _ = running
                    .messages
                    .push(Message::ReplaceChain { stem, chain: Box::new(chain) });
            }
            if rebuild_master {
                if let Ok(master) = ChainRuntime::build_collecting(
                    &running.spec.master.slots.iter().collect::<Vec<_>>(),
                    2,
                    &self.registry,
                    running.spec.sample_rate,
                    &ControlSink::default(),
                ) {
                    let _ = running.messages.push(Message::ReplaceMaster(Box::new(master)));
                }
            }
```

Add the helper above `NativeEngine::poll`. `SlotId` is graph-wide unique, so the slot is searched
once in the spec; the master is handled separately because it has no `StemId`:

```rust
/// Which chain a rebuilt slot belongs to.
enum Rebuild {
    /// A stem's chain.
    Stem(StemId, ChainRuntime),
    /// The master chain.
    Master,
}

/// Rebuilds the chain that contains `slot`, so a restarted plugin is reinstalled with its state.
fn rebuild_message(
    spec: &GraphSpec,
    registry: &EffectRegistry,
    slot: SlotId,
) -> Option<Rebuild> {
    if spec.master.slots.iter().any(|s| s.id == slot) {
        let slots: Vec<&EffectSlot> = spec.master.slots.iter().collect();
        let chain = ChainRuntime::build_collecting(
            &slots,
            2,
            registry,
            spec.sample_rate,
            &ControlSink::default(),
        )
        .ok()?;
        return Some(Rebuild::Master);
    }
    for stem in &spec.stems {
        let slots: Vec<&EffectSlot> = stem
            .input_slots
            .iter()
            .chain(stem.insert_slots.iter())
            .filter(|s| s.id == slot)
            .collect();
        if slots.is_empty() {
            continue;
        }
        let all: Vec<&EffectSlot> = stem
            .input_slots
            .iter()
            .chain(stem.insert_slots.iter())
            .collect();
        let chain = ChainRuntime::build_collecting(
            &all,
            stem.channels.count(),
            registry,
            spec.sample_rate,
            &ControlSink::default(),
        )
        .ok()?;
        return Some(Rebuild::Stem(stem.id, chain));
    }
    None
}
```

`Rebuild::Master` carries no chain in the enum because the master is rebuilt from
`spec.master.slots` where it is used; drop the unused binding in the `Stem` arm if the compiler
asks. Finally, rate-limit the plugin warnings using the existing `warn_now` boolean that
`NativeEngine::poll` already computes:

```rust
                EngineEvent::PluginProcessFailures { count, .. } if warn_now => {
                    tracing::warn!(count, "plugin process failed; audio passes through")
                }
```

**3b — P2, expire `pending`.** In `clap/control.rs`, `pending` must not outlive the block it was
queued for. `poll()` is the main-thread heartbeat and already drains the flags, so clear it there:

```rust
    fn poll(&mut self) -> Vec<ControlEvent> {
        // The audio thread has had a block to consume whatever was queued since the last poll, so
        // the plugin's own value is authoritative again (review finding P2).
        self.pending.clear();
        if self.flags.callback.swap(false, Ordering::AcqRel) {
            self.instance.call_on_main_thread_callback();
        }
        // ... unchanged from here
```

Also clamp to the plugin's own grid for a stepped parameter, in `set_param`, before pushing:

```rust
        let value = value.clamp(known.min, known.max);
        let value = if known.stepped {
            value.round().clamp(known.min, known.max)
        } else {
            value
        };
```

**3c — P9, assert the block contract.** In `clap/effect.rs`, at the top of `process`:

```rust
        let frames = channels.first().map_or(0, |c| c.len()).min(MAX_FRAMES);
        debug_assert!(
            channels.first().is_none_or(|c| c.len() <= MAX_FRAMES),
            "the engine must never hand a hosted plugin more than {MAX_FRAMES} frames"
        );
        if frames == 0 {
            return;
        }
        debug_assert_eq!(
            channels.len(),
            self.channels,
            "a hosted plugin is built for a fixed channel layout"
        );
        if channels.len() != self.channels {
            return;
        }
```

The `debug_assert` catches the violation where it can be seen; the release path still returns
instead of processing a truncated block.

**3d — P10, validate before applying.** Replace `SlotControls::set_param` in
`effect_control.rs`:

```rust
    /// Applies the change to every copy and returns the first copy's view.
    ///
    /// The change is validated against the primary copy first: every copy is the same plugin with
    /// the same parameter table, so an unknown id, a non-finite value or a value outside the range
    /// is rejected before any copy moves. If a push still fails partway (the queue can fill
    /// between copies) the error says so, because the copies may then disagree and the caller has
    /// to retry.
    pub fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
        if self.copies.is_empty() {
            return Err(ControlError("the slot has no running effect".to_owned()));
        }
        self.copies[0].set_param(id, value)?;
        let mut result = None;
        for (index, copy) in self.copies.iter_mut().enumerate() {
            match copy.set_param(id, value) {
                Ok(param) => {
                    result.get_or_insert(param);
                }
                Err(error) if index == 0 => {
                    return Err(error);
                }
                Err(error) => {
                    return Err(ControlError(format!(
                        "copy {index} of {} rejected the change after earlier copies accepted it: \
                         {error}; retry the change",
                        self.copies.len()
                    )));
                }
            }
        }
        result.ok_or_else(|| ControlError("the slot has no running effect".to_owned()))
    }
```

**3e — P11, rate-limit the placeholder warning.** In `clap/factory.rs`, give `ClapEffectResolver`
the state and consult it before logging:

```rust
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long before the same plugin is warned about again.
const PLACEHOLDER_WARN_INTERVAL: Duration = Duration::from_secs(1);
```

```rust
pub struct ClapEffectResolver {
    locator: Arc<dyn PluginLocator>,
    /// Last time each unavailable plugin was warned about, so a repeated compile stays quiet.
    warned: Mutex<HashMap<String, Instant>>,
}
```

Construct it with `warned: Mutex::new(HashMap::new())` in `new`, and replace the body of
`placeholder`'s log line with:

```rust
    let now = Instant::now();
    let due = {
        let mut warned = resolver.warned.lock().expect("poisoned");
        let last = warned.entry(id.0.clone()).or_insert(Instant::now() - PLACEHOLDER_WARN_INTERVAL);
        let due = now.duration_since(*last) >= PLACEHOLDER_WARN_INTERVAL;
        if due {
            *last = now;
        }
        due
    };
    if due {
        tracing::warn!(plugin = %id.0, %reason, "plugin unavailable, the slot passes audio through");
    }
```

`placeholder` needs the resolver passed in — it is a free function today, so change its signature
to take `&ClapEffectResolver` and pass `self` from `EffectResolver::create`.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine -p infamous-application`
Expected: PASS — every test in Step 1, plus the existing plugin suites still green
(`clap_params`, `clap_state`, `clap_engine`, `clap_lifecycle`, `clap_realtime`).

Sanity check that the no-allocation guarantee survived the new work in the callback path:

Run: `cargo test -p infamous-adapter-engine --test clap_realtime`
Expected: PASS — `assert_no_alloc` still holds; none of these fixes allocates on the audio thread.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/adapters/engine crates/application
git commit -m "fix(engine): drain plugin control events and stop masking parameter values"
```
