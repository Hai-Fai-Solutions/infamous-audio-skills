# Task 16 review — sub-project 6b (live warp), Bungee adapter

Reviewed: commit 6bf9201 on `feat/live-warp-task-16` (worktree lw-16), diff 92642ae..6bf9201, brief
`task-16-bungee.md` + `shared-constraints.md`, report `task-16-report.md`.

**Spec compliance: ❌** (one Critical: the C++ library still aborts on inputs the adapter accepts,
which breaks the controller ruling "errors as StretchFault, never a panic/abort").
**Code quality: not approved** (Critical 1, Important 2–5).

Verification done: `cargo test --release -p infamous-adapter-stretch` passes (bungee 15 in 2.9 s,
signalsmith 11, no_c_allocations 1). On top of that I built an out-of-tree harness on the public
`StretcherFactory`/`Stretcher` API (outside the repo, in the session scratchpad: `bx/src/main.rs`,
`bx/src/bin/alloc.rs`). Every run was a child process under `timeout`, so aborts and hangs show up.

## Findings

### 1. Critical — the library still aborts inside the accepted range (speed ≤ 8, ≤ 8 × pitch)
`crates/adapters/stretch/src/bungee.rs:82,86,89,255-262`

Minimal repro (48 kHz, `max_block` 64, mono or stereo): 100 blocks of 64→64 at pitch 0.5, then
32→256 frames out→in (speed 8) at pitch 1 or 2 → `Stream.h:78: assert(end - begin <= channelStride)`,
SIGABRT. Every call in that sequence passes the adapter's guards (`8 <= 8 * 1`). More configs that
abort with the same pattern (pitch ≈0.5 history, then speed ≳6.7): 48k/128, 44.1k/256, 96k/512,
192k/512, 8k/3, 8k/16, 44.1k/16, 44.1k/64. Random "edge" fuzz (`fuzzedge`) aborted in 9 of 30
configs. Only 48k/512, the config every adapter test uses, survives (12/12 seeds). The headroom is
`2 × max_input`, which scales with the block, but the grain lag grows with sample rate, pitch history
and speed. So the guard `speed <= 8 × pitch`, which looks only at the current call, cannot cover a
crash that depends on what came before. The report's note "pitch → speed switches abort" is this
same bug; it is not fixed.

What holds: speeds **1/8..4** with pitch 0.5..2 (edges plus log-uniform random, block sizes 1..2048,
rates 8k..768k, mono and stereo). 192 fuzz runs (`fuzz4`) and 210 runs over 0.25..4 (`fuzzspec`)
gave no abort, no hang and no fault in range.

Fix: `SPEED = 0.125..=4.0` (the spec clamps the rate to 0.25..4, so nothing is lost). Then
`SPEED_OVER_PITCH` is redundant (4 ≤ 8 × 0.5), so drop it or keep it only as documentation. Rewrite
the module docs ("Speeds the library cannot take"). Another option is headroom that scales with the
grain (sample rate) rather than the block; that would need the same re-fuzz. Either way, parametrize
`random_runs_within_the_ranges_never_fault` and the edge test over sample rates (8k, 44.1k, 96k,
192k) and small blocks (16, 64, 128), and add the deterministic repro above as a regression test.

### 2. Important — `prefill` does not forget what came before: stale pre-seek audio plays after a seek
`bungee.rs:219-237` (and the port contract `crates/application/src/stretch_ports.rs:46-50`)

The stream has no seek, and `prefill` plays only `min(history, input+output)` frames through it. If
the history is shorter than `input + output` (9728), audio from before the seek comes out after it.
Measured: tone, then `prefill` of L_in = 8192 zeros (exactly what Task 17 plans to pass), then
silence → 1536 output frames of full-level old tone. With history 0..1536 (a seek near source
start, where Task 17 clamps `start − L_in` at 0), 8192 frames of old tone. With ≥ 9728 frames:
clean. `reset` would clear it, but `reset` allocates (finding 4), so the engine cannot call it there.

Fix: in `prefill`, always push exactly `input + output` frames: the shortfall as silence first
(`Stream::process(None, …)` is mute input and allocation-free), then the history. Add a test:
"tone, prefill(L_in zeros), the output after it is silent".

Note for the controller (Task 15, outside this diff): Signalsmith's `prefill` leaks too.
It plays ~5120 stale frames even with a 100 000-frame history (its `seek` does not clear the
output). The port does not say whether `prefill` forgets history. That needs a port-level rule
before Task 17: either `prefill` forgets (and each adapter makes that true), or the engine calls
`reset` first (which Bungee cannot do on the audio thread).

### 3. Important — the reported latency is wrong for small blocks and high rates; the split is wrong at low rates
`bungee.rs:93-94,150-185`

Warm-up runs at most 64 blocks of `min(max_block, 512)` frames and stops at the first block whose
latency equals the previous one. With small steps the reported latency stays flat between grains, so
the loop stops early. Impulse-measured vs reported (sum):

| config | reported | measured |
|---|---|---|
| 48k / mb 1 | 8256 | 9728 |
| 48k / mb 4 | 8448 | 9728 |
| 48k / mb 16 | 9216 | 9728 |
| 192k / mb 64 | 36864 | 38912 |
| 384k / mb 64 | 69632 | 77824 |
| 768k / mb 64 | 135168 | 155648 |

48k with mb ≥ 32 is exact. The pre-roll (`-output_position()` after the first block) also depends
on the block size at low rates: 8 kHz mb 128 gives {1024, 192}, mb 1024 gives {704, 512} (same
total). At speed ≠ 1 that leads to up to 320 frames (40 ms at 8 kHz) of playhead error; 11.025 kHz
gives up to 128.

Fix: warm up by frames, not blocks: feed silence until the input position passes a bound that
scales with the rate (e.g. ≥ 2 × the settled latency, or until it has been stable across more than
one grain), and measure the pre-roll with a small first block. Test the impulse latency over
{8k, 48k, 192k} × {16, 64, 512}, not only 48k/512.

### 4. Important — `reset` allocates; the port does not say so
`bungee.rs:212-217` vs `stretch_ports.rs:44-46`

The port says only that `process` runs on the audio thread. Signalsmith's `reset` is allocation-free
(10 µs), so an engine written against the port and tested with Signalsmith or the fake stretcher can
call `reset` on the audio thread. The only warning is in the Bungee module docs. Measured cost: 58
mallocs, 0.8 ms (48k) to 3.8 ms (192k). Two fixes:
(a) Make `reset` allocation-free: flush with `input + output` frames of mute input, the same
mechanism as fix 2, so both adapters behave the same and the contract stays simple. Recommended.
(b) Document in the port that `reset` may allocate (control thread only). Task 17 would then need
a build/prefill/swap path, and the fake stretcher should allocate in `reset` so engine tests catch
misuse.

### 5. Important (handoff to Task 17/19) — the CPU cost of Bungee `prefill` on the audio thread, and the empty-input fault
Task 17 calls `stretcher.prefill` inside `WarpInput::pull`, which is the audio thread. Bungee's
`prefill` of L_in + L_out frames costs **2.3 ms at 48k** (128-frame period 2.67 ms), **4.1 ms at
96k/256** (period 2.67 ms) and **9.2 ms at 192k** — per stem. Signalsmith takes 14–42 µs. A seek
with several Bungee stems will overrun the callback. Task 17 needs to spread Bungee priming over
blocks or do it off the audio thread; record that in the Task 17 brief.

Also: `process` with `in_frames == 0` and `out_frames > 0` is a fault (`bungee.rs:255-259`;
bungee-rs asserts on 0). Task 17's `source_frames = floor(carry + frames·rate)` is 0 for blocks
under 4 frames at rate 0.25, so tiny host or split blocks would play silent faults with Bungee. Task
17 must keep `source_frames ≥ 1` (and the speed in [1/8, 4] after fix 1). Pitch must stay exactly
within [0.5, 2]: `2f64.powf(-1.0)` is exactly 0.5, but a glided pitch should be clamped, not only
the target.

### 6. Minor — `unsafe_code = "deny"` in the adapter crate
`crates/adapters/stretch/Cargo.toml:20-25`, `xtask/src/lints.rs:5,24`, `xtask/src/unsafe_scan.rs:24-25,275-278`

The relaxation does widen what the compiler allows: any file of the crate could `#[allow(unsafe_code)]`.
The xtask scan closes that gap. The keyword and any `unsafe_code` relaxation are allowed only in the
exact path `crates/adapters/stretch/tests/no_c_allocations.rs`, and there is a unit test (including
`!is_allowed(".../stretch/tests/bungee.rs")`). So it is pinned, as long as `arch-check` runs in CI.
It still departs from shared-constraints ("`unsafe_code` stays forbidden in our crates") and from
the ruling "unsafe only in stretch-ffi", and it duplicates about 60 interposer lines.

A cleaner option to offer: a tiny dev-only crate (e.g. `crates/adapters/alloc-counter`, one
allow-listed `src/lib.rs`) exporting the interposer and `count()`, used as a dev-dependency by both
tests. The stretch crate then goes back to `forbid` and the copy is gone. Controller's call.

Also: `lints.rs:5` is an over-long doc line.

### 7. Minor — the allocation test covers a narrow path
`tests/no_c_allocations.rs` drives only speeds 0.8–1.25 and pitch 1/1.19 at 48k/512. My
interposer run over the full accepted range (speeds 1/8..4 plus refused calls, pitch 0.5..2, mute
blocks, interleaved prefills, 48k/64, 96k/256, 8k/128, 44.1k/1024) counted **0** C allocations on
the first and second pass; the mechanism was checked (`reset` = 58). So the claim holds. The test
would be stronger with an edge-speed and pitch-0.5/2 segment.

### 8. Minor — the post-check is sound
`bungee.rs:295-298`

The non-finite/`|v|>64` check scans the interleaved output with `iter().any` and `fill(0.0)`: no
allocation, and it runs after the copy, so the zero-padded tail is covered too. NaN, ±inf, f32::MAX
or 1e30 input: the poisoned block plays silence with a fault for 11 blocks, and the stream recovers
by itself after about 23 blocks (no reset needed); after a reset, 0 faults. Denormals: no faults. No
non-finite value ever reached the output in any run. Note: one fault silences the whole block
(acceptable; the engine counts it).

### 9. Minor — what is fine
- Speeds ≥ 30 or ≤ 1/8: refused. No hang in any run, including blocks of 1–3 frames, max_input
  blocks, and odd rates 8k..768k.
- Pitch NaN, inf, ≤0 and out of range: refused, output silent.
- Process after a fault, repeated faults, reset then process, empty prefill, 1M-frame prefill,
  partial-frame prefill: all fine.
- Latency semantics at 48k: `{input: 8192, output: 1536}` matches impulses within 1 frame at speeds
  0.5, 2 and 4, at 48k and 192k (16384+3072 at 96k), and `input/s + output` holds. It fits the port's
  "read ahead `input` source frames, hear it `output` later", as Signalsmith's input+output does.
  (The difference is the split: Signalsmith 2880/2880 is symmetric; Bungee is mostly pre-roll.)
  Engine displays must use `input/rate + output`.
- deny.toml: MPL-2.0 is already on the global allow list with the "unmodified" comment, so D11 is
  met as far as cargo-deny can check. The brief's sentence "it cannot be limited to bungee-rs/bungee-sys" is
  not accurate: cargo-deny `[[licenses.exceptions]]` could allow MPL-2.0 per crate (cssparser*,
  bungee-rs, bungee-sys) and drop it from the global list. That is a policy choice, not a defect.
  Fix the wording, or tighten if the controller wants per-crate MPL.
- CI/mise: cmake was already in `ci.yml` (install_args `rust cmake`) and `mise.toml` (`cmake = 4.4.4`)
  from Task 15, so no change was needed. The no_c_allocations test is gated to linux-gnu, and
  `build.rs` adds `-rdynamic` to linux tests only, so macOS CI is unaffected.
- Tests: the fuzz is deterministic (xorshift with fixed seeds), runtime ~3 s, no flakiness seen over
  repeated runs. The edge and fuzz tests only use 48k/512 and 48k/64-mono, which is why they missed
  finding 1. The finite-output assert in the fuzz test is close to vacuous: the adapter already
  silences non-finite blocks, so `is_ok() == allowed` is the real check, and that check is good.

### 10. Minor — nits
- `crates/adapters/stretch/Cargo.toml:3`: the description still says "(Signalsmith Stretch)" only.
- `bungee.rs:272-279`: duplicates `deinterleave` (`189-199`). Borrow the fields separately
  (`let Self { stream, input, .. } = self`) and call one helper.
- `output` buffers are `max_block + 1`: the `+1` is unneeded (integer output counts make bungee-rs
  dither to exactly `out_frames`). Harmless; comment it or drop it.
- `Quality` is ignored for Bungee (`lib.rs` create arm). Fine for Live, but Task 18 (offline
  export) should know.
- `new` bounds only `max_input × 2` against i32. The C++ side computes `channelStride × channels`
  (+ its own grain size) in `int`, and a huge `max_block` aborts on allocation instead of returning
  `PortError`. Signalsmith has the same gap, and engine blocks are small. A sane cap (e.g.
  `max_block ≤ 65536`) would make `create` total.

## Must fix before merge
1 (narrow SPEED to ≤ 4, plus multi-rate/small-block fuzz and the repro test), 2 (flushing prefill),
3 (frame-based warm-up and multi-config latency test), 4 (allocation-free reset, or a documented
port contract). 5 goes into the Task 17 brief.
