# Task 5 — M1: plugin process failures show up in `EngineHealth` and in the metrics

> Task 5 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** 2, 3, 6, 10 · **Shared files (append conflicts possible):** `crates/adapters/engine/src/engine.rs` (hot spot **E**, with Tasks 1 and 4); `crates/application/src/{engine_ports,fakes}.rs`; `crates/adapters/logging/src/metrics.rs`
> **Gates sub-project 4:** no (advised before app-shell Tasks 15 and 26, which build `EngineHealth` values — see the README)

**The gap.** The original plan's Review Focus 2 promised "the failure surfaces in health rather than as
silence nobody notices". A failing plugin's blocks pass through unchanged (so the track sounds *dry*, not
broken), and the count reaches only `EngineEvent::PluginProcessFailures` (once per poll, logged once per
second). `EngineHealth` — what `GetEngineHealth`, the telemetry port and the OTel gauges read — has no field
for it.

**The fix.** `EngineHealth` gains `plugin_failures: u64`: the number of failed plugin `process` calls since
the current audio stream started (it restarts at 0 after a device recovery, like `xruns`). `Running` keeps
the sum, `poll` adds each `ControlEvent::ProcessFailed { count }` to it, `health()` reports it, and the OTel
adapter records an `audio.plugin_failures` gauge. As with the events, the value is as fresh as the last
`poll`.

**Files:**
- Modify: `crates/application/src/engine_ports.rs:11-30` (`EngineHealth`)
- Modify: `crates/application/src/fakes.rs:~229` (`FakeEngine::new` literal)
- Modify: `crates/adapters/engine/src/engine.rs` (`Running` ~160, `start` ~635, `poll` ~892, `health` ~1143, tests)
- Modify: `crates/adapters/logging/src/metrics.rs` (gauge, `record_engine`, test ~109)
- Test: `crates/adapters/engine/src/engine.rs` (`mod tests`), `crates/adapters/engine/tests/clap_engine.rs`

**Interfaces:**
- Consumes: `ControlEvent::ProcessFailed { count: u64 }`, `restart_fakes::FakePlugin`.
- Produces: `EngineHealth.plugin_failures: u64` (public field of a `Copy` struct: **every struct literal in the workspace needs it** — `engine.rs` ×2, `fakes.rs` ×1, `metrics.rs` test ×1, and any literal the app-shell plan adds); gauge name `audio.plugin_failures`; test-only `FakePlugin.process_failures: Arc<AtomicU64>`.

- [ ] **Step 1: Write the failing tests**

In `restart_fakes`: add `pub process_failures: Arc<AtomicU64>` to `FakePlugin` (import `AtomicU64` next to
`AtomicU32`), `process_failures: Arc::new(AtomicU64::new(0))` in `new()`, and let `FakeControl::poll`
report it first:

```rust
            fn poll(&mut self) -> Vec<ControlEvent> {
                let failed = self.plugin.process_failures.swap(0, Ordering::Relaxed);
                if failed > 0 {
                    return vec![ControlEvent::ProcessFailed { count: failed }];
                }
                // … the existing restart logic continues unchanged …
```

Test in `engine.rs` `mod tests` (next to the other fake-engine tests):

```rust
    /// Review finding M1: failures were events only; health must carry the running total.
    #[test]
    fn plugin_process_failures_add_up_in_engine_health() {
        let plugin = FakePlugin::new();
        let failures = Arc::clone(&plugin.process_failures);
        let mut e = fake_engine(plugin);
        assert_eq!(e.health().plugin_failures, 0);

        failures.store(3, Ordering::Relaxed);
        let events = e.poll();
        assert!(
            events.contains(&EngineEvent::PluginProcessFailures {
                slot: SlotId(1),
                count: 3
            }),
            "{events:?}"
        );
        assert_eq!(e.health().plugin_failures, 3);

        failures.store(2, Ordering::Relaxed);
        e.poll();
        assert_eq!(e.health().plugin_failures, 5, "the total must accumulate");
    }
```

Real-plugin version in `tests/clap_engine.rs` (the fixture's `Fail` switch):

```rust
#[test]
fn a_plugin_process_failure_reaches_engine_health() {
    let backend = backend();
    let mut e = plugin_engine(FIXTURE_ID, &backend, 400_000);
    let fail = param_id(&mut e, SlotId(1), "Fail");
    e.set_effect_param(SlotId(1), fail, 1.0).unwrap();
    e.play().unwrap();
    wait_until_failures_are_reported(&mut e, &backend, 1);
    assert!(
        e.health().plugin_failures >= 1,
        "the failure was reported as an event but not in health"
    );
}
```

(Add `use infamous_application::AudioEngine;` is already imported there; `health` is an `AudioEngine`
method.) In `metrics.rs`, extend the existing test `engine_health_is_recorded_as_gauges`: add
`plugin_failures: 4,` to the `EngineHealth` literal and `"audio.plugin_failures"` to the `expected` list.

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p infamous-adapter-engine -p infamous-adapter-logging`
Expected: FAIL to compile — `struct EngineHealth has no field named plugin_failures` (in the three tests).
Add the field (Step 3, first block) and fix the literals; the engine tests then fail with
`left: 0, right: 3` and the metrics test with `audio.plugin_failures missing`.

- [ ] **Step 3: Implement**

`engine_ports.rs`, in `EngineHealth` after `read_errors`:

```rust
    /// Plugin `process` calls that failed since the current audio stream started; the block
    /// passed through unchanged each time. As fresh as the engine's last `poll`.
    pub plugin_failures: u64,
```

Literals: `fakes.rs` `plugin_failures: 0,`; `engine.rs` `health()`: `plugin_failures: r.plugin_failures,` in
the running arm and `plugin_failures: 0,` in the `None` arm. `Running`: add `plugin_failures: u64,` (before
`controls`, which must stay last — see the drop-order comment) and `plugin_failures: 0,` in `start`. In
`poll`, extend the `ProcessFailed` arm:

```rust
                        ControlEvent::ProcessFailed { count } => {
                            running.plugin_failures = running.plugin_failures.saturating_add(count);
                            events.push(EngineEvent::PluginProcessFailures { slot, count });
                        }
```

`metrics.rs`: field `plugin_failures: Gauge<u64>,`, constructor
`plugin_failures: meter.u64_gauge("audio.plugin_failures").build(),`, and in `record_engine`
`self.plugin_failures.record(health.plugin_failures, &[]);`.

(`running.plugin_failures` is a different field from the `running.controls` borrow that `controls` holds, so
the borrow checker accepts this.)

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test --workspace` (the new field is workspace-wide)
Expected: PASS.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/application crates/adapters/engine crates/adapters/logging
git commit -m "feat(engine): report plugin process failures in the engine health"
```
