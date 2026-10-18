# Task 19 — M17 (stress): 24 stems with real plugin instances

> Task 19 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 0 · **Can run in parallel with:** everything outside `crates/adapters/engine/benches` and `tests/clap_stress_smoke.rs` · **Shared files (append conflicts possible):** `crates/adapters/engine/benches/stress.rs` (nobody else)
> **Gates sub-project 4:** no

**The gap (review M17, second half).** The overview's testing section wants "a stress test with 24 stems and
several plugins". `benches/stress.rs` builds 24 stems with built-in `gain`/`lowpass` effects only
(`EffectRegistry::with_builtin()`; no resolver is registered), so the cost of hosting real plugins — the
`PluginAudioProcessor` calls, the input copies, the per-copy doubling — is never measured against the
2.67 ms budget of a 128-frame callback.

**What this task adds.**
1. A guard that runs in `cargo test`: `tests/clap_stress_smoke.rs` loads 24 mono stems with six real
   compressor instances, plays 200 callbacks and requires sound, six available plugins and no failure
   events. (It makes no timing claims; debug builds are slow.)
2. The bench case: with `STRESS_PLUGINS=N` (default 6, `0` = the old run) the first N stems get a compressor
   insert. The plugin is built with `cargo build --release` (the bench profile is optimised; a debug cdylib
   would measure the wrong thing) and located through a bench-local `PluginLocator`. The run reports the same
   p50/p99/max numbers, the xruns, and fails loudly if any plugin reported `process` failures.

**Files:**
- Create: `crates/adapters/engine/tests/clap_stress_smoke.rs`
- Modify: `crates/adapters/engine/benches/stress.rs`

**Interfaces:**
- Consumes: `support::{COMPRESSOR_ID, drive_until_sound, engine, graph, mono_stem, plugin_slot}`; `ClapEffectResolver::new(Arc<dyn PluginLocator>)`, `EffectRegistry::register_resolver(prefix, Arc<dyn EffectResolver>)`, `PluginLocator::locate`, `NativeEngine::{loaded_effects, poll}` (`LoadedEffect { available, .. }`).
- Produces: env var `STRESS_PLUGINS` (documented in the bench's module doc).

- [ ] **Step 1: Write the smoke test (characterization; green on arrival)**

Create `crates/adapters/engine/tests/clap_stress_smoke.rs`:

```rust
//! A 24-stem graph with real plugin instances loads, plays and stays healthy. The timing side of
//! this lives in `benches/stress.rs` (`cargo bench`); this test makes no timing claim because a
//! debug build says nothing about the 2.67 ms budget.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use infamous_adapter_engine::{EngineEvent, FakeBackend};
use infamous_application::AudioEngine;
use infamous_domain::Channels;
use support::{COMPRESSOR_ID, drive_until_sound, engine, graph, mono_stem, plugin_slot};

const STEMS: u32 = 24;
const PLUGINS: u32 = 6;
const FRAMES: u64 = 100_000;

#[test]
fn twenty_four_stems_with_six_compressors_load_play_and_stay_healthy() {
    let backend = FakeBackend::new(vec![48_000], 48_000);
    let sources: Vec<(String, Channels, Vec<f32>)> = (0..STEMS)
        .map(|n| (format!("s{n}"), Channels::Mono, vec![0.05; FRAMES as usize]))
        .collect();
    let mut e = engine(
        sources.iter().map(|(k, c, d)| (k.as_str(), *c, d.clone())).collect(),
        &backend,
    );
    let stems = (0..STEMS)
        .map(|n| {
            let mut stem = mono_stem(n, &format!("s{n}"), FRAMES, 0.0);
            if n < PLUGINS {
                stem.insert_slots = vec![plugin_slot(n * 10 + 1, COMPRESSOR_ID)];
            }
            stem
        })
        .collect();
    e.load(&graph(stems)).unwrap();
    e.play().unwrap();
    drive_until_sound(&backend, 128);
    for _ in 0..200 {
        backend.drive(128);
    }

    let loaded = e.loaded_effects();
    assert_eq!(loaded.len(), PLUGINS as usize);
    assert!(loaded.iter().all(|effect| effect.available), "{loaded:?}");
    let events = e.poll();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, EngineEvent::PluginProcessFailures { .. })),
        "a plugin failed while playing: {events:?}"
    );
}
```


Run: `cargo test -p infamous-adapter-engine --test clap_stress_smoke`
Expected: PASS (it builds the compressor library the first time). If it fails at `e.load`, a graph of this
size with plugins does not load — a real defect to report; the remaining steps wait for it.

- [ ] **Step 2: Extend the bench**

In `benches/stress.rs`: update the module doc (add: "Set `STRESS_PLUGINS` (default 6, `0` for none) to
insert that many first-party compressors, built in release, on the first stems"), and add imports:

```rust
use std::path::PathBuf;
use std::process::Command;

use infamous_adapter_engine::{ClapEffectResolver, EngineEvent};
use infamous_application::{LocateError, PluginLocation, PluginLocator};
use infamous_domain::PluginId;
```

and, above `main`:

```rust
const COMPRESSOR_ID: &str = "com.hai-fai.infamous.compressor";

/// Builds the compressor plugin in release mode and returns the shared library. The bench
/// profile is optimised; a debug plugin would make the numbers meaningless.
fn build_release_compressor() -> PathBuf {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args([
            "build",
            "--release",
            "--quiet",
            "--message-format=json",
            "-p",
            "infamous-plugin-compressor",
        ])
        .output()
        .expect("run cargo build");
    assert!(
        output.status.success(),
        "building the compressor failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|m| m["reason"] == "compiler-artifact")
        .filter(|m| {
            m["package_id"]
                .as_str()
                .is_some_and(|id| id.contains("infamous-plugin-compressor"))
        })
        .flat_map(|m| m["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|f| f.as_str().map(PathBuf::from))
        .find(|f| matches!(f.extension().and_then(|e| e.to_str()), Some("so" | "dylib" | "dll")))
        .expect("the compressor produced no shared library")
}

/// Answers only for the compressor, with the library built above.
struct CompressorLocator(PathBuf);

impl PluginLocator for CompressorLocator {
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
        if id.0 == COMPRESSOR_ID {
            Ok(PluginLocation {
                path: self.0.clone(),
                version: env!("CARGO_PKG_VERSION").to_owned(),
            })
        } else {
            Err(LocateError::NotInstalled(id.clone()))
        }
    }
}
```

In `main`: read `let plugins: u32 = std::env::var("STRESS_PLUGINS").ok().and_then(|v| v.parse().ok()).unwrap_or(6).min(STEMS);`;
in the stem loop add, after the `insert_slots: vec![…]` literal is built (make the stem `let mut stem = StemSpec { … };`
then push):

```rust
        if i < plugins {
            stem.insert_slots.push(EffectSlot {
                id: SlotId(i * 10 + 3),
                kind: EffectKind::clap(&PluginId(COMPRESSOR_ID.to_owned())),
                bypassed: false,
                state: None,
                params: BTreeMap::new(),
            });
        }
        spec.stems.push(stem);
```

replace the registry construction:

```rust
    let mut registry = EffectRegistry::with_builtin();
    if plugins > 0 {
        let library = build_release_compressor();
        registry.register_resolver(
            "clap:",
            Arc::new(ClapEffectResolver::new(Arc::new(CompressorLocator(library)))),
        );
    }
```
(pass `Arc::new(registry)` to `NativeEngine::new`), change the header line to print
`plugin effects: {plugins}`, and at the end, after the xruns line:

```rust
    let failures = engine
        .poll()
        .iter()
        .filter(|event| matches!(event, EngineEvent::PluginProcessFailures { .. }))
        .count();
    assert_eq!(failures, 0, "a plugin failed during the stress run");
```

- [ ] **Step 3: Run it**

```bash
env STRESS_SECONDS=3 STRESS_PLUGINS=6 cargo bench -p infamous-adapter-engine --bench stress
env STRESS_SECONDS=3 STRESS_PLUGINS=0 cargo bench -p infamous-adapter-engine --bench stress
```
(`--bench stress` keeps cargo from also running the library's unit tests in bench mode.) Expected: both print
the report; the first says `plugin effects: 6` and the second reproduces the earlier numbers. One
data point from the plan's second pass on a 3 s run (the numbers are noisy, take them as an order of
magnitude): 6 compressors p50 116 µs / p99 953 µs (35.8 % of the 2.67 ms budget), none p50 88 µs /
p99 620 µs (23.2 %), no xruns either way. Record the p99 of each in the ledger note (a before/after pair is the actual deliverable); if the
six-plugin p99 exceeds 50 % of the budget, say so plainly — the bench "reports only", it does not fail on
timing.

- [ ] **Step 4: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/engine
git commit -m "test(engine): add a plugin case to the 24-stem stress run"
```
