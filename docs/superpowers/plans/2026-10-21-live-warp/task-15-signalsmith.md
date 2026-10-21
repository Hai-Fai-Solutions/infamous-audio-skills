# Task 15 — Stretcher port and the Signalsmith adapter

> Task 15 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md), section 2.3 of [`api-inventory.md`](api-inventory.md) and the spike record `docs/superpowers/spikes/2026-10-21-stretcher-listening.md` first.
>
> **Depends on:** 9 (and Task 1's verdict recorded) · **Can run in parallel with:** 4, 5, 10 · **Shared files:** **A** (`lib.rs`), root `Cargo.toml`, `xtask/src/arch.rs`, `.github/workflows/ci.yml`, `mise.toml`

The `Stretcher` port (spec section 5) in `application`, and a new adapter crate
`crates/adapters/stretch` with the Signalsmith Stretch implementation through the **`ssstretch`**
wrapper (a safe Rust API over the C++ library via `cxx`). The workspace forbids `unsafe_code`; using
the wrapper keeps every `unsafe` inside a dependency, as `clack` does for CLAP hosting. **If
`ssstretch` turns out unusable** (Task 0's inventory, or this task's tests), STOP and ask the human:
the alternative is our own C shim over the header-only library, which needs an `unsafe_code`
exception for this one crate — a decision for the human, not for this task.

A stretcher is given an input block and an output block; the **ratio of their lengths is the rate**
(that is Signalsmith's own model). Buffers are interleaved at the port and converted to planar
inside the adapter into preallocated buffers sized for the largest block at the largest rate.

**Files:**
- Create: `crates/application/src/stretch_ports.rs`
- Create: `crates/adapters/stretch/Cargo.toml`, `src/lib.rs`, `src/signalsmith.rs`, `tests/signalsmith.rs`
- Modify: `crates/application/src/lib.rs`, root `Cargo.toml` (member; `ssstretch = "=<version>"`), `xtask/src/arch.rs` (the new adapter), `.github/workflows/ci.yml` and `mise.toml` (a C++17 compiler on every CI image — Linux `g++`, macOS Xcode clang; record what you changed)

**Interfaces:**
- `application::stretch_ports`:

```rust
/// What a stretcher was configured for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    /// Live playback: small blocks, low latency.
    Live,
    /// Offline export: larger blocks, the best quality.
    Offline,
}

/// A stretcher's delays, in frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StretchLatency {
    /// Input frames it needs ahead of the playing position.
    pub input: usize,
    /// Output frames between an input and its sound.
    pub output: usize,
}

/// The stretcher failed in a block; the caller plays silence for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the stretcher failed")]
pub struct StretchFault;

/// One time/pitch stretcher for one stem (mono or linked stereo).
///
/// `process` runs on the audio thread: it must not allocate, lock, block or log.
pub trait Stretcher: Send {
    /// The delays.
    fn latency(&self) -> StretchLatency;
    /// Forgets all history.
    fn reset(&mut self);
    /// Primes the stretcher with `input` (interleaved, `latency().input` frames) before playback
    /// starts from the frame after it, so the first output is on time.
    fn prefill(&mut self, input: &[f32], pitch: f64);
    /// Stretches `input` (interleaved) into `output` (interleaved); the ratio of their frame counts is
    /// the rate. At most `max_input_frames()` in and `max_output_frames()` out per call.
    fn process(&mut self, input: &[f32], output: &mut [f32], pitch: f64) -> Result<(), StretchFault>;
    /// The largest input block.
    fn max_input_frames(&self) -> usize;
    /// The largest output block.
    fn max_output_frames(&self) -> usize;
}

/// Makes stretchers; created at the composition root, used by the engine off the audio thread.
pub trait StretcherFactory: Send + Sync {
    /// A stretcher of `kind` for `channels` at `rate`, for output blocks up to `max_block`.
    fn create(&self, kind: StretcherKind, channels: Channels, rate: SampleRate, max_block: usize, quality: Quality) -> Result<Box<dyn Stretcher>, PortError>;
}
```

- `infamous_adapter_stretch::StretchFactory` — `new()`, `impl StretcherFactory` (Bungee → `Err` until Task 16)

- [ ] **Step 1: Write the failing tests** — `crates/adapters/stretch/tests/signalsmith.rs`:

```rust
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use infamous_adapter_stretch::StretchFactory;
use infamous_application::{Quality, StretcherFactory};
use infamous_domain::{Channels, StretcherKind};
use infamous_units::SampleRate;

const FS: f64 = 48_000.0;

fn sine(freq: f64, frames: usize, channels: usize) -> Vec<f32> {
    (0..frames).flat_map(|n| std::iter::repeat((0.5 * (2.0 * std::f64::consts::PI * freq * n as f64 / FS).sin()) as f32).take(channels)).collect()
}

/// Frequency of the first channel by counting upward zero crossings.
fn frequency(x: &[f32], channels: usize) -> f64 {
    let mono: Vec<f32> = x.iter().step_by(channels).copied().collect();
    let ups = mono.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f64 * FS / mono.len() as f64
}

/// Runs `seconds` of a 440 Hz sine through a fresh stretcher at `rate` and `pitch`; returns the
/// output after the latency.
fn stretch(rate: f64, pitch: f64, channels: Channels) -> Vec<f32> {
    let f = StretchFactory::new();
    let mut s = f.create(StretcherKind::Signalsmith, channels, SampleRate(48_000), 512, Quality::Live).unwrap();
    let ch = channels.count();
    let input = sine(440.0, 48_000 * 4, ch);
    let out_block = 512;
    let in_block = (out_block as f64 * rate).round() as usize;
    let mut out = Vec::new();
    let mut buf = vec![0.0_f32; out_block * ch];
    for chunk in input.chunks_exact(in_block * ch) {
        s.process(chunk, &mut buf, pitch).unwrap();
        out.extend_from_slice(&buf);
    }
    let skip = s.latency().output * ch * 2;
    out[skip.min(out.len())..].to_vec()
}

#[test]
fn half_speed_keeps_the_pitch() {
    let out = stretch(0.5, 1.0, Channels::Mono);
    assert!((frequency(&out, 1) - 440.0).abs() < 4.0, "{}", frequency(&out, 1));
}

#[test]
fn one_and_a_half_speed_keeps_the_pitch() {
    let out = stretch(1.5, 1.0, Channels::Stereo);
    assert!((frequency(&out, 2) - 440.0).abs() < 4.0);
}

#[test]
fn three_semitones_up_at_normal_speed() {
    let out = stretch(1.0, 2.0_f64.powf(3.0 / 12.0), Channels::Mono);
    assert!((frequency(&out, 1) - 440.0 * 2.0_f64.powf(0.25)).abs() < 5.0);
}

#[test]
fn the_reported_latency_matches_an_impulse() {
    let f = StretchFactory::new();
    let mut s = f.create(StretcherKind::Signalsmith, Channels::Mono, SampleRate(48_000), 256, Quality::Live).unwrap();
    let lat = s.latency();
    let mut input = vec![0.0_f32; 256 * 64];
    input[lat.input] = 1.0;
    s.prefill(&input[..lat.input], 1.0);
    let mut out = Vec::new();
    let mut buf = vec![0.0_f32; 256];
    for chunk in input[lat.input..].chunks_exact(256) {
        s.process(chunk, &mut buf, 1.0).unwrap();
        out.extend_from_slice(&buf);
    }
    let peak = out.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
    assert!(peak.abs_diff(lat.output) <= 64, "peak at {peak}, reported {}", lat.output);
}

#[test]
fn process_does_not_allocate() {
    let f = StretchFactory::new();
    let mut s = f.create(StretcherKind::Signalsmith, Channels::Stereo, SampleRate(48_000), 512, Quality::Live).unwrap();
    let input = sine(440.0, 410, 2);
    let mut out = vec![0.0_f32; 512 * 2];
    s.process(&input, &mut out, 1.0).unwrap(); // warm up
    assert_no_alloc::assert_no_alloc(|| s.process(&input, &mut out, 1.0).unwrap());
}

#[test]
fn bungee_is_not_there_yet() {
    assert!(StretchFactory::new().create(StretcherKind::Bungee, Channels::Mono, SampleRate(48_000), 512, Quality::Live).is_err());
}
```

(`assert_no_alloc` needs its global allocator in the test binary — copy how the engine's tests set
it up, inventory section 2.5. The last test is removed by Task 16.)

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-adapter-stretch --release`; FAIL (the crate does not exist).

- [ ] **Step 3: Implement**

- `stretch_ports.rs` as above; exported from `lib.rs`.
- `crates/adapters/stretch/src/signalsmith.rs`: a struct holding the `ssstretch` stretcher, its
  channel count, and planar scratch `Vec<Vec<f32>>` for input (`max_block · 4` frames) and output
  (`max_block` frames), allocated in `new`. `create` configures with the default preset
  (`Quality::Live`) or a larger block (`Quality::Offline`, e.g. the preset's double size) as the
  inventory records. `process`: deinterleave into the scratch, call the wrapper's process with the
  two lengths, set the transpose factor to `pitch` first (only when it changed), interleave the
  output. `prefill`: the wrapper's `seek` with the given input at rate 1. `reset`: the wrapper's
  `reset`. Latencies from the wrapper's `input_latency`/`output_latency`.
- `src/lib.rs`: `StretchFactory` matching on the kind.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-stretch --release && cargo deny check && cargo xtask arch-check`; PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add Cargo.toml Cargo.lock crates xtask .github mise.toml
git commit -m "feat(stretch): the stretcher port and Signalsmith Stretch through its safe Rust wrapper"
```
