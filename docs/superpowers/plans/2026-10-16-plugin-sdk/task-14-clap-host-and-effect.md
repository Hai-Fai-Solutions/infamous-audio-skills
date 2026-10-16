# Task 14 — CLAP host handlers, port layout, the audio-thread effect

> This is Task 14 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 14: CLAP host handlers, port layout, the audio-thread effect

**Files:**
- Create: `crates/adapters/engine/src/clap/host.rs`, `crates/adapters/engine/src/clap/layout.rs`,
  `crates/adapters/engine/src/clap/effect.rs`, `crates/adapters/engine/tests/clap_realtime.rs`,
  `crates/adapters/engine/tests/clap_effect.rs`,
  `crates/adapters/engine/tests/support/mod.rs` (extend — Step 3),
  `crates/adapters/engine/tests/fixtures/` (directory only; no file of this task lands in it —
  see the note below)
- Modify: `crates/adapters/engine/src/clap/mod.rs`

**Interfaces:**
- Consumes: `clack-host` / `clack-extensions` (pinned in Task 9); `entry::load_entry` and the
  `clap/mod.rs` skeleton from Task 9; `infamous_dsp::{AudioEffect, ChannelSupport}`;
  `EffectSlot.state` (Task 16); `EffectKind::clap`, `PluginId` (Task 11); `EffectParam` (Task 16,
  carried over from Task 13); `support::{PathLocator, COMPRESSOR_ID, FIXTURE_ID}` (Step 3 below
  adds them to `tests/support/mod.rs`); the compressor and fixture plugin libraries (Tasks 7 and
  8); `ClapEffectResolver`, `CreateRequest`, `CreatedEffect`, `EffectResolver` (Task 17) — the
  integration tests create effects through the resolver, so they stay red until then.
- Produces (`clap` module of `infamous-adapter-engine`):
  - `host::Flags { restart: AtomicBool, callback: AtomicBool, state_dirty: AtomicBool,
    failures: AtomicU64 }`; `HostShared` (`SharedHandler`, `HostParamsImplShared`),
    `HostMain::new(&HostShared)` (`MainThreadHandler`, `HostLatencyImpl`, `HostStateImpl`,
    `HostParamsImplMainThread`), `Host` (`HostHandlers`, registering `HostLatency`, `HostParams`,
    `HostState`).
  - `layout::Layout { channels: usize }`, `Layout::support(wanted: usize) -> ChannelSupport`,
    `layout::choose(&mut PluginInstance<Host>, wanted: usize) -> Result<Layout, String>`.
  - `effect::ClapEffect::new(processor: StoppedPluginAudioProcessor<Host>, changes:
    Consumer<ParamChange>, flags: Arc<Flags>, support: ChannelSupport, channels: usize,
    latency: u32, alive: Arc<()>)` and `impl AudioEffect for ClapEffect`.
  - In `clap/mod.rs`: `mod effect; mod host; mod layout;`, `MAX_FRAMES = 4_096`,
    `MAX_CHANNELS = 2`, `CHANGE_QUEUE = 256`, `EVENT_CAPACITY = 256` and
    `struct ParamChange { id: u32, value: f64 }`. (`mod control;` follows in Task 15, the
    `factory`/`placeholder` modules and the `ClapEffectResolver` re-export in Task 17.)

**The host handlers are pure flag-writers.** `HostShared::request_restart` stores `restart`,
`request_callback` stores `callback`, `request_process` is a no-op because the engine calls
`process` every block anyway. On the main half, `HostLatencyImpl::changed` also sets `restart` —
a new latency only applies after a restart, which is what rebuilding the effect does (Task 17;
review focus 5) — `HostStateImpl::mark_dirty` sets `state_dirty`, and `HostParamsImplMainThread`
`rescan`/`clear` are no-ops because the parameter list is re-read whenever it is asked for.
`Flags.failures` counts `process` failures; the audio half increments it, Task 15's
`ClapControl::poll` reads it.

**`MAX_FRAMES` is 4096** (the engine's maximum block) and **`MAX_CHANNELS` is 2** — plugins are
activated for exactly that range, so `ClapEffect` can preallocate its input copy at that size.
`CHANGE_QUEUE` (256 parameter changes) and `EVENT_CAPACITY` (256 events per block) are the queue
sizes `shared-constraints.md` fixes. `layout::choose` selects an audio-port configuration with
`wanted` channels (or the first usable one), rejects sidechain and multi-port plugins, and
`Layout::support` tells the chain how to run the effect: a stereo instance on a mono signal is
`StereoOnly`, a mono instance on a stereo signal is `MonoOnly` (two copies, hence two controls).

**`ClapEffect` never allocates.** Everything `process` touches is built in `new()`: the copy of
the input (CLAP wants separate input and output buffers, and the copy is what makes the failure
path a pass-through), both `AudioPorts` descriptors and both `EventBuffer`s. `run` only clears
buffers, drains the `rtrb` consumer into preallocated `ParamValueEvent`s (capped at
`EVENT_CAPACITY`) and hands the block to the plugin; on error `process` restores the input copy
into the output and increments `flags.failures`, and non-empty out-events store `state_dirty`.
Review focus 3 lands in `tests/clap_realtime.rs` below: `assert_no_alloc` wraps real `process`
calls, including the full-queue path, under a global `AllocDisabler` that is wired only under
`debug_assertions`.

**Step 3 extends `tests/support/mod.rs` with the surface Tasks 14, 15 and 17 all consume.**
`PathLocator` is a test double implementing `infamous_application::PluginLocator`: it maps the
two CLAP ids the workspace plugins declare — `COMPRESSOR_ID` is
`com.hai-fai.infamous.compressor` (`CLAP_ID` of `plugins/compressor/src/plugin.rs`, built by
`clap_id!` and pinned by that crate's own test) and `FIXTURE_ID` is
`com.hai-fai.infamous.test-fixture` (`CLAP_ID` of `plugins/test-fixture/src/lib.rs`) — to the
built cdylibs through the file's existing `compressor()`/`fixture()` helpers, so the host tests
load the REAL plugins without going through the filesystem catalog. An unknown id is
`Err(LocateError::NotInstalled(id))`, never a panic:
`a_plugin_that_is_not_installed_becomes_a_pass_through_that_keeps_its_state` depends on the
resolver turning that error into the pass-through. The reported `version` is
`env!("CARGO_PKG_VERSION")`: every workspace crate inherits `version = "0.11.0"` from
`[workspace.package]`, so the engine test binary's compile-time version is also the version of
the freshly built plugin (the compressor's own `the_plugin_reports_the_workspace_version` pins
the same equality).

**The File Structure table's `tests/fixtures/` row resolves as a directory only.** Nothing this
task writes lands there — no test of Task 14 reads a fixture, and none of its steps produces a
binary. The saved-state fixture the table means, `tests/fixtures/compressor-state-0.11.0.bin`,
is created and committed by Task 15, whose **Files:** list names it and whose ignored
`regenerate_the_reference_state` test writes it. This task names the directory only; it
arrives with Task 15's fixture.

- [x] **Step 1: Write the failing tests**

Create `crates/adapters/engine/tests/clap_realtime.rs` and
`crates/adapters/engine/tests/clap_effect.rs` in full (below), and
`crates/adapters/engine/src/clap/layout.rs` with only its `#[cfg(test)]` module; add
`mod layout;` to `clap/mod.rs` for now. Both test files' `use support::{…}` imports stay
unresolved until Step 3 adds the three items.

```rust
//! The audio thread's work on a hosted plugin must not allocate.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use assert_no_alloc::assert_no_alloc;
use infamous_adapter_engine::{ClapEffectResolver, CreateRequest, CreatedEffect, EffectResolver};
use infamous_domain::{EffectKind, EffectSlot, PluginId, SlotId};
use infamous_units::SampleRate;
use support::{COMPRESSOR_ID, FIXTURE_ID, PathLocator};

/// `assert_no_alloc` aborts when code inside its guard allocates; elsewhere this behaves like the
/// system allocator. Debug builds only: the guard is a no-op in release.
#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

fn create(plugin: &str, channels: usize) -> CreatedEffect {
    let resolver = ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()));
    let slot = EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(plugin.to_owned())),
        bypassed: false,
        params: BTreeMap::new(),
        state: None,
    };
    resolver
        .create(&CreateRequest {
            slot: &slot,
            rate: SampleRate(48_000),
            channels,
        })
        .unwrap()
}

#[test]
fn processing_with_parameter_changes_never_allocates() {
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
    let (mut left, mut right) = (vec![0.5_f32; 256], vec![-0.5_f32; 256]);
    // The first block starts the plugin (activation work belongs outside the guard).
    effect.process(&mut [&mut left, &mut right]);
    for round in 0..200 {
        control.set_param(wet, f64::from(round % 2)).unwrap();
        assert_no_alloc(|| {
            effect.process(&mut [&mut left, &mut right]);
        });
    }
}

#[test]
fn a_failing_plugin_does_not_allocate_either() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(FIXTURE_ID, 1);
    let mut control = control.unwrap();
    let fail = control
        .params()
        .into_iter()
        .find(|p| p.name == "Fail")
        .unwrap()
        .id;
    control.set_param(fail, 1.0).unwrap();
    let mut block = vec![0.25_f32; 128];
    effect.process(&mut [&mut block]);
    assert_no_alloc(|| {
        for _ in 0..100 {
            effect.process(&mut [&mut block]);
        }
    });
}
```

`tests/clap_effect.rs`, in full — the three compressor tests exercise `ClapEffect` through the
resolver (review focus: the hosted plugin equals the built-in DSP); the remaining three go through
the resolver and the control as well, and are carried with the file so that nothing in
`clap_effect.rs` is dropped:

```rust
//! A real CLAP plugin running as an engine effect.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use infamous_adapter_engine::{ClapEffectResolver, CreateRequest, EffectResolver};
use infamous_domain::{EffectKind, EffectSlot, PluginId, SlotId};
use infamous_dsp::{ChannelSupport, Compressor, CompressorSettings};
use infamous_units::SampleRate;
use support::{COMPRESSOR_ID, PathLocator};

const RATE: SampleRate = SampleRate(48_000);

fn resolver() -> ClapEffectResolver {
    ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()))
}

fn slot(plugin: &str) -> EffectSlot {
    EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(plugin.to_owned())),
        bypassed: false,
        params: BTreeMap::new(),
        state: None,
    }
}

fn request(slot: &EffectSlot, channels: usize) -> CreateRequest<'_> {
    CreateRequest {
        slot,
        rate: RATE,
        channels,
    }
}

fn signal(len: usize, seed: u32) -> Vec<f32> {
    let mut state = seed;
    (0..len)
        .map(|n| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = ((state >> 8) as f32 / 8_388_608.0 - 1.0) * 0.1;
            let tone = (n as f32 * 0.05).sin() * if (n / 4_000) % 2 == 0 { 0.8 } else { 0.05 };
            tone + noise
        })
        .collect()
}

/// The plugin's defaults: the DSP defaults, fully wet.
fn default_settings() -> CompressorSettings {
    CompressorSettings {
        wet_pct: 100.0,
        ..CompressorSettings::default()
    }
}

#[test]
fn the_hosted_compressor_matches_the_dsp_compressor_in_stereo() {
    let slot = slot(COMPRESSOR_ID);
    let mut hosted = resolver().create(&request(&slot, 2)).unwrap().effect;
    assert_eq!(hosted.channel_support(), ChannelSupport::Either);
    assert_eq!(hosted.latency(), 0);

    let (left, right) = (signal(12_000, 2), signal(12_000, 3));
    let (mut want_l, mut want_r) = (left.clone(), right.clone());
    Compressor::new(RATE, default_settings()).process_stereo(&mut want_l, &mut want_r);
    let (mut got_l, mut got_r) = (left, right);
    for (l, r) in got_l.chunks_mut(100).zip(got_r.chunks_mut(100)) {
        hosted.process(&mut [l, r]);
    }
    for (a, b) in got_l.iter().zip(&want_l).chain(got_r.iter().zip(&want_r)) {
        assert!((a - b).abs() < 1e-6);
    }
    assert!(
        want_l
            .iter()
            .zip(&signal(12_000, 2))
            .any(|(a, b)| (a - b).abs() > 0.05)
    );
}

#[test]
fn the_hosted_compressor_matches_the_dsp_compressor_in_mono() {
    let slot = slot(COMPRESSOR_ID);
    let mut hosted = resolver().create(&request(&slot, 1)).unwrap().effect;
    // A mono chain gets a mono instance: nothing is widened.
    assert_eq!(hosted.channel_support(), ChannelSupport::Either);

    let input = signal(24_000, 1);
    let mut expected = input.clone();
    Compressor::new(RATE, default_settings()).process_mono(&mut expected);
    let mut actual = input;
    for block in actual.chunks_mut(256) {
        hosted.process(&mut [block]);
    }
    let worst = actual
        .iter()
        .zip(&expected)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-6, "worst difference {worst}");
}

#[test]
fn the_block_size_does_not_change_the_result() {
    let slot = slot(COMPRESSOR_ID);
    let input = (signal(8_192, 4), signal(8_192, 5));
    let render = |block: usize| {
        let mut effect = resolver().create(&request(&slot, 2)).unwrap().effect;
        let (mut l, mut r) = input.clone();
        for (l, r) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
            effect.process(&mut [l, r]);
        }
        (l, r)
    };
    assert_eq!(render(64), render(4_096));
}

#[test]
fn a_plugin_that_is_not_installed_becomes_a_pass_through_that_keeps_its_state() {
    let mut slot = slot("com.example.missing");
    slot.state = Some(infamous_domain::EffectState::new(vec![7, 7, 7]));
    let created = resolver().create(&request(&slot, 2)).unwrap();
    let mut effect = created.effect;
    let mut control = created.control.unwrap();
    assert!(!control.available());
    assert!(control.name().contains("com.example.missing"));
    assert_eq!(control.save_state().unwrap(), vec![7, 7, 7]);

    let (mut l, mut r) = (vec![0.5_f32; 32], vec![-0.5_f32; 32]);
    effect.process(&mut [&mut l, &mut r]);
    assert!(l.iter().all(|v| *v == 0.5) && r.iter().all(|v| *v == -0.5));
}

#[test]
fn a_kind_that_is_not_a_plugin_is_an_error() {
    let mut slot = slot(COMPRESSOR_ID);
    slot.kind = EffectKind("gain".into());
    assert!(resolver().create(&request(&slot, 2)).is_err());
}

#[test]
fn the_control_reports_the_plugin_name_and_latency() {
    let slot = slot(COMPRESSOR_ID);
    let created = resolver().create(&request(&slot, 2)).unwrap();
    let mut control = created.control.unwrap();
    assert!(control.available());
    assert_eq!(control.name(), "Infamous Compressor");
    assert_eq!(control.latency(), 0);
    assert!(control.poll().is_empty());
}
```

`tests/clap_realtime.rs`'s first test calls `control.set_param`, which Task 15 implements, and all
of them call the resolver, which Task 17 builds — that is expected, see Step 5.

- [x] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile, with exactly these errors and no others. `clap_effect.rs` and
`clap_realtime.rs` report `COMPRESSOR_ID`, `FIXTURE_ID` and `PathLocator` not found in `support`
(Step 3 adds them), and `ClapEffectResolver`, `CreateRequest`, `CreatedEffect` and
`EffectResolver` not found in `infamous_adapter_engine` (Task 17); both files also set
`EffectSlot.state`, a field `EffectSlot` gains only in Task 16, so `state` is reported as an
unknown field. `layout.rs` reports `Layout`, `ChannelSupport` and `usable` not found (the
Step-1 file carries only the test module, so `use super::*` imports none of the items the tests
name; Step 4 fills the file). Carried over from Task 13, the `EffectParam` import in
`src/effect_control.rs` is still unresolved — the type arrives with Task 16. `EffectKind::clap`,
`PluginId` and `EffectState` do **not** error: Task 11 delivered all three.

- [x] **Step 3: Extend the shared test support**

Append this to `crates/adapters/engine/tests/support/mod.rs`, after the `fixture()` helper. The
locator sits above the two id constants so that `FIXTURE_ID` stays the file's last item — Task
17 appends its engine helpers "after the `FIXTURE_ID` constant" (item order inside a module has
no meaning in Rust):

```rust
use infamous_application::{LocateError, PluginLocation, PluginLocator};
use infamous_domain::PluginId;

/// Resolves a plugin id straight to the built cdylib of the corresponding workspace plugin, so
/// the host tests load the real plugins without going through the filesystem catalog.
pub struct PathLocator;

impl PathLocator {
    /// A locator that knows the compressor and the test fixture.
    pub fn with_test_plugins() -> Self {
        Self
    }
}

impl PluginLocator for PathLocator {
    fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
        let path = match id.0.as_str() {
            COMPRESSOR_ID => compressor(),
            FIXTURE_ID => fixture(),
            _ => return Err(LocateError::NotInstalled(id.clone())),
        };
        Ok(PluginLocation {
            path,
            // Every workspace crate takes its version from `[workspace.package]`, so this
            // compile-time version is also the version of the freshly built plugin.
            version: env!("CARGO_PKG_VERSION").to_owned(),
        })
    }
}

/// CLAP id of the compressor plugin (`plugins/compressor`).
pub const COMPRESSOR_ID: &str = "com.hai-fai.infamous.compressor";

/// CLAP id of the test fixture plugin (`plugins/test-fixture`).
pub const FIXTURE_ID: &str = "com.hai-fai.infamous.test-fixture";
```

The three answers the later tasks consume are fixed here: an unknown id returns
`LocateError::NotInstalled`, the path comes from the same `compressor()`/`fixture()` →
`plugin_library` mechanism Task 9's helpers already use (one build path, cached once per test
binary), and `version` is the shared workspace version. `crates/adapters/engine/tests/fixtures/`
stays empty in this task (see the note above).

Run: `cargo test -p infamous-adapter-engine`
Expected: still FAIL to compile, but the three `support` errors from Step 2 are gone; every
other error is unchanged.

- [x] **Step 4: Implement**

`clap/mod.rs`: keep Task 9's re-exports and insert the three new module declarations so the
whole `mod` list stays alphabetical (`cargo fmt` reorders module declarations and then checks
them): `mod effect;` before `mod entry;`, `mod host;` and `mod layout;` after it:

```rust
mod effect;
mod entry;
mod host;
mod layout;
```

```rust
/// Largest block a plugin is activated for (the engine's maximum block).
pub(crate) const MAX_FRAMES: usize = 4_096;
/// Channels per main port the host supports.
pub(crate) const MAX_CHANNELS: usize = 2;
/// Parameter changes that can wait for the next block.
pub(crate) const CHANGE_QUEUE: usize = 256;
/// Most events handed to a plugin per block.
pub(crate) const EVENT_CAPACITY: usize = 256;

/// A parameter change travelling from the control to the audio thread.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ParamChange {
    /// CLAP parameter id.
    pub id: u32,
    /// New value in the plugin's units.
    pub value: f64,
}
```

`clap/host.rs`, in full:

```rust
//! The host side of the CLAP callbacks: what a plugin may ask of us while it runs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};

use clack_extensions::latency::{HostLatency, HostLatencyImpl};
use clack_extensions::params::{
    HostParams, HostParamsImplMainThread, HostParamsImplShared, ParamClearFlags, ParamRescanFlags,
};
use clack_extensions::state::{HostState, HostStateImpl};
use clack_host::prelude::*;
use std::sync::atomic::Ordering;

/// Facts shared by the callbacks, the control (main thread) and the effect (audio thread).
#[derive(Default)]
pub(super) struct Flags {
    /// The plugin asked to be restarted (new latency, new ports, ...).
    pub restart: AtomicBool,
    /// The plugin asked for `on_main_thread` to be called.
    pub callback: AtomicBool,
    /// The plugin's state changed on its own.
    pub state_dirty: AtomicBool,
    /// Number of `process` calls that failed so far.
    pub failures: AtomicU64,
}

/// Thread-safe part of the host handlers.
pub(super) struct HostShared {
    pub flags: Arc<Flags>,
}

impl<'a> SharedHandler<'a> for HostShared {
    fn request_restart(&self) {
        self.flags.restart.store(true, Ordering::Release);
    }

    fn request_process(&self) {
        // The engine calls `process` every block, whether or not the plugin asked for it.
    }

    fn request_callback(&self) {
        self.flags.callback.store(true, Ordering::Release);
    }
}

impl HostParamsImplShared for HostShared {
    fn request_flush(&self) {
        // Parameter events are delivered with every `process` call.
    }
}

/// Main-thread part of the host handlers.
pub(super) struct HostMain<'a> {
    shared: &'a HostShared,
}

impl<'a> HostMain<'a> {
    pub fn new(shared: &'a HostShared) -> Self {
        Self { shared }
    }
}

impl<'a> MainThreadHandler<'a> for HostMain<'a> {}

impl HostLatencyImpl for HostMain<'_> {
    fn changed(&self) {
        // A new latency only applies after a restart, which is what rebuilding the effect does.
        self.shared.flags.restart.store(true, Ordering::Release);
    }
}

impl HostStateImpl for HostMain<'_> {
    fn mark_dirty(&self) {
        self.shared.flags.state_dirty.store(true, Ordering::Release);
    }
}

impl HostParamsImplMainThread for HostMain<'_> {
    fn rescan(&self, _flags: ParamRescanFlags) {
        // The parameter list is read again whenever it is asked for.
    }

    fn clear(&self, _param_id: ClapId, _flags: ParamClearFlags) {}
}

/// The handler set of every plugin instance of this host.
pub(super) struct Host;

impl HostHandlers for Host {
    type Shared<'a> = HostShared;
    type MainThread<'a> = HostMain<'a>;
    type AudioProcessor<'a> = ();

    fn declare_extensions(builder: &mut HostExtensions<Self>, _shared: &Self::Shared<'_>) {
        builder
            .register::<HostLatency>()
            .register::<HostParams>()
            .register::<HostState>();
    }
}
```

`clap/layout.rs`, in full (the tests from Step 1 sit at the bottom):

```rust
//! Choosing the audio port layout of a plugin instance before it is activated.

use clack_extensions::audio_ports::{AudioPortInfoBuffer, PluginAudioPorts};
use clack_extensions::audio_ports_config::{AudioPortsConfigBuffer, PluginAudioPortsConfig};
use clack_host::prelude::*;
use infamous_dsp::ChannelSupport;

use super::MAX_CHANNELS;
use super::host::Host;

/// The layout an instance will run with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    /// Channels of the main input and output port.
    pub channels: usize,
}

impl Layout {
    /// How the chain must treat an effect with this layout.
    pub fn support(self, wanted: usize) -> ChannelSupport {
        match (wanted, self.channels) {
            (1, 1) | (2, 2) => ChannelSupport::Either,
            (1, _) => ChannelSupport::StereoOnly,
            _ => ChannelSupport::MonoOnly,
        }
    }
}

fn usable(channels: u32) -> Option<usize> {
    let channels = usize::try_from(channels).ok()?;
    (1..=MAX_CHANNELS).contains(&channels).then_some(channels)
}

/// Selects the port configuration that matches `wanted` channels (or the first usable one) and
/// returns the layout. Plugins with sidechain or several output ports are not supported.
pub(super) fn choose(instance: &mut PluginInstance<Host>, wanted: usize) -> Result<Layout, String> {
    let configs: Option<PluginAudioPortsConfig> = instance.plugin_handle().get_extension();
    if let Some(ext) = configs {
        let count = ext.count(&instance.plugin_handle());
        let mut candidates = Vec::new();
        for index in 0..count {
            let mut buffer = AudioPortsConfigBuffer::new();
            let Some(config) = ext.get(&instance.plugin_handle(), index, &mut buffer) else {
                continue;
            };
            if config.input_port_count > 1 || config.output_port_count > 1 {
                continue;
            }
            if let (Some(input), Some(output)) = (config.main_input, config.main_output)
                && input.channel_count == output.channel_count
                && let Some(channels) = usable(input.channel_count)
            {
                candidates.push((config.id, channels));
            }
        }
        let (id, channels) = candidates
            .iter()
            .find(|(_, channels)| *channels == wanted)
            .or(candidates.first())
            .copied()
            .ok_or("the plugin has no mono or stereo layout with a single input and output")?;
        ext.select(&instance.plugin_handle(), id)
            .map_err(|_| "the plugin refused its audio port configuration".to_owned())?;
        return Ok(Layout { channels });
    }

    let ports: Option<PluginAudioPorts> = instance.plugin_handle().get_extension();
    let ports = ports.ok_or("the plugin does not describe its audio ports")?;
    let handle = instance.plugin_handle();
    if ports.count(&handle, true) != 1 || ports.count(&handle, false) != 1 {
        return Err("only plugins with one audio input and one audio output are supported".into());
    }
    let mut buffer = AudioPortInfoBuffer::new();
    let channels = ports
        .get(&handle, 0, true, &mut buffer)
        .and_then(|info| usable(info.channel_count))
        .ok_or("the plugin's audio port is neither mono nor stereo")?;
    Ok(Layout { channels })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_follows_the_chain_and_the_layout() {
        assert_eq!(Layout { channels: 1 }.support(1), ChannelSupport::Either);
        assert_eq!(Layout { channels: 2 }.support(2), ChannelSupport::Either);
        assert_eq!(
            Layout { channels: 2 }.support(1),
            ChannelSupport::StereoOnly
        );
        assert_eq!(Layout { channels: 1 }.support(2), ChannelSupport::MonoOnly);
    }

    #[test]
    fn only_mono_and_stereo_are_usable() {
        assert_eq!(usable(1), Some(1));
        assert_eq!(usable(2), Some(2));
        assert_eq!(usable(0), None);
        assert_eq!(usable(6), None);
    }
}
```

`clap/effect.rs`, in full:

```rust
//! The audio-thread half of a hosted plugin.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use clack_host::events::event_types::ParamValueEvent;
use clack_host::prelude::*;
use infamous_dsp::{AudioEffect, ChannelSupport};
use rtrb::Consumer;

use super::host::{Flags, Host};
use super::{EVENT_CAPACITY, MAX_CHANNELS, MAX_FRAMES, ParamChange};

/// Runs a CLAP plugin as an [`AudioEffect`].
///
/// Everything `process` touches is allocated in [`ClapEffect::new`]: a copy of the input (CLAP
/// wants separate input and output buffers), the port descriptors and the event buffers. When
/// the plugin reports an error, the block passes through unchanged and the failure is counted
/// for the main thread to report.
pub(super) struct ClapEffect {
    processor: PluginAudioProcessor<Host>,
    changes: Consumer<ParamChange>,
    flags: Arc<Flags>,
    support: ChannelSupport,
    channels: usize,
    latency: u32,
    input: Vec<Vec<f32>>,
    ports_in: AudioPorts,
    ports_out: AudioPorts,
    events_in: EventBuffer,
    events_out: EventBuffer,
    steady_time: u64,
    /// Dropped with the effect; the control watches it to know when it may go.
    _alive: Arc<()>,
}

impl ClapEffect {
    pub fn new(
        processor: StoppedPluginAudioProcessor<Host>,
        changes: Consumer<ParamChange>,
        flags: Arc<Flags>,
        support: ChannelSupport,
        channels: usize,
        latency: u32,
        alive: Arc<()>,
    ) -> Self {
        Self {
            processor: processor.into(),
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

    /// Hands the block to the plugin; `false` when the plugin failed.
    fn run(&mut self, channels: &mut [&mut [f32]], frames: usize) -> bool {
        self.events_in.clear();
        self.events_out.clear();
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
        let Ok(started) = self.processor.ensure_processing_started() else {
            return false;
        };
        let input = self.ports_in.with_input_buffers([AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_input_only(
                self.input
                    .iter_mut()
                    .map(|c| InputChannel::variable(&mut c[..frames])),
            ),
        }]);
        let mut output = self.ports_out.with_output_buffers([AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_output_only(
                channels.iter_mut().map(|c| &mut c[..frames]),
            ),
        }]);
        let steady = Some(self.steady_time);
        self.steady_time += frames as u64;
        started
            .process(
                &input,
                &mut output,
                &InputEvents::from_buffer(&self.events_in),
                &mut OutputEvents::from_buffer(&mut self.events_out),
                steady,
                None,
            )
            .is_ok()
    }
}

impl AudioEffect for ClapEffect {
    fn channel_support(&self) -> ChannelSupport {
        self.support
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn reset(&mut self) {
        self.processor.reset();
    }

    fn process(&mut self, channels: &mut [&mut [f32]]) {
        let frames = channels.first().map_or(0, |c| c.len()).min(MAX_FRAMES);
        if frames == 0 || channels.len() != self.channels {
            return;
        }
        for (copy, channel) in self.input.iter_mut().zip(channels.iter()) {
            copy[..frames].copy_from_slice(&channel[..frames]);
        }
        if self.run(channels, frames) {
            if !self.events_out.is_empty() {
                self.flags.state_dirty.store(true, Ordering::Release);
            }
        } else {
            for (channel, copy) in channels.iter_mut().zip(&self.input) {
                channel[..frames].copy_from_slice(&copy[..frames]);
            }
            self.flags.failures.fetch_add(1, Ordering::Relaxed);
        }
    }
}
```

- [x] **Step 5: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile with exactly the declared cross-task reds and nothing else —
`EffectParam` and the `EffectSlot.state` field (both Task 16) and `ClapEffectResolver`,
`CreateRequest`, `CreatedEffect` and `EffectResolver` (Task 17).
Everything this task owns is compiled by then: Task 15 adds `ClapControl` and `mod control;`,
Task 16 the engine effect API and the `state` field, Task 17 the resolver that constructs
`ClapEffect`. From Task 17 on, this file's suite is green in full: layout's two unit tests, the
six `clap_effect` tests and both `assert_no_alloc` tests of `clap_realtime` (the first of which
also needs Task 15's `set_param`).

- [x] **Step 6: Lint and commit**

Run: `cargo fmt --all --check && cargo xtask arch-check`, then
`cargo clippy -p infamous-adapter-engine --all-targets --all-features -- -D warnings`.
Expected: format and architecture rules clean. `clippy` for the engine crate cannot pass before
the workspace completes: before Task 16 the crate does not build (`EffectParam`), and afterwards
`ClapEffect` reports `dead_code` until Task 17's `ClapEffectResolver::start` constructs it. The
full `mise run rs-check` goes green again in Task 17.

```bash
git add crates/adapters/engine/src/clap crates/adapters/engine/tests
git commit -m "feat(engine): host CLAP callbacks and run a plugin as an audio effect"
```
