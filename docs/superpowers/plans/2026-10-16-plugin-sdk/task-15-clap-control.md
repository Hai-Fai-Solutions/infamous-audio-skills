# Task 15 — The main-thread control: parameters, state, notifications

> This is Task 15 of the plugin SDK plan. Tasks run test-first, in order. Global constraints,
> design decisions, review focus and the file structure live in
> [`shared-constraints.md`](shared-constraints.md); the index and the orchestrator prompt are
> [`README.md`](README.md).

### Task 15: `ClapControl` — parameters, state and notifications on the main thread

**Files:**
- Create: `crates/adapters/engine/src/clap/control.rs`,
  `crates/adapters/engine/tests/clap_params.rs`,
  `crates/adapters/engine/tests/clap_state.rs`,
  `crates/adapters/engine/tests/fixtures/compressor-state-0.11.0.bin`
  (a committed BINARY fixture — 183 bytes, produced by the ignored
  `regenerate_the_reference_state` test below; never edit it by hand)
- Modify: `crates/adapters/engine/src/clap/mod.rs` (add `mod control;`)

**Interfaces:**
- Consumes: `ParamChange`, `CHANGE_QUEUE` and `host::{Flags, Host}` (Task 14); `EffectParam`
  (Task 16); `EffectState` (Task 11); `ClapEffectResolver`, `CreateRequest`, `CreatedEffect`,
  `EffectResolver` (Task 17); `support::{PathLocator, COMPRESSOR_ID}` (Task 9); the compressor
  plugin (Task 7); `clack_extensions::params::{ParamInfoBuffer, ParamInfoFlags, PluginParams}` and
  `clack_extensions::state::PluginState` (pinned in Task 9); `rtrb::Producer` (workspace
  dependency).
- Produces (`clap` module of `infamous-adapter-engine`):
  - `ClapControl::new(instance: PluginInstance<Host>, flags: Arc<Flags>, changes:
    Producer<ParamChange>, name: String, latency: u32, alive: Weak<()>)`.
  - `impl EffectControl for ClapControl` — `available` is `true`, `name`/`latency` are fixed at
    construction, `params()`/`set_param()`/`save_state()`/`poll()` are the bodies below, and
    `in_use()` reports `alive.strong_count() > 0`.

**Deliberately `!Send`.** `ClapControl` holds the `PluginInstance`, and CLAP requires every
lifecycle call on the thread that created it, so the type is not `Send` and the compiler enforces
what no test can: `NativeEngine` stays owned by the process main thread (the hard rule in
`shared-constraints.md`).

**Reading parameters** — `describe(index)` reads one parameter through a stack
`ParamInfoBuffer`: id, name, module, min/max/default, the `IS_STEPPED` flag, then the current
value, and finally the plugin's own text for it through a 64-byte scratch buffer
(`value_to_text`, falling back to `to_string()`). `find(id)` walks the list for one id and
`params()` collects all of them. **Known follow-up:** the `pending` map is inserted by
`set_param` and *never cleared*, so `describe()` permanently prefers the optimistic host value
over `params.get_value()` — a value the plugin's editor, a preset load or `state_dirty` reports
is hidden behind ours. That is review finding **P2** (review focus 4), and it is fixed in
**Task 19** by expiring pending entries; this task deliberately matches the verified reference so
the plan's history stays truthful.

**Writing a parameter (design D7).** `set_param` rejects unknown ids, rejects non-finite values,
clamps to `[min, max]`, then pushes a `ParamChange` into the `rtrb` producer — the lock-free
queue the audio half drains at the next block. A full queue is an error to the caller, never a
silent drop. `save_state` writes through the `state` extension into a plain `Vec<u8>`.

**`poll` translates the `Flags`** into `ControlEvent`s: an outstanding `callback` first runs
`call_on_main_thread_callback()` (Task 14's atomic), then `restart` becomes `RestartRequested`
(review focus 5, consumed by Task 17), `state_dirty` becomes `StateChanged`, and the `failures`
counter's delta since the last poll becomes one `ProcessFailed { count }` (review focus 2). This
is also where `ClapEffect::in_use`'s other half lives: `alive.strong_count() > 0` is the `Weak`
side of the `Arc<()>` handshake Task 13's trait documents; Task 17's factory creates the pair and
its graveyard consumes it.

**The fixture.** `tests/fixtures/compressor-state-0.11.0.bin` is the compressor's saved state as
written by the v0.11.0 release (threshold −40 dB, wet 80 %, makeup 6 dB; the rest at defaults),
so `the_state_saved_by_an_earlier_release_still_loads` is a real compatibility test, not a
round-trip of the current build. It is produced by the `#[ignore]`d
`regenerate_the_reference_state` test — run it only when a release intentionally changes what the
state means, and keep the old fixtures. Review focus 7 (state round-trips through a real plugin)
lands in `clap_state.rs`.

- [ ] **Step 1: Write the failing tests**

Create `crates/adapters/engine/tests/clap_params.rs` and
`crates/adapters/engine/tests/clap_state.rs` in full (below). `clap_state.rs` also carries the
ignored `regenerate_the_reference_state` test
that (re)writes the committed binary fixture; the fixture file itself is committed as-is.

```rust
//! Listing and changing the parameters of a hosted plugin.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use infamous_adapter_engine::{
    ClapEffectResolver, CreateRequest, CreatedEffect, EffectControl, EffectResolver,
};
use infamous_application::EffectParam;
use infamous_domain::{EffectKind, EffectSlot, PluginId, SlotId};
use infamous_dsp::{Compressor, CompressorSettings};
use infamous_units::{Db, SampleRate};
use support::{COMPRESSOR_ID, PathLocator};

const RATE: SampleRate = SampleRate(48_000);

fn create() -> CreatedEffect {
    let resolver = ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()));
    let slot = EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(COMPRESSOR_ID.to_owned())),
        bypassed: false,
        params: BTreeMap::new(),
        state: None,
    };
    resolver
        .create(&CreateRequest {
            slot: &slot,
            rate: RATE,
            channels: 1,
        })
        .unwrap()
}

fn named(control: &mut dyn EffectControl, name: &str) -> EffectParam {
    control
        .params()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("no parameter called {name}"))
}

fn loud_noise(len: usize) -> Vec<f32> {
    let mut state = 99_u32;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((state >> 8) as f32 / 8_388_608.0 - 1.0) * 0.9
        })
        .collect()
}

#[test]
fn the_compressor_lists_its_six_parameters_with_their_text() {
    let mut control = create().control.unwrap();
    let params = control.params();
    let mut names: Vec<_> = params.iter().map(|p| p.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["Attack", "Makeup", "Ratio", "Release", "Threshold", "Wet"]
    );
    let threshold = named(control.as_mut(), "Threshold");
    assert_eq!(threshold.text, "-24.0 dB");
    assert!((threshold.default - threshold.value).abs() < 1e-9);
    assert!(threshold.min < threshold.max);
    assert!(!threshold.stepped);
}

#[test]
fn setting_a_parameter_returns_it_as_it_now_stands() {
    let mut control = create().control.unwrap();
    let threshold = named(control.as_mut(), "Threshold");
    // The plugin's range is normalised: -40 dB of -60..0 is one third.
    let updated = control.set_param(threshold.id, 1.0 / 3.0).unwrap();
    assert_eq!(updated.text, "-40.0 dB");
    assert!((updated.value - 1.0 / 3.0).abs() < 1e-9);
    assert_eq!(named(control.as_mut(), "Threshold").text, "-40.0 dB");
}

#[test]
fn a_changed_parameter_changes_the_sound_exactly_like_the_dsp_setting() {
    let CreatedEffect {
        mut effect,
        control,
    } = create();
    let mut control = control.unwrap();
    let threshold = named(control.as_mut(), "Threshold");
    control.set_param(threshold.id, 1.0 / 3.0).unwrap();

    let input = loud_noise(4_096);
    let mut hosted = input.clone();
    effect.process(&mut [&mut hosted]);

    let mut expected = input;
    let settings = CompressorSettings {
        threshold: Db(-40.0),
        wet_pct: 100.0,
        ..CompressorSettings::default()
    };
    Compressor::new(RATE, settings).process_mono(&mut expected);
    let worst = hosted
        .iter()
        .zip(&expected)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-5, "worst difference {worst}");
}

#[test]
fn the_last_change_before_a_block_wins() {
    let CreatedEffect {
        mut effect,
        control,
    } = create();
    let mut control = control.unwrap();
    let wet = named(control.as_mut(), "Wet");
    control.set_param(wet.id, 0.0).unwrap();
    control.set_param(wet.id, 1.0).unwrap();
    let mut out = loud_noise(2_048);
    let before = out.clone();
    effect.process(&mut [&mut out]);
    // Wet 100 % compresses; wet 0 % would have left the signal alone.
    assert!(out.iter().zip(&before).any(|(a, b)| (a - b).abs() > 0.05));
}

#[test]
fn values_are_clamped_and_bad_requests_are_errors() {
    let mut control = create().control.unwrap();
    let ratio = named(control.as_mut(), "Ratio");
    let clamped = control.set_param(ratio.id, 7.5).unwrap();
    assert!((clamped.value - ratio.max).abs() < 1e-9);
    assert!(control.set_param(ratio.id, f64::NAN).is_err());
    let error = control.set_param(12_345, 0.5).unwrap_err();
    assert!(error.0.contains("12345"), "{error}");
}

#[test]
fn a_full_queue_is_an_error_instead_of_a_wait() {
    let mut control = create().control.unwrap();
    let wet = named(control.as_mut(), "Wet");
    let mut failed = false;
    for n in 0..1_000 {
        if control.set_param(wet.id, f64::from(n % 2)).is_err() {
            failed = true;
            break;
        }
    }
    assert!(failed, "no block ran, so the queue must fill up");
}
```

```rust
//! Saving and restoring the state of a hosted plugin.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use infamous_adapter_engine::{
    ClapEffectResolver, CreateRequest, CreatedEffect, EffectControl, EffectResolver,
};
use infamous_domain::{EffectKind, EffectSlot, EffectState, PluginId, SlotId};
use infamous_units::SampleRate;
use support::{COMPRESSOR_ID, PathLocator};

fn create(state: Option<EffectState>) -> Result<CreatedEffect, String> {
    let resolver = ClapEffectResolver::new(Arc::new(PathLocator::with_test_plugins()));
    let slot = EffectSlot {
        id: SlotId(1),
        kind: EffectKind::clap(&PluginId(COMPRESSOR_ID.to_owned())),
        bypassed: false,
        params: BTreeMap::new(),
        state,
    };
    resolver.create(&CreateRequest {
        slot: &slot,
        rate: SampleRate(48_000),
        channels: 2,
    })
}

fn text_of(control: &mut dyn EffectControl, name: &str) -> String {
    control
        .params()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap()
        .text
}

fn set(control: &mut dyn EffectControl, name: &str, normalized: f64) {
    let id = control
        .params()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap()
        .id;
    control.set_param(id, normalized).unwrap();
}

/// Applies the parameter changes by running one block, as the engine would.
fn settle(effect: &mut dyn infamous_dsp::AudioEffect) {
    let (mut l, mut r) = (vec![0.0_f32; 64], vec![0.0_f32; 64]);
    effect.process(&mut [&mut l, &mut r]);
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/compressor-state-0.11.0.bin")
}

/// Threshold -40 dB, wet 80 %, makeup 6 dB; everything else at its default.
fn make_reference_state() -> Vec<u8> {
    let CreatedEffect {
        mut effect,
        control,
    } = create(None).unwrap();
    let mut control = control.unwrap();
    set(control.as_mut(), "Threshold", 1.0 / 3.0);
    set(control.as_mut(), "Wet", 0.8);
    set(control.as_mut(), "Makeup", 0.25);
    settle(effect.as_mut());
    control.save_state().unwrap()
}

#[test]
fn a_saved_state_restores_the_parameters_in_a_new_instance() {
    let CreatedEffect {
        mut effect,
        control,
    } = create(None).unwrap();
    let mut control = control.unwrap();
    set(control.as_mut(), "Threshold", 1.0 / 3.0);
    settle(effect.as_mut());
    let bytes = control.save_state().unwrap();
    assert!(!bytes.is_empty());

    let restored = create(Some(EffectState::new(bytes))).unwrap();
    let mut restored_control = restored.control.unwrap();
    assert_eq!(text_of(restored_control.as_mut(), "Threshold"), "-40.0 dB");
    assert_eq!(text_of(restored_control.as_mut(), "Wet"), "100 %");
}

#[test]
fn a_state_the_plugin_cannot_read_leaves_a_placeholder_that_keeps_it() {
    let created = create(Some(EffectState::new(b"garbage".to_vec()))).unwrap();
    let mut control = created.control.unwrap();
    assert!(!control.available());
    assert!(control.name().contains("could not be loaded"));
    assert_eq!(control.save_state().unwrap(), b"garbage".to_vec());
}

#[test]
fn the_state_saved_by_an_earlier_release_still_loads() {
    let bytes = std::fs::read(fixture_path()).expect("fixture; see regenerate_the_reference_state");
    let created = create(Some(EffectState::new(bytes))).unwrap();
    let mut control = created.control.unwrap();
    assert_eq!(text_of(control.as_mut(), "Threshold"), "-40.0 dB");
    assert_eq!(text_of(control.as_mut(), "Wet"), "80 %");
    assert_eq!(text_of(control.as_mut(), "Makeup"), "6.0 dB");
}

/// Writes the fixture. Run it only when a release intentionally changes what the state means,
/// and keep the old fixtures:
/// `cargo test -p infamous-adapter-engine --test clap_state -- --ignored`.
#[test]
#[ignore = "writes tests/fixtures/compressor-state-0.11.0.bin"]
fn regenerate_the_reference_state() {
    std::fs::create_dir_all(fixture_path().parent().unwrap()).unwrap();
    std::fs::write(fixture_path(), make_reference_state()).unwrap();
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile, in the order of discovery: carried over from Task 14,
`ClapEffectResolver`, `CreateRequest`, `EffectResolver` (Task 17); `EffectParam` (Task 16);
`EffectState`, `EffectKind::clap` and `PluginId` (Task 11); `EffectSlot.state` (Task 16). Nothing
here names `ClapControl` yet — Step 3 adds the module.

- [ ] **Step 3: Implement**

Add `mod control;` to `crates/adapters/engine/src/clap/mod.rs` — alphabetically, so it comes
before `mod effect;` — then create `crates/adapters/engine/src/clap/control.rs` in full:

```rust
//! The main-thread half of a hosted plugin.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

use clack_extensions::params::{ParamInfoBuffer, ParamInfoFlags, PluginParams};
use clack_extensions::state::PluginState;
use clack_host::prelude::*;
use infamous_application::EffectParam;
use rtrb::Producer;

use super::ParamChange;
use super::host::{Flags, Host};
use crate::effect_control::{ControlError, ControlEvent, EffectControl};

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Controls one plugin instance. Not `Send`: the instance belongs to its creating thread.
pub(super) struct ClapControl {
    instance: PluginInstance<Host>,
    flags: Arc<Flags>,
    changes: Producer<ParamChange>,
    name: String,
    latency: u32,
    params: Option<PluginParams>,
    state: Option<PluginState>,
    /// Values set through this control; the plugin applies them at the next block.
    pending: HashMap<u32, f64>,
    failures_seen: u64,
    alive: Weak<()>,
}

impl ClapControl {
    pub fn new(
        mut instance: PluginInstance<Host>,
        flags: Arc<Flags>,
        changes: Producer<ParamChange>,
        name: String,
        latency: u32,
        alive: Weak<()>,
    ) -> Self {
        let params = instance.plugin_handle().get_extension();
        let state = instance.plugin_handle().get_extension();
        Self {
            instance,
            flags,
            changes,
            name,
            latency,
            params,
            state,
            pending: HashMap::new(),
            failures_seen: 0,
            alive,
        }
    }

    fn describe(&mut self, index: u32) -> Option<EffectParam> {
        let params = self.params?;
        let mut buffer = ParamInfoBuffer::new();
        let info = params.get_info(&self.instance.plugin_handle(), index, &mut buffer)?;
        let (id, name, module) = (info.id, text(info.name), text(info.module));
        let (min, max, default) = (info.min_value, info.max_value, info.default_value);
        let stepped = info.flags.contains(ParamInfoFlags::IS_STEPPED);
        let value = match self.pending.get(&id.get()) {
            Some(value) => *value,
            None => params.get_value(&self.instance.plugin_handle(), id)?,
        };
        let mut scratch = [0_u8; 64];
        let shown = params
            .value_to_text(&self.instance.plugin_handle(), id, value, &mut scratch)
            .map(|bytes| text(bytes))
            .unwrap_or_else(|_| value.to_string());
        Some(EffectParam {
            id: id.get(),
            name,
            module,
            min,
            max,
            default,
            value,
            text: shown,
            stepped,
        })
    }

    fn find(&mut self, id: u32) -> Option<EffectParam> {
        let count = self.params?.count(&self.instance.plugin_handle());
        (0..count)
            .filter_map(|index| self.describe(index))
            .find(|p| p.id == id)
    }
}

impl EffectControl for ClapControl {
    fn available(&self) -> bool {
        true
    }

    fn name(&self) -> String {
        self.name.clone()
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn params(&mut self) -> Vec<EffectParam> {
        let Some(params) = self.params else {
            return Vec::new();
        };
        let count = params.count(&self.instance.plugin_handle());
        (0..count)
            .filter_map(|index| self.describe(index))
            .collect()
    }

    fn set_param(&mut self, id: u32, value: f64) -> Result<EffectParam, ControlError> {
        let known = self
            .find(id)
            .ok_or_else(|| ControlError(format!("the plugin has no parameter {id}")))?;
        if !value.is_finite() {
            return Err(ControlError(format!("{value} is not a valid value")));
        }
        let value = value.clamp(known.min, known.max);
        self.changes.push(ParamChange { id, value }).map_err(|_| {
            ControlError("too many parameter changes are waiting; try again".into())
        })?;
        self.pending.insert(id, value);
        self.find(id)
            .ok_or_else(|| ControlError(format!("the plugin lost parameter {id}")))
    }

    fn save_state(&mut self) -> Result<Vec<u8>, ControlError> {
        let state = self
            .state
            .ok_or_else(|| ControlError("the plugin cannot save its state".into()))?;
        let mut bytes = Vec::new();
        state
            .save(&self.instance.plugin_handle(), &mut bytes)
            .map_err(|e| ControlError(format!("saving the plugin state failed: {e}")))?;
        Ok(bytes)
    }

    fn in_use(&self) -> bool {
        self.alive.strong_count() > 0
    }

    fn poll(&mut self) -> Vec<ControlEvent> {
        if self.flags.callback.swap(false, Ordering::AcqRel) {
            self.instance.call_on_main_thread_callback();
        }
        let mut events = Vec::new();
        if self.flags.restart.swap(false, Ordering::AcqRel) {
            events.push(ControlEvent::RestartRequested);
        }
        if self.flags.state_dirty.swap(false, Ordering::AcqRel) {
            events.push(ControlEvent::StateChanged);
        }
        let failures = self.flags.failures.load(Ordering::Relaxed);
        if failures > self.failures_seen {
            events.push(ControlEvent::ProcessFailed {
                count: failures - self.failures_seen,
            });
            self.failures_seen = failures;
        }
        events
    }
}
```

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile with exactly the declared cross-task reds and nothing else —
`EffectState`, `EffectKind::clap` and `PluginId` (Task 11); `EffectParam` and `EffectSlot.state`
(Task 16); and `ClapEffectResolver`, `CreateRequest`, `EffectResolver` (Task 17); `ClapControl`
itself compiles.
From Task 17 on this file's suite is green in full: the six `clap_params` tests (clamping, the
full queue as an error, sound parity with the DSP) and the three active `clap_state` tests plus
the ignored fixture writer — including the placeholder case that only Task 17's resolver can
produce.

- [ ] **Step 5: Lint and commit**

Run: `cargo fmt --all --check && cargo xtask arch-check`, then
`cargo clippy -p infamous-adapter-engine --all-targets --all-features -- -D warnings`.
Expected: format and architecture rules clean. `clippy` for the engine crate cannot pass before
the workspace completes: before Task 16 the crate does not build (`EffectParam`), and afterwards
`ClapControl` reports `dead_code` until Task 17's factory constructs it. The full
`mise run rs-check` goes green again in Task 17.

```bash
git add crates/adapters/engine/src/clap crates/adapters/engine/tests
git commit -m "feat(engine): drive plugin parameters, state and notifications from the main thread"
```
