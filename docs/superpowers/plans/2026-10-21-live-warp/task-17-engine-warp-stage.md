# Task 17 — Engine: the real-time warp stage

> Task 17 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) and section 3 (engine) of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 13, 15 · **Can run in parallel with:** 14 · **Shared files:** **E** (`live.rs`, `core.rs`, `lib.rs`), `input.rs`, `voice.rs`, `compile.rs`, `engine.rs`

Spec section 5 in the live engine. The design reuses what exists:

- **`WarpInput`** wraps a stem's `StemInput` (the prefetch stream) and is itself a `StemInput`:
  `pull(out, frames)` takes exactly the **source** frames the core decided for this block from the
  inner input, runs them through the voice's stretcher and writes `frames` output frames. `Voice`
  does not change except for one forwarding method.
- **The core decides consumption once per block** (L8): `RealtimeCore` owns the `WarpState` (the
  map as a preallocated slice, the gliding rate and pitch, the fractional carry, `neutral`) and, per
  block, computes `source_frames = floor(carry + frames · rate)`, splits a block that crosses a
  segment start, and hands the same `BlockWarp { source_frames, pitch }` to every voice before
  `voice.process_block`. It returns the consumed source frames so the transport advances by them.
- **Neutral** (`plan.neutral`): `WarpInput` passes straight through — no stretcher call, no latency,
  bit-identical (L9).
- **Seek / restart:** `WarpInput::restart(start, loop)` restarts the inner input at
  `start − L_in` (clamped at 0) and marks itself "needs prefill"; the first `pull` after the stream is
  ready reads `L_in` frames into `stretcher.prefill`. **Loops** need nothing: the prefetch stream
  already wraps the source sample-exactly, so the stretcher hears the loop as continuous audio.
- **Latency:** the published position is `position − round(L_out · rate)` (source frames, saturating).
- **A stretcher-kind change** recompiles the voices through the existing graph-load path (the kind
  is part of the compile context), which fades old voices out and new ones in — no new crossfade
  code. A plan with the same kind only sends `Message::SetWarp`.
- **Glide:** rate and pitch move toward the plan's values with a one-pole smoother of ≈50 ms per
  block, so a speed change does not jump.
- Stretchers are created on the control thread through the `StretcherFactory` the engine got at
  construction, one per voice, also while neutral (so leaving neutral allocates nothing).

**Files:**
- Create: `crates/adapters/engine/src/warp.rs` (`WarpState`, `BlockWarp`, `WarpInput`), `src/testing.rs` addition (`FakeStretcher`, `FakeStretcherFactory`)
- Modify: `input.rs` (`StemInput::set_block_warp` with an empty default), `voice.rs` (`set_block_warp` forwarding to the input), `core.rs` (owns `WarpState`; `process_block` returns the consumed source frames), `compile.rs` (wrap every voice's input in a `WarpInput`; the kind in `CompileContext`), `live.rs` (`Message::SetWarp`, the transport advances by consumed frames, the published position), `engine.rs` (`NativeEngine::new` takes an `Arc<dyn StretcherFactory>`; `set_warp`), `render.rs` (passes the identity for now — Task 18)

**Interfaces:**
- `NativeEngine::new(…, stretchers: Arc<dyn StretcherFactory>)` (the composition root passes the adapter's factory in Task 19; tests pass `FakeStretcherFactory`)
- `impl AudioEngine for NativeEngine { fn set_warp(&mut self, plan: &WarpPlan) -> Result<(), PortError> }`
- `pub(crate) struct BlockWarp { pub source_frames: usize, pub pitch: f64, pub neutral: bool }`
- `FakeStretcher` — deterministic: linear-interpolation resampling of the input block to the output length (it changes the pitch, which is fine for engine tests), a configurable latency (delays its output by `L_out` frames), counts its calls

- [ ] **Step 1: Write the failing tests** — in `warp.rs` and `live_changes_tests.rs` (the engine's live-engine test file; use its rig to build a `NativeEngine` on the fake backend):

```rust
    #[test]
    fn neutral_settings_are_bit_identical() {
        let (plain, _) = render_live(vec![stem(1, "a", Channels::Stereo, 48_000)], None, 48_000);
        let (neutral, _) = render_live(vec![stem(1, "a", Channels::Stereo, 48_000)], Some(neutral_plan()), 48_000);
        assert_eq!(plain, neutral);
    }

    #[test]
    fn half_speed_consumes_half_the_source() {
        let (_, positions) = render_live(vec![stem(1, "a", Channels::Mono, 96_000)], Some(constant_plan(0.5)), 48_000);
        let last = *positions.last().unwrap();
        assert!((last as i64 - 24_000).abs() <= 512, "after 48 000 output frames at 0.5 the source is at ≈24 000, not {last}");
    }

    #[test]
    fn two_stems_stay_aligned_while_the_map_changes() {
        // Two identical stems, one hard left, one hard right: the two output channels must stay equal.
        let mut a = stem(1, "x", Channels::Mono, 96_000);
        a.mix.pan = -1.0;
        let mut b = stem(2, "x", Channels::Mono, 96_000);
        b.mix.pan = 1.0;
        let plan = WarpPlan { map: WarpMap::new(vec![(FrameCount(0), 0.8), (FrameCount(20_000), 1.3), (FrameCount(40_000), 0.6)]).unwrap(), ..constant_plan(1.0) };
        let (out, _) = render_live(vec![a, b], Some(plan), 48_000);
        for frame in out.chunks_exact(2) {
            assert_eq!(frame[0], frame[1]);
        }
    }

    #[test]
    fn a_new_plan_keeps_the_source_position() {
        let mut rig = live_rig(vec![stem(1, "a", Channels::Mono, 200_000)]);
        rig.engine.set_warp(&constant_plan(0.8)).unwrap();
        rig.engine.play().unwrap();
        rig.drive(24_000);
        let before = rig.source_position();
        rig.engine.set_warp(&constant_plan(1.2)).unwrap();
        rig.drive(256);
        let after = rig.source_position();
        assert!(after >= before && after - before < 1_000, "{before} → {after}");
    }

    #[test]
    fn a_seek_while_stretched_starts_on_time() {
        let mut rig = live_rig_with_latency(vec![stem(1, "a", Channels::Mono, 200_000)], 256, 1_024);
        rig.engine.set_warp(&constant_plan(0.8)).unwrap();
        rig.engine.seek(FrameCount(100_000)).unwrap();
        rig.engine.play().unwrap();
        rig.drive_until_ready();
        assert!(rig.fake_stretchers().iter().all(|s| s.prefilled_from() == Some(100_000 - 256)));
    }

    #[test]
    fn a_loop_wraps_without_a_gap_while_stretched() {
        let mut rig = live_rig(vec![stem(1, "ramp", Channels::Mono, 48_000)]);
        rig.engine.set_warp(&constant_plan(0.8)).unwrap();
        rig.engine.set_loop(Some(LoopRegion::new(FrameCount(10_000), FrameCount(20_000)).unwrap())).unwrap();
        rig.engine.seek(FrameCount(10_000)).unwrap();
        rig.engine.play().unwrap();
        let fed = rig.drive_and_collect_stretcher_input(40_000);
        // The stretcher saw 10 000..20 000, then 10 000.. again — no zeros at the joins.
        assert!(fed.windows(2).all(|w| w[1] != 0.0 || w[0] == 0.0));
    }

    #[test]
    fn the_playhead_is_compensated_for_latency() {
        let mut rig = live_rig_with_latency(vec![stem(1, "a", Channels::Mono, 200_000)], 256, 2_000);
        rig.engine.set_warp(&constant_plan(1.0 * 0.999)).unwrap(); // not neutral, rate ≈ 1
        rig.engine.play().unwrap();
        rig.drive(48_000);
        let shown = rig.published_position();
        let real = rig.source_position();
        assert!(real - shown >= 1_900 && real - shown <= 2_100, "{real} − {shown}");
    }

    #[test]
    fn a_change_of_stretcher_kind_rebuilds_the_voices() {
        let mut rig = live_rig(vec![stem(1, "a", Channels::Mono, 48_000)]);
        rig.engine.set_warp(&constant_plan(0.8)).unwrap();
        let created = rig.factory.created();
        rig.engine.set_warp(&WarpPlan { kind: StretcherKind::Bungee, ..constant_plan(0.8) }).unwrap();
        assert!(rig.factory.created() > created);
        assert_eq!(rig.factory.last_kind(), Some(StretcherKind::Bungee));
    }

    #[test]
    fn the_warp_stage_never_allocates() {
        assert_no_alloc_while_rendering(constant_plan(0.7));
    }
```

(Build `render_live`, `live_rig`, `live_rig_with_latency`, `constant_plan`, `neutral_plan` and the
rig accessors in the test module from the existing live-engine rig of `live_changes_tests.rs`; the
fake stretcher records what it was fed and where it was prefilled from. `assert_no_alloc_while_rendering`
follows `core.rs`'s `process_block_never_allocates`.)

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-adapter-engine warp`; FAIL to compile.

- [ ] **Step 3: Implement**

`warp.rs` — the core's state and the per-block decision:

```rust
/// What the core tells every voice for one block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BlockWarp {
    /// Source frames to take this block (the same for every voice).
    pub source_frames: usize,
    /// The pitch ratio.
    pub pitch: f64,
    /// Pass the audio through unchanged.
    pub neutral: bool,
}

/// The audio thread's warp: the map, the glides, the fractional carry.
pub(crate) struct WarpState {
    map: Box<[(u64, f64)]>,
    rate: f64,
    pitch: f64,
    target_pitch: f64,
    carry: f64,
    neutral: bool,
    glide: f64, // per-block smoothing coefficient for ≈50 ms at the block size
}

impl WarpState {
    /// The source frames of the next block of `frames` output frames at source `position`.
    pub fn next_block(&mut self, position: u64, frames: usize) -> BlockWarp {
        if self.neutral {
            return BlockWarp { source_frames: frames, pitch: 1.0, neutral: true };
        }
        let target = rate_at(&self.map, position);
        self.rate += (target - self.rate) * self.glide;
        self.pitch += (self.target_pitch - self.pitch) * self.glide;
        let exact = self.carry + frames as f64 * self.rate;
        let source_frames = exact.floor() as usize;
        self.carry = exact - source_frames as f64;
        BlockWarp { source_frames, pitch: self.pitch, neutral: false }
    }
}
```

(`rate_at` is a binary search over the slice — no allocation. A block crossing a segment start is
handled by the glide: the rate moves toward the new segment's rate within ≈50 ms, which is below a
beat; splitting blocks exactly is not needed for audible correctness and keeps every voice's pull a
single call. Note this in the module doc as a deliberate simplification of spec section 5.)

`WarpInput`: fields `inner: Box<dyn StemInput>`, `stretcher: Box<dyn Stretcher>`, preallocated
`source: Vec<f32>` (`max_block · MAX_RATE · channels`), `block: BlockWarp`, `needs_prefill: bool`,
`prefill_buf: Vec<f32>`. `pull(out, frames)`: neutral → `inner.pull(out, frames)`; else, if
`needs_prefill` and `inner.ready(L_in)`, pull `L_in` frames into `prefill_buf`, `stretcher.prefill`,
clear the flag; pull `block.source_frames` into `source` (zero the rest if short), then
`stretcher.process(&source[..n·ch], &mut out[..frames·ch], block.pitch)`; on `Err`, zero `out` and
count a fault (read by the engine's health like `take_read_errors`). Return `frames`.

`core.rs`: `process_block(&mut self, out, frames, retire) -> usize` gets `let warp = self.warp.next_block(self.position_hint, frames);`, calls `voice.set_block_warp(warp)` for each voice before processing, and returns `warp.source_frames`. `live.rs` advances the transport by that value instead of `frames`, and publishes `position.saturating_sub((L_out as f64 * rate) as u64)`; `Message::SetWarp(Box<[(u64, f64)]>, f64, bool)` installs a new map (the old boxed slice is retired through the `Retirer`).

`engine.rs`: `set_warp(plan)`: if `plan.kind != self.kind`, store it and reload the current graph
(the compile context now creates stretchers of the new kind); otherwise build the boxed map on this
thread and send `Message::SetWarp`.

`compile.rs`: every voice's input becomes `WarpInput::new(input, factory.create(kind, channels, rate, max_block, Quality::Live)?)`; a factory error falls back to `StretcherKind::Signalsmith` once, then fails the compile with the error (Task 19 reports the fallback).

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-engine --release`; PASS, including all existing engine tests (they construct the engine with `FakeStretcherFactory` and neutral warp, which is bit-identical).

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/adapters/engine
git commit -m "feat(engine): the live warp stage — one map, one consumption per block, latency compensated, neutral bypass"
```
