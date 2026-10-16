# Task 7 — Engine core: chains, voices, master and offline render

> This is Task 7. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../../specs/2026-10-15-audio-engine-design.md).

### Task 7: Engine core — chains, voices, master and offline render

**Files:**
- Create: `crates/adapters/engine/Cargo.toml`, `src/lib.rs`, `src/planar.rs`, `src/registry.rs`,
  `src/chain.rs`, `src/input.rs`, `src/voice.rs`, `src/core.rs`, `src/compile.rs`,
  `src/memory.rs`, `src/render.rs`, `src/testing.rs`, `tests/golden.rs`
- Modify: root `Cargo.toml` (member, `rtrb`, `assert_no_alloc`)

**Interfaces:**
- Consumes: Tasks 2–5 (`dsp`, `domain`, ports).
- Produces (`infamous_adapter_engine`):
  - `EffectRegistry::new()`, `with_builtin()` (kinds `"gain"` param `db`; `"lowpass"` params `hz`,
    `q`), `register(kind, EffectBuilder)`; `EffectBuilder = Box<dyn Fn(&BTreeMap<String, f32>, SampleRate) -> Result<Box<dyn AudioEffect>, String> + Send + Sync>`;
    `CompileError::{UnknownEffect, EffectFailed, Source, ChannelMismatch, Invalid}`.
  - `MemorySourceOpener::new()`, `insert(CacheKey, Channels, SampleRate, Vec<f32>)` (interleaved).
  - `OfflineEngine::new(EffectRegistry, Arc<dyn SourceOpener>)` implementing `OfflineRenderer`.
  - crate-internal: `Planar`, `ChainRuntime`, `StemInput` (+ `DirectInput`), `Voice`,
    `RealtimeCore`, `MasterRuntime`, `CompileContext`, `build_voices`, `build_master`, with the
    signatures in the code below (Task 8 and 9 build on them).

- [x] **Step 1: Crate skeleton and shared test helpers**

Root `Cargo.toml`: add `"crates/adapters/engine"` to `members`;
`infamous-adapter-engine = { path = "crates/adapters/engine" }`, `rtrb = "0.3"`,
`assert_no_alloc = "1.1"` to `[workspace.dependencies]` (pinned per the Global Constraints).

`crates/adapters/engine/Cargo.toml`:

```toml
[package]
name = "infamous-adapter-engine"
description = "Real-time audio engine: graph, voices, transport, prefetch and the device backend."
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
infamous-application.workspace = true
infamous-domain.workspace = true
infamous-dsp.workspace = true
infamous-units.workspace = true
rtrb.workspace = true
thiserror.workspace = true
tracing.workspace = true

[dev-dependencies]
assert_no_alloc.workspace = true
hound.workspace = true
serde_json.workspace = true
tempfile.workspace = true

[lints]
workspace = true
```

`src/lib.rs`:

```rust
//! Real-time audio engine adapter.
//!
//! The real-time core (`core`, `voice`, `chain`) never allocates, locks, logs or does I/O inside
//! `process_block`; sources are read by worker threads (`prefetch`, Task 8) or directly for
//! offline renders (`render`).

// Some internals are only used by the live engine of Tasks 8–10; Task 10 removes this allowance.
#![allow(dead_code)]

mod chain;
mod compile;
mod core;
mod input;
mod memory;
mod planar;
mod registry;
mod render;
mod voice;

#[cfg(test)]
mod testing;

pub use memory::MemorySourceOpener;
pub use registry::{CompileError, EffectBuilder, EffectRegistry};
pub use render::OfflineEngine;
```

`src/testing.rs`:

```rust
//! Helpers shared by the unit tests of this crate.

use std::sync::Arc;

use infamous_application::{CancelToken, OfflineRenderer, RenderRequest, RenderSink, PortError};
use infamous_domain::{BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap};
use infamous_units::{FrameCount, SampleRate};

use crate::{EffectRegistry, MemorySourceOpener, OfflineEngine};

/// One allocator for the whole unit-test binary: `assert_no_alloc` blocks (the real-time
/// tests) abort when they allocate; everywhere else it behaves like the system allocator.
#[global_allocator]
pub static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

pub const RATE: SampleRate = SampleRate(48_000);

pub fn stem(id: u32, key: &str, channels: Channels, frames: u64) -> StemSpec {
    StemSpec {
        id: StemId(id),
        name: format!("stem {id}"),
        source: CacheKey(key.to_owned()),
        channels,
        frames: FrameCount(frames),
        output: BusId::Master,
        mix: StemMix::default(),
        input_slots: vec![],
        insert_slots: vec![],
        time_map: TimeMap::identity(),
    }
}

pub fn graph(stems: Vec<StemSpec>) -> GraphSpec {
    let mut g = GraphSpec::new(RATE);
    g.stems = stems;
    g
}

pub fn sine(freq: f32, amp: f32, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|n| amp * (2.0 * std::f32::consts::PI * freq * n as f32 / RATE.0 as f32).sin())
        .collect()
}

/// `value(n) = n * 1e-6`: every frame is identifiable from its sample value.
pub fn ramp_signal(frames: usize) -> Vec<f32> {
    (0..frames).map(|n| n as f32 * 1e-6).collect()
}

pub fn opener(sources: Vec<(&str, Channels, Vec<f32>)>) -> MemorySourceOpener {
    let mut o = MemorySourceOpener::new();
    for (key, channels, data) in sources {
        o.insert(CacheKey(key.to_owned()), channels, RATE, data);
    }
    o
}

struct VecSink(Vec<f32>);

impl RenderSink for VecSink {
    fn write(&mut self, interleaved_stereo: &[f32]) -> Result<(), PortError> {
        self.0.extend_from_slice(interleaved_stereo);
        Ok(())
    }
}

/// Renders the whole graph offline and returns interleaved stereo.
pub fn render_all(spec: &GraphSpec, opener: MemorySourceOpener, block: u32) -> Vec<f32> {
    let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(opener));
    let mut sink = VecSink(Vec::new());
    let request = RenderRequest { spec, start: FrameCount(0), end: spec.length(), block_frames: block };
    engine.render(&request, &mut sink, &CancelToken::new(), &mut |_| {}).unwrap();
    sink.0
}
```

- [x] **Step 2: Write the failing tests**

`src/render.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use crate::testing::*;
    use infamous_domain::{Channels, EffectKind, EffectSlot, SlotId};
    use infamous_units::Db;
    use std::collections::BTreeMap;

    fn lowpass_slot(id: u32) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind("lowpass".into()),
            bypassed: false,
            params: BTreeMap::from([("hz".to_owned(), 2_000.0), ("q".to_owned(), 0.7)]),
        }
    }

    fn gain_slot(id: u32, db: f32) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind("gain".into()),
            bypassed: false,
            params: BTreeMap::from([("db".to_owned(), db)]),
        }
    }

    #[test]
    fn a_centred_mono_stem_renders_to_both_channels_unchanged() {
        let x = sine(440.0, 0.5, 4_800);
        let spec = graph(vec![stem(1, "a", Channels::Mono, 4_800)]);
        let out = render_all(&spec, opener(vec![("a", Channels::Mono, x.clone())]), 256);
        assert_eq!(out.len(), 2 * 4_800);
        for (n, v) in x.iter().enumerate() {
            assert_eq!(out[2 * n], *v);
            assert_eq!(out[2 * n + 1], *v);
        }
    }

    #[test]
    fn mono_pan_uses_the_equal_power_law_with_compensation() {
        let x = vec![0.5_f32; 1_000];
        let mut s = stem(1, "a", Channels::Mono, 1_000);
        s.mix.pan = -1.0;
        let out = render_all(&graph(vec![s]), opener(vec![("a", Channels::Mono, x)]), 256);
        // pan -1: left gain cos(0)*sqrt2, right gain sin(0)*sqrt2.
        assert!((out[2_000 - 2] - 0.5 * std::f32::consts::SQRT_2).abs() < 1e-6);
        assert!(out[2_000 - 1].abs() < 1e-6);
    }

    #[test]
    fn stereo_balance_passes_the_centre_through_bit_exactly() {
        let l = sine(300.0, 0.4, 2_000);
        let r = sine(500.0, 0.3, 2_000);
        let inter: Vec<f32> = l.iter().zip(&r).flat_map(|(a, b)| [*a, *b]).collect();
        let spec = graph(vec![stem(1, "a", Channels::Stereo, 2_000)]);
        let out = render_all(&spec, opener(vec![("a", Channels::Stereo, inter.clone())]), 128);
        assert_eq!(out, inter);
    }

    #[test]
    fn trim_fader_and_polarity_apply_in_order() {
        let x = vec![0.8_f32; 500];
        let mut s = stem(1, "a", Channels::Mono, 500);
        s.mix.trim = Db(-6.0206);
        s.mix.fader = Db(-6.0206);
        s.mix.polarity_inverted = true;
        let out = render_all(&graph(vec![s]), opener(vec![("a", Channels::Mono, x)]), 256);
        assert!((out[2 * 499] + 0.2).abs() < 1e-3);
    }

    #[test]
    fn solo_overrides_mute_and_silences_the_others() {
        let a = vec![0.25_f32; 100];
        let b = vec![0.5_f32; 100];
        let mut sa = stem(1, "a", Channels::Mono, 100);
        sa.mix.mute = true;
        sa.mix.solo = true;
        let sb = stem(2, "b", Channels::Mono, 100);
        let spec = graph(vec![sa, sb]);
        let out = render_all(
            &spec,
            opener(vec![("a", Channels::Mono, a), ("b", Channels::Mono, b)]),
            64,
        );
        assert!((out[2 * 99] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn input_slots_and_inserts_run_in_order() {
        let x = vec![1.0_f32; 4_800];
        let mut s = stem(1, "a", Channels::Mono, 4_800);
        s.input_slots = vec![gain_slot(1, -6.0206)];
        s.insert_slots = vec![gain_slot(2, -6.0206)];
        let out = render_all(&graph(vec![s]), opener(vec![("a", Channels::Mono, x)]), 256);
        assert!((out[2 * 4_799] - 0.25).abs() < 1e-3);
    }

    #[test]
    fn a_stem_that_ends_early_plays_silence_afterwards() {
        let short = vec![0.5_f32; 100];
        let long = vec![0.25_f32; 400];
        let spec = graph(vec![stem(1, "s", Channels::Mono, 100), stem(2, "l", Channels::Mono, 400)]);
        let out = render_all(
            &spec,
            opener(vec![("s", Channels::Mono, short), ("l", Channels::Mono, long)]),
            64,
        );
        assert_eq!(out.len(), 2 * 400);
        assert!((out[2 * 50] - 0.75).abs() < 1e-6);
        assert!((out[2 * 300] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn output_is_identical_for_any_block_size() {
        let a = sine(220.0, 0.4, 20_000);
        let b = sine(330.0, 0.3, 20_000);
        let mut sa = stem(1, "a", Channels::Mono, 20_000);
        sa.mix.pan = -0.6;
        sa.input_slots = vec![gain_slot(1, -3.0)];
        sa.insert_slots = vec![lowpass_slot(2)];
        let mut sb = stem(2, "b", Channels::Mono, 20_000);
        sb.mix.pan = 0.35;
        let mut spec = graph(vec![sa, sb]);
        spec.master.slots = vec![lowpass_slot(3)];
        let render = |block: u32| {
            render_all(
                &spec,
                opener(vec![("a", Channels::Mono, a.clone()), ("b", Channels::Mono, b.clone())]),
                block,
            )
        };
        let reference = render(64);
        for block in [128, 256, 1_000, 4_096] {
            assert_eq!(reference, render(block), "block size {block}");
        }
    }

    #[test]
    fn silent_sources_render_exact_zeros() {
        let spec = graph(vec![stem(1, "a", Channels::Stereo, 3_000)]);
        let out = render_all(&spec, opener(vec![("a", Channels::Stereo, vec![0.0; 6_000])]), 256);
        assert!(out.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn unknown_effects_and_mismatched_sources_are_compile_errors() {
        use crate::{EffectRegistry, OfflineEngine};
        use infamous_application::{CancelToken, OfflineRenderer, RenderRequest, RenderSink};
        use infamous_units::FrameCount;
        use std::sync::Arc;

        struct Null;
        impl RenderSink for Null {
            fn write(&mut self, _: &[f32]) -> Result<(), infamous_application::PortError> {
                Ok(())
            }
        }
        let mut s = stem(1, "a", Channels::Mono, 100);
        s.insert_slots = vec![EffectSlot {
            id: SlotId(1),
            kind: EffectKind("nope".into()),
            bypassed: false,
            params: BTreeMap::new(),
        }];
        let spec = graph(vec![s]);
        let engine = OfflineEngine::new(
            EffectRegistry::with_builtin(),
            Arc::new(opener(vec![("a", Channels::Mono, vec![0.0; 100])])),
        );
        let request = RenderRequest { spec: &spec, start: FrameCount(0), end: FrameCount(100), block_frames: 64 };
        let err = engine.render(&request, &mut Null, &CancelToken::new(), &mut |_| {}).unwrap_err();
        assert!(err.0.contains("nope"), "{}", err.0);

        // The spec says stereo, the prepared source is mono.
        let spec = graph(vec![stem(1, "a", Channels::Stereo, 100)]);
        let request = RenderRequest { spec: &spec, start: FrameCount(0), end: FrameCount(100), block_frames: 64 };
        let engine = OfflineEngine::new(
            EffectRegistry::with_builtin(),
            Arc::new(opener(vec![("a", Channels::Mono, vec![0.0; 100])])),
        );
        assert!(engine.render(&request, &mut Null, &CancelToken::new(), &mut |_| {}).is_err());
    }
}
```

`src/chain.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_dsp::{AudioEffect, ChannelSupport};
    use infamous_domain::{EffectKind, SlotId};
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct Latent(u32, infamous_dsp::DelayLine);
    impl AudioEffect for Latent {
        fn channel_support(&self) -> ChannelSupport {
            ChannelSupport::Either
        }
        fn latency(&self) -> u32 {
            self.0
        }
        fn reset(&mut self) {
            self.1.reset();
        }
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            for c in channels.iter_mut() {
                self.1.process(c);
            }
        }
    }

    struct Negate;
    impl AudioEffect for Negate {
        fn channel_support(&self) -> ChannelSupport {
            ChannelSupport::StereoOnly
        }
        fn reset(&mut self) {}
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            // Right becomes the inverted left: obviously stereo.
            let (l, r) = channels.split_at_mut(1);
            for (a, b) in l[0].iter().zip(r[0].iter_mut()) {
                *b = -*a;
            }
        }
    }

    struct MonoCounter(Arc<AtomicUsize>);
    impl AudioEffect for MonoCounter {
        fn channel_support(&self) -> ChannelSupport {
            ChannelSupport::MonoOnly
        }
        fn reset(&mut self) {}
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            assert_eq!(channels.len(), 1);
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn slot(id: u32, kind: &str) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind(kind.into()),
            bypassed: false,
            params: BTreeMap::new(),
        }
    }

    fn registry(counter: Arc<AtomicUsize>) -> EffectRegistry {
        let mut r = EffectRegistry::with_builtin();
        r.register("latent10", Box::new(|_, _| Ok(Box::new(Latent(10, infamous_dsp::DelayLine::new(10))))));
        r.register("negate", Box::new(|_, _| Ok(Box::new(Negate))));
        r.register("monocount", Box::new(move |_, _| Ok(Box::new(MonoCounter(Arc::clone(&counter))))));
        r
    }

    const RATE: SampleRate = SampleRate(48_000);

    #[test]
    fn latency_adds_up_and_pdc_delays_the_signal() {
        let reg = registry(Arc::default());
        let slots = [slot(1, "latent10"), slot(2, "latent10")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let mut chain = ChainRuntime::build(&refs, 1, &reg, RATE).unwrap();
        assert_eq!(chain.latency(), 20);
        chain.set_pdc(5);
        assert_eq!(chain.total_latency(), 25);
        let mut buf = Planar::new(64);
        buf.pair(64).0[0] = 1.0;
        chain.process(&mut buf, 64);
        let (l, _) = buf.pair(64);
        assert_eq!(l.iter().position(|v| *v == 1.0), Some(25));
    }

    #[test]
    fn stereo_only_effects_widen_a_mono_chain() {
        let reg = registry(Arc::default());
        let slots = [slot(1, "negate")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let mut chain = ChainRuntime::build(&refs, 1, &reg, RATE).unwrap();
        assert_eq!(chain.out_channels(), 2);
        let mut buf = Planar::new(8);
        buf.pair(8).0.fill(0.5);
        chain.process(&mut buf, 8);
        let (l, r) = buf.pair(8);
        assert_eq!((l[3], r[3]), (0.5, -0.5));
    }

    #[test]
    fn mono_only_effects_run_once_per_channel_on_stereo() {
        let counter = Arc::new(AtomicUsize::new(0));
        let reg = registry(Arc::clone(&counter));
        let slots = [slot(1, "monocount")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let mut chain = ChainRuntime::build(&refs, 2, &reg, RATE).unwrap();
        let mut buf = Planar::new(16);
        chain.process(&mut buf, 16);
        assert_eq!(counter.load(Ordering::Relaxed), 2);
        assert_eq!(chain.out_channels(), 2);
    }

    #[test]
    fn bypassed_slots_are_skipped_and_unknown_kinds_fail() {
        let reg = registry(Arc::default());
        let mut bypassed = slot(1, "latent10");
        bypassed.bypassed = true;
        let slots = [bypassed];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let chain = ChainRuntime::build(&refs, 1, &reg, RATE).unwrap();
        assert_eq!(chain.latency(), 0);

        let slots = [slot(2, "missing")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        assert!(matches!(
            ChainRuntime::build(&refs, 1, &reg, RATE),
            Err(CompileError::UnknownEffect(kind)) if kind == "missing"
        ));
    }
}
```

`src/core.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use crate::testing::*;
    use assert_no_alloc::assert_no_alloc;
    use infamous_domain::Channels;

    #[test]
    fn process_block_never_allocates() {
        use crate::compile::{CompileContext, build_master, build_voices};
        use crate::core::RealtimeCore;
        use crate::input::DirectInput;
        use crate::EffectRegistry;
        use infamous_application::SourceOpener;

        let mut spec = graph(vec![stem(1, "a", Channels::Mono, 20_000), stem(2, "b", Channels::Stereo, 20_000)]);
        spec.master.safety_limiter = true;
        let o = opener(vec![
            ("a", Channels::Mono, sine(220.0, 0.3, 20_000)),
            ("b", Channels::Stereo, sine(330.0, 0.3, 40_000)),
        ]);
        let registry = EffectRegistry::with_builtin();
        let ctx = CompileContext { registry: &registry, max_block: 512, ramp_frames: 240 };
        let voices = build_voices(&spec, &ctx, &mut |s| {
            let reader = o.open(&s.source).map_err(|e| crate::CompileError::Source { stem: s.id, message: e.0 })?;
            Ok(Box::new(DirectInput::new(reader)))
        })
        .unwrap();
        let master = build_master(&spec, &ctx, true).unwrap();
        let mut core = RealtimeCore::new(voices, master, 512);
        let mut out = vec![0.0_f32; 2 * 256];
        assert_no_alloc(|| {
            for _ in 0..20 {
                core.process_block(&mut out, 256);
            }
        });
        assert!(out.iter().any(|v| *v != 0.0));
    }
}
```

`tests/golden.rs`:

```rust
//! The engine's pan law against the reference renders captured from v0.11.0.

// The helpers below are not `#[test]` functions, so `clippy.toml` does not exempt their `unwrap`.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;

use infamous_adapter_engine::{EffectRegistry, MemorySourceOpener, OfflineEngine};
use infamous_application::{CancelToken, OfflineRenderer, PortError, RenderRequest, RenderSink};
use infamous_domain::{
    BusId, CacheKey, Channels, GraphSpec, StemId, StemMix, StemSpec, TimeMap,
};
use infamous_units::{FrameCount, SampleRate};

struct VecSink(Vec<f32>);

impl RenderSink for VecSink {
    fn write(&mut self, block: &[f32]) -> Result<(), PortError> {
        self.0.extend_from_slice(block);
        Ok(())
    }
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn read_wav(name: &str) -> (u16, Vec<f32>) {
    let mut reader = hound::WavReader::open(golden_dir().join(name)).unwrap();
    let spec = reader.spec();
    let samples: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
    (spec.channels, samples)
}

/// Renders the case's stems with the engine and compares with `{case}_mix.wav`.
fn check_case(case: &str) {
    let meta: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(golden_dir().join("cases.json")).unwrap()).unwrap();
    let case_meta = &meta[case];
    let rate = SampleRate(case_meta["rate"].as_u64().unwrap() as u32);
    let mut spec = GraphSpec::new(rate);
    spec.mono_pan_compensation = case_meta["compensate"].as_bool().unwrap();
    let mut opener = MemorySourceOpener::new();
    for (k, stem) in case_meta["stems"].as_array().unwrap().iter().enumerate() {
        let (channels, samples) = read_wav(&format!("{case}_stem{k}.wav"));
        let layout = Channels::from_count(usize::from(channels)).unwrap();
        let key = CacheKey(format!("{case}-{k}"));
        let frames = (samples.len() / layout.count()) as u64;
        opener.insert(key.clone(), layout, rate, samples);
        spec.stems.push(StemSpec {
            id: StemId(k as u32),
            name: format!("stem {k}"),
            source: key,
            channels: layout,
            frames: FrameCount(frames),
            output: BusId::Master,
            mix: StemMix { pan: stem["pan"].as_f64().unwrap() as f32, ..StemMix::default() },
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        });
    }
    let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(opener));
    let mut sink = VecSink(Vec::new());
    let request = RenderRequest { spec: &spec, start: FrameCount(0), end: spec.length(), block_frames: 256 };
    engine.render(&request, &mut sink, &CancelToken::new(), &mut |_| {}).unwrap();

    let (channels, expected) = read_wav(&format!("{case}_mix.wav"));
    assert_eq!(channels, 2);
    assert_eq!(sink.0.len(), expected.len(), "{case}: length");
    let max_diff = sink.0.iter().zip(&expected).fold(0.0_f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(max_diff < 1e-5, "{case}: max difference {max_diff}");
}

#[test]
fn mono_pan_matches_v0_11_0() {
    check_case("mono_pan");
}

#[test]
fn stereo_balance_matches_v0_11_0() {
    check_case("stereo_balance");
}

#[test]
fn mixed_layouts_match_v0_11_0() {
    check_case("loudness");
    check_case("loudness_clamped");
}
```

- [x] **Step 3: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile (modules not implemented).

- [x] **Step 4: Implement the building blocks**

`src/planar.rs`:

```rust
//! Planar stereo scratch buffers sized once for the maximum block.

/// Two preallocated channel buffers.
#[derive(Debug, Clone)]
pub(crate) struct Planar {
    data: [Vec<f32>; 2],
}

impl Planar {
    pub fn new(max_frames: usize) -> Self {
        Self { data: [vec![0.0; max_frames], vec![0.0; max_frames]] }
    }

    /// Both channels, limited to `frames`.
    pub fn pair(&mut self, frames: usize) -> (&mut [f32], &mut [f32]) {
        let [left, right] = &mut self.data;
        (&mut left[..frames], &mut right[..frames])
    }

    pub fn clear(&mut self, frames: usize) {
        let (l, r) = self.pair(frames);
        l.fill(0.0);
        r.fill(0.0);
    }
}
```

`src/registry.rs`:

```rust
//! Maps effect kinds to constructors.

use std::collections::{BTreeMap, HashMap};

use infamous_domain::{EffectSlot, GraphError, StemId};
use infamous_dsp::{AudioEffect, GainEffect, LowPass};
use infamous_units::{Db, Hz, SampleRate};

/// Builds an effect from its slot parameters.
pub type EffectBuilder = Box<
    dyn Fn(&BTreeMap<String, f32>, SampleRate) -> Result<Box<dyn AudioEffect>, String> + Send + Sync,
>;

/// Why a graph could not be turned into a runnable schedule.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CompileError {
    /// No builder registered for this effect kind.
    #[error("unknown effect kind {0:?}")]
    UnknownEffect(String),
    /// A builder rejected its parameters.
    #[error("effect {kind:?} could not be created: {message}")]
    EffectFailed {
        /// Effect kind.
        kind: String,
        /// Builder message.
        message: String,
    },
    /// A source could not be opened or does not match the stem.
    #[error("stem {stem:?}: {message}")]
    Source {
        /// The stem.
        stem: StemId,
        /// What is wrong.
        message: String,
    },
    /// The graph itself is invalid.
    #[error("invalid graph")]
    Invalid(#[from] GraphError),
}

/// The effects the engine can instantiate.
#[derive(Default)]
pub struct EffectRegistry {
    builders: HashMap<String, EffectBuilder>,
}

impl EffectRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry with the built-in `gain` (`db`) and `lowpass` (`hz`, `q`) effects.
    pub fn with_builtin() -> Self {
        let mut registry = Self::new();
        registry.register(
            "gain",
            Box::new(|params, _| {
                let db = params.get("db").copied().unwrap_or(0.0);
                Ok(Box::new(GainEffect::new(Db(db))) as Box<dyn AudioEffect>)
            }),
        );
        registry.register(
            "lowpass",
            Box::new(|params, rate| {
                let hz = params.get("hz").copied().unwrap_or(1_000.0);
                let q = params.get("q").copied().unwrap_or(0.707);
                if hz <= 0.0 || hz >= rate.0 as f32 / 2.0 || q <= 0.0 {
                    return Err("cutoff or q out of range".to_owned());
                }
                Ok(Box::new(LowPass::new(Hz(hz), q, rate)) as Box<dyn AudioEffect>)
            }),
        );
        registry
    }

    /// Registers (or replaces) a builder.
    pub fn register(&mut self, kind: impl Into<String>, builder: EffectBuilder) {
        self.builders.insert(kind.into(), builder);
    }

    pub(crate) fn create(
        &self,
        slot: &EffectSlot,
        rate: SampleRate,
    ) -> Result<Box<dyn AudioEffect>, CompileError> {
        let builder = self
            .builders
            .get(&slot.kind.0)
            .ok_or_else(|| CompileError::UnknownEffect(slot.kind.0.clone()))?;
        builder(&slot.params, rate).map_err(|message| CompileError::EffectFailed {
            kind: slot.kind.0.clone(),
            message,
        })
    }
}
```

`src/chain.rs` (above its tests):

```rust
//! A compiled effect chain with channel handling and latency compensation.

use infamous_domain::EffectSlot;
use infamous_dsp::{AudioEffect, ChannelSupport, DelayLine};
use infamous_units::SampleRate;

use crate::planar::Planar;
use crate::registry::{CompileError, EffectRegistry};

struct Stage {
    copies: Vec<Box<dyn AudioEffect>>,
    widen_before: bool,
    channels: usize,
}

/// The effects of one chain, ready to run on the audio thread.
pub(crate) struct ChainRuntime {
    stages: Vec<Stage>,
    out_channels: usize,
    latency: u32,
    delay: Vec<DelayLine>,
}

impl ChainRuntime {
    /// Instantiates the non-bypassed slots for a signal with `in_channels` channels.
    pub fn build(
        slots: &[&EffectSlot],
        in_channels: usize,
        registry: &EffectRegistry,
        rate: SampleRate,
    ) -> Result<Self, CompileError> {
        let mut channels = in_channels;
        let mut latency = 0;
        let mut stages = Vec::new();
        for slot in slots.iter().filter(|s| !s.bypassed) {
            let first = registry.create(slot, rate)?;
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
                ChannelSupport::MonoOnly => (vec![first, registry.create(slot, rate)?], false),
            };
            stages.push(Stage { copies, widen_before, channels });
        }
        Ok(Self { stages, out_channels: channels, latency, delay: Vec::new() })
    }

    /// Adds a fixed delay after the chain so that stems with less latency stay aligned.
    pub fn set_pdc(&mut self, frames: u32) {
        self.delay = if frames == 0 {
            Vec::new()
        } else {
            (0..self.out_channels).map(|_| DelayLine::new(frames as usize)).collect()
        };
    }

    /// Latency of the effects.
    pub fn latency(&self) -> u32 {
        self.latency
    }

    /// Effects latency plus compensation delay.
    pub fn total_latency(&self) -> u32 {
        self.latency + self.delay.first().map_or(0, |d| d.delay() as u32)
    }

    /// Channel count after the chain.
    pub fn out_channels(&self) -> usize {
        self.out_channels
    }

    /// Clears the state of every effect and delay.
    pub fn reset(&mut self) {
        for stage in &mut self.stages {
            for effect in &mut stage.copies {
                effect.reset();
            }
        }
        for line in &mut self.delay {
            line.reset();
        }
    }

    /// Runs the chain in place on the first `frames` frames of `buf`.
    pub fn process(&mut self, buf: &mut Planar, frames: usize) {
        for stage in &mut self.stages {
            let (a, b) = buf.pair(frames);
            if stage.widen_before {
                b.copy_from_slice(a);
            }
            match stage.copies.as_mut_slice() {
                [one] if stage.channels == 2 => one.process(&mut [&mut *a, &mut *b]),
                [one] => one.process(&mut [&mut *a]),
                [first, second] => {
                    first.process(&mut [&mut *a]);
                    second.process(&mut [&mut *b]);
                }
                _ => {}
            }
        }
        if !self.delay.is_empty() {
            let (a, b) = buf.pair(frames);
            self.delay[0].process(a);
            if self.out_channels == 2 {
                self.delay[1].process(b);
            }
        }
    }
}
```

`src/input.rs`:

```rust
//! Where a voice gets its frames from: the stream of a worker thread (live) or a direct reader
//! (offline).

use infamous_application::SourceReader;
use infamous_units::FrameCount;

/// A source of interleaved frames for one stem.
pub(crate) trait StemInput: Send {
    /// Channels of the delivered frames (1 or 2).
    fn channels(&self) -> usize;

    /// Writes up to `frames` interleaved frames into `out` and returns how many were delivered;
    /// the caller silences the rest. Must not block, allocate or lock when used live.
    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize;

    /// Repositions the input at `start`, optionally looping over `[start, end)`.
    fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>);

    /// Whether at least `min_frames` are buffered (or the source has ended).
    fn ready(&mut self, min_frames: usize) -> bool;
}

/// Frames that can be read from `position` before the loop wraps.
pub(crate) fn run_length(position: u64, loop_region: Option<(u64, u64)>, want: usize) -> usize {
    match loop_region {
        Some((_, end)) if position < end => (end - position).min(want as u64) as usize,
        _ => want,
    }
}

/// Position after reading up to the loop end.
pub(crate) fn wrap(position: u64, loop_region: Option<(u64, u64)>) -> u64 {
    match loop_region {
        Some((start, end)) if position == end => start,
        _ => position,
    }
}

/// Reads straight from a [`SourceReader`]; used by offline renders and tests.
pub(crate) struct DirectInput {
    reader: Box<dyn SourceReader>,
    channels: usize,
    position: u64,
    loop_region: Option<(u64, u64)>,
}

impl DirectInput {
    pub fn new(reader: Box<dyn SourceReader>) -> Self {
        let channels = reader.info().channels.count();
        Self { reader, channels, position: 0, loop_region: None }
    }
}

impl StemInput for DirectInput {
    fn channels(&self) -> usize {
        self.channels
    }

    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        let ch = self.channels;
        let mut done = 0;
        while done < frames {
            let limit = run_length(self.position, self.loop_region, frames - done);
            let slice = &mut out[done * ch..(done + limit) * ch];
            let read = self.reader.read(FrameCount(self.position), slice).unwrap_or(0);
            done += read;
            self.position += read as u64;
            if read < limit {
                break;
            }
            self.position = wrap(self.position, self.loop_region);
        }
        done
    }

    fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>) {
        self.position = start;
        self.loop_region = loop_region;
    }

    fn ready(&mut self, _min_frames: usize) -> bool {
        true
    }
}
```

`src/memory.rs`:

```rust
//! In-memory sources for tests, tools and offline use.

use std::collections::HashMap;
use std::sync::Arc;

use infamous_application::{PortError, SourceInfo, SourceOpener, SourceReader};
use infamous_domain::{CacheKey, Channels};
use infamous_units::{FrameCount, SampleRate};

/// A [`SourceOpener`] over interleaved samples held in memory.
#[derive(Debug, Default, Clone)]
pub struct MemorySourceOpener {
    sources: HashMap<CacheKey, (SourceInfo, Arc<Vec<f32>>)>,
}

impl MemorySourceOpener {
    /// An opener without sources.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a source from interleaved samples.
    pub fn insert(&mut self, key: CacheKey, channels: Channels, rate: SampleRate, interleaved: Vec<f32>) {
        let frames = FrameCount((interleaved.len() / channels.count()) as u64);
        let info = SourceInfo { frames, channels, sample_rate: rate };
        self.sources.insert(key, (info, Arc::new(interleaved)));
    }
}

struct MemoryReader {
    info: SourceInfo,
    data: Arc<Vec<f32>>,
}

impl SourceReader for MemoryReader {
    fn info(&self) -> SourceInfo {
        self.info
    }

    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError> {
        let ch = self.info.channels.count();
        let begin = (start.0 as usize).saturating_mul(ch);
        if begin >= self.data.len() {
            return Ok(0);
        }
        let n = (out.len().min(self.data.len() - begin) / ch) * ch;
        out[..n].copy_from_slice(&self.data[begin..begin + n]);
        Ok(n / ch)
    }
}

impl SourceOpener for MemorySourceOpener {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        let (info, data) = self
            .sources
            .get(key)
            .ok_or_else(|| PortError(format!("no source {}", key.0)))?;
        Ok(Box::new(MemoryReader { info: *info, data: Arc::clone(data) }))
    }
}
```

`src/voice.rs`:

```rust
//! One stem at run time: input, trim, chain, fader and pan, summed into the bus.

use infamous_domain::{StemId, StemMix, StemSpec};
use infamous_dsp::{balance_gains, mono_gains, Ramp};

use crate::chain::ChainRuntime;
use crate::input::StemInput;
use crate::planar::Planar;

pub(crate) struct Voice {
    pub id: StemId,
    /// Length of the source in frames (for transport end and underrun accounting).
    pub length: u64,
    /// Frames delivered by the input in the last block.
    pub last_delivered: usize,
    input: Box<dyn StemInput>,
    in_channels: usize,
    trim: Ramp,
    level: Ramp,
    pan: Ramp,
    compensate: bool,
    chain: Box<ChainRuntime>,
    scratch: Planar,
    interleaved: Vec<f32>,
    ramp_frames: u32,
}

fn trim_gain(mix: &StemMix) -> f32 {
    mix.trim.to_linear() * if mix.polarity_inverted { -1.0 } else { 1.0 }
}

fn level_gain(mix: &StemMix, audible: bool) -> f32 {
    if audible { mix.fader.to_linear() } else { 0.0 }
}

impl Voice {
    pub fn new(
        spec: &StemSpec,
        audible: bool,
        input: Box<dyn StemInput>,
        chain: ChainRuntime,
        compensate: bool,
        max_block: usize,
        ramp_frames: u32,
    ) -> Self {
        let in_channels = input.channels();
        Self {
            id: spec.id,
            length: spec.frames.0,
            last_delivered: 0,
            input,
            in_channels,
            trim: Ramp::new(trim_gain(&spec.mix)),
            level: Ramp::new(level_gain(&spec.mix, audible)),
            pan: Ramp::new(spec.mix.pan),
            compensate,
            chain: Box::new(chain),
            scratch: Planar::new(max_block),
            interleaved: vec![0.0; max_block * 2],
            ramp_frames,
        }
    }

    pub fn latency(&self) -> u32 {
        self.chain.total_latency()
    }

    pub fn set_mix(&mut self, mix: &StemMix, audible: bool) {
        self.trim.set_target(trim_gain(mix), self.ramp_frames);
        self.level.set_target(level_gain(mix, audible), self.ramp_frames);
        self.pan.set_target(mix.pan, self.ramp_frames);
    }

    pub fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>) {
        self.input.restart(start, loop_region);
        self.chain.reset();
    }

    pub fn ready(&mut self, min_frames: usize) -> bool {
        self.input.ready(min_frames)
    }

    /// Mixes `frames` frames into `bus` (which accumulates).
    pub fn process_block(&mut self, frames: usize, bus: &mut Planar) {
        let ch = self.in_channels;
        let got = self.input.pull(&mut self.interleaved, frames);
        self.last_delivered = got;
        self.interleaved[got * ch..frames * ch].fill(0.0);
        {
            let (l, r) = self.scratch.pair(frames);
            for i in 0..frames {
                let g = self.trim.next();
                l[i] = self.interleaved[i * ch] * g;
                if ch == 2 {
                    r[i] = self.interleaved[i * ch + 1] * g;
                }
            }
        }
        self.chain.process(&mut self.scratch, frames);
        let out_ch = self.chain.out_channels();
        let ramping = !self.pan.is_idle();
        let (sl, sr) = self.scratch.pair(frames);
        let (bl, br) = bus.pair(frames);
        let fixed_mono = mono_gains(self.pan.value(), self.compensate);
        let fixed_balance = balance_gains(self.pan.value());
        for i in 0..frames {
            let level = self.level.next();
            let pan = self.pan.next();
            if out_ch == 1 {
                let (gl, gr) = if ramping { mono_gains(pan, self.compensate) } else { fixed_mono };
                let x = sl[i] * level;
                bl[i] += x * gl;
                br[i] += x * gr;
            } else {
                let g = if ramping { balance_gains(pan) } else { fixed_balance };
                let (a, b) = (sl[i] * level, sr[i] * level);
                bl[i] += a * g.l_from_l + b * g.l_from_r;
                br[i] += b * g.r_from_r + a * g.r_from_l;
            }
        }
    }
}
```

`src/core.rs` (above its tests):

```rust
//! The mixing core shared by live playback and offline render.

use infamous_dsp::TruePeakLimiter;

use crate::chain::ChainRuntime;
use crate::planar::Planar;
use crate::voice::Voice;

/// Master chain and the optional safety limiter.
pub(crate) struct MasterRuntime {
    pub chain: Box<ChainRuntime>,
    pub limiter: Option<TruePeakLimiter>,
}

impl MasterRuntime {
    pub fn latency(&self) -> u32 {
        self.chain.total_latency() + self.limiter.as_ref().map_or(0, TruePeakLimiter::latency)
    }
}

/// Voices, master and the bus. `process_block` is the only real-time entry point.
// `Vec<Box<Voice>>` on purpose: a voice added or retired on the audio thread moves as a pointer;
// an unboxed `Vec<Voice>` would have to box a removed voice there, which allocates.
#[allow(clippy::vec_box)]
pub(crate) struct RealtimeCore {
    /// Boxed so that voices can be handed over and retired without moving large structs.
    pub voices: Vec<Box<Voice>>,
    pub master: MasterRuntime,
    bus: Planar,
    max_block: usize,
}

impl RealtimeCore {
    #[allow(clippy::vec_box)] // see the struct
    pub fn new(voices: Vec<Box<Voice>>, master: MasterRuntime, max_block: usize) -> Self {
        Self { voices, master, bus: Planar::new(max_block), max_block }
    }

    /// Total latency from source frame to output frame.
    pub fn latency(&self) -> u32 {
        self.voices.iter().map(|v| v.latency()).max().unwrap_or(0) + self.master.latency()
    }

    /// Renders `frames` (≤ the maximum block) of interleaved stereo into `out`.
    pub fn process_block(&mut self, out: &mut [f32], frames: usize) {
        debug_assert!(frames <= self.max_block);
        self.bus.clear(frames);
        for voice in &mut self.voices {
            voice.process_block(frames, &mut self.bus);
        }
        self.master.chain.process(&mut self.bus, frames);
        let (l, r) = self.bus.pair(frames);
        if let Some(limiter) = self.master.limiter.as_mut() {
            limiter.process(&mut [&mut *l, &mut *r]);
        }
        for i in 0..frames {
            out[2 * i] = l[i];
            out[2 * i + 1] = r[i];
        }
    }
}
```

`src/compile.rs`:

```rust
//! Turns a `GraphSpec` into voices and a master.

use infamous_domain::{EffectSlot, GraphSpec, StemSpec};
use infamous_dsp::TruePeakLimiter;

use crate::chain::ChainRuntime;
use crate::core::MasterRuntime;
use crate::input::StemInput;
use crate::registry::{CompileError, EffectRegistry};
use crate::voice::Voice;

/// Limiter settings of the safety stage.
pub(crate) const LIMITER_LOOKAHEAD_MS: f32 = 1.0;
pub(crate) const LIMITER_RELEASE_MS: f32 = 100.0;

pub(crate) struct CompileContext<'a> {
    pub registry: &'a EffectRegistry,
    pub max_block: usize,
    pub ramp_frames: u32,
}

/// Effects chain of a stem: input slots followed by insert slots.
pub(crate) fn stem_chain(stem: &StemSpec, ctx: &CompileContext<'_>, rate: infamous_units::SampleRate) -> Result<ChainRuntime, CompileError> {
    let slots: Vec<&EffectSlot> = stem.input_slots.iter().chain(stem.insert_slots.iter()).collect();
    ChainRuntime::build(&slots, stem.channels.count(), ctx.registry, rate)
}

/// Opens the input of one stem (a stream for live playback, a direct reader for offline render).
pub(crate) type MakeInput<'a> = dyn FnMut(&StemSpec) -> Result<Box<dyn StemInput>, CompileError> + 'a;

/// Builds every voice; latency compensation is applied so all stems stay aligned.
#[allow(clippy::vec_box)] // boxed on purpose, see `RealtimeCore::voices`
pub(crate) fn build_voices(
    spec: &GraphSpec,
    ctx: &CompileContext<'_>,
    make_input: &mut MakeInput<'_>,
) -> Result<Vec<Box<Voice>>, CompileError> {
    spec.validate()?;
    let any_solo = spec.any_solo();
    let mut chains = Vec::with_capacity(spec.stems.len());
    for stem in &spec.stems {
        chains.push(stem_chain(stem, ctx, spec.sample_rate)?);
    }
    let longest = chains.iter().map(ChainRuntime::latency).max().unwrap_or(0);
    let mut voices = Vec::with_capacity(spec.stems.len());
    for (stem, mut chain) in spec.stems.iter().zip(chains) {
        chain.set_pdc(longest - chain.latency());
        let input = make_input(stem)?;
        voices.push(Box::new(Voice::new(
            stem,
            stem.mix.audible(any_solo),
            input,
            chain,
            spec.mono_pan_compensation,
            ctx.max_block,
            ctx.ramp_frames,
        )));
    }
    Ok(voices)
}

/// Builds the master chain and, for live playback, the safety limiter.
pub(crate) fn build_master(
    spec: &GraphSpec,
    ctx: &CompileContext<'_>,
    with_limiter: bool,
) -> Result<MasterRuntime, CompileError> {
    let slots: Vec<&EffectSlot> = spec.master.slots.iter().collect();
    let chain = ChainRuntime::build(&slots, 2, ctx.registry, spec.sample_rate)?;
    let limiter = with_limiter.then(|| {
        let mut limiter = TruePeakLimiter::new(
            spec.sample_rate,
            2,
            spec.master.ceiling,
            LIMITER_LOOKAHEAD_MS,
            LIMITER_RELEASE_MS,
        );
        limiter.set_enabled(spec.master.safety_limiter);
        limiter
    });
    Ok(MasterRuntime { chain: Box::new(chain), limiter })
}
```

`src/render.rs` (above its tests):

```rust
//! Offline render through the same core, without a device.

use std::sync::Arc;

use infamous_application::{
    CancelToken, OfflineRenderer, PortError, RenderRequest, RenderSink, SourceOpener,
};
use infamous_units::FrameCount;

use crate::compile::{CompileContext, build_master, build_voices};
use crate::core::RealtimeCore;
use crate::input::DirectInput;
use crate::registry::{CompileError, EffectRegistry};

const MAX_BLOCK: usize = 4_096;
const RAMP_FRAMES: u32 = 240;

/// Renders graphs offline; the safety limiter is not part of an export.
pub struct OfflineEngine {
    registry: EffectRegistry,
    opener: Arc<dyn SourceOpener>,
}

impl OfflineEngine {
    /// An engine resolving effects through `registry` and sources through `opener`.
    pub fn new(registry: EffectRegistry, opener: Arc<dyn SourceOpener>) -> Self {
        Self { registry, opener }
    }
}

impl OfflineRenderer for OfflineEngine {
    fn render(
        &self,
        request: &RenderRequest<'_>,
        sink: &mut dyn RenderSink,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(FrameCount),
    ) -> Result<FrameCount, PortError> {
        let spec = request.spec;
        let ctx = CompileContext { registry: &self.registry, max_block: MAX_BLOCK, ramp_frames: RAMP_FRAMES };
        let opener = &self.opener;
        let voices = build_voices(spec, &ctx, &mut |stem| {
            let reader = opener
                .open(&stem.source)
                .map_err(|e| CompileError::Source { stem: stem.id, message: e.0 })?;
            let info = reader.info();
            if info.channels != stem.channels {
                return Err(CompileError::Source {
                    stem: stem.id,
                    message: format!("source has {:?}, the stem says {:?}", info.channels, stem.channels),
                });
            }
            Ok(Box::new(DirectInput::new(reader)))
        })
        .map_err(|e| PortError(e.to_string()))?;
        let master = build_master(spec, &ctx, false).map_err(|e| PortError(e.to_string()))?;
        let mut core = RealtimeCore::new(voices, master, MAX_BLOCK);
        for voice in &mut core.voices {
            voice.restart(request.start.0, None);
        }

        let latency = u64::from(core.latency());
        let total = request.end.0.saturating_sub(request.start.0);
        let block = (request.block_frames as usize).clamp(1, MAX_BLOCK);
        let mut out = vec![0.0_f32; block * 2];
        let mut to_drop = latency;
        let mut remaining = total + latency;
        let mut written = 0_u64;
        while remaining > 0 {
            if cancel.is_cancelled() {
                return Err(PortError("render cancelled".into()));
            }
            let frames = (remaining as usize).min(block);
            core.process_block(&mut out, frames);
            remaining -= frames as u64;
            let skip = (to_drop as usize).min(frames);
            to_drop -= skip as u64;
            if skip < frames {
                sink.write(&out[skip * 2..frames * 2])?;
                written += (frames - skip) as u64;
                progress(FrameCount(written));
            }
        }
        Ok(FrameCount(written))
    }
}
```

- [x] **Step 5: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS (render tests, chain tests, the no-allocation test and the golden tests). If a
golden case fails by more than `1e-5`, print the case and the index of the largest difference;
a difference that grows with the sample index points to a pan-law formula error, not rounding.

- [x] **Step 6: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check && cargo deny check`
Expected: clean.

```bash
git add Cargo.toml Cargo.lock crates/adapters/engine
git commit -m "feat(engine): add chains, voices, master and the offline renderer with golden tests"
```
