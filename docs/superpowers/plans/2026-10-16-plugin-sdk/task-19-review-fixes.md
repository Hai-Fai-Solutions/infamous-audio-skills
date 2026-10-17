# Task 19 — Drain control events, expire pending values, flush changes while stopped, assert the plugin contracts

> This is Task 19 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

Tasks 13–17 built the plugin control path. This task closes six defects found in it by the code
review (P1, P2, P9, P10, P11 in
[`../../reviews/2026-10-16-subproject-2-plugin-sdk-review.md`](../../../reviews/2026-10-16-subproject-2-plugin-sdk-review.md))
and by a follow-up phase review of the CLAP host (H-1). They are grouped because they all touch
the same control path and must not be split across parallel workers.

The six, in one line each:

- **H-1** — a parameter change made while the engine is not processing — stopped, syncing, or
  with a lost device — is accepted, reported as current, and silently never delivered: only
  `ClapEffect::process` drains the change queue, so a state saved afterwards loses the edit,
  and after 256 undelivered changes the caller gets the misleading "too many parameter
  changes" error while nothing is even running.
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
- Modify: `crates/dsp/src/effect.rs`
- Modify: `crates/adapters/engine/src/engine.rs`
- Modify: `crates/adapters/engine/src/effect_control.rs`
- Modify: `crates/adapters/engine/src/clap/control.rs`
- Modify: `crates/adapters/engine/src/clap/effect.rs`
- Modify: `crates/adapters/engine/src/clap/factory.rs`
- Modify: `crates/adapters/engine/src/live.rs`
- Modify: `crates/adapters/engine/src/core.rs`
- Modify: `crates/adapters/engine/src/voice.rs`
- Modify: `crates/adapters/engine/src/chain.rs`
- Modify: `crates/application/src/engine_ports.rs`
- Tests in: `crates/adapters/engine/tests/clap_engine.rs`, `tests/clap_params.rs`,
  `tests/clap_realtime.rs`, `crates/adapters/engine/src/effect_control.rs` (`mod tests`)

**Interfaces:**
- Consumes (all created by earlier tasks): `SlotControls::{poll, in_use, set_param, primary}`
  (Task 13); `ClapControl`, `ParamChange` (Task 15); `ClapEffect` (Task 14);
  `ChainRuntime::build_collecting`, `ClapEffectResolver` (Task 17);
  `Message::{ReplaceChain, ReplaceMaster}`, `Running` (sub-project 1).
- Produces (`infamous_application`):
  - `EngineEvent::PluginStateChanged { slot: SlotId }`
  - `EngineEvent::PluginRestarted { slot: SlotId }`
  - `EngineEvent::PluginProcessFailures { slot: SlotId, count: u64 }`
- Produces (`infamous_dsp`):
  - `AudioEffect::flush_params`, a defaulted no-op that a hosted plugin overrides
- Produces (`infamous-adapter-engine`, internal):
  - `Running::seen_plugin_failures: u64`
  - `Running::last_plugin_warn: Instant`
  - `ClapControl::pending` cleared on every `poll()`
  - `EffectControl::describe` no longer trusts a stale `pending`
  - `ClapEffect::flush_params` delivering queued changes through the plugin's parameter flush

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

### Note on H-1 vs P2

P2's fix changes what `describe()` *reports*; it does not *deliver* anything. A change queued
while the engine is not processing still waits in the `rtrb` queue however `pending` is
cleared, and `save_state` still calls the plugin's `state.save` on the main thread, which
serialises the plugin's own — unchanged — values. Only H-1's flush moves the change into the
plugin. Neither fix subsumes the other: without P2 the host masks the plugin's value, without
H-1 the plugin never receives the host's value.

### Note on how a not-processing plugin is reached (H-1)

CLAP's parameter flush is the delivery path for a plugin that is not inside `process`, and
`clack-extensions` 0.2 exposes both halves of it: `PluginParams::flush` wants an
`InactivePluginMainThreadHandle`, and `PluginParams::flush_active` wants a
`PluginAudioProcessorHandle`. The host activates every plugin in `factory::start` and keeps
it activated for its whole life, so `PluginInstance::inactive_plugin_handle()` always returns
`None` and the main-thread half is unreachable. The reachable half is the audio thread's:
`ClapEffect` owns the `PluginAudioProcessor`, and `PluginAudioProcessor::plugin_handle`
produces the `PluginAudioProcessorHandle` in both its started and stopped states. CLAP permits
`flush_active` on the audio thread outside `process` — exactly the paused and syncing phases
of `process_chunk`, which still run in the device callback while the transport is stopped.
The compressor plugin implements the plugin side (`nice-plug` sets `clap_plugin_params.flush`),
and the flush applies incoming values immediately, so a `state.save` on the main thread
afterwards serialises the new value. This sub-step therefore delivers on the next device
callback; the stream runs from `load` onwards whether or not the transport plays.

Two residuals are accepted, both narrow and reported rather than silent:

- A save issued in the same main-thread turn as the change, before the next device callback,
  still sees the pre-change value. The guarantee is "delivered at the next callback".
- A change pushed after the device's final callback but before `poll` observes the loss dies
  with the queue when recovery rebuilds the graph from the last saved state. Once `lost` is
  set, `set_effect_param` refuses with a plain error, so this window is at worst a handful of
  microseconds wide, not a standing state.

- [x] **Step 1: Write the failing tests**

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

`crates/adapters/engine/tests/clap_engine.rs` — H-1, the data loss itself, and the honest
error on a lost device:

```rust
    #[test]
    fn a_parameter_change_while_stopped_is_delivered_before_it_is_saved() {
        let backend = backend();
        let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 100_000])], &backend);
        let mut stem = mono_stem(1, "a", 100_000, 0.0);
        stem.insert_slots = vec![plugin_slot(1, COMPRESSOR_ID)];
        e.load(&graph(vec![stem])).unwrap();
        // No `play`: the transport stays in its paused phase, so the chain runs no audio
        // through the plugin and its `process` never drains the parameter queue.
        let wet = e
            .effect_params(SlotId(1))
            .unwrap()
            .into_iter()
            .find(|p| p.name == "Wet")
            .unwrap();
        e.set_effect_param(SlotId(1), wet.id, 0.0).unwrap();
        // The device stream runs from `load` onwards even while stopped; the next callback
        // must deliver the change although no audio is processed.
        backend.drive(512);
        let saved = e.effect_state(SlotId(1)).unwrap();

        // Reopen the saved bytes the way a project reload would: a fresh graph whose slot
        // carries the saved state, and a plugin instance created from it.
        let mut restored_slot = plugin_slot(1, COMPRESSOR_ID);
        restored_slot.state = Some(saved);
        let mut restored_stem = mono_stem(1, "a", 100_000, 0.0);
        restored_stem.insert_slots = vec![restored_slot];
        let reopened_device = FakeBackend::new(vec![48_000], 48_000);
        let mut reopened = engine(
            vec![("a", Channels::Mono, vec![0.2; 100_000])],
            &reopened_device,
        );
        reopened.load(&graph(vec![restored_stem])).unwrap();
        let restored = reopened
            .effect_params(SlotId(1))
            .unwrap()
            .into_iter()
            .find(|p| p.name == "Wet")
            .unwrap();
        assert_eq!(
            restored.text, "0 %",
            "the change made while stopped was lost"
        );
    }

    #[test]
    fn a_change_while_the_device_is_lost_is_rejected_instead_of_queued() {
        let backend = backend();
        let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 100_000])], &backend);
        let mut stem = mono_stem(1, "a", 100_000, 0.0);
        stem.insert_slots = vec![plugin_slot(1, COMPRESSOR_ID)];
        e.load(&graph(vec![stem])).unwrap();
        let wet = e
            .effect_params(SlotId(1))
            .unwrap()
            .into_iter()
            .find(|p| p.name == "Wet")
            .unwrap();
        // With the device gone no callback runs, so nothing could ever deliver a queued
        // change: the caller must be told instead of filling a queue that recovery drops.
        backend.lose_device();
        let error = e.set_effect_param(SlotId(1), wet.id, 0.0).unwrap_err();
        assert!(error.0.contains("device"), "{error}");
        // The engine recovers on the next poll and the same change is accepted again.
        e.poll();
        assert!(e.set_effect_param(SlotId(1), wet.id, 0.0).is_ok());
    }
```

`crates/adapters/engine/tests/clap_realtime.rs` — H-1's flush must keep the no-allocation
promise on the audio thread:

```rust
    #[test]
    fn flushing_changes_while_not_processing_never_allocates() {
        let CreatedEffect {
            mut effect,
            control,
        } = create(COMPRESSOR_ID, 2);
        let mut control = control.unwrap();
        let wet = control
            .params()
            .into_iter()
            .find(|p| p.name == "Wet")
            .unwrap()
            .id;
        for round in 0..100 {
            // The queueing side is main-thread work; only the flush runs on the audio thread.
            control.set_param(wet, f64::from(round % 2)).unwrap();
            assert_no_alloc(|| {
                effect.flush_params();
            });
        }
    }
```

- [x] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile — `PluginStateChanged`, `PluginRestarted` and `PluginProcessFailures`
do not exist on `EngineEvent`, `AudioEffect` has no `flush_params` yet, and
`the_plugin_owns_the_value_after_it_is_applied` is the wrong shape until `pending` is cleared.
Once the missing names exist, the two H-1 tests still fail until 3f lands:
`a_parameter_change_while_stopped_is_delivered_before_it_is_saved` and
`a_change_while_the_device_is_lost_is_rejected_instead_of_queued`.

- [x] **Step 3: Implement**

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

**3f — H-1, flush changes into plugins that are not processing.** The queue must be drained
even in the phases where `process_chunk` runs no audio; the CLAP-correct call for that is the
plugin's parameter flush from the audio thread (the note above explains why the main-thread
half is unreachable). Five layers pass the request down to the effects, then the engine
declines the changes it can no longer deliver.

`crates/dsp/src/effect.rs`, on the `AudioEffect` trait:

```rust
    /// Hands queued control changes to the effect without processing audio.
    ///
    /// The device callback calls this even in phases that run no audio through the effects,
    /// so a change made while the engine is stopped still reaches the effect before anything
    /// can read its state. The default does nothing: an effect whose only input is `process`
    /// has already applied everything there.
    fn flush_params(&mut self) {}
```

`crates/adapters/engine/src/chain.rs`, on `ChainRuntime` (next to `reset`) and on
`ChainTransition` (next to `process`):

```rust
    /// Hands queued parameter changes to every effect copy without running a block.
    pub fn flush_params(&mut self) {
        for stage in &mut self.stages {
            for effect in &mut stage.copies {
                effect.flush_params();
            }
        }
    }
```

```rust
    /// Hands queued changes to the current chain and, while one is being replaced, also to
    /// the outgoing chain — exactly the two chains `process` runs.
    pub fn flush_params(&mut self, current: &mut Box<ChainRuntime>) {
        current.flush_params();
        if let Some(fade) = self.fading.as_mut() {
            fade.old.flush_params();
        }
    }
```

`crates/adapters/engine/src/voice.rs`, on `Voice` (next to `replace_chain`):

```rust
    /// Hands queued parameter changes to the chain without processing a block.
    pub fn flush_params(&mut self) {
        self.transition.flush_params(&mut self.chain);
    }
```

`crates/adapters/engine/src/core.rs`, on `MasterRuntime` and on `RealtimeCore`:

```rust
    /// Hands queued parameter changes to the master chain without processing a block.
    pub fn flush_params(&mut self) {
        self.transition.flush_params(&mut self.chain);
    }
```

```rust
    /// Hands queued control changes to every effect without running a block.
    pub fn flush_params(&mut self) {
        for voice in &mut self.voices {
            voice.flush_params();
        }
        self.master.flush_params();
    }
```

`crates/adapters/engine/src/live.rs`, at the top of `process_chunk`, before the `match` on
`self.phase`:

```rust
        // The paused and syncing arms below produce silence without ever calling
        // `core.process_block`, so the effects' `process` never drains their parameter
        // queues. The parameter flush is the audio-thread call that delivers changes to an
        // active plugin outside `process`: without it a change made while stopped would be
        // reported as current, silently never arrive, and be lost by the next
        // `state.save` (review finding H-1).
        if matches!(self.phase, Phase::Paused | Phase::Syncing) {
            self.core.flush_params();
        }
```

`crates/adapters/engine/src/clap/effect.rs`, give `ClapEffect` the extension and the flush.
Add `use clack_extensions::params::PluginParams;` to the imports, add the field
`params: Option<PluginParams>,` to the struct, and change the constructor to fetch it —
`plugin_handle` exists on the stopped processor and derefs to the shared handle that can look
up extensions:

```rust
    pub fn new(
        mut processor: StoppedPluginAudioProcessor<Host>,
        changes: Consumer<ParamChange>,
        flags: Arc<Flags>,
        support: ChannelSupport,
        channels: usize,
        latency: u32,
        alive: Arc<()>,
    ) -> Self {
        let params = processor.plugin_handle().get_extension();
        Self {
            processor: processor.into(),
            params,
            changes,
            flags,
            support,
            channels,
            latency,
            input: vec![vec![0.0; MAX_FRAMES]; channels],
            ports_in: AudioPorts::with_capacity(MAX_CHANNELS, 1),
            ports_out: AudioPorts::with_capacity(MAX_CHANNELS, 1),
            events_in: EventBuffer::with_capacity(EVENT_CAPACITY),
            events_out: EventBuffer::with_capacity(EVENT_CAPACITY),
            steady_time: 0,
            _alive: alive,
        }
    }
```

Pull the event-building loop out of `run` into a helper both paths share (inside
`impl ClapEffect`):

```rust
        /// Moves queued changes into the event buffer; true when there is at least one.
        fn take_changes(&mut self) -> bool {
            while let Ok(change) = self.changes.pop() {
                if self.events_in.len() as usize >= EVENT_CAPACITY {
                    break;
                }
                if let Some(id) = ClapId::from_raw(change.id) {
                    self.events_in.push(&ParamValueEvent::new(
                        0,
                        id,
                        Pckn::match_all(),
                        change.value,
                    ));
                }
            }
            !self.events_in.is_empty()
        }
```

`run` keeps its two `clear` calls and replaces the pop loop with `self.take_changes();`. The
`AudioEffect` impl for `ClapEffect` gains the override, next to `process`:

```rust
    /// Delivers queued parameter changes while the engine runs no audio through the plugin.
    ///
    /// This is CLAP's parameter flush on the audio thread, the documented way an active
    /// plugin that is not inside `process` receives changes; the main-thread flush is
    /// unreachable because the host keeps every plugin activated (see the note above).
    fn flush_params(&mut self) {
        // Checked before anything is popped: without the extension the changes could never
        // be delivered, and dropping them here would be the silent loss this path prevents.
        let Some(params) = self.params else {
            return;
        };
        self.events_in.clear();
        self.events_out.clear();
        if !self.take_changes() {
            return;
        }
        let mut handle = self.processor.plugin_handle();
        params.flush_active(
            &mut handle,
            &InputEvents::from_buffer(&self.events_in),
            &mut OutputEvents::from_buffer(&mut self.events_out),
        );
        // A plugin may answer the flush with changes of its own, exactly as in `process`.
        if !self.events_out.is_empty() {
            self.flags.state_dirty.store(true, Ordering::Release);
        }
    }
```

Finally `crates/adapters/engine/src/engine.rs`, replace `set_effect_param`. The change is
declined while no callback can deliver it, instead of filling a queue whose contents the
device-loss recovery then drops on the floor:

```rust
    fn set_effect_param(
        &mut self,
        slot: SlotId,
        param: u32,
        value: f64,
    ) -> Result<EffectParam, PortError> {
        // With the device lost no callback runs, so nothing could ever deliver a queued
        // change: refusing is honest, where queueing would fill the queue and then lose the
        // change in the recovery rebuild (review finding H-1).
        let lost = self
            .running
            .as_ref()
            .is_some_and(|r| r.lost.load(Ordering::Relaxed));
        if lost {
            return Err(PortError(
                "the audio device is lost; parameter changes cannot be delivered".to_owned(),
            ));
        }
        self.controls_of(slot)?
            .set_param(param, value)
            .map_err(port)
    }
```

This sub-step and 3a both edit `engine.rs` but different functions — 3a touches `poll` and adds
the `Running` counters, 3f touches only `set_effect_param` — so they can be applied in either
order; nothing else in 3a–3e overlaps 3f's files.

- [x] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine -p infamous-application`
Expected: PASS — every test in Step 1, plus the existing plugin suites still green
(`clap_params`, `clap_state`, `clap_engine`, `clap_lifecycle`, `clap_realtime`).

Sanity check that the no-allocation guarantee survived the new work in the callback path:

Run: `cargo test -p infamous-adapter-engine --test clap_realtime`
Expected: PASS — `assert_no_alloc` still holds; none of these fixes allocates on the audio thread.

- [x] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/adapters/engine crates/application crates/dsp
git commit -m "fix(engine): flush plugin parameters while stopped and drain control events"
```
