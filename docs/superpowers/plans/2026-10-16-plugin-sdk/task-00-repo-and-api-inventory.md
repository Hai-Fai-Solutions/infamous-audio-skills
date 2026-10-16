# Task 0 — Scan the repo and record the sub-project 1 APIs this plan relies on

> This is Task 0 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

Sub-project 1 left the engine with an `AudioEffect` seam and a registry keyed by `EffectKind`.
This plan builds plugins on top of that seam, so Task 0 exists to make sure the plan is written
against the code that actually exists, not against code someone remembered. Every signature below
was read from `design/rust-rewrite` before this plan was written. **Verify them.** If one has
drifted, fix the task file that depends on it rather than inventing a matching API.

This task produces no Rust code.

**Files:**
- Create: `docs/superpowers/plans/2026-10-16-plugin-sdk/api-inventory.md`
- Modify: whichever `task-*.md` file disagrees with reality (if any)

**Interfaces:**
- Consumes: nothing (this is the inventory task).
- Produces: `api-inventory.md`, a record of the seam as found.

### Expected inventory

Everything here is verified against the repository. The worker's job is to confirm it still holds.

**The effect seam** — `crates/dsp/src/effect.rs`:

```rust
pub enum ChannelSupport { Either, MonoOnly, StereoOnly }

pub trait AudioEffect: Send {
    fn channel_support(&self) -> ChannelSupport;
    fn latency(&self) -> u32 { 0 }
    fn reset(&mut self);
    fn process(&mut self, channels: &mut [&mut [f32]]);
}
```

A hosted plugin implements exactly this. `latency()` is already folded into the chain's PDC, so a
plugin with lookahead needs no new engine plumbing.

**The registry** — `crates/adapters/engine/src/registry.rs`, as it stands today:

```rust
pub type EffectBuilder = Box<
    dyn Fn(&BTreeMap<String, f32>, SampleRate) -> Result<Box<dyn AudioEffect>, String>
        + Send + Sync,
>;

pub struct EffectRegistry { builders: HashMap<String, EffectBuilder> }

impl EffectRegistry {
    pub fn new() -> Self;
    pub fn with_builtin() -> Self;          // "gain", "lowpass", …
    pub fn register(&mut self, kind: impl Into<String>, builder: EffectBuilder);
    pub(crate) fn create(&self, slot: &EffectSlot, rate: SampleRate)
        -> Result<Box<dyn AudioEffect>, CompileError>;
}
```

`create` is `pub(crate)` and returns a bare effect. **This plan changes it**: it gains a
`channels: usize` argument and returns a `CreatedEffect` carrying an optional main-thread control
(see `create` in Task 17 — Task 0 correction: the rewrite lives in task 17, not task 16). That is
a breaking change to every caller and is the single widest edit in the plan.

**The slot** — `crates/domain/src/stem.rs`:

```rust
pub struct EffectSlot {
    pub id: SlotId,
    pub kind: EffectKind,                       // EffectKind(pub String)
    pub bypassed: bool,
    pub params: BTreeMap<String, f32>,
}
```

There is **no `state` field**. A plugin's saved state has to live somewhere the project file can
carry, so Task 15 adds `pub state: Option<EffectState>` and every `EffectSlot { … }` literal in
the workspace must be updated. Expect the compiler to enumerate them; do not grep for them by
hand.

**The graph compile path** — the callers of `create`, all of which gain a control sink in Task 17
(Task 0 correction: it is task 17 that rewrites `create`, not task 16):

- `crates/adapters/engine/src/chain.rs` — `ChainRuntime::build(&slots, channels, &registry, rate)`
- `crates/adapters/engine/src/compile.rs` — `CompileContext { registry, max_block, ramp_frames }`,
  `stem_chain`, `build_voices` (applies `chain.set_pdc(longest - chain.latency())`),
  `build_master`
- `crates/adapters/engine/src/core.rs` — `MasterRuntime`, `RealtimeCore::latency`
- `crates/adapters/engine/src/live.rs` —
  `build_live(spec, registry, opener, prefetcher, ring_frames, messages, shared) -> Result<LiveCore, CompileError>`
- `crates/adapters/engine/src/engine.rs` — `NativeEngine`, `EngineEvent`, `EngineHealth`,
  `pub fn poll(&mut self) -> Vec<EngineEvent>`
- `crates/adapters/engine/src/render.rs` — `OfflineEngine::render` builds a `CompileContext`
  (found by Task 0; missing from the original list, see `api-inventory.md` deviation 1)

**`EngineEvent`** as it stands:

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

Task 18 adds the plugin variants that `ControlEvent` currently has no route into.

**Application ports** — `crates/application/src/engine_ports.rs` exposes `AudioEngine`,
`EngineHealth`, `PortError` and `OfflineRenderer`; `crates/application/src/fakes.rs` holds the
test doubles that Task 15 extends with a catalog fake.

**Architecture rules** — `xtask/src/arch.rs` defines `Layer::{Units, Domain, Dsp, Mir,
Application, Adapter, UiKit, App, Plugin, Tool}` with `Layer::of` and `may_depend_on`. `Plugin`
already exists for `plugins/*`; Task 1 adds `PluginSdk` and rewrites the `Plugin` arm of
`may_depend_on`.

**The algorithm of record** — `rust/audiofx/src/compressor.rs` still exists in the repo and is
still tested by a `cargo test --manifest-path rust/audiofx/Cargo.toml` line in both
`.github/workflows/ci.yml` and `mise.toml`. Task 2 ports its behaviour into `crates/dsp`;
Task 5 decides whether the original is deleted or kept, and must leave CI consistent either way.

**Tooling** — `.pre-commit-config.yaml` (commitizen, never `--no-verify`), `.cz.toml`, `mise.toml`
(`rs-check`), `deny.toml`, `.github/workflows/ci.yml`.

### Steps

- [x] **Step 1: Confirm the seam.**

  Read `crates/dsp/src/effect.rs` and `crates/adapters/engine/src/registry.rs` in full. Run:

  ```bash
  sed -n '1,40p' crates/dsp/src/effect.rs
  sed -n '1,45p' crates/adapters/engine/src/registry.rs
  ```

  Expected: the `AudioEffect` trait and `EffectBuilder` exactly as recorded above.

- [x] **Step 2: Confirm the compile path.**

  ```bash
  grep -rn 'registry.create\|\.create(&slot\|ChainRuntime::build\|build_live\|CompileContext' \
    crates/adapters/engine/src
  ```

  Expected: the five callers listed above, and no others. If a sixth appears, the ripple list in
  Task 17 is incomplete — add it there. (Task 0 found one: `render.rs`. Task 0 correction: the
  ripple list lives in `task-17-engine-integration.md`, not task 16.)

- [x] **Step 3: Confirm the slot has no `state` field.**

  ```bash
  grep -n 'pub struct EffectSlot' -A10 crates/domain/src/stem.rs
  grep -rn 'EffectSlot {' --include='*.rs' crates apps | wc -l
  ```

  Expected: four fields, no `state`; the second count is the number of literal constructors that
  Task 15 will have to update. Record that number — after Task 15 it must be zero missing the
  field.

- [x] **Step 4: Confirm `rust/audiofx` is still live.**

  ```bash
  ls rust/audiofx/src
  grep -n 'audiofx' .github/workflows/ci.yml mise.toml .gitignore
  ```

  Expected: `analysis.rs compressor.rs history.rs lib.rs py_bridge.rs types.rs`, and an
  `audiofx` line in each of the three files. If any is already gone, Task 5's decision has partly
  been taken: read Task 5 before proceeding and record what you found.

- [x] **Step 5: Write the inventory.**

  Create `docs/superpowers/plans/2026-10-16-plugin-sdk/api-inventory.md` containing, for each
  item above: the path, the signature or shape as found, and `matches plan` or the difference.
  Keep it under 150 lines. It exists so a later worker can answer "what did the seam look like
  before this plan touched it?" without reading git history.

- [x] **Step 6: Reconcile.**

  If anything differed, amend the task file that depends on it and note the change at the top of
  `api-inventory.md` under `## Deviations from the plan`. Do not silently "fix" a task file by
  inventing an API that the code does not provide; if the gap is real, report it as blocked
  instead.

- [x] **Step 7: Commit.**

  Expected: no Rust files changed, `mise run rs-check` still green (it is unchanged by this task,
  but run it anyway — a green baseline is what makes the next task's red step meaningful).

  ```bash
  git add docs/superpowers/plans/2026-10-16-plugin-sdk/api-inventory.md
  git commit -m "docs(plan): record the sub-project 1 APIs the plugin SDK plan relies on"
  ```
