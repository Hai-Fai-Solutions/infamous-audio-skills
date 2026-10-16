# Task 17 — Resolver, placeholder and engine integration

> This is Task 17 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 17: Resolver, placeholder and engine integration

**Files:**
- Create: `crates/adapters/engine/src/clap/factory.rs`,
  `crates/adapters/engine/src/clap/placeholder.rs`,
  `crates/adapters/engine/tests/clap_engine.rs`,
  `crates/adapters/engine/tests/clap_lifecycle.rs`
- Modify: `crates/domain/src/graph.rs`, `crates/adapters/engine/src/registry.rs`,
  `crates/adapters/engine/src/compile.rs`, `crates/adapters/engine/src/chain.rs`,
  `crates/adapters/engine/src/live.rs`, `crates/adapters/engine/src/engine.rs`,
  `crates/adapters/engine/src/render.rs`, `crates/adapters/engine/src/lib.rs`,
  `crates/adapters/engine/tests/support/mod.rs`
  (`render.rs` added by Task 0: `OfflineEngine::render` is a `CompileContext` caller too,
  see `api-inventory.md` deviation 1)

**Interfaces:**
- Consumes: `EffectControl`, `ControlError`, `ControlEvent`, `SlotControls`, `ControlSink`
  (`effect_control.rs`); the `clap` host half from the host tasks — `entry::load_entry`,
  `host::{Flags, Host, HostMain, HostShared}`, `effect::ClapEffect`, `control::ClapControl`,
  `layout::choose`, `CHANGE_QUEUE`, `MAX_FRAMES`; `PluginLocator`, `EffectState` and the
  `EffectKind::clap` / `plugin_id` helpers (Task 11); `EffectParam` and the `EffectSlot.state`
  field (Task 16).
- Produces (`infamous-adapter-engine`): `CreateRequest<'a> { slot: &'a EffectSlot, rate:
  SampleRate, channels: usize }`; `CreatedEffect { effect: Box<dyn AudioEffect>, control:
  Option<Box<dyn EffectControl>> }`; `trait EffectResolver: Send + Sync`;
  `EffectRegistry::register_resolver(prefix, Arc<dyn EffectResolver>)`; `ClapEffectResolver`;
  `ChainRuntime::build_collecting`; `GraphSpec::slots()`; `NativeEngine` implementing the four
  `AudioEngine` methods of Task 16.

**Read this before you start.** Three decisions are baked into this code. **(D4)** Any load
failure — not installed, disabled, broken, unreadable state, refused activation — becomes a
pass-through: `ClapEffectResolver::create` returns `Ok` with `PassThrough` as the effect and a
`PlaceholderControl` that keeps `request.slot.state` verbatim, so a project with a missing plugin
opens, plays, and saves the user's state intact for a later load. The `tracing::warn!` in
`factory.rs::placeholder` is on the compile path (never the audio callback) but is un-rate-limited;
that is review finding P11, fixed in Task 19 — leave it. **(D8)** `PluginLatency` is read once,
right after activation inside `start()`, exposed through `AudioEffect::latency()`, summed into the
chain by `build_collecting` and folded into the existing `chain.set_pdc(longest -
chain.latency())` in `compile.rs::build_voices`. There is no new plumbing: latency compensation
was already per-chain. **Drop order** (the shared-constraints rule): the audio half of a plugin
holds an `Arc<()>`, the control a `Weak<()>`; whichever half drops last destroys the instance, and
that must be the main thread. `Running`'s `controls` and `graveyard` fields are therefore its
**last** fields — read the comment on them — and `poll` drops graveyard entries only once
`SlotControls::in_use` says their audio half is gone. Never reorder or "tidy" that.

- [ ] **Step 1: Write the failing tests**

`crates/domain/src/graph.rs` test module: add this test (its helper `slot(id)` already exists):

```rust
    #[test]
    fn slots_lists_stem_slots_before_the_master_chain() {
        let mut a = stem(1, 10);
        a.input_slots = vec![slot(1)];
        a.insert_slots = vec![slot(2)];
        let mut b = stem(2, 10);
        b.insert_slots = vec![slot(3)];
        let mut g = graph(vec![a, b]);
        g.master.slots = vec![slot(4)];
        let ids: Vec<u32> = g.slots().map(|s| s.id.0).collect();
        assert_eq!(ids, vec![1, 2, 3, 4]);
    }
```

`crates/adapters/engine/src/registry.rs` test module: add the stub resolver and the three tests.
They call `create(&slot, rate, channels)` — the signature Step 3 introduces — so they are red now,
which is the point:

```rust
    struct StubResolver {
        fail: bool,
    }

    impl EffectResolver for StubResolver {
        fn create(&self, request: &CreateRequest<'_>) -> Result<CreatedEffect, String> {
            if self.fail {
                return Err("plugin missing".to_owned());
            }
            assert_eq!(request.channels, 2);
            Ok(CreatedEffect {
                effect: Box::new(GainEffect::new(Db(-6.0))),
                control: None,
            })
        }
    }

    #[test]
    fn kinds_with_a_registered_prefix_go_to_the_resolver() {
        let mut registry = EffectRegistry::with_builtin();
        registry.register_resolver("clap:", Arc::new(StubResolver { fail: false }));
        let created = registry
            .create(&slot("clap:com.example.x", &[]), SampleRate(48_000), 2)
            .unwrap();
        assert!(created.control.is_none());
    }

    #[test]
    fn built_in_builders_win_over_resolvers_and_unknown_kinds_still_fail() {
        let mut registry = EffectRegistry::with_builtin();
        registry.register_resolver("", Arc::new(StubResolver { fail: true }));
        // `gain` has a builder, so the failing catch-all resolver is never asked.
        assert!(
            registry
                .create(&slot("gain", &[]), SampleRate(48_000), 2)
                .is_ok()
        );
        let plain = EffectRegistry::with_builtin();
        assert!(matches!(
            plain.create(&slot("clap:x", &[]), SampleRate(48_000), 2),
            Err(CompileError::UnknownEffect(kind)) if kind == "clap:x"
        ));
    }

    #[test]
    fn a_resolver_failure_names_the_kind() {
        let mut registry = EffectRegistry::new();
        registry.register_resolver("clap:", Arc::new(StubResolver { fail: true }));
        assert!(matches!(
            registry.create(&slot("clap:x", &[]), SampleRate(48_000), 2),
            Err(CompileError::EffectFailed { kind, message })
                if kind == "clap:x" && message == "plugin missing"
        ));
    }
```

`crates/adapters/engine/src/chain.rs` test module: add the stub control, a resolver that returns
it, and the collection test:

```rust
    struct Resolver;

    struct NoControl;

    impl crate::effect_control::EffectControl for NoControl {
        fn available(&self) -> bool {
            true
        }
        fn name(&self) -> String {
            "stub".into()
        }
        fn latency(&self) -> u32 {
            0
        }
        fn params(&mut self) -> Vec<infamous_application::EffectParam> {
            Vec::new()
        }
        fn set_param(
            &mut self,
            _id: u32,
            _value: f64,
        ) -> Result<infamous_application::EffectParam, crate::effect_control::ControlError>
        {
            Err(crate::effect_control::ControlError("no params".into()))
        }
        fn save_state(&mut self) -> Result<Vec<u8>, crate::effect_control::ControlError> {
            Ok(Vec::new())
        }
        fn poll(&mut self) -> Vec<crate::effect_control::ControlEvent> {
            Vec::new()
        }
    }

    impl crate::registry::EffectResolver for Resolver {
        fn create(
            &self,
            _request: &crate::registry::CreateRequest<'_>,
        ) -> Result<crate::registry::CreatedEffect, String> {
            Ok(crate::registry::CreatedEffect {
                effect: Box::new(infamous_dsp::GainEffect::new(infamous_units::Db(0.0))),
                control: Some(Box::new(NoControl)),
            })
        }
    }

    #[test]
    fn building_a_chain_collects_the_controls_by_slot() {
        let mut reg = EffectRegistry::with_builtin();
        reg.register_resolver("clap:", std::sync::Arc::new(Resolver));
        let plugin = slot(7, "clap:x");
        let builtin = slot(8, "gain");
        let sink = ControlSink::default();
        let refs = [&plugin, &builtin];
        ChainRuntime::build_collecting(&refs, 1, &reg, RATE, &sink).unwrap();
        let controls = sink.take();
        assert_eq!(controls.len(), 1);
        assert!(controls.contains_key(&infamous_domain::SlotId(7)));
    }
```

Create `crates/adapters/engine/src/clap/placeholder.rs` with **only** its test module:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_placeholder_passes_audio_through_unchanged() {
        let mut effect = PassThrough;
        let mut block = vec![0.1, -0.2, 0.3];
        effect.process(&mut [&mut block]);
        assert_eq!(block, vec![0.1, -0.2, 0.3]);
        assert_eq!(effect.latency(), 0);
    }

    #[test]
    fn the_placeholder_keeps_its_state_and_refuses_edits() {
        let mut control = PlaceholderControl::new(
            PluginId("com.example.gone".into()),
            "not installed".into(),
            Some(EffectState::new(vec![1, 2, 3])),
        );
        assert!(!control.available());
        assert!(control.name().contains("not installed"));
        assert_eq!(control.save_state().unwrap(), vec![1, 2, 3]);
        assert!(control.set_param(1, 0.5).is_err());
        assert!(control.params().is_empty());
        let mut stateless = PlaceholderControl::new(PluginId("x".into()), "y".into(), None);
        assert!(stateless.save_state().is_err());
    }
}
```

Append this to `crates/adapters/engine/tests/support/mod.rs`, after the `FIXTURE_ID` constant (the
`PathLocator` and `plugin_library` helpers above it already exist):

```rust
use std::sync::Arc;
use std::time::{Duration, Instant};

use infamous_adapter_engine::{
    ClapEffectResolver, EffectRegistry, EngineConfig, FakeBackend, MemorySourceOpener, NativeEngine,
};
use infamous_application::SourceOpener;
use infamous_domain::{
    BusId, CacheKey, Channels, EffectKind, EffectSlot, GraphSpec, SlotId, StemId, StemMix,
    StemSpec, TimeMap,
};
use infamous_units::{FrameCount, SampleRate};

/// The project rate of the engine tests.
pub const RATE: SampleRate = SampleRate(48_000);

/// An engine over a fake device whose effect registry can host the test plugins.
pub fn engine(
    sources: Vec<(&str, Channels, Vec<f32>)>,
    backend: &FakeBackend,
) -> NativeEngine<FakeBackend> {
    let mut opener = MemorySourceOpener::new();
    for (key, channels, samples) in sources {
        opener.insert(CacheKey(key.to_owned()), channels, RATE, samples);
    }
    let opener: Arc<dyn SourceOpener> = Arc::new(opener);
    let mut registry = EffectRegistry::with_builtin();
    registry.register_resolver(
        "clap:",
        Arc::new(ClapEffectResolver::new(Arc::new(
            PathLocator::with_test_plugins(),
        ))),
    );
    NativeEngine::new(
        EngineConfig::default(),
        Arc::new(registry),
        opener,
        backend.clone(),
    )
}

/// A mono stem reading source `key`, panned to `pan`.
pub fn mono_stem(id: u32, key: &str, frames: u64, pan: f32) -> StemSpec {
    StemSpec {
        id: StemId(id),
        name: format!("stem {id}"),
        source: CacheKey(key.to_owned()),
        channels: Channels::Mono,
        frames: FrameCount(frames),
        output: BusId::Master,
        mix: StemMix {
            pan,
            ..StemMix::default()
        },
        input_slots: vec![],
        insert_slots: vec![],
        time_map: TimeMap::identity(),
    }
}

/// A graph of `stems` at the project rate.
pub fn graph(stems: Vec<StemSpec>) -> GraphSpec {
    let mut graph = GraphSpec::new(RATE);
    graph.stems = stems;
    graph
}

/// A plugin effect slot without saved state.
pub fn plugin_slot(id: u32, plugin: &str) -> EffectSlot {
    EffectSlot {
        id: SlotId(id),
        kind: EffectKind::clap(&infamous_domain::PluginId(plugin.to_owned())),
        bypassed: false,
        params: std::collections::BTreeMap::new(),
        state: None,
    }
}

/// Runs the device callback until the output is not silent (the readers fill asynchronously).
pub fn drive_until_sound(backend: &FakeBackend, frames: usize) -> Vec<f32> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let out = backend.drive(frames);
        if out.iter().any(|v| *v != 0.0) {
            return out;
        }
        assert!(Instant::now() < deadline, "the engine stayed silent");
        std::thread::sleep(Duration::from_millis(2));
    }
}
```

Create `crates/adapters/engine/tests/clap_engine.rs` in full — plugin effects inside the running
engine (review focus 2 and 4):

```rust
//! Plugin effects inside the running engine: parameters, state and missing plugins.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use infamous_adapter_engine::FakeBackend;
use infamous_application::AudioEngine;
use infamous_domain::{Channels, EffectState, SlotId};
use support::{COMPRESSOR_ID, drive_until_sound, engine, graph, mono_stem, plugin_slot};

fn backend() -> FakeBackend {
    FakeBackend::new(vec![48_000], 48_000)
}

/// Left channel of interleaved stereo output.
fn left(out: &[f32]) -> Vec<f32> {
    out.chunks(2).map(|frame| frame[0]).collect()
}

#[test]
fn a_plugin_effect_lists_its_parameters_and_changes_them_while_playing() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 400_000])], &backend);
    let mut stem = mono_stem(1, "a", 400_000, 0.0);
    stem.insert_slots = vec![plugin_slot(1, COMPRESSOR_ID)];
    e.load(&graph(vec![stem])).unwrap();
    e.play().unwrap();

    let compressed = left(&drive_until_sound(&backend, 512));
    assert!(*compressed.last().unwrap() < 0.19, "{compressed:?}");

    let params = e.effect_params(SlotId(1)).unwrap();
    assert_eq!(params.len(), 6);
    let wet = params.iter().find(|p| p.name == "Wet").unwrap();
    let updated = e.set_effect_param(SlotId(1), wet.id, 0.0).unwrap();
    assert_eq!(updated.text, "0 %");

    for _ in 0..8 {
        backend.drive(512);
    }
    let dry = left(&backend.drive(512));
    assert!((dry.last().unwrap() - 0.2).abs() < 1e-3, "{dry:?}");
}

#[test]
fn loaded_effects_and_saved_state_describe_the_running_plugins() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 100_000])], &backend);
    let mut stem = mono_stem(1, "a", 100_000, 0.0);
    stem.insert_slots = vec![plugin_slot(7, COMPRESSOR_ID)];
    e.load(&graph(vec![stem])).unwrap();

    let loaded = e.loaded_effects();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].slot, SlotId(7));
    assert_eq!(loaded[0].name, "Infamous Compressor");
    assert_eq!(loaded[0].plugin.as_ref().unwrap().0, COMPRESSOR_ID);
    assert!(loaded[0].available);
    assert_eq!(loaded[0].latency, 0);

    let state = e.effect_state(SlotId(7)).unwrap();
    assert!(!state.as_bytes().is_empty());
    assert!(e.effect_params(SlotId(99)).is_err());
    assert!(e.effect_state(SlotId(99)).is_err());
    assert!(e.set_effect_param(SlotId(99), 1, 0.5).is_err());
}

#[test]
fn a_missing_plugin_loads_as_a_pass_through_that_keeps_its_state() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 100_000])], &backend);
    let mut stem = mono_stem(1, "a", 100_000, 0.0);
    let mut slot = plugin_slot(1, "com.example.gone");
    slot.state = Some(EffectState::new(vec![9, 9, 9]));
    stem.insert_slots = vec![slot];
    e.load(&graph(vec![stem])).unwrap();
    e.play().unwrap();

    let out = left(&drive_until_sound(&backend, 512));
    assert!((out.last().unwrap() - 0.2).abs() < 1e-6);
    let loaded = e.loaded_effects();
    assert!(!loaded[0].available);
    assert_eq!(e.effect_state(SlotId(1)).unwrap().as_bytes(), &[9, 9, 9]);
    assert!(e.set_effect_param(SlotId(1), 1, 0.5).is_err());
}

#[test]
fn a_graph_without_plugins_has_no_loaded_effects() {
    let backend = backend();
    let mut e = engine(vec![("a", Channels::Mono, vec![0.2; 1_000])], &backend);
    assert!(e.loaded_effects().is_empty());
    e.load(&graph(vec![mono_stem(1, "a", 1_000, 0.0)])).unwrap();
    assert!(e.loaded_effects().is_empty());
}
```

Create `crates/adapters/engine/tests/clap_lifecycle.rs` in full — latency and restarts through a
real plugin instance (review focus 5), and the process-failure pass-through of the fixture:

```rust
//! Latency, restarts and failures of a hosted plugin, with the test fixture.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use infamous_adapter_engine::{
    ClapEffectResolver, ControlEvent, CreateRequest, CreatedEffect, EffectControl, EffectResolver,
};
use infamous_domain::{EffectKind, EffectSlot, EffectState, PluginId, SlotId};
use infamous_units::SampleRate;
use support::{FIXTURE_ID, PathLocator};

fn create(state: Option<EffectState>) -> CreatedEffect {
    let resolver = ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()));
    let slot = EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(FIXTURE_ID.to_owned())),
        bypassed: false,
        params: BTreeMap::new(),
        state,
    };
    resolver
        .create(&CreateRequest {
            slot: &slot,
            rate: SampleRate(48_000),
            channels: 1,
        })
        .unwrap()
}

fn param_id(control: &mut dyn EffectControl, name: &str) -> u32 {
    control
        .params()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap()
        .id
}

/// A one-sample impulse followed by silence.
fn impulse(len: usize) -> Vec<f32> {
    let mut block = vec![0.0; len];
    block[0] = 1.0;
    block
}

#[test]
fn a_latency_change_asks_for_a_restart_and_the_new_instance_reports_it() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(None);
    let mut control = control.unwrap();
    assert_eq!(effect.latency(), 0);
    assert!(control.poll().is_empty());

    // Latency 128 of a range of 0..=4096.
    let latency = param_id(control.as_mut(), "Latency");
    control.set_param(latency, 128.0).unwrap();
    let mut block = vec![0.0_f32; 64];
    effect.process(&mut [&mut block]);
    assert!(control.poll().contains(&ControlEvent::RestartRequested));
    // The running instance keeps its old latency until it is rebuilt.
    assert_eq!(effect.latency(), 0);

    let state = EffectState::new(control.save_state().unwrap());
    let rebuilt = create(Some(state));
    assert_eq!(rebuilt.effect.latency(), 128);
    assert_eq!(rebuilt.control.unwrap().latency(), 128);
}

#[test]
fn the_reported_latency_is_the_real_delay() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(None);
    let mut control = control.unwrap();
    let latency = param_id(control.as_mut(), "Latency");
    control.set_param(latency, 100.0).unwrap();
    effect.process(&mut [&mut [0.0_f32; 16]]);
    let state = EffectState::new(control.save_state().unwrap());

    let mut delayed = create(Some(state)).effect;
    assert_eq!(delayed.latency(), 100);
    let mut out = impulse(256);
    delayed.process(&mut [&mut out]);
    let at = out.iter().position(|v| v.abs() > 0.5).unwrap();
    assert_eq!(at, 100);
}

#[test]
fn a_failing_plugin_passes_audio_through_and_reports_the_failure_once() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(None);
    let mut control = control.unwrap();
    let gain = param_id(control.as_mut(), "Gain");
    // Minimum gain (-60 dB), so that processing is clearly different from pass-through.
    control.set_param(gain, 0.0).unwrap();
    let fail = param_id(control.as_mut(), "Fail");
    control.set_param(fail, 1.0).unwrap();

    let input: Vec<f32> = (0..64).map(|n| n as f32 / 64.0).collect();
    let mut out = input.clone();
    effect.process(&mut [&mut out]);
    assert_eq!(out, input);
    let mut again = input.clone();
    effect.process(&mut [&mut again]);
    assert_eq!(again, input);
    assert_eq!(
        control.poll(),
        vec![ControlEvent::ProcessFailed { count: 2 }]
    );
    assert!(control.poll().is_empty());

    // Once the plugin works again, its gain applies (minimum gain: -60 dB).
    control.set_param(fail, 0.0).unwrap();
    let mut recovered = input.clone();
    effect.process(&mut [&mut recovered]);
    assert!(
        recovered
            .iter()
            .zip(&input)
            .all(|(a, b)| a.abs() <= b.abs())
    );
    assert!(recovered[63] < 0.01);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-domain -p infamous-adapter-engine`
Expected: FAIL to compile. `domain` reports `GraphSpec::slots` missing. The engine crate reports,
in this order of discovery: `CreateRequest`, `CreatedEffect`, `EffectResolver` and the
`channels` parameter of `EffectRegistry::create` missing; `build_collecting`,
`build_live_with_controls`, `ClapEffectResolver`, `PassThrough` and `PlaceholderControl` missing;
and — carried over from Task 16 — `NativeEngine` still not implementing the four `AudioEngine`
methods.

- [ ] **Step 3: Implement**

`crates/domain/src/graph.rs`: add the method next to `stem`/`any_solo`:

```rust
    /// Every effect slot of the graph: the input and insert slots of each stem in order, then the
    /// master chain.
    pub fn slots(&self) -> impl Iterator<Item = &EffectSlot> {
        self.stems
            .iter()
            .flat_map(|s| s.input_slots.iter().chain(s.insert_slots.iter()))
            .chain(self.master.slots.iter())
    }
```

`crates/adapters/engine/src/registry.rs`. Add `use std::sync::Arc;` and
`use crate::effect_control::EffectControl;` to the imports, then the three new items after the
`EffectBuilder` type alias, the `resolvers` field to `EffectRegistry`, and the new `create`:

```rust
/// What a resolver is asked to build.
pub struct CreateRequest<'a> {
    /// The slot, including its saved state.
    pub slot: &'a EffectSlot,
    /// Project sample rate.
    pub rate: SampleRate,
    /// Channels of the signal at this point of the chain (1 or 2). A resolver builds the effect
    /// for exactly this layout when the plugin allows it.
    pub channels: usize,
}

/// A freshly built effect and, for plugins, its main-thread control.
pub struct CreatedEffect {
    /// Runs on the audio thread.
    pub effect: Box<dyn AudioEffect>,
    /// Stays on the main thread.
    pub control: Option<Box<dyn EffectControl>>,
}

/// Builds the effects of one family of kinds (for example every `clap:` kind).
pub trait EffectResolver: Send + Sync {
    /// Builds the effect for `request`, or says why not.
    fn create(&self, request: &CreateRequest<'_>) -> Result<CreatedEffect, String>;
}
```

```rust
#[derive(Default)]
pub struct EffectRegistry {
    builders: HashMap<String, EffectBuilder>,
    resolvers: Vec<(String, Arc<dyn EffectResolver>)>,
}
```

```rust
    /// Hands every kind that starts with `prefix` (for example `clap:`) to `resolver`. Kinds with
    /// a registered builder keep using the builder.
    pub fn register_resolver(
        &mut self,
        prefix: impl Into<String>,
        resolver: Arc<dyn EffectResolver>,
    ) {
        self.resolvers.push((prefix.into(), resolver));
    }

    pub(crate) fn create(
        &self,
        slot: &EffectSlot,
        rate: SampleRate,
        channels: usize,
    ) -> Result<CreatedEffect, CompileError> {
        let failed = |message: String| CompileError::EffectFailed {
            kind: slot.kind.0.clone(),
            message,
        };
        if let Some(builder) = self.builders.get(&slot.kind.0) {
            return builder(&slot.params, rate)
                .map(|effect| CreatedEffect {
                    effect,
                    control: None,
                })
                .map_err(failed);
        }
        if let Some((_, resolver)) = self
            .resolvers
            .iter()
            .find(|(prefix, _)| slot.kind.0.starts_with(prefix.as_str()))
        {
            return resolver
                .create(&CreateRequest {
                    slot,
                    rate,
                    channels,
                })
                .map_err(failed);
        }
        Err(CompileError::UnknownEffect(slot.kind.0.clone()))
    }
```

The two existing registry tests now call `create` with the new third argument, `channels` (`1` in
both); let the compiler list the call sites and fix exactly those.

`crates/adapters/engine/src/compile.rs`: add `use crate::effect_control::ControlSink;`, then:

```rust
pub(crate) struct CompileContext<'a> {
    pub registry: &'a EffectRegistry,
    pub max_block: usize,
    pub ramp_frames: u32,
    /// Receives the main-thread controls of the plugin effects that get created.
    pub controls: ControlSink,
}
```

```rust
    ChainRuntime::build_collecting(
        &slots,
        stem.channels.count(),
        ctx.registry,
        rate,
        &ctx.controls,
    )
```

```rust
    let chain =
        ChainRuntime::build_collecting(&slots, 2, ctx.registry, spec.sample_rate, &ctx.controls)?;
```

`CompileContext` has a new field, so every literal of it — `engine.rs`, `live.rs`, `render.rs`
(`OfflineEngine::render`) and the `core.rs` tests included — gains
`controls: ControlSink::default(),`; the compiler lists them.

`crates/adapters/engine/src/chain.rs`: add `use crate::effect_control::ControlSink;` to the
imports, then replace `ChainRuntime::build` with the pair below (the old `build` stays as a
test-only wrapper so the existing chain tests are untouched):

```rust
impl ChainRuntime {
    /// Instantiates the non-bypassed slots for a signal with `in_channels` channels; the
    /// controls of plugin effects are dropped.
    #[cfg(test)]
    pub fn build(
        slots: &[&EffectSlot],
        in_channels: usize,
        registry: &EffectRegistry,
        rate: SampleRate,
    ) -> Result<Self, CompileError> {
        Self::build_collecting(slots, in_channels, registry, rate, &ControlSink::default())
    }

    /// Like [`ChainRuntime::build`], and hands the main-thread controls of plugin effects to
    /// `controls`.
    pub fn build_collecting(
        slots: &[&EffectSlot],
        in_channels: usize,
        registry: &EffectRegistry,
        rate: SampleRate,
        controls: &ControlSink,
    ) -> Result<Self, CompileError> {
        let mut channels = in_channels;
        let mut latency = 0;
        let mut stages = Vec::new();
        for slot in slots.iter().filter(|s| !s.bypassed) {
            let created = registry.create(slot, rate, channels)?;
            let first = created.effect;
            if let Some(control) = created.control {
                controls.push(slot.id, control);
            }
            let support = first.channel_support();
            latency += first.latency();
            let (copies, widen_before) = match support {
                ChannelSupport::Either => (vec![first], false),
                ChannelSupport::StereoOnly => {
                    let widen = channels == 1;
                    channels = 2;
                    (vec![first], widen)
                }
                ChannelSupport::MonoOnly if channels == 1 => (vec![first], false),
                ChannelSupport::MonoOnly => {
                    let second = registry.create(slot, rate, channels)?;
                    if let Some(control) = second.control {
                        controls.push(slot.id, control);
                    }
                    (vec![first, second.effect], false)
                }
            };
            stages.push(Stage {
                copies,
                widen_before,
                channels,
            });
        }
        Ok(Self {
            stages,
            out_channels: channels,
            latency,
            delay: Compensation::new(0),
        })
    }
```

`crates/adapters/engine/src/live.rs`: widen the `infamous_domain` import with `SlotId`, add
`use crate::effect_control::{ControlSink, SlotControls};`, then replace `build_live` with the
test-only wrapper and the collecting version (the `build_voices` input closure is the one the
current `build_live` already has; it is repeated here in full):

```rust
/// Builds a core from a graph and an opener; the controls of plugin effects are dropped.
#[cfg(test)]
pub(crate) fn build_live(
    spec: &infamous_domain::GraphSpec,
    registry: &EffectRegistry,
    opener: &Arc<dyn SourceOpener>,
    prefetcher: &Prefetcher,
    ring_frames: usize,
    messages: MessageConsumer,
    shared: Arc<Shared>,
) -> Result<LiveCore, crate::CompileError> {
    build_live_with_controls(
        spec,
        registry,
        opener,
        prefetcher,
        ring_frames,
        messages,
        shared,
    )
    .map(|(core, _controls)| core)
}

/// Like `build_live`, and also returns the main-thread controls of the plugin effects.
pub(crate) fn build_live_with_controls(
    spec: &infamous_domain::GraphSpec,
    registry: &EffectRegistry,
    opener: &Arc<dyn SourceOpener>,
    prefetcher: &Prefetcher,
    ring_frames: usize,
    messages: MessageConsumer,
    shared: Arc<Shared>,
) -> Result<(LiveCore, HashMap<SlotId, SlotControls>), crate::CompileError> {
    let ctx = CompileContext {
        registry,
        max_block: MAX_BLOCK,
        ramp_frames: 240,
        controls: ControlSink::default(),
    };
    let voices = build_voices(spec, &ctx, &mut |stem| {
        let reader = opener
            .open(&stem.source)
            .map_err(|e| crate::CompileError::Source {
                stem: stem.id,
                message: e.0,
            })?;
        if reader.info().channels != stem.channels {
            return Err(crate::CompileError::Source {
                stem: stem.id,
                message: "the source does not have the stem's channel layout".to_owned(),
            });
        }
        Ok(Box::new(open_stream(prefetcher, reader, ring_frames)))
    })?;
    let master = build_master(spec, &ctx, true)?;
    let core = RealtimeCore::new(voices, master, ctx.max_block);
    shared
        .latency
        .store(u64::from(core.latency()), Ordering::Relaxed);
    let live = LiveCore::new(core, messages, shared, 240)
        .with_mixes(spec.stems.iter().map(|s| (s.id, s.mix)).collect());
    Ok((live, ctx.controls.take()))
}
```

`crates/adapters/engine/src/engine.rs`. The imports become:

```rust
use infamous_application::{
    AudioEngine, EffectParam, EngineHealth, LoadedEffect, PortError, SourceOpener,
};
use infamous_domain::{EffectState, GraphSpec, LoopRegion, SlotId, StemId, StemMix, StemSpec};
use crate::effect_control::{ControlSink, SlotControls};
use crate::live::{
    LiveCore, Message, MessageProducer, Shared, build_live_with_controls, message_ring, record_load,
};
```

In `struct Running`, after `last_warn: Instant,` and as its **last** fields:

```rust
    // The controls come last on purpose: a plugin instance is destroyed by whichever of its two
    // halves is dropped last, and that must be a control on the main thread, so the controls are
    // dropped after the retire queue (and, because the stream is closed first, after the audio
    // callback) have released their effects.
    /// Main-thread controls of the plugin effects, by slot.
    controls: HashMap<SlotId, SlotControls>,
    /// Replaced controls, kept until the audio-side effect they belong to has been dropped.
    graveyard: Vec<SlotControls>,
```

New helper next to `running_mut`:

```rust
    fn controls_of(&mut self, slot: SlotId) -> Result<&mut SlotControls, PortError> {
        self.running_mut()?
            .controls
            .get_mut(&slot)
            .ok_or_else(|| PortError(format!("slot {} has no plugin effect", slot.0)))
    }
```

In `load`, the `build_live` call becomes (note the destructuring and the split `.map_err`):

```rust
        let (live, controls) = build_live_with_controls(
            spec,
            &self.registry,
            &self.opener,
            &self.prefetcher,
            ring,
            message_rx,
            Arc::clone(&shared),
        )
        .map_err(port)?;
        let live = live.with_retirer(Retirer::new(retire_tx));
```

and the `Running` literal gains `controls,` and `graveyard: Vec::new(),` after `last_warn,`. In
`apply_diff`, three edits: the `ctx` literal gains `controls: ControlSink::default(),`; the master
chain is built with

```rust
            let chain = ChainRuntime::build_collecting(&slots, 2, &registry, rate, &ctx.controls)
                .map_err(port)?;
```

and, just before `let running = self.running_mut()?;` and after the messages loop respectively:

```rust
        let new_controls = ctx.controls.take();
```

```rust
        // Controls of rebuilt chains replace the old ones, which wait in the graveyard until their
        // effects have been retired; controls of slots that no longer run go there as well.
        for (slot, controls) in new_controls {
            if let Some(old) = running.controls.insert(slot, controls) {
                running.graveyard.push(old);
            }
        }
        let live: std::collections::HashSet<SlotId> = spec
            .slots()
            .filter(|slot| !slot.bypassed)
            .map(|slot| slot.id)
            .collect();
        let gone: Vec<SlotId> = running
            .controls
            .keys()
            .filter(|slot| !live.contains(slot))
            .copied()
            .collect();
        for slot in gone {
            if let Some(controls) = running.controls.remove(&slot) {
                running.graveyard.push(controls);
            }
        }
```

In `poll`, right after `while running.retired.pop().is_ok() {}`:

```rust
            running.graveyard.retain(SlotControls::in_use);
```

Inside `impl<B: AudioBackend> AudioEngine for NativeEngine<B>`, after `set_loop` and before
`health`, the four methods Task 16 opened the trait for:

```rust
    fn effect_params(&mut self, slot: SlotId) -> Result<Vec<EffectParam>, PortError> {
        Ok(self.controls_of(slot)?.primary().params())
    }

    fn set_effect_param(
        &mut self,
        slot: SlotId,
        param: u32,
        value: f64,
    ) -> Result<EffectParam, PortError> {
        self.controls_of(slot)?
            .set_param(param, value)
            .map_err(port)
    }

    fn effect_state(&mut self, slot: SlotId) -> Result<EffectState, PortError> {
        self.controls_of(slot)?
            .primary()
            .save_state()
            .map(EffectState::new)
            .map_err(port)
    }

    fn loaded_effects(&mut self) -> Vec<LoadedEffect> {
        let Some(running) = self.running.as_mut() else {
            return Vec::new();
        };
        let mut loaded = Vec::new();
        for slot in running.spec.slots() {
            if let Some(controls) = running.controls.get_mut(&slot.id) {
                let control = controls.primary();
                loaded.push(LoadedEffect {
                    slot: slot.id,
                    plugin: slot.kind.plugin_id(),
                    name: control.name(),
                    latency: control.latency(),
                    available: control.available(),
                });
            }
        }
        loaded
    }
```

The engine test module adds `use crate::live::build_live;` (the wrapper is `#[cfg(test)]` now) and
its `CompileContext` literals gain `controls: ControlSink::default(),`.

`crates/adapters/engine/src/lib.rs`: the re-export block becomes:

```rust
pub use clap::{ClapEffectResolver, ClapError, ScanReport, ScannedPlugin, scan_bundle};
pub use effect_control::{ControlError, ControlEvent, EffectControl, SlotControls};
pub use engine::{EngineConfig, EngineEvent, NativeEngine};
pub use memory::MemorySourceOpener;
pub use registry::{
    CompileError, CreateRequest, CreatedEffect, EffectBuilder, EffectRegistry, EffectResolver,
};
```

`crates/adapters/engine/src/clap/factory.rs` in full — the resolver, the plugin start sequence and
the placeholder switch:

```rust
//! Creating hosted plugin effects for the engine's effect registry.

use std::ffi::CString;
use std::path::Path;
use std::sync::Arc;

use clack_extensions::latency::PluginLatency;
use clack_extensions::state::PluginState;
use clack_host::prelude::*;
use infamous_application::PluginLocator;
use infamous_domain::PluginId;

use super::control::ClapControl;
use super::effect::ClapEffect;
use super::entry::load_entry;
use super::host::{Flags, Host, HostMain, HostShared};
use super::layout;
use super::placeholder::{PassThrough, PlaceholderControl};
use super::{CHANGE_QUEUE, MAX_FRAMES};
use crate::registry::{CreateRequest, CreatedEffect, EffectResolver};

/// Resolves `clap:<plugin id>` kinds: finds the file through the catalog and starts the plugin.
pub struct ClapEffectResolver {
    locator: Arc<dyn PluginLocator>,
}

impl ClapEffectResolver {
    /// A resolver that finds plugin files through `locator`.
    pub fn new(locator: Arc<dyn PluginLocator>) -> Self {
        Self { locator }
    }
}

fn host_info() -> Result<HostInfo, String> {
    HostInfo::new(
        "infamous-audio",
        "Hai-Fai Solutions",
        "https://github.com/Hai-Fai-Solutions/infamous-audio-skills",
        env!("CARGO_PKG_VERSION"),
    )
    .map_err(|e| format!("invalid host information: {e}"))
}

/// Starts the plugin `id` from the bundle at `path` for the chain position in `request`.
fn start(path: &Path, id: &PluginId, request: &CreateRequest<'_>) -> Result<CreatedEffect, String> {
    let entry = load_entry(path).map_err(|e| e.to_string())?;
    let clap_id = CString::new(id.0.as_str()).map_err(|_| "the plugin id contains a NUL")?;
    let flags = Arc::new(Flags::default());
    let shared_flags = Arc::clone(&flags);
    let mut instance = PluginInstance::<Host>::new(
        move |_| HostShared {
            flags: shared_flags,
        },
        |shared| HostMain::new(shared),
        &entry,
        &clap_id,
        &host_info()?,
    )
    .map_err(|e| format!("cannot create the plugin: {e}"))?;

    let chosen = layout::choose(&mut instance, request.channels)?;
    if let Some(bytes) = request.slot.state.as_ref().map(|s| s.as_bytes()) {
        let state: Option<PluginState> = instance.plugin_handle().get_extension();
        if let Some(state) = state {
            state
                .load(&instance.plugin_handle(), &mut &bytes[..])
                .map_err(|e| format!("the saved plugin state could not be loaded: {e}"))?;
        }
    }
    let configuration = PluginAudioConfiguration {
        sample_rate: f64::from(request.rate.0),
        min_frames_count: 1,
        max_frames_count: MAX_FRAMES as u32,
    };
    let processor = instance
        .activate(|_, _| (), configuration)
        .map_err(|e| format!("cannot activate the plugin: {e}"))?;
    let latency = {
        let ext: Option<PluginLatency> = instance.plugin_handle().get_extension();
        ext.map_or(0, |ext| ext.get(&instance.plugin_handle()))
    };

    let name = entry
        .get_plugin_factory()
        .and_then(|factory| {
            factory
                .plugin_descriptors()
                .find(|d| d.id().is_some_and(|i| i == clap_id.as_c_str()))
                .and_then(|d| d.name().map(|n| n.to_string_lossy().into_owned()))
        })
        .unwrap_or_else(|| id.0.clone());

    let alive = Arc::new(());
    let (producer, consumer) = rtrb::RingBuffer::new(CHANGE_QUEUE);
    let effect = ClapEffect::new(
        processor,
        consumer,
        Arc::clone(&flags),
        chosen.support(request.channels),
        chosen.channels,
        latency,
        Arc::clone(&alive),
    );
    let control = ClapControl::new(
        instance,
        flags,
        producer,
        name,
        latency,
        Arc::downgrade(&alive),
    );
    Ok(CreatedEffect {
        effect: Box::new(effect),
        control: Some(Box::new(control)),
    })
}

/// A pass-through that keeps the slot's saved state, for a plugin that cannot run.
fn placeholder(id: PluginId, reason: String, request: &CreateRequest<'_>) -> CreatedEffect {
    tracing::warn!(plugin = %id.0, %reason, "plugin unavailable, the slot passes audio through");
    CreatedEffect {
        effect: Box::new(PassThrough),
        control: Some(Box::new(PlaceholderControl::new(
            id,
            reason,
            request.slot.state.clone(),
        ))),
    }
}

impl EffectResolver for ClapEffectResolver {
    fn create(&self, request: &CreateRequest<'_>) -> Result<CreatedEffect, String> {
        let id = request
            .slot
            .kind
            .plugin_id()
            .ok_or_else(|| format!("{:?} is not a plugin kind", request.slot.kind.0))?;
        let started = self
            .locator
            .locate(&id)
            .map_err(|e| e.to_string())
            .and_then(|location| start(&location.path, &id, request));
        Ok(started.unwrap_or_else(|reason| placeholder(id, reason, request)))
    }
}
```

`crates/adapters/engine/src/clap/placeholder.rs`, above the tests:

```rust
//! The stand-in for a plugin that cannot be loaded.
//!
//! A project must open even when a plugin was uninstalled, disabled or fails to start. The slot
//! then runs a pass-through and keeps the state it was given, so nothing the user set up is lost
//! and the plugin picks it up again once it is available.

use infamous_application::EffectParam;
use infamous_domain::{EffectState, PluginId};
use infamous_dsp::{AudioEffect, ChannelSupport};

use crate::effect_control::{ControlError, ControlEvent, EffectControl};

/// Passes audio through unchanged.
pub(super) struct PassThrough;

impl AudioEffect for PassThrough {
    fn channel_support(&self) -> ChannelSupport {
        ChannelSupport::Either
    }

    fn reset(&mut self) {}

    fn process(&mut self, _channels: &mut [&mut [f32]]) {}
}

/// Control of a missing plugin: no parameters, and the saved state it was created with.
pub(super) struct PlaceholderControl {
    plugin: PluginId,
    reason: String,
    state: Option<EffectState>,
}

impl PlaceholderControl {
    pub fn new(plugin: PluginId, reason: String, state: Option<EffectState>) -> Self {
        Self {
            plugin,
            reason,
            state,
        }
    }
}

impl EffectControl for PlaceholderControl {
    fn available(&self) -> bool {
        false
    }

    fn name(&self) -> String {
        format!("{} (unavailable: {})", self.plugin.0, self.reason)
    }

    fn latency(&self) -> u32 {
        0
    }

    fn params(&mut self) -> Vec<EffectParam> {
        Vec::new()
    }

    fn set_param(&mut self, _id: u32, _value: f64) -> Result<EffectParam, ControlError> {
        Err(ControlError(format!(
            "{} is unavailable: {}",
            self.plugin.0, self.reason
        )))
    }

    fn save_state(&mut self) -> Result<Vec<u8>, ControlError> {
        self.state
            .as_ref()
            .map(|state| state.as_bytes().to_vec())
            .ok_or_else(|| ControlError(format!("{} has no saved state", self.plugin.0)))
    }

    fn poll(&mut self) -> Vec<ControlEvent> {
        Vec::new()
    }
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-domain -p infamous-adapter-engine`
Expected: PASS. The support helpers build the compressor and fixture plugin crates on first use,
so `clap_engine.rs` and `clap_lifecycle.rs` run against real `.clap` libraries: all four
`clap_engine` tests and all three `clap_lifecycle` tests are green, alongside the registry, chain
and placeholder unit tests.

Run: `cargo test --workspace && mise run rs-check`
Expected: PASS — the workspace red Task 16 left behind (`NativeEngine` without the four
`AudioEngine` methods) is gone; `loaded_effects`, `effect_params`, `set_effect_param` and
`effect_state` are implemented, and the graveyard runs in `poll`.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings` followed by
`cargo fmt --all --check && cargo xtask arch-check && cargo deny check`.
Expected: clean (no dependency changed in this task; `cargo deny check` merely re-verifies).

```bash
git add crates/domain crates/adapters/engine
git commit -m "feat(engine): route clap: kinds through a resolver with a pass-through placeholder"
```
