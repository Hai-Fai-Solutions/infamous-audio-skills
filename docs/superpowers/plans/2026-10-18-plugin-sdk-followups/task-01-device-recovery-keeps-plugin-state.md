# Task 1 — I1: device recovery keeps the plugin values the user edited

> Task 1 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** 2, 6, 10 · **Shared files (append conflicts possible):** `crates/adapters/engine/src/engine.rs` (hot spot **E**, with Tasks 4 and 5)
> **Gates sub-project 4:** **yes** (app-shell Tasks 31/32 are untrustworthy without it)

**The bug.** `NativeEngine::poll` recovers from a lost device (USB unplug, sleep/resume) with
`self.start(&running.spec, …)`. `running.spec` is the spec of the last `load`; `set_effect_param` edits and
the state a restart-rebuild carried over live only in the plugin instances (`SlotControls`), which the
recovery throws away. Every plugin therefore reverts to its project-load values mid-session.

**The fix.** Before the old `Running` is dropped, snapshot each plugin slot with `save_state` (falling back
to its current parameter values when the plugin cannot save), exactly as `rebuild_restarted` already does,
and build the new instances from that snapshot.

**The decision about `running.spec` (the review asked for one).** `running.spec` stays the *caller's
baseline*: the last spec given to `load`, plus engine-side mix edits. It is **not** a description of the
live plugins and is never overwritten with plugin values. Reason: `apply_diff` decides "did this chain
change?" by comparing the caller's new spec with `running.spec`; if recovery stored the snapshot there, a
caller that resends its unchanged spec would see every plugin slot as "different" and rebuild (and reset)
every plugin. So recovery builds the *instances* from the snapshot and then puts the baseline back.
The `same_effects` residual — a later `load` that rebuilds a chain for another reason (bypass toggled, slot
added) re-creates its plugins from the caller's values — is **unchanged here and is closed by the app**:
the app shell writes live values back into its `Project` (app-shell Tasks 8 and 16, where `same_effects`
also stops comparing plugin values). The doc comment on `same_effects` is rewritten to say exactly this.

**Known residual (documented, not fixed).** A parameter change the user made in the last audio block *before* the
device vanished is still in the `rtrb` queue (no callback runs to deliver it), so `save_state` does not contain
it. `set_effect_param` already refuses edits once the device is lost (`a_change_while_the_device_is_lost_is_rejected_instead_of_queued`);
the window is one callback long. The doc comment on `carry_current_values` says so.

**Files:**
- Modify: `crates/adapters/engine/src/engine.rs` (new `carry_current_values`; `rebuild_restarted` ~310–362 calls it; `poll` ~914–977; `same_effects` doc ~991–1006; tests)
- Test: `crates/adapters/engine/src/engine.rs` (`mod tests`), `crates/adapters/engine/tests/clap_engine.rs`

**Interfaces:**
- Consumes: `SlotControls::primary()`, `EffectControl::{save_state, params, available}`, `EffectParam::slot_key()`, `EffectState::new`, `GraphSpec`, `restart_fakes::{FakePlugin, effect_param}`, `fake_engine_with_backend`.
- Produces: private `fn carry_current_values(spec: &mut GraphSpec, controls: &mut HashMap<SlotId, SlotControls>, slots: &[SlotId])`. No public API change.

- [ ] **Step 1: Write the failing tests**

Add to `mod tests` in `engine.rs` (after `carried_parameters_are_keyed_by_module_and_name`):

```rust
    /// A lost device must not revert the plugins: recovery restarts them from what they
    /// hold now (review finding I1). The fake plugin's `save_state` answers `[42]`; the
    /// load-time spec carries no state, so only a snapshot can put `[42]` into the rebuild.
    #[test]
    fn device_recovery_restarts_plugins_from_their_current_state() {
        let plugin = FakePlugin {
            save_state: Ok(vec![42]),
            ..FakePlugin::new()
        };
        let created = Arc::clone(&plugin.created);
        let (mut e, backend) = fake_engine_with_backend(plugin);
        backend.lose_device();
        let events = e.poll();
        assert!(
            events
                .iter()
                .any(|ev| matches!(ev, EngineEvent::DeviceRecovered { .. })),
            "{events:?}"
        );
        let created = created.lock().unwrap();
        assert_eq!(created.len(), 2, "recovery did not rebuild the plugin");
        assert_eq!(
            created[1].state,
            Some(EffectState::new(vec![42])),
            "the recovered plugin was built from the load-time spec, not its current state"
        );
    }

    /// A plugin that cannot save its state carries its current parameter values instead,
    /// as in a restart rebuild (M4).
    #[test]
    fn device_recovery_carries_parameters_when_the_plugin_cannot_snapshot() {
        let plugin = FakePlugin {
            save_state: Err("the plugin cannot save its state".to_owned()),
            params: vec![restart_fakes::effect_param("Gain", 0.75)],
            ..FakePlugin::new()
        };
        let created = Arc::clone(&plugin.created);
        let (mut e, backend) = fake_engine_with_backend(plugin);
        backend.lose_device();
        e.poll();
        let created = created.lock().unwrap();
        assert_eq!(created.len(), 2);
        assert!(created[1].state.is_none());
        assert_eq!(created[1].params.get("Gain"), Some(&0.75_f32), "{created:?}");
    }

    /// Guard (green before the fix too): the snapshot must go into the *instances* only.
    /// If recovery stored it as `running.spec`, a caller resending its unchanged spec would
    /// see every plugin slot as changed and reset every plugin.
    #[test]
    fn a_load_of_the_unchanged_spec_after_recovery_does_not_rebuild_plugins() {
        let plugin = FakePlugin {
            save_state: Ok(vec![42]),
            ..FakePlugin::new()
        };
        let created = Arc::clone(&plugin.created);
        let (mut e, backend) = fake_engine_with_backend(plugin);
        let caller_spec = e.running.as_ref().unwrap().spec.clone();
        backend.lose_device();
        e.poll();
        assert_eq!(created.lock().unwrap().len(), 2);
        e.load(&caller_spec).unwrap();
        assert_eq!(
            created.lock().unwrap().len(),
            2,
            "an unchanged spec rebuilt the plugin after recovery"
        );
    }
```

Add to `crates/adapters/engine/tests/clap_engine.rs`:

```rust
/// The user-visible form of review finding I1: edit a real plugin, pull the plug, and the
/// edit is still there after the engine recovered onto the next device.
#[test]
fn device_recovery_keeps_the_edited_plugin_values() {
    let backend = backend();
    let mut e = plugin_engine(COMPRESSOR_ID, &backend, 400_000);
    let wet = param_id(&mut e, SlotId(1), "Wet");
    e.set_effect_param(SlotId(1), wet, 0.0).unwrap();
    // The audio thread delivers the queued change on its next callback (paused or playing).
    backend.drive(512);
    backend.lose_device();
    let events = e.poll();
    assert!(
        events
            .iter()
            .any(|ev| matches!(ev, EngineEvent::DeviceRecovered { .. })),
        "{events:?}"
    );
    let wet_after = e
        .effect_params(SlotId(1))
        .unwrap()
        .into_iter()
        .find(|p| p.name == "Wet")
        .unwrap();
    assert_eq!(wet_after.text, "0 %", "the edit was lost by the device recovery");
}

/// Guard (green before the fix too): a placeholder for a missing plugin keeps the state it
/// was given through a recovery; the snapshot must not overwrite it with nothing.
#[test]
fn a_missing_plugin_keeps_its_saved_state_through_device_recovery() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 100_000])], &backend);
    let mut stem = mono_stem(1, "a", 100_000, 0.0);
    let mut slot = plugin_slot(1, "com.example.gone");
    slot.state = Some(EffectState::new(vec![9, 9, 9]));
    stem.insert_slots = vec![slot];
    e.load(&graph(vec![stem])).unwrap();
    backend.lose_device();
    e.poll();
    assert_eq!(e.effect_state(SlotId(1)).unwrap().as_bytes(), &[9, 9, 9]);
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-adapter-engine device_recovery`
Expected: `device_recovery_restarts_plugins_from_their_current_state`, `…carries_parameters…` and
`device_recovery_keeps_the_edited_plugin_values` FAIL (`created[1].state` is `None`; `Wet` text is
`"100 %"`). The unchanged-spec test and the placeholder test PASS (they are guards). If any of the three
reds passes, STOP: the recovery path is not what this plan read.

- [ ] **Step 3: Extract `carry_current_values`**

In `engine.rs`, add above `rebuild_restarted` (and make `rebuild_restarted` use it in place of the loop at
~327–362):

```rust
/// Writes the *current* state of every plugin slot in `slots` into `spec`.
///
/// A plugin that saves its state contributes those bytes (and no parameter map); a plugin
/// that cannot — no CLAP `state` extension, or a failed save — contributes its current
/// parameter values instead, which creation re-applies (M4). A slot whose plugin is missing
/// (a placeholder, `available() == false`) is left exactly as the spec has it: the
/// placeholder already holds the saved state it was given, and there are no live values.
///
/// A change still waiting in a control's queue (made within the last audio block, never
/// delivered because the callback stopped) is not part of the snapshot.
fn carry_current_values(
    spec: &mut GraphSpec,
    controls: &mut HashMap<SlotId, SlotControls>,
    slots: &[SlotId],
) {
    for &slot_id in slots {
        let Some(slot_controls) = controls.get_mut(&slot_id) else {
            continue;
        };
        if !slot_controls.primary().available() {
            continue;
        }
        let (state, params) = match slot_controls.primary().save_state() {
            Ok(bytes) => (Some(EffectState::new(bytes)), BTreeMap::new()),
            Err(error) => {
                let values = slot_controls
                    .primary()
                    .params()
                    .into_iter()
                    .map(|p| (p.slot_key(), p.value as f32))
                    .collect();
                tracing::warn!(
                    slot = slot_id.0,
                    %error,
                    "the plugin could not save its state; its parameters carry over to the rebuild"
                );
                (None, values)
            }
        };
        let mut every = spec.master.slots.iter_mut().chain(
            spec.stems
                .iter_mut()
                .flat_map(|s| s.input_slots.iter_mut().chain(s.insert_slots.iter_mut())),
        );
        if let Some(entry) = every.find(|e| e.id == slot_id) {
            entry.state = state;
            entry.params = params;
        }
    }
}
```

In `rebuild_restarted` replace the `for &slot_id in &chain_slots { … }` loop with
`carry_current_values(&mut spec, &mut running.controls, &chain_slots);` (keep the comment above it).

- [ ] **Step 4: Use it in the recovery**

In `poll`, replace the `if running.lost.load(…) { … }` block with:

```rust
            if running.lost.load(Ordering::Relaxed) {
                events.push(EngineEvent::DeviceLost);
                // The instances are about to be thrown away: take what they hold now (I1).
                // `baseline` stays the caller's spec — see the `same_effects` doc.
                let baseline = running.spec.clone();
                let mut snapshot = baseline.clone();
                let slots: Vec<SlotId> = running.controls.keys().copied().collect();
                carry_current_values(&mut snapshot, &mut running.controls, &slots);
                recover = Some((
                    running.shared.position.load(Ordering::Relaxed),
                    running.shared.playing.load(Ordering::Relaxed),
                    running.loop_region,
                    baseline,
                    snapshot,
                ));
            }
```

and the recovery block (the whole `if let Some(...) = recover { … }` at the end of `poll`):

```rust
        if let Some((position, playing, region, baseline, snapshot)) = recover {
            // Recover into a temporary flag so the user's configured device name is not lost.
            let recover_device = self.config.device.clone();
            self.config.device = None;
            self.running = None;
            match self.start(&snapshot, Some((position, playing, region))) {
                Ok(()) => {
                    self.config.device = recover_device;
                    // The instances were built from the snapshot; later `load`s diff against
                    // the caller's spec, so put that back (see `same_effects`).
                    if let Some(running) = self.running.as_mut() {
                        running.spec = baseline;
                    }
                    let (sample_rate, resampling) = self
                        .running
                        .as_ref()
                        .map_or((0, false), |r| (r.device.sample_rate, r.resampling));
                    tracing::info!(sample_rate, resampling, "audio device recovered");
                    events.push(EngineEvent::DeviceRecovered {
                        sample_rate,
                        resampling,
                    });
                }
                Err(e) => {
                    self.config.device = recover_device;
                    tracing::error!(error = %e, "audio device recovery failed");
                    events.push(EngineEvent::RecoveryFailed(e.0));
                }
            }
        }
```

Replace the doc comment of `same_effects` (the "final review L-2"
paragraph) with:

```rust
/// True when both specs describe the same effect chain, so the compiled latency is the same.
///
/// Whole `EffectSlot`s are compared, `params` and `state` included. `running.spec` is the
/// *caller's baseline* — the last spec given to `load`, plus engine-side mix edits — and is
/// never overwritten with live plugin values: those belong to the running instances.
/// That is what lets a caller resend an unchanged spec without rebuilding its plugins, and
/// why device recovery (`poll`) builds its instances from a snapshot of the controls but
/// restores the baseline afterwards (review finding I1).
///
/// Residual, closed by the caller: the first `apply_diff` that re-compiles a stem for
/// another reason (bypass toggled, slot added or removed) re-creates its plugins from the
/// *caller's* values. A caller that edits plugin parameters through `set_effect_param` must
/// therefore keep those values in the spec it passes — the app shell records them in its
/// `Project` (app-shell Tasks 8 and 16, which also make this comparison ignore plugin
/// values).
```

- [ ] **Step 5: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine` — Expected: all pass, including the three reds and the
existing restart tests (`rebuild_restarted` now goes through the extracted function).

- [ ] **Step 6: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/engine
git commit -m "fix(engine): keep edited plugin values across a device recovery"
```
