# Task 16 — Bungee adapter

> Task 16 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) and section 2.4 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 15 · **Can run in parallel with:** 6, 7, 11 · **Shared files:** `crates/adapters/stretch/src/lib.rs`, root `Cargo.toml`, `.github/workflows/ci.yml`, `mise.toml`

The second stretcher (L6) through `bungee-rs`'s high-level stream API (MPL-2.0, used unmodified —
overview D11). Bungee is a push/pull streamer with a per-call speed and pitch; the adapter turns the
port's "input block → output block, ratio = rate" into Bungee's calls with `speed = in / out`.
Building it needs **CMake** and C++17, and the crate's C++ sources come as a git submodule — add
CMake to CI and `mise.toml`.

**Files:**
- Create: `crates/adapters/stretch/src/bungee.rs`, `tests/bungee.rs`
- Modify: `crates/adapters/stretch/src/lib.rs` (the `Bungee` arm), `Cargo.toml` (`bungee-rs = "=<version>"`), `tests/signalsmith.rs` (delete `bungee_is_not_there_yet`), CI and `mise.toml` (CMake), `deny.toml` (allow MPL-2.0 for `bungee-rs`/`bungee-sys` only, if it is not allowed already — overview D11 allows MPL-2.0 for unmodified dependencies)

**Interfaces:** `bungee::BungeeStretcher` implementing `Stretcher`; `StretchFactory::create(StretcherKind::Bungee, …)` returns it.

- [ ] **Step 1: Write the failing tests** — `tests/bungee.rs`: the same five checks as
  `tests/signalsmith.rs` (half speed keeps the pitch, 1.5× keeps it on stereo, +3 st, the reported
  latency against an impulse, `process` without allocation) with `StretcherKind::Bungee`. Copy the
  helpers `sine`, `frequency` and `stretch` from `tests/signalsmith.rs` into a shared
  `tests/common/mod.rs` first and use them from both files (the `stretch` helper takes the kind as a
  parameter).

```rust
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use infamous_domain::{Channels, StretcherKind};

#[test]
fn half_speed_keeps_the_pitch() {
    let out = stretch(StretcherKind::Bungee, 0.5, 1.0, Channels::Mono);
    assert!((frequency(&out, 1) - 440.0).abs() < 4.0, "{}", frequency(&out, 1));
}

#[test]
fn one_and_a_half_speed_keeps_the_pitch() {
    let out = stretch(StretcherKind::Bungee, 1.5, 1.0, Channels::Stereo);
    assert!((frequency(&out, 2) - 440.0).abs() < 4.0);
}

#[test]
fn three_semitones_up_at_normal_speed() {
    let out = stretch(StretcherKind::Bungee, 1.0, 2.0_f64.powf(3.0 / 12.0), Channels::Mono);
    assert!((frequency(&out, 1) - 440.0 * 2.0_f64.powf(0.25)).abs() < 5.0);
}

#[test]
fn the_reported_latency_matches_an_impulse() {
    let peak = impulse_peak(StretcherKind::Bungee);
    assert!(peak.0.abs_diff(peak.1) <= 128, "peak at {}, reported {}", peak.0, peak.1);
}

#[test]
fn process_does_not_allocate() {
    assert_process_does_not_allocate(StretcherKind::Bungee);
}
```

(`impulse_peak` and `assert_process_does_not_allocate` are the bodies of the Signalsmith tests moved
into `common` and parameterised by the kind. Bungee's latency tolerance is wider — its grains are
larger — record the measured value in your report.)

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-adapter-stretch --release --test bungee`; FAIL.

- [ ] **Step 3: Implement** `BungeeStretcher` over the stream API recorded in the inventory:
  preallocated planar scratch, `process` = feed `input` and pull exactly `output.len() / channels`
  frames at `speed = in_frames / out_frames` and `pitch`; when the stream delivers fewer frames than
  asked (start-up), zero the rest — not an error. `prefill` feeds the input at speed 1 and discards the
  output. If `bungee-rs`'s stream allocates per call (the allocation test fails), STOP and report:
  the fix belongs upstream or needs a design decision.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-stretch --release && cargo deny check`; PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add Cargo.toml Cargo.lock crates deny.toml .github mise.toml
git commit -m "feat(stretch): Bungee as the second stretcher, chosen per project"
```
