# Phase 4 — Engine core, live transport and live changes

> This is Tasks 7–9. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`../2026-10-15-audio-engine.md`](../2026-10-15-audio-engine.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../specs/2026-10-15-audio-engine-design.md).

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

- [ ] **Step 1: Crate skeleton and shared test helpers**

Root `Cargo.toml`: add `"crates/adapters/engine"` to `members`;
`infamous-adapter-engine = { path = "crates/adapters/engine" }`, `rtrb = "0.3"`,
`assert_no_alloc = "1"` to `[workspace.dependencies]` (resolve per the Global Constraints).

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

- [ ] **Step 2: Write the failing tests**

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

- [ ] **Step 3: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile (modules not implemented).

- [ ] **Step 4: Implement the building blocks**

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
pub(crate) struct RealtimeCore {
    /// Boxed so that voices can be handed over and retired without moving large structs.
    pub voices: Vec<Box<Voice>>,
    pub master: MasterRuntime,
    bus: Planar,
    max_block: usize,
}

impl RealtimeCore {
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

/// Builds every voice; latency compensation is applied so all stems stay aligned.
pub(crate) fn build_voices(
    spec: &GraphSpec,
    ctx: &CompileContext<'_>,
    make_input: &mut dyn FnMut(&StemSpec) -> Result<Box<dyn StemInput>, CompileError>,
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

- [ ] **Step 5: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS (render tests, chain tests, the no-allocation test and the golden tests). If a
golden case fails by more than `1e-5`, print the case and the index of the largest difference;
a difference that grows with the sample index points to a pan-law formula error, not rounding.

- [ ] **Step 6: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check && cargo deny check`
Expected: clean.

```bash
git add Cargo.toml Cargo.lock crates/adapters/engine
git commit -m "feat(engine): add chains, voices, master and the offline renderer with golden tests"
```

---

---
### Task 8: Streams, prefetch readers and the live transport (play, pause, seek, loop)

**Files:**
- Create: `crates/adapters/engine/src/ring.rs`, `prefetch.rs`, `transport.rs`, `live.rs`
- Modify: `crates/adapters/engine/src/lib.rs`, `src/testing.rs`

**Interfaces:**
- Consumes: Task 7 (`StemInput`, `Voice`, `RealtimeCore`, `compile`, `MemorySourceOpener`).
- Produces (crate-internal unless noted):
  - `ring::{FrameProducer, FrameConsumer, frame_ring(capacity) -> (FrameProducer, FrameConsumer),
    message_ring::<T>(capacity)}` — thin wrappers over `rtrb` (API isolation).
  - `Prefetcher::new(threads: usize)`; `open_stream(&Prefetcher, Box<dyn SourceReader>, ring_frames: usize) -> StreamInput`
    (implements `StemInput`).
  - `Transport` (position/loop/phase state machine, see Step 3) and `advance(position, frames, loop, length) -> u64`.
  - `Shared` telemetry: `position: AtomicU64`, `playing: AtomicBool`, `underruns: AtomicU64`,
    `xruns: AtomicU64`, `dsp_load_bits: AtomicU32`.
  - `LiveCore::new(core: RealtimeCore, messages: MessageConsumer, shared: Arc<Shared>, length: u64, fade_frames: u32)`,
    `process(&mut self, out: &mut [f32], frames: usize)` (any `frames`, chunked internally),
    `Message::{Play, Pause, Seek(u64), SetLoop(Option<(u64, u64)>)}`.

- [ ] **Step 1: Test helpers and the failing tests**

Append to `src/testing.rs`:

```rust
use std::time::{Duration, Instant};

use infamous_application::{SourceInfo, SourceOpener, SourceReader};

/// Wraps an opener so that every read sleeps, to provoke underruns.
pub struct SlowOpener {
    pub inner: MemorySourceOpener,
    pub delay: Duration,
}

struct SlowReader {
    inner: Box<dyn SourceReader>,
    delay: Duration,
}

impl SourceReader for SlowReader {
    fn info(&self) -> SourceInfo {
        self.inner.info()
    }

    fn read(&mut self, start: FrameCount, out: &mut [f32]) -> Result<usize, PortError> {
        std::thread::sleep(self.delay);
        self.inner.read(start, out)
    }
}

impl SourceOpener for SlowOpener {
    fn open(&self, key: &CacheKey) -> Result<Box<dyn SourceReader>, PortError> {
        Ok(Box::new(SlowReader { inner: self.inner.open(key)?, delay: self.delay }))
    }
}

/// Polls `condition` for up to two seconds.
pub fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    false
}
```

`src/transport.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advance_wraps_exactly_at_the_loop_end() {
        let region = Some((1_000, 3_000));
        assert_eq!(advance(2_998, 5, region, 10_000), 1_003);
        assert_eq!(advance(1_000, 2_000, region, 10_000), 1_000);
        assert_eq!(advance(1_000, 4_500, region, 10_000), 1_500);
    }

    #[test]
    fn advance_ignores_a_loop_that_is_already_behind() {
        assert_eq!(advance(5_000, 100, Some((1_000, 3_000)), 10_000), 5_100);
    }

    #[test]
    fn advance_stops_at_the_end_without_a_loop() {
        assert_eq!(advance(9_990, 100, None, 10_000), 10_000);
        assert_eq!(advance(10_000, 100, None, 10_000), 10_000);
    }
}
```

`src/live.rs` (tests only for now):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::*;
    use infamous_domain::Channels;

    /// A live core over memory sources; blocks are 256 frames.
    struct Rig {
        core: LiveCore,
        messages: MessageProducer,
        shared: Arc<Shared>,
        _prefetcher: Prefetcher,
    }

    fn rig(stems: Vec<(&str, Channels, Vec<f32>)>, configure: impl FnOnce(&mut infamous_domain::GraphSpec)) -> Rig {
        rig_with(stems, configure, None, 16_384)
    }

    fn rig_with(
        stems: Vec<(&str, Channels, Vec<f32>)>,
        configure: impl FnOnce(&mut infamous_domain::GraphSpec),
        delay: Option<Duration>,
        ring_frames: usize,
    ) -> Rig {
        let mut specs = Vec::new();
        for (i, (key, channels, data)) in stems.iter().enumerate() {
            specs.push(stem(i as u32 + 1, key, *channels, (data.len() / channels.count()) as u64));
        }
        let mut spec = graph(specs);
        configure(&mut spec);
        let memory = opener(stems);
        let opener: Arc<dyn SourceOpener> = match delay {
            Some(delay) => Arc::new(SlowOpener { inner: memory, delay }),
            None => Arc::new(memory),
        };
        let prefetcher = Prefetcher::new(2);
        let registry = EffectRegistry::with_builtin();
        let ctx = CompileContext { registry: &registry, max_block: 512, ramp_frames: 240 };
        let voices = build_voices(&spec, &ctx, &mut |s| {
            let reader = opener.open(&s.source).map_err(|e| crate::CompileError::Source { stem: s.id, message: e.0 })?;
            Ok(Box::new(open_stream(&prefetcher, reader, ring_frames)))
        })
        .unwrap();
        let master = build_master(&spec, &ctx, true).unwrap();
        let core = RealtimeCore::new(voices, master, 512);
        let (producer, consumer) = message_ring(64);
        let shared = Arc::new(Shared::default());
        let length = spec.length().0;
        let core = LiveCore::new(core, consumer, Arc::clone(&shared), length, 240);
        Rig { core, messages: producer, shared, _prefetcher: prefetcher }
    }

    impl Rig {
        fn send(&mut self, m: Message) {
            assert!(self.messages.push(m).is_ok());
        }

        /// Renders `blocks` blocks of 256 frames and returns the interleaved output.
        fn run(&mut self, blocks: usize) -> Vec<f32> {
            let mut all = Vec::new();
            let mut out = vec![0.0_f32; 512];
            for _ in 0..blocks {
                self.core.process(&mut out, 256);
                all.extend_from_slice(&out);
            }
            all
        }

        fn left(out: &[f32]) -> Vec<f32> {
            out.iter().step_by(2).copied().collect()
        }
    }

    fn quiet_ramp(frames: usize) -> Vec<f32> {
        // Values below the limiter ceiling so the safety limiter stays out of the way.
        ramp_signal(frames).into_iter().map(|v| v * 0.5).collect()
    }

    #[test]
    fn playing_reproduces_the_source_after_the_latency() {
        let src = quiet_ramp(300_000);
        let mut r = rig(vec![("a", Channels::Mono, src)], |_| {});
        r.send(Message::Play);
        // Wait for the streams to fill and the fade-in to finish.
        let out = {
            let mut collected = Vec::new();
            assert!(wait_until(|| {
                collected = r.run(40);
                Rig::left(&collected).iter().any(|v| *v != 0.0)
            }));
            let mut more = r.run(40);
            collected.append(&mut more);
            collected
        };
        let left = Rig::left(&out);
        // After the 5 ms fade-in, consecutive samples are consecutive source frames.
        let tail = &left[left.len() - 2_000..];
        for pair in tail.windows(2) {
            assert!((pair[1] - pair[0] - 0.5e-6).abs() < 1e-8, "{} -> {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn seek_lands_on_the_requested_frame() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(300_000))], |_| {});
        r.send(Message::Seek(50_000));
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(20);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        let more = r.run(20);
        let left = Rig::left(&more);
        let first_frame = (left[left.len() - 1_000] / 0.5e-6).round() as u64;
        assert!(first_frame >= 50_000, "played frame {first_frame}");
        assert!(first_frame < 50_000 + 20_000, "played frame {first_frame}");
    }

    #[test]
    fn the_loop_wraps_without_a_gap() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(10_000))], |_| {});
        r.send(Message::SetLoop(Some((1_000, 3_000))));
        r.send(Message::Seek(1_000));
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(30);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        let out = r.run(80);
        let left = Rig::left(&out);
        let mut wraps = 0;
        for pair in left[500..].windows(2) {
            let step = pair[1] - pair[0];
            if (step - 0.5e-6).abs() < 1e-8 {
                continue;
            }
            // The only other allowed step is the jump from frame 2999 back to 1000.
            assert!((pair[0] - 2_999.0 * 0.5e-6).abs() < 1e-7, "unexpected jump {} -> {}", pair[0], pair[1]);
            assert!((pair[1] - 1_000.0 * 0.5e-6).abs() < 1e-7, "unexpected jump {} -> {}", pair[0], pair[1]);
            wraps += 1;
        }
        assert!(wraps >= 3, "wraps {wraps}");
    }

    #[test]
    fn seek_beyond_the_end_clamps_and_stops() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(10_000))], |_| {});
        r.send(Message::Play);
        r.run(10);
        r.send(Message::Seek(1_000_000));
        let out = r.run(60);
        assert_eq!(r.shared.position.load(Ordering::Relaxed), 10_000);
        assert!(!r.shared.playing.load(Ordering::Relaxed));
        assert!(Rig::left(&out)[out.len() / 2 - 512..].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn short_stem_plays_silence_after_its_end() {
        let mut r = rig(
            vec![("s", Channels::Mono, vec![0.2; 1_000]), ("l", Channels::Mono, vec![0.1; 20_000])],
            |_| {},
        );
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(10);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        let more = Rig::left(&r.run(30));
        // Once the short stem has ended only the long one (0.1) remains.
        let tail = &more[more.len() - 512..];
        assert!(tail.iter().all(|v| (*v - 0.1).abs() < 1e-6), "{:?}", &tail[..4]);
    }

    #[test]
    fn pausing_stops_consuming_and_resuming_continues_in_place() {
        let mut r = rig(vec![("a", Channels::Mono, quiet_ramp(300_000))], |_| {});
        r.send(Message::Play);
        let mut out = Vec::new();
        assert!(wait_until(|| {
            out = r.run(10);
            Rig::left(&out).iter().any(|v| *v != 0.0)
        }));
        r.run(20);
        r.send(Message::Pause);
        r.run(10); // fade-out
        let paused_at = r.shared.position.load(Ordering::Relaxed);
        let silent = r.run(10);
        assert!(silent.iter().all(|v| *v == 0.0));
        assert_eq!(r.shared.position.load(Ordering::Relaxed), paused_at);
        r.send(Message::Play);
        let resumed = Rig::left(&r.run(30));
        let tail = &resumed[resumed.len() - 256..];
        let frame = (tail[0] / 0.5e-6).round() as u64;
        assert!(frame >= paused_at, "resumed at {frame}, paused at {paused_at}");
    }

    #[test]
    fn a_slow_source_is_counted_as_underruns_and_playback_continues() {
        let mut r = rig_with(
            vec![("a", Channels::Mono, quiet_ramp(200_000))],
            |_| {},
            Some(Duration::from_millis(20)),
            1_024,
        );
        r.send(Message::Play);
        let out = {
            let mut all = Vec::new();
            for _ in 0..80 {
                all.extend(r.run(1));
                std::thread::sleep(Duration::from_millis(3));
            }
            all
        };
        assert!(out.iter().all(|v| v.is_finite()));
        assert!(r.shared.underruns.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn live_processing_never_allocates() {
        use assert_no_alloc::assert_no_alloc;
        let mut r = rig(vec![("a", Channels::Stereo, vec![0.1; 40_000])], |_| {});
        r.send(Message::Play);
        let mut out = vec![0.0_f32; 512];
        assert!(wait_until(|| {
            r.core.process(&mut out, 256);
            out.iter().any(|v| *v != 0.0)
        }));
        r.send(Message::Seek(2_000));
        assert_no_alloc(|| {
            for _ in 0..30 {
                r.core.process(&mut out, 256);
            }
        });
    }
}
```

(The test binary's single global allocator is declared in `src/testing.rs` since Task 7.)

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine`
Expected: FAIL to compile (`LiveCore`, `Prefetcher`, … not found).

- [ ] **Step 3: Implement**

`src/lib.rs`: add `mod live; mod prefetch; mod ring; mod transport;`.
Root `Cargo.toml` needs no change.

`src/ring.rs` (all `rtrb` calls live here):

```rust
//! Lock-free single-producer single-consumer queues (thin wrappers around `rtrb`).

use rtrb::{Consumer, Producer, RingBuffer};

/// Producing side of a sample ring.
pub(crate) type FrameProducer = Producer<f32>;
/// Consuming side of a sample ring.
pub(crate) type FrameConsumer = Consumer<f32>;

/// A ring of `capacity` samples.
pub(crate) fn frame_ring(capacity: usize) -> (FrameProducer, FrameConsumer) {
    RingBuffer::new(capacity)
}

/// A queue of `capacity` messages.
pub(crate) fn queue<T>(capacity: usize) -> (Producer<T>, Consumer<T>) {
    RingBuffer::new(capacity)
}

/// Copies `n` readable samples into `out` and consumes them; returns how many were copied.
pub(crate) fn read_into(consumer: &mut FrameConsumer, out: &mut [f32]) -> usize {
    let n = out.len().min(consumer.slots());
    if n == 0 {
        return 0;
    }
    match consumer.read_chunk(n) {
        Ok(chunk) => {
            let (first, second) = chunk.as_slices();
            out[..first.len()].copy_from_slice(first);
            out[first.len()..first.len() + second.len()].copy_from_slice(second);
            chunk.commit_all();
            n
        }
        Err(_) => 0,
    }
}

/// Discards up to `n` readable samples; returns how many were discarded.
pub(crate) fn discard(consumer: &mut FrameConsumer, n: usize) -> usize {
    let n = n.min(consumer.slots());
    if n == 0 {
        return 0;
    }
    match consumer.read_chunk(n) {
        Ok(chunk) => {
            chunk.commit_all();
            n
        }
        Err(_) => 0,
    }
}
```

`src/prefetch.rs`:

```rust
//! Worker threads that keep one ring buffer per stem filled, and the consumer side of a stream.
//!
//! Seeking works with a generation counter: the consumer asks the reader to restart and then
//! discards exactly the samples that were pushed before the reader acknowledged the restart
//! (`boundary - popped`), so no stale audio can leak into the new position.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use infamous_application::SourceReader;
use infamous_units::FrameCount;
use rtrb::{Consumer, Producer};

use crate::input::{StemInput, run_length, wrap};
use crate::ring::{FrameConsumer, FrameProducer, discard, frame_ring, queue, read_into};

const READ_CHUNK_FRAMES: usize = 4_096;
const COMMAND_QUEUE: usize = 8;

enum ReaderCommand {
    Restart { generation: u32, start: u64, loop_region: Option<(u64, u64)> },
}

#[derive(Default)]
struct StreamShared {
    ack_generation: AtomicU32,
    boundary: AtomicU64,
    end_generation: AtomicU32,
    closed: AtomicBool,
}

struct ReaderJob {
    reader: Box<dyn SourceReader>,
    producer: FrameProducer,
    commands: Consumer<ReaderCommand>,
    shared: Arc<StreamShared>,
    channels: usize,
    position: u64,
    loop_region: Option<(u64, u64)>,
    generation: u32,
    pushed_total: u64,
    scratch: Vec<f32>,
    at_end: bool,
}

impl ReaderJob {
    fn handle_commands(&mut self) {
        while let Ok(command) = self.commands.pop() {
            let ReaderCommand::Restart { generation, start, loop_region } = command;
            self.position = start;
            self.loop_region = loop_region.filter(|(_, end)| start < *end);
            self.generation = generation;
            self.at_end = false;
            self.shared.boundary.store(self.pushed_total, Ordering::Release);
            self.shared.ack_generation.store(generation, Ordering::Release);
        }
    }

    /// Fills the ring as far as possible; returns whether anything was pushed.
    fn service(&mut self) -> bool {
        self.handle_commands();
        if self.at_end {
            return false;
        }
        let ch = self.channels;
        let want = (self.producer.slots() / ch).min(READ_CHUNK_FRAMES);
        if want == 0 {
            return false;
        }
        self.scratch.resize(want * ch, 0.0);
        let mut frames = 0;
        while frames < want {
            let limit = run_length(self.position, self.loop_region, want - frames);
            let slice = &mut self.scratch[frames * ch..(frames + limit) * ch];
            let read = self.reader.read(FrameCount(self.position), slice).unwrap_or(0);
            frames += read;
            self.position += read as u64;
            if read < limit {
                self.at_end = true;
                self.shared.end_generation.store(self.generation, Ordering::Release);
                break;
            }
            self.position = wrap(self.position, self.loop_region);
        }
        for sample in &self.scratch[..frames * ch] {
            if self.producer.push(*sample).is_err() {
                break;
            }
        }
        self.pushed_total += (frames * ch) as u64;
        frames > 0
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type JobList = Arc<Mutex<Vec<ReaderJob>>>;

/// A small pool of reader threads.
pub(crate) struct Prefetcher {
    workers: Vec<JobList>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Prefetcher {
    pub fn new(thread_count: usize) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let mut workers = Vec::new();
        let mut threads = Vec::new();
        for _ in 0..thread_count.max(1) {
            let jobs: JobList = Arc::default();
            let (list, flag) = (Arc::clone(&jobs), Arc::clone(&stop));
            threads.push(std::thread::spawn(move || worker(&list, &flag)));
            workers.push(jobs);
        }
        Self { workers, stop, threads }
    }

    fn add(&self, job: ReaderJob) {
        if let Some(least) = self.workers.iter().min_by_key(|w| locked(w).len()) {
            locked(least).push(job);
        }
    }
}

fn worker(jobs: &JobList, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        let mut did_work = false;
        {
            let mut list = locked(jobs);
            list.retain(|job| !job.shared.closed.load(Ordering::Relaxed));
            for job in list.iter_mut() {
                did_work |= job.service();
            }
        }
        if !did_work {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Prefetcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
    }
}

/// The consumer side of one stem's ring; implements [`StemInput`].
pub(crate) struct StreamInput {
    consumer: FrameConsumer,
    commands: Producer<ReaderCommand>,
    shared: Arc<StreamShared>,
    channels: usize,
    generation: u32,
    popped_total: u64,
    syncing: bool,
    unsent: Option<ReaderCommand>,
    skip_debt: u64,
    capacity_samples: usize,
}

/// Creates a stream over `reader`, positioned at frame 0, with a ring of `ring_frames`.
pub(crate) fn open_stream(prefetcher: &Prefetcher, reader: Box<dyn SourceReader>, ring_frames: usize) -> StreamInput {
    let channels = reader.info().channels.count();
    let capacity_samples = ring_frames.max(READ_CHUNK_FRAMES / 4) * channels;
    let (producer, consumer) = frame_ring(capacity_samples);
    let (command_producer, command_consumer) = queue::<ReaderCommand>(COMMAND_QUEUE);
    let shared = Arc::new(StreamShared::default());
    prefetcher.add(ReaderJob {
        reader,
        producer,
        commands: command_consumer,
        shared: Arc::clone(&shared),
        channels,
        position: 0,
        loop_region: None,
        generation: 0,
        pushed_total: 0,
        scratch: Vec::new(),
        at_end: false,
    });
    let mut stream = StreamInput {
        consumer,
        commands: command_producer,
        shared,
        channels,
        generation: 0,
        popped_total: 0,
        syncing: false,
        unsent: None,
        skip_debt: 0,
        capacity_samples,
    };
    stream.restart(0, None);
    stream
}

impl Drop for StreamInput {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
    }
}

impl StreamInput {
    fn flush_command(&mut self) {
        if let Some(command) = self.unsent.take() {
            if let Err(rtrb::PushError::Full(command)) = self.commands.push(command) {
                self.unsent = Some(command);
            }
        }
    }

    /// Completes a pending restart once the reader acknowledged it; true when streaming.
    fn sync(&mut self) -> bool {
        self.flush_command();
        if !self.syncing {
            return true;
        }
        if self.unsent.is_some() || self.shared.ack_generation.load(Ordering::Acquire) != self.generation {
            return false;
        }
        let boundary = self.shared.boundary.load(Ordering::Acquire);
        let stale = boundary.saturating_sub(self.popped_total) as usize;
        let dropped = discard(&mut self.consumer, stale);
        self.popped_total += dropped as u64;
        self.syncing = false;
        true
    }
}

impl StemInput for StreamInput {
    fn channels(&self) -> usize {
        self.channels
    }

    fn pull(&mut self, out: &mut [f32], frames: usize) -> usize {
        if !self.sync() {
            return 0;
        }
        if self.skip_debt > 0 {
            let dropped = discard(&mut self.consumer, self.skip_debt as usize);
            self.popped_total += dropped as u64;
            self.skip_debt -= dropped as u64;
            if self.skip_debt > 0 {
                self.skip_debt += (frames * self.channels) as u64;
                return 0;
            }
        }
        let ch = self.channels;
        let take = (frames * ch).min(self.consumer.slots()) / ch * ch;
        let read = read_into(&mut self.consumer, &mut out[..take]);
        self.popped_total += read as u64;
        let delivered = read / ch;
        if delivered < frames {
            // Stay aligned in time: frames that arrive late are dropped when they show up.
            self.skip_debt += ((frames - delivered) * ch) as u64;
        }
        delivered
    }

    fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>) {
        self.generation = self.generation.wrapping_add(1);
        self.skip_debt = 0;
        self.syncing = true;
        self.unsent = Some(ReaderCommand::Restart { generation: self.generation, start, loop_region });
        self.flush_command();
    }

    fn ready(&mut self, min_frames: usize) -> bool {
        if !self.sync() {
            return false;
        }
        let needed = (min_frames * self.channels).min(self.capacity_samples / 2);
        self.consumer.slots() >= needed
            || self.shared.end_generation.load(Ordering::Acquire) == self.generation
    }
}
```

`src/transport.rs` (above its tests):

```rust
//! Transport state on the audio thread: position, loop, fades and phases.

use crate::input::wrap;

/// Position after playing `frames` frames from `position`.
pub(crate) fn advance(position: u64, frames: u64, loop_region: Option<(u64, u64)>, length: u64) -> u64 {
    let mut position = position;
    let mut remaining = frames;
    while remaining > 0 {
        match loop_region {
            Some((_, end)) if position < end => {
                let step = (end - position).min(remaining);
                position += step;
                remaining -= step;
                position = wrap(position, loop_region);
            }
            _ => {
                position = position.saturating_add(remaining);
                remaining = 0;
            }
        }
    }
    if loop_region.is_none() { position.min(length) } else { position }
}

/// What the transport will do once its fade-out has finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum After {
    /// Stop producing sound.
    Pause,
    /// Reposition, then keep playing once the streams are ready.
    Seek(u64),
    /// Reposition and stay paused (a pause arrived during the fade).
    SeekPaused(u64),
}

/// Phase of the transport state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Silent; streams keep their data.
    Paused,
    /// Producing sound.
    Running,
    /// Fading out before `After`.
    FadeOut(After),
    /// Playing was requested but streams are not ready yet; silent.
    Syncing,
}
```

`src/live.rs` (above its tests):

```rust
//! The live core: messages, transport and telemetry around the mixing core.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use infamous_application::SourceOpener;
use infamous_dsp::Ramp;
use rtrb::{Consumer, Producer};

use crate::compile::{CompileContext, build_master, build_voices};
use crate::core::RealtimeCore;
use crate::prefetch::{Prefetcher, open_stream};
use crate::registry::EffectRegistry;
use crate::ring::queue;
use crate::transport::{After, Phase, advance};

/// Frames a stream must have buffered before playback (re)starts.
const MIN_FILL_FRAMES: usize = 2_048;
/// Largest block the mixing core accepts.
const MAX_BLOCK: usize = 512;

/// Control messages from the main thread to the audio thread.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Message {
    Play,
    Pause,
    Seek(u64),
    SetLoop(Option<(u64, u64)>),
}

pub(crate) type MessageProducer = Producer<Message>;
pub(crate) type MessageConsumer = Consumer<Message>;

/// A queue for control messages.
pub(crate) fn message_ring(capacity: usize) -> (MessageProducer, MessageConsumer) {
    queue(capacity)
}

/// Values the audio thread publishes for the rest of the program.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    pub position: AtomicU64,
    pub playing: AtomicBool,
    pub underruns: AtomicU64,
    pub xruns: AtomicU64,
    pub dsp_load_bits: AtomicU32,
}

/// Mixing core plus transport; `process` is the device callback body.
pub(crate) struct LiveCore {
    core: RealtimeCore,
    messages: MessageConsumer,
    shared: Arc<Shared>,
    length: u64,
    position: u64,
    loop_region: Option<(u64, u64)>,
    phase: Phase,
    gain: Ramp,
    fade_frames: u32,
}

impl LiveCore {
    pub fn new(
        core: RealtimeCore,
        messages: MessageConsumer,
        shared: Arc<Shared>,
        length: u64,
        fade_frames: u32,
    ) -> Self {
        Self {
            core,
            messages,
            shared,
            length,
            position: 0,
            loop_region: None,
            phase: Phase::Paused,
            gain: Ramp::new(0.0),
            fade_frames,
        }
    }

    fn publish(&self) {
        self.shared.position.store(self.position, Ordering::Relaxed);
        self.shared.playing.store(self.phase != Phase::Paused, Ordering::Relaxed);
    }

    fn restart_voices(&mut self, start: u64) {
        let region = self.loop_region.filter(|(_, end)| start < *end);
        for voice in &mut self.core.voices {
            voice.restart(start, region);
        }
    }

    fn all_ready(&mut self) -> bool {
        self.core.voices.iter_mut().all(|v| v.ready(MIN_FILL_FRAMES))
    }

    fn begin_playing(&mut self) {
        if self.all_ready() {
            self.phase = Phase::Running;
            self.gain.set_target(1.0, self.fade_frames);
        } else {
            self.phase = Phase::Syncing;
        }
    }

    fn apply(&mut self, message: Message) {
        match message {
            Message::Play => {
                if self.phase == Phase::Paused {
                    self.begin_playing();
                }
            }
            Message::Pause => match self.phase {
                Phase::Running => {
                    self.phase = Phase::FadeOut(After::Pause);
                    self.gain.set_target(0.0, self.fade_frames);
                }
                Phase::FadeOut(After::Seek(target)) => {
                    self.phase = Phase::FadeOut(After::SeekPaused(target));
                }
                Phase::Syncing => self.phase = Phase::Paused,
                _ => {}
            },
            Message::Seek(target) => {
                let target = target.min(self.length);
                match self.phase {
                    Phase::Running | Phase::FadeOut(_) => {
                        let after = if matches!(self.phase, Phase::FadeOut(After::Pause | After::SeekPaused(_))) {
                            After::SeekPaused(target)
                        } else {
                            After::Seek(target)
                        };
                        self.phase = Phase::FadeOut(after);
                        self.gain.set_target(0.0, self.fade_frames);
                    }
                    Phase::Paused | Phase::Syncing => {
                        self.position = target;
                        self.restart_voices(target);
                    }
                }
            }
            Message::SetLoop(region) => {
                self.loop_region = region;
                // Streams must wrap in the right place: restart at the current position.
                self.apply(Message::Seek(self.position));
            }
        }
    }

    /// Fills `out` (interleaved stereo, at least `frames * 2` samples).
    pub fn process(&mut self, out: &mut [f32], frames: usize) {
        while let Ok(message) = self.messages.pop() {
            self.apply(message);
        }
        let mut done = 0;
        while done < frames {
            let chunk = (frames - done).min(MAX_BLOCK);
            self.process_chunk(&mut out[done * 2..(done + chunk) * 2], chunk);
            done += chunk;
        }
        self.publish();
    }

    fn process_chunk(&mut self, out: &mut [f32], frames: usize) {
        match self.phase {
            Phase::Paused => out[..frames * 2].fill(0.0),
            Phase::Syncing => {
                out[..frames * 2].fill(0.0);
                if self.all_ready() {
                    self.phase = Phase::Running;
                    self.gain.set_target(1.0, self.fade_frames);
                }
            }
            Phase::Running | Phase::FadeOut(_) => {
                self.core.process_block(out, frames);
                let mut underrun = false;
                for voice in &self.core.voices {
                    if voice.last_delivered < frames && self.position < voice.length {
                        underrun = true;
                    }
                }
                if underrun {
                    self.shared.underruns.fetch_add(1, Ordering::Relaxed);
                }
                for i in 0..frames {
                    let g = self.gain.next();
                    out[2 * i] *= g;
                    out[2 * i + 1] *= g;
                }
                self.position = advance(self.position, frames as u64, self.loop_region, self.length);
                if self.loop_region.is_none() && self.position >= self.length {
                    self.phase = Phase::Paused;
                    self.position = self.length;
                    return;
                }
                if let Phase::FadeOut(after) = self.phase {
                    if self.gain.is_idle() {
                        match after {
                            After::Pause => self.phase = Phase::Paused,
                            After::Seek(target) => {
                                self.position = target;
                                self.restart_voices(target);
                                self.begin_playing();
                            }
                            After::SeekPaused(target) => {
                                self.position = target;
                                self.restart_voices(target);
                                self.phase = Phase::Paused;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Everything the live tests need to build a core from a graph and an opener.
pub(crate) fn build_live(
    spec: &infamous_domain::GraphSpec,
    registry: &EffectRegistry,
    opener: &Arc<dyn SourceOpener>,
    prefetcher: &Prefetcher,
    ring_frames: usize,
    messages: MessageConsumer,
    shared: Arc<Shared>,
) -> Result<LiveCore, crate::CompileError> {
    let ctx = CompileContext { registry, max_block: MAX_BLOCK, ramp_frames: 240 };
    let voices = build_voices(spec, &ctx, &mut |stem| {
        let reader = opener
            .open(&stem.source)
            .map_err(|e| crate::CompileError::Source { stem: stem.id, message: e.0 })?;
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
    Ok(LiveCore::new(core, messages, shared, spec.length().0, 240))
}

/// Telemetry snapshot of the DSP load for a measured callback.
pub(crate) fn record_load(shared: &Shared, elapsed: Duration, budget: Duration) {
    let load = if budget.is_zero() { 0.0 } else { elapsed.as_secs_f32() / budget.as_secs_f32() };
    shared.dsp_load_bits.store(load.to_bits(), Ordering::Relaxed);
    if load > 1.0 {
        shared.xruns.fetch_add(1, Ordering::Relaxed);
    }
}
```

The `record_load` helper is wired by the device backend in Task 10.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS. These tests use real threads and a two-second wait budget; on a heavily loaded
machine re-run once before investigating. A failure of `the_loop_wraps_without_a_gap` that shows
an unexpected jump means the reader and the transport disagree on the wrap position (check
`run_length`/`wrap` use in `ReaderJob::service`).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/adapters/engine Cargo.lock
git commit -m "feat(engine): add stream prefetch and the live transport with gapless loop and seek"
```

---

---
### Task 9: Live changes — mix ramps, chain and source swaps, stems added and removed

**Files:**
- Create: `crates/adapters/engine/src/retire.rs`, `src/live_changes_tests.rs`
- Modify: `src/lib.rs`, `src/planar.rs`, `src/chain.rs`, `src/voice.rs`, `src/core.rs`,
  `src/render.rs` (retirer argument), `src/live.rs`

**Interfaces:**
- Consumes: Tasks 7–8.
- Produces (crate-internal):
  - `Retired::{Chain(Box<ChainRuntime>), Input(Box<dyn StemInput>), Voice(Box<Voice>)}`;
    `Retirer::new(Producer<Retired>)`, `Retirer::none()`, `retire(&mut self, Retired)`, field
    `leaked: u64`.
  - `ChainFade` (`new(old, frames)`, `blend(...)`, `is_done()`); `Planar::copy_from`.
  - `Voice`: `replace_chain(Box<ChainRuntime>, frames, &mut Retirer)`,
    `begin_source_swap(...)`, `replace_source_now(...)`, `swap_due()`, `swap_ready(min)`,
    `start_swap_fade(frames)`, `postpone_swap(...)`, `consume_swap_time(frames)`,
    `swap_countdown()`, `mark_removed()`, `is_removed()`, `is_removing()`, `set_compensation(bool)`;
    `Voice::process_block(frames, bus, &mut Retirer)`.
  - `RealtimeCore::process_block(out, frames, &mut Retirer)`; `MasterRuntime::replace_chain`,
    `set_safety_limiter(bool)`.
  - `Message` extended: `SetMix { stem, mix }`, `SetCompensation(bool)`, `SetSafetyLimiter(bool)`,
    `ReplaceChain { stem, chain }`, `ReplaceMaster(Box<ChainRuntime>)`,
    `ReplaceSource { stem, input, length }`, `AddStem { voice, mix }`, `RemoveStem(StemId)`
    (no longer `Copy`).
  - `LiveCore::with_mixes(Vec<(StemId, StemMix)>)`, `with_retirer(Retirer)`;
    `build_live(..., retirer)` now also passes the initial mixes.

- [ ] **Step 1: Write the failing tests**

Add `#[cfg(test)] mod live_changes_tests;` to `src/lib.rs`. `src/live_changes_tests.rs`:

```rust
//! Structural and parameter changes while the engine is playing.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use assert_no_alloc::assert_no_alloc;
use infamous_application::SourceOpener;
use infamous_domain::{Channels, EffectKind, EffectSlot, GraphSpec, SlotId, StemId, StemMix};
use infamous_units::Db;
use rtrb::Consumer;

use crate::chain::ChainRuntime;
use crate::input::DirectInput;
use crate::live::{LiveCore, Message, Shared, build_live, message_ring};
use crate::prefetch::Prefetcher;
use crate::registry::EffectRegistry;
use crate::retire::{Retired, Retirer};
use crate::ring::queue;
use crate::testing::*;

struct Rig {
    core: LiveCore,
    tx: rtrb::Producer<Message>,
    retired: Consumer<Retired>,
    shared: Arc<Shared>,
    registry: Arc<EffectRegistry>,
    spec: GraphSpec,
    prefetcher: Prefetcher,
}

fn gain_slot(id: u32, db: f32) -> EffectSlot {
    EffectSlot {
        id: SlotId(id),
        kind: EffectKind("gain".into()),
        bypassed: false,
        params: std::collections::BTreeMap::from([("db".to_owned(), db)]),
    }
}

fn rig(stems: Vec<(&str, Channels, Vec<f32>)>) -> Rig {
    let specs: Vec<_> = stems
        .iter()
        .enumerate()
        .map(|(i, (k, c, d))| stem(i as u32 + 1, k, *c, (d.len() / c.count()) as u64))
        .collect();
    let spec = graph(specs);
    let opener: Arc<dyn SourceOpener> = Arc::new(opener(stems));
    let prefetcher = Prefetcher::new(2);
    let registry = Arc::new(EffectRegistry::with_builtin());
    let (tx, rx) = message_ring(64);
    let (retire_tx, retired) = queue::<Retired>(64);
    let shared = Arc::new(Shared::default());
    let core = build_live(&spec, &registry, &opener, &prefetcher, 16_384, rx, Arc::clone(&shared), Retirer::new(retire_tx))
        .unwrap();
    Rig { core, tx, retired, shared, registry, spec, prefetcher }
}

impl Rig {
    fn send(&mut self, m: Message) {
        assert!(self.tx.push(m).is_ok());
    }

    fn run(&mut self, blocks: usize) -> Vec<f32> {
        let mut all = Vec::new();
        let mut out = vec![0.0_f32; 512];
        for _ in 0..blocks {
            self.core.process(&mut out, 256);
            all.extend(out.iter().step_by(2));
        }
        all
    }

    fn start(&mut self) {
        self.send(Message::Play);
        assert!(wait_until(|| self.run(4).iter().any(|v| *v != 0.0)));
        self.run(8); // finish the fade-in
    }

    fn mix(&self, id: u32) -> StemMix {
        self.spec.stem(StemId(id)).unwrap().mix
    }
}

fn max_step(samples: &[f32]) -> f32 {
    samples.windows(2).fold(0.0_f32, |m, w| m.max((w[1] - w[0]).abs()))
}

#[test]
fn a_fader_change_ramps_without_a_click() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.4; 200_000])]);
    r.start();
    let mut mix = r.mix(1);
    mix.fader = Db(-6.0206);
    r.send(Message::SetMix { stem: StemId(1), mix });
    let out = r.run(8);
    assert!(max_step(&out) < 0.002, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 0.2).abs() < 1e-3);
}

#[test]
fn soloing_one_stem_silences_the_others() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000]), ("b", Channels::Mono, vec![0.2; 200_000])]);
    r.start();
    let mut mix = r.mix(2);
    mix.solo = true;
    r.send(Message::SetMix { stem: StemId(2), mix });
    let out = r.run(8);
    assert!((out[out.len() - 1] - 0.2).abs() < 1e-4);
    let mut back = r.mix(2);
    back.solo = false;
    r.send(Message::SetMix { stem: StemId(2), mix: back });
    let out = r.run(8);
    assert!((out[out.len() - 1] - 0.3).abs() < 1e-4);
}

#[test]
fn replacing_a_chain_crossfades_and_retires_the_old_one() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.4; 200_000])]);
    r.start();
    let slots = [gain_slot(1, -6.0206)];
    let refs: Vec<&EffectSlot> = slots.iter().collect();
    let chain = ChainRuntime::build(&refs, 1, &r.registry, RATE).unwrap();
    r.send(Message::ReplaceChain { stem: StemId(1), chain: Box::new(chain) });
    let out = r.run(8);
    assert!(max_step(&out) < 0.002, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 0.2).abs() < 1e-3);
    assert!(matches!(r.retired.pop(), Ok(Retired::Chain(_))));
}

#[test]
fn replacing_a_source_switches_without_a_discontinuity() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 400_000])]);
    r.start();
    let replacement = opener(vec![("b", Channels::Mono, vec![0.3; 400_000])]);
    let reader = replacement.open(&infamous_domain::CacheKey("b".into())).unwrap();
    let input = crate::prefetch::open_stream(&r.prefetcher, reader, 16_384);
    r.send(Message::ReplaceSource { stem: StemId(1), input: Box::new(input), length: 400_000 });
    let out = r.run(60);
    assert!(max_step(&out) < 0.01, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 0.3).abs() < 1e-4);
    assert!(matches!(r.retired.pop(), Ok(Retired::Input(_))));
}

#[test]
fn a_removed_stem_fades_out_and_is_retired() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000]), ("b", Channels::Mono, vec![0.2; 200_000])]);
    r.start();
    r.send(Message::RemoveStem(StemId(2)));
    let out = r.run(8);
    assert!((out[out.len() - 1] - 0.1).abs() < 1e-4);
    assert!(max_step(&out) < 0.002);
    assert!(matches!(r.retired.pop(), Ok(Retired::Voice(_))));
}

#[test]
fn a_stem_added_while_playing_joins_the_mix() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000])]);
    r.start();
    let mut spec = stem(2, "b", Channels::Mono, 200_000);
    spec.mix = StemMix::default();
    let o = opener(vec![("b", Channels::Mono, vec![0.2; 200_000])]);
    let reader = o.open(&spec.source).unwrap();
    let chain = ChainRuntime::build(&[], 1, &r.registry, RATE).unwrap();
    let voice = crate::voice::Voice::new(&spec, true, Box::new(DirectInput::new(reader)), chain, true, 512, 240);
    r.send(Message::AddStem { voice: Box::new(voice), mix: spec.mix });
    let out = r.run(30);
    assert!((out[out.len() - 1] - 0.3).abs() < 1e-4, "{}", out[out.len() - 1]);
}

#[test]
fn the_safety_limiter_switch_ramps() {
    let mut r = rig(vec![("a", Channels::Mono, vec![1.5; 200_000])]);
    r.start();
    r.run(8);
    let limited = r.run(2);
    assert!(limited.iter().all(|v| *v <= 0.91), "{}", limited[0]);
    r.send(Message::SetSafetyLimiter(false));
    let out = r.run(8);
    assert!(max_step(&out) < 0.01, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 1.5).abs() < 1e-3);
}

#[test]
fn structural_changes_do_not_allocate_on_the_audio_thread() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000]), ("b", Channels::Mono, vec![0.2; 200_000])]);
    r.start();
    let slots = [gain_slot(1, -3.0)];
    let refs: Vec<&EffectSlot> = slots.iter().collect();
    let chain = ChainRuntime::build(&refs, 1, &r.registry, RATE).unwrap();
    let mut mix = r.mix(1);
    mix.pan = 0.5;
    r.send(Message::SetMix { stem: StemId(1), mix });
    r.send(Message::ReplaceChain { stem: StemId(1), chain: Box::new(chain) });
    r.send(Message::RemoveStem(StemId(2)));
    r.send(Message::SetSafetyLimiter(false));
    let mut out = vec![0.0_f32; 512];
    assert_no_alloc(|| {
        for _ in 0..20 {
            r.core.process(&mut out, 256);
        }
    });
    assert_eq!(r.shared.xruns.load(Ordering::Relaxed), 0);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p infamous-adapter-engine live_changes`
Expected: FAIL to compile (`Retirer`, new `Message` variants, `build_live` signature).

- [ ] **Step 3: Implement**

`src/retire.rs`:

```rust
//! Hands objects that were replaced on the audio thread back to the main thread to be dropped.

use rtrb::{Producer, PushError};

use crate::chain::ChainRuntime;
use crate::input::StemInput;
use crate::voice::Voice;

/// Something the audio thread no longer needs.
pub(crate) enum Retired {
    Chain(Box<ChainRuntime>),
    Input(Box<dyn StemInput>),
    Voice(Box<Voice>),
}

/// The audio thread's side of the retire queue.
pub(crate) struct Retirer {
    queue: Option<Producer<Retired>>,
    /// Items that did not fit the queue and were leaked instead of freed on the audio thread.
    pub leaked: u64,
}

impl Retirer {
    pub fn new(queue: Producer<Retired>) -> Self {
        Self { queue: Some(queue), leaked: 0 }
    }

    /// A retirer for offline use: items are simply dropped (allocation is fine there).
    pub fn none() -> Self {
        Self { queue: None, leaked: 0 }
    }

    pub fn retire(&mut self, item: Retired) {
        match self.queue.as_mut() {
            Some(queue) => {
                if let Err(PushError::Full(item)) = queue.push(item) {
                    // Freeing here would allocate/deallocate on the audio thread: leak instead.
                    self.leaked += 1;
                    std::mem::forget(item);
                }
            }
            None => drop(item),
        }
    }
}
```

`src/planar.rs`: re-add

```rust
    pub fn copy_from(&mut self, other: &Self, frames: usize) {
        self.data[0][..frames].copy_from_slice(&other.data[0][..frames]);
        self.data[1][..frames].copy_from_slice(&other.data[1][..frames]);
    }
```

`src/chain.rs`: append (needs `use infamous_dsp::{Crossfade, FadeShape};`):

```rust
/// An outgoing chain that is faded out while its replacement fades in.
pub(crate) struct ChainFade {
    pub old: Box<ChainRuntime>,
    fade: Crossfade,
}

impl ChainFade {
    pub fn new(old: Box<ChainRuntime>, frames: u32) -> Self {
        Self { old, fade: Crossfade::new(FadeShape::Linear, frames) }
    }

    /// Blends `old_out` (output of the outgoing chain) and `new_out` into `new_out`.
    pub fn blend(&mut self, old_out: &mut Planar, new_out: &mut Planar, new_channels: usize, frames: usize) {
        let old_channels = self.old.out_channels();
        let (ol, or) = old_out.pair(frames);
        let (nl, nr) = new_out.pair(frames);
        if old_channels == 1 {
            or.copy_from_slice(ol);
        }
        if new_channels == 1 {
            nr.copy_from_slice(nl);
        }
        for i in 0..frames {
            let (go, gn) = self.fade.next();
            nl[i] = ol[i] * go + nl[i] * gn;
            nr[i] = or[i] * go + nr[i] * gn;
        }
    }

    pub fn is_done(&self) -> bool {
        self.fade.is_done()
    }
}
```

`src/voice.rs` — modifications (the unchanged parts of Task 7 stay):

1. Imports: add `use infamous_dsp::{Crossfade, FadeShape};`, `use crate::chain::ChainFade;`,
   `use crate::retire::{Retired, Retirer};`.
2. Add types and fields:

```rust
struct SourceSwap {
    input: Box<dyn StemInput>,
    length: u64,
    countdown: u64,
    fade: Option<Crossfade>,
    region: Option<(u64, u64)>,
}
```

   Fields of `Voice`: `fading: Option<ChainFade>`, `fade_buf: Planar`, `swap: Option<SourceSwap>`,
   `interleaved_b: Vec<f32>`, `removing: bool`; initialise in `Voice::new` to `None`,
   `Planar::new(max_block)`, `None`, `vec![0.0; max_block * 2]`, `false`.
3. New methods:

```rust
    pub fn set_compensation(&mut self, on: bool) {
        self.compensate = on;
    }

    /// Replaces the chain; the outgoing one is faded out over `frames` and then retired.
    pub fn replace_chain(&mut self, chain: Box<ChainRuntime>, frames: u32, retire: &mut Retirer) {
        let old = std::mem::replace(&mut self.chain, chain);
        if let Some(previous) = self.fading.take() {
            retire.retire(Retired::Chain(previous.old));
        }
        self.fading = Some(ChainFade::new(old, frames));
    }

    /// Replaces the input immediately (nothing is playing, so there is no click to avoid).
    pub fn replace_source_now(
        &mut self,
        mut input: Box<dyn StemInput>,
        length: u64,
        position: u64,
        region: Option<(u64, u64)>,
        retire: &mut Retirer,
    ) {
        input.restart(position, region.filter(|(_, end)| position < *end));
        let old = std::mem::replace(&mut self.input, input);
        self.length = length;
        retire.retire(Retired::Input(old));
        if let Some(swap) = self.swap.take() {
            retire.retire(Retired::Input(swap.input));
        }
    }

    /// Prepares a swap that happens `horizon` frames from now, at project position `switch_pos`.
    pub fn begin_source_swap(
        &mut self,
        mut input: Box<dyn StemInput>,
        length: u64,
        switch_pos: u64,
        region: Option<(u64, u64)>,
        horizon: u64,
        retire: &mut Retirer,
    ) {
        input.restart(switch_pos, region.filter(|(_, end)| switch_pos < *end));
        if let Some(previous) = self.swap.take() {
            retire.retire(Retired::Input(previous.input));
        }
        self.swap = Some(SourceSwap { input, length, countdown: horizon, fade: None, region });
    }

    /// Frames until the pending swap is due (only while it has not started fading).
    pub fn swap_countdown(&self) -> Option<u64> {
        self.swap.as_ref().filter(|s| s.fade.is_none() && s.countdown > 0).map(|s| s.countdown)
    }

    /// True when the pending swap's moment has come and it has not started fading yet.
    pub fn swap_due(&self) -> bool {
        self.swap.as_ref().is_some_and(|s| s.fade.is_none() && s.countdown == 0)
    }

    pub fn swap_ready(&mut self, min_frames: usize) -> bool {
        self.swap.as_mut().is_some_and(|s| s.input.ready(min_frames))
    }

    pub fn start_swap_fade(&mut self, frames: u32) {
        if let Some(swap) = self.swap.as_mut() {
            swap.fade = Some(Crossfade::new(FadeShape::EqualPower, frames));
        }
    }

    /// The new input was not ready in time: try again `horizon` frames later at `switch_pos`.
    pub fn postpone_swap(&mut self, switch_pos: u64, horizon: u64) {
        if let Some(swap) = self.swap.as_mut() {
            let region = swap.region.filter(|(_, end)| switch_pos < *end);
            swap.input.restart(switch_pos, region);
            swap.countdown = horizon;
        }
    }

    /// Counts played frames down towards the swap.
    pub fn consume_swap_time(&mut self, frames: u64) {
        if let Some(swap) = self.swap.as_mut() {
            if swap.fade.is_none() {
                swap.countdown = swap.countdown.saturating_sub(frames);
            }
        }
    }

    /// Starts fading the stem out; it is removed once silent.
    pub fn mark_removed(&mut self) {
        self.removing = true;
        self.level.set_target(0.0, self.ramp_frames);
    }

    pub fn is_removed(&self) -> bool {
        self.removing && self.level.is_idle() && self.level.value() == 0.0
    }

    pub fn is_removing(&self) -> bool {
        self.removing
    }
```

4. In `process_block`: change the signature to
   `pub fn process_block(&mut self, frames: usize, bus: &mut Planar, retire: &mut Retirer)`;
   replace the line `let got = self.input.pull(&mut self.interleaved, frames);` with:

```rust
        let ch = self.in_channels;
        let mut swap_finished = false;
        let got = match self.swap.as_mut() {
            Some(swap) if swap.fade.is_some() => {
                let a = self.input.pull(&mut self.interleaved, frames);
                self.interleaved[a * ch..frames * ch].fill(0.0);
                let b = swap.input.pull(&mut self.interleaved_b, frames);
                self.interleaved_b[b * ch..frames * ch].fill(0.0);
                if let Some(fade) = swap.fade.as_mut() {
                    for i in 0..frames {
                        let (old, new) = fade.next();
                        for c in 0..ch {
                            let k = i * ch + c;
                            self.interleaved[k] = self.interleaved[k] * old + self.interleaved_b[k] * new;
                        }
                    }
                    swap_finished = fade.is_done();
                }
                a.max(b)
            }
            _ => self.input.pull(&mut self.interleaved, frames),
        };
        if swap_finished {
            if let Some(swap) = self.swap.take() {
                let old = std::mem::replace(&mut self.input, swap.input);
                self.length = swap.length;
                retire.retire(Retired::Input(old));
            }
        }
```

   (delete the earlier `let ch = self.in_channels;` line so it is declared once.) Replace
   `self.chain.process(&mut self.scratch, frames);` with:

```rust
        if let Some(fade) = self.fading.as_mut() {
            self.fade_buf.copy_from(&self.scratch, frames);
            fade.old.process(&mut self.fade_buf, frames);
            self.chain.process(&mut self.scratch, frames);
            fade.blend(&mut self.fade_buf, &mut self.scratch, self.chain.out_channels(), frames);
            if fade.is_done() {
                if let Some(done) = self.fading.take() {
                    retire.retire(Retired::Chain(done.old));
                }
            }
        } else {
            self.chain.process(&mut self.scratch, frames);
        }
```

`src/core.rs`:

```rust
impl MasterRuntime {
    /// Replaces the master chain; the outgoing one fades out and is then retired.
    pub fn replace_chain(&mut self, chain: Box<ChainRuntime>, frames: u32, retire: &mut Retirer) {
        let old = std::mem::replace(&mut self.chain, chain);
        if let Some(previous) = self.fading.take() {
            retire.retire(Retired::Chain(previous.old));
        }
        self.fading = Some(ChainFade::new(old, frames));
    }

    pub fn set_safety_limiter(&mut self, enabled: bool) {
        if let Some(limiter) = self.limiter.as_mut() {
            limiter.set_enabled(enabled);
        }
    }
}
```

   Add to `MasterRuntime` the fields `pub fading: Option<ChainFade>` and `pub fade_buf: Planar`
   (create in `build_master` with `None` and `Planar::new(ctx.max_block)`), change
   `RealtimeCore::process_block(&mut self, out, frames, retire: &mut Retirer)` to pass `retire` to
   `voice.process_block(frames, &mut self.bus, retire)`, and replace
   `self.master.chain.process(&mut self.bus, frames);` with:

```rust
        if let Some(fade) = self.master.fading.as_mut() {
            self.master.fade_buf.copy_from(&self.bus, frames);
            fade.old.process(&mut self.master.fade_buf, frames);
            self.master.chain.process(&mut self.bus, frames);
            fade.blend(&mut self.master.fade_buf, &mut self.bus, 2, frames);
            if fade.is_done() {
                if let Some(done) = self.master.fading.take() {
                    retire.retire(Retired::Chain(done.old));
                }
            }
        } else {
            self.master.chain.process(&mut self.bus, frames);
        }
```

   Imports: `ChainFade`, `Retired`, `Retirer`. Every caller of `process_block` gets a
   `&mut Retirer`: in `render.rs` create `let mut retirer = Retirer::none();` and pass it; in the
   Task 7 core test use `&mut Retirer::none()`.

`src/live.rs` modifications:

```rust
use infamous_domain::{StemId, StemMix};
use crate::chain::ChainRuntime;
use crate::retire::{Retired, Retirer};
use crate::input::StemInput;
use crate::voice::Voice;
use crate::transport::advance;

/// Frames between a source swap request and the crossfade (the new stream fills meanwhile).
const SWAP_HORIZON: u64 = 4_800;

/// Control messages from the main thread to the audio thread.
pub(crate) enum Message {
    Play,
    Pause,
    Seek(u64),
    SetLoop(Option<(u64, u64)>),
    SetMix { stem: StemId, mix: StemMix },
    SetCompensation(bool),
    SetSafetyLimiter(bool),
    ReplaceChain { stem: StemId, chain: Box<ChainRuntime> },
    ReplaceMaster(Box<ChainRuntime>),
    ReplaceSource { stem: StemId, input: Box<dyn StemInput>, length: u64 },
    AddStem { voice: Box<Voice>, mix: StemMix },
    RemoveStem(StemId),
}
```

(remove the `#[derive(Debug, Clone, Copy, PartialEq)]` of `Message`; Task 8 tests only construct
and push messages.) Add to `LiveCore` the fields `mixes: Vec<(StemId, StemMix)>` and
`retirer: Retirer` (initialised `Vec::with_capacity(MAX_STEMS)` and `Retirer::none()` in `new`,
and in `new` also `core.voices.reserve(MAX_STEMS)`; `MAX_STEMS` from `infamous_domain`), with:

```rust
    /// Initial mixer state of every stem (needed to resolve solo/mute for all stems).
    #[must_use]
    pub fn with_mixes(mut self, mixes: Vec<(StemId, StemMix)>) -> Self {
        self.mixes.extend(mixes);
        self
    }

    #[must_use]
    pub fn with_retirer(mut self, retirer: Retirer) -> Self {
        self.retirer = retirer;
        self
    }

    fn apply_mixes(&mut self) {
        let any_solo = self.mixes.iter().any(|(_, m)| m.solo);
        for voice in &mut self.core.voices {
            if voice.is_removing() {
                continue;
            }
            if let Some((_, mix)) = self.mixes.iter().find(|(id, _)| *id == voice.id) {
                voice.set_mix(mix, mix.audible(any_solo));
            }
        }
    }

    fn set_stem_mix(&mut self, stem: StemId, mix: StemMix) {
        match self.mixes.iter_mut().find(|(id, _)| *id == stem) {
            Some(entry) => entry.1 = mix,
            None => {
                if self.mixes.len() < self.mixes.capacity() {
                    self.mixes.push((stem, mix));
                }
            }
        }
        self.apply_mixes();
    }
```

In `apply` add the new arms:

```rust
            Message::SetMix { stem, mix } => self.set_stem_mix(stem, mix),
            Message::SetCompensation(on) => {
                for voice in &mut self.core.voices {
                    voice.set_compensation(on);
                }
            }
            Message::SetSafetyLimiter(enabled) => self.core.master.set_safety_limiter(enabled),
            Message::ReplaceChain { stem, chain } => {
                match self.core.voices.iter_mut().find(|v| v.id == stem) {
                    Some(voice) => voice.replace_chain(chain, self.fade_frames, &mut self.retirer),
                    None => self.retirer.retire(Retired::Chain(chain)),
                }
            }
            Message::ReplaceMaster(chain) => {
                self.core.master.replace_chain(chain, self.fade_frames, &mut self.retirer);
            }
            Message::ReplaceSource { stem, input, length } => {
                let playing = matches!(self.phase, Phase::Running | Phase::FadeOut(_));
                let position = self.position;
                let region = self.loop_region;
                let switch_pos = advance(position, SWAP_HORIZON, region, self.length);
                match self.core.voices.iter_mut().find(|v| v.id == stem) {
                    Some(voice) if playing => {
                        voice.begin_source_swap(input, length, switch_pos, region, SWAP_HORIZON, &mut self.retirer);
                    }
                    Some(voice) => voice.replace_source_now(input, length, position, region, &mut self.retirer),
                    None => self.retirer.retire(Retired::Input(input)),
                }
            }
            Message::AddStem { mut voice, mix } => {
                if self.core.voices.len() < self.core.voices.capacity() {
                    let region = self.loop_region.filter(|(_, e)| self.position < *e);
                    voice.restart(self.position, region);
                    let id = voice.id;
                    self.core.voices.push(voice);
                    self.set_stem_mix(id, mix);
                } else {
                    self.retirer.retire(Retired::Voice(voice));
                }
            }
            Message::RemoveStem(stem) => {
                if let Some(voice) = self.core.voices.iter_mut().find(|v| v.id == stem) {
                    voice.mark_removed();
                }
            }
```

   `mix_stem` is a no-op helper that only returns the id argument; simplify to
   `let id = voice.id;` before the push and call `self.set_stem_mix(id, mix)`.

   In `process_chunk`, in the `Phase::Running | Phase::FadeOut(_)` arm: before `self.core.process_block`
   run the swap activation, and replace the call with the retirer-passing version:

```rust
                for i in 0..self.core.voices.len() {
                    if self.core.voices[i].swap_due() {
                        if self.core.voices[i].swap_ready(MIN_FILL_FRAMES) {
                            self.core.voices[i].start_swap_fade(self.fade_frames);
                        } else {
                            let again = advance(self.position, SWAP_HORIZON, self.loop_region, self.length);
                            self.core.voices[i].postpone_swap(again, SWAP_HORIZON);
                        }
                    }
                }
                self.core.process_block(out, frames, &mut self.retirer);
                for voice in &mut self.core.voices {
                    voice.consume_swap_time(frames as u64);
                }
                let mut i = 0;
                while i < self.core.voices.len() {
                    if self.core.voices[i].is_removed() {
                        let voice = self.core.voices.swap_remove(i);
                        let id = voice.id;
                        self.retirer.retire(Retired::Voice(voice));
                        // A replacement voice with the same id may already be in the list.
                        if !self.core.voices.iter().any(|v| v.id == id) {
                            self.mixes.retain(|(m, _)| *m != id);
                        }
                        self.apply_mixes();
                    } else {
                        i += 1;
                    }
                }
```

   (Voices are boxed since Task 7, so retiring one moves a pointer and allocates nothing.)
   Also limit each chunk so a swap starts exactly on its frame: in `process`, compute
   `let chunk = (frames - done).min(MAX_BLOCK).min(self.next_swap_distance());` with

```rust
    /// Frames until the nearest pending source swap becomes due (at least 1).
    fn next_swap_distance(&self) -> usize {
        self.core
            .voices
            .iter()
            .filter_map(|v| v.swap_countdown())
            .min()
            .map_or(usize::MAX, |d| d.max(1) as usize)
    }
```

   `build_live` gains the parameter `retirer: Retirer` and ends with
   `Ok(LiveCore::new(core, messages, shared, spec.length().0, 240)
       .with_mixes(spec.stems.iter().map(|s| (s.id, s.mix)).collect())
       .with_retirer(retirer))`.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine`
Expected: PASS (Task 7 and 8 tests included; `process_block` calls updated).

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/adapters/engine
git commit -m "feat(engine): add live mix ramps, chain and source swaps and stem add/remove"
```

---
