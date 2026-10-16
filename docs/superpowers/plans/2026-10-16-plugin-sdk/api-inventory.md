# API inventory — the sub-project 1 seam as found on 2026-10-16 (Task 0)

Verified against the `feat/plugin-sdk` worktree at `ea1f0c2`. Everything below was read from the
tree; nothing is remembered. A later worker can use this to answer "what did the seam look like
before this plan touched it?" without reading git history.

## Deviations from the plan

1. **A sixth production caller of the compile path: `crates/adapters/engine/src/render.rs`.**
   `OfflineEngine::render` (line 41) constructs `CompileContext` and calls `build_voices` /
   `build_master` exactly like `core.rs`, `live.rs` and `engine.rs`, but neither Task 0's list nor
   the ripple in `task-17-engine-integration.md` mentioned it. Per Task 0 Step 2, task 17 was
   amended in two places: the `Modify:` file list and the "`CompileContext` has a new field"
   ripple sentence (was: "`engine.rs`, `live.rs` and the `core.rs` tests").
2. **The `create` rewrite lives in Task 17, not Task 16.** Task 0 said "see `create` in Task 16"
   and "all of which gain a control sink in Task 16"; `CreatedEffect`, `EffectResolver` and
   `ChainRuntime::build_collecting` are all defined in `task-17-engine-integration.md`. Task 0's
   two references were corrected to Task 17. Task 16 owns the engine effect API and the
   `EffectSlot.state` field; the application ports it was recorded as owning moved to Task 11,
   their first consumer.
3. **`.gitignore` has no `audiofx` line** (Task 0 Step 4 expected one in each of the three files).
   `rust/audiofx/target` is covered by the `rust/*/target/` glob instead. Nothing about audiofx
   was removed, so Task 5's keep/delete decision has not been partly taken; Task 5 was not read.
4. **`rust/audiofx/src` has one file more than recorded:** `wasm_bridge.rs` sits beside the six
   expected files. Nothing is missing; CI still runs `cargo test --manifest-path
   rust/audiofx/Cargo.toml` from both `.github/workflows/ci.yml` (line 65) and `mise.toml` (line 18).

No recorded signature differed from the code. Everything in the sections below matches the plan
verbatim.

## The effect seam — `crates/dsp/src/effect.rs`

Matches plan (lines 4–29):

```rust
pub enum ChannelSupport { Either, MonoOnly, StereoOnly }

pub trait AudioEffect: Send {
    fn channel_support(&self) -> ChannelSupport;
    fn latency(&self) -> u32 { 0 }
    fn reset(&mut self);
    fn process(&mut self, channels: &mut [&mut [f32]]);
}
```

## The registry — `crates/adapters/engine/src/registry.rs`

Matches plan (lines 10–14, 44–101):

```rust
pub type EffectBuilder = Box<
    dyn Fn(&BTreeMap<String, f32>, SampleRate) -> Result<Box<dyn AudioEffect>, String>
        + Send + Sync,
>;

#[derive(Default)]
pub struct EffectRegistry { builders: HashMap<String, EffectBuilder> }

impl EffectRegistry {
    pub fn new() -> Self;                    // Self::default()
    pub fn with_builtin() -> Self;           // "gain" (db), "lowpass" (hz, q)
    pub fn register(&mut self, kind: impl Into<String>, builder: EffectBuilder);
    pub(crate) fn create(&self, slot: &EffectSlot, rate: SampleRate)
        -> Result<Box<dyn AudioEffect>, CompileError>;
}
```

`create` is `pub(crate)` and returns a bare effect. `CompileError` (`UnknownEffect`,
`EffectFailed { kind, message }`, `Source`, `Invalid`) also lives here. Task 17 changes `create`
in a breaking way; every caller is enumerated below.

## The slot — `crates/domain/src/stem.rs` (lines 60–69)

Matches plan. Four fields, **no `state`**:

```rust
pub struct EffectSlot {
    pub id: SlotId,
    pub kind: EffectKind,                       // EffectKind(pub String)
    pub bypassed: bool,
    pub params: BTreeMap<String, f32>,
}
```

`grep -rn 'EffectSlot {' --include='*.rs' crates apps | wc -l` → **26** (the 25 constructor
literals Task 15 must update, plus the struct-definition line itself). After Task 15 that count
must be 25 literals, all carrying `state`.

## The compile path — callers of `create` / builders of `CompileContext`

Production sites, all confirmed by grep and read:

| File | Site |
|---|---|
| `chain.rs:67,78` | `ChainRuntime::build(slots: &[&EffectSlot], in_channels, registry, rate)` — the only direct `registry.create` calls |
| `compile.rs` | `CompileContext<'a> { registry, max_block, ramp_frames }` (line 16); `stem_chain` → `build` (line 33); `build_master` → `build` (line 78) |
| `core.rs:133,171` | two `CompileContext` literals in `RealtimeCore` |
| `live.rs:543` | `build_live(spec, registry, opener, prefetcher, ring_frames, messages, shared) -> Result<LiveCore, CompileError>` |
| `engine.rs:215,302,430` | `build_live`, a `CompileContext` literal, and `ChainRuntime::build` for `Message::ReplaceMaster` |
| `render.rs:41` | **not in the plan's list** — `OfflineEngine::render` builds `CompileContext`, `build_voices`, `build_master` (deviation 1) |

Test-only sites, which the compiler enumerates when the signatures change: `chain.rs` tests,
`core.rs` tests, `engine.rs` tests, `live.rs` tests, `live_changes_tests.rs`, `registry.rs` tests,
`testing.rs`, `voice.rs` tests. No seventh production caller exists.

## Engine surface — `crates/adapters/engine/src/engine.rs`

Matches plan. `NativeEngine` with `pub fn poll(&mut self) -> Vec<EngineEvent>` (line 453),
`EngineHealth`, and (lines 57–75):

```rust
pub enum EngineEvent {
    DeviceLost,
    DeviceRecovered { sample_rate: u32, resampling: bool },
    RecoveryFailed(String),
    UnderrunsIncreased(u64),
    SourceReadErrors(u64),
    XrunsIncreased(u64),
}
```

## Application ports — `crates/application/src/`

Matches plan. `engine_ports.rs` holds `EngineHealth` (line 11), `AudioEngine` (33), `RenderSink`
(54), `RenderRequest` (61), `OfflineRenderer` (73). `PortError` is defined in `ports.rs`, appears
in every signature here, and is re-exported at the crate root. `fakes.rs` exists and holds the
test doubles Task 16 extends.

## Architecture rules — `xtask/src/arch.rs`

Matches plan. `Layer::{Units, Domain, Dsp, Mir, Application, Adapter, UiKit, App, Plugin, Tool}`
(lines 12–32), `Layer::of` (line 37), `may_depend_on` (line 55). `Plugin` already exists for
`plugins/*`; Task 1 adds `PluginSdk`.

## The algorithm of record — `rust/audiofx/`

`src/` holds `analysis.rs compressor.rs history.rs lib.rs py_bridge.rs types.rs wasm_bridge.rs` —
the six files the plan recorded plus `wasm_bridge.rs` (deviation 4). CI lines intact:
`.github/workflows/ci.yml:65`, `mise.toml:18`; `.gitignore` covers the artifacts by glob
(deviation 3). Task 5's decision is untouched.

## Tooling

All present and as recorded: `.pre-commit-config.yaml` (commitizen), `.cz.toml`, `mise.toml`
(`rs-check` task at line 12), `deny.toml`, `.github/workflows/ci.yml`.
