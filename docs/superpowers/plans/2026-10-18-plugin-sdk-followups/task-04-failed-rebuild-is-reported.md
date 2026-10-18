# Task 4 — M3: a restart whose rebuild fails is reported, not dropped

> Task 4 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 (and Task 1 if both are in flight: same function family in `engine.rs`) · **Can run in parallel with:** 2, 3, 6, 10 · **Shared files (append conflicts possible):** `crates/adapters/engine/src/engine.rs` (hot spot **E**, with Tasks 1 and 5)
> **Gates sub-project 4:** no — but app-shell Tasks 13 and 15 map every `EngineEvent` variant exhaustively, so land this before them or add the variant there (see the README, "Coordination with the app-shell plan").

**The bug.** A plugin that asks to be restarted (its latency changed) is rebuilt by `rebuild_restarted`. The
rebuild charges the slot's restart budget, then compiles each affected chain. If compiling fails,

```rust
let Ok(chain) = stem_chain(stem_spec, &ctx, spec.sample_rate) else { continue; };   // engine.rs ~392
if let Ok(chain) = ChainRuntime::build_collecting(…) { … }                            // engine.rs ~407
```

the error is thrown away. The running chain keeps its old latency (so the PDC is stale), the control already
consumed the request (`flags.restart.swap(false)`), nothing is retried and the user is told nothing.

**The fix.** Keep the running chain (that part is right), log the error, and emit a new event
`EngineEvent::PluginRestartFailed { slot, reason }` for every restart slot whose chain failed to build.
The request is not retried: it would fail the same way every poll. (The plugin asks again if its latency
changes again; the user can reload the project.)

**Related, not fixed here.** With the real CLAP resolver a failed plugin start never fails the *build*: the
resolver substitutes a pass-through placeholder (`placeholder()` in `clap/factory.rs`). So a rebuild can
silently turn a working plugin into a placeholder (for example because its file was disabled meanwhile) and
the engine still reports `PluginRestarted`. `loaded_effects()[..].available` shows it. Decided
(decision 8 / M3) and done in a follow-up commit: a restart whose rebuilt control is an unavailable
placeholder is reported as `PluginRestartFailed` (the placeholder chain keeps running, as for a failed build).

**Files:**
- Modify: `crates/adapters/engine/src/engine.rs` (`EngineEvent` ~97–134, `rebuild_restarted` ~386–414 and ~450–470, tests: `restart_fakes::FakePlugin`/`FakeResolver` ~1218–1290)
- Test: same file, `mod tests`

**Interfaces:**
- Consumes: `CompileError: Display` (`registry.rs`), `restart_fakes::{FakePlugin, FakeResolver}`, `fake_engine`.
- Produces: `EngineEvent::PluginRestartFailed { slot: SlotId, reason: String }` (`Debug, Clone, PartialEq, Eq` like the others); test-only `FakePlugin.fail_creations: Arc<AtomicBool>`.

- [ ] **Step 1: Write the failing test**

In `restart_fakes`, add the field to `FakePlugin` (after `created`), initialise it in `new()` with
`fail_creations: Arc::new(AtomicBool::new(false))` (derive `Clone` already covers it), and make
`FakeResolver::create` refuse when it is set — after recording the request, before building anything:

```rust
            /// While set, the resolver refuses to create effects: how a rebuild fails.
            pub fail_creations: Arc<AtomicBool>,
```

```rust
            fn create(&self, request: &CreateRequest<'_>) -> Result<CreatedEffect, String> {
                self.0.created.lock().unwrap().push(request.slot.clone());
                if self.0.fail_creations.load(Ordering::Relaxed) {
                    return Err("the fake plugin refused to start".to_owned());
                }
                // … the existing body continues unchanged …
```

Add the test after `a_rebuild_that_cannot_snapshot_carries_the_current_parameters`:

```rust
    /// Review finding M3: a rebuild whose chain cannot be compiled used to vanish. The running
    /// plugin must stay, the failure must be reported once, and the request must not loop.
    #[test]
    fn a_restart_whose_rebuild_fails_is_reported_and_keeps_the_running_plugin() {
        let plugin = FakePlugin::new();
        let restart_once = Arc::clone(&plugin.restart_once);
        let fail = Arc::clone(&plugin.fail_creations);
        let created = Arc::clone(&plugin.created);
        let mut e = fake_engine(plugin);
        assert_eq!(created.lock().unwrap().len(), 1);

        fail.store(true, Ordering::Relaxed);
        restart_once.store(true, Ordering::Relaxed);
        let events = e.poll();

        assert!(
            events.iter().any(|event| matches!(
                event,
                EngineEvent::PluginRestartFailed { slot, reason }
                    if *slot == SlotId(1) && reason.contains("the fake plugin refused to start")
            )),
            "the failed rebuild was not reported: {events:?}"
        );
        assert!(
            !events.contains(&EngineEvent::PluginRestarted { slot: SlotId(1) }),
            "a failed rebuild claimed success: {events:?}"
        );
        assert_eq!(created.lock().unwrap().len(), 2, "the rebuild was attempted once");
        assert_eq!(
            e.loaded_effects().len(),
            1,
            "the running plugin must stay in place"
        );
        // The request was consumed: the next poll neither retries nor repeats the report.
        let quiet = e.poll();
        assert!(
            !quiet
                .iter()
                .any(|event| matches!(event, EngineEvent::PluginRestartFailed { .. })),
            "{quiet:?}"
        );
        assert_eq!(created.lock().unwrap().len(), 2, "a failed rebuild must not be retried");
    }
```

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p infamous-adapter-engine --lib a_restart_whose_rebuild_fails`
Expected: FAIL to compile — `no variant named PluginRestartFailed`. Add the variant (Step 3, first block) and
re-run: the test then compiles and fails with `the failed rebuild was not reported: []`. If it passes at
that point, the failure path is not the one this plan read: STOP.

- [ ] **Step 3: Implement**

Add to `EngineEvent` (after `PluginRestarted`):

```rust
    /// A plugin asked to be restarted but the rebuilt effect chain could not be compiled. The
    /// running chain stays as it was (so its latency compensation may be stale) and the request
    /// is not retried.
    PluginRestartFailed {
        /// The slot that asked to be restarted.
        slot: SlotId,
        /// Why the chain could not be built.
        reason: String,
    },
```

In `rebuild_restarted`, replace the two silent branches. Declare next to `collected`:

```rust
    // Why a chain could not be rebuilt, by stem; the running chain stays in place.
    let mut failures: Vec<(StemId, String)> = Vec::new();
    let mut master_failure: Option<String> = None;
```

stem loop:

```rust
        let chain = match stem_chain(stem_spec, &ctx, spec.sample_rate) {
            Ok(chain) => chain,
            Err(error) => {
                tracing::warn!(stem = stem_id.0, %error, "a plugin restart could not rebuild its chain; the running chain stays");
                failures.push((stem_id, error.to_string()));
                continue;
            }
        };
```

master:

```rust
        match ChainRuntime::build_collecting(&slots, 2, registry, spec.sample_rate, &ctx.controls) {
            Ok(chain) => {
                collected.extend(ctx.controls.take());
                master_chain = Some(Box::new(chain));
            }
            Err(error) => {
                tracing::warn!(%error, "a plugin restart could not rebuild the master chain; the running chain stays");
                master_failure = Some(error.to_string());
            }
        }
```

and the final reporting loop becomes (with a small free function next to `compensation`):

```rust
/// True when `slot` is one of the chain slots of `stem`.
fn stem_holds(stem: &StemSpec, slot: SlotId) -> bool {
    stem.input_slots
        .iter()
        .chain(&stem.insert_slots)
        .any(|s| s.id == slot)
}
```

```rust
    // Report every restart: rebuilt, or why it could not be.
    for &slot in restarts {
        let in_master = spec.master.slots.iter().any(|s| s.id == slot);
        let in_built = (master && built_master && in_master)
            || rebuilt
                .iter()
                .any(|stem_id| spec.stem(*stem_id).is_some_and(|stem| stem_holds(stem, slot)));
        if in_built {
            events.push(EngineEvent::PluginRestarted { slot });
            continue;
        }
        let reason = master_failure
            .clone()
            .filter(|_| in_master)
            .or_else(|| {
                failures.iter().find_map(|(stem_id, reason)| {
                    spec.stem(*stem_id)
                        .is_some_and(|stem| stem_holds(stem, slot))
                        .then(|| reason.clone())
                })
            });
        if let Some(reason) = reason {
            events.push(EngineEvent::PluginRestartFailed { slot, reason });
        }
    }
```

(The `bail` path above is unchanged: nothing is reported there because the attempt is retried.)

- [ ] **Step 4: Run to verify it passes**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS, including the existing restart tests.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/engine
git commit -m "fix(engine): report a plugin restart whose rebuild fails"
```
