# Task 18 — M17 (fuzz): hostile blocks and parameters through a hosted plugin

> Task 18 of the plugin SDK follow-ups plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 17 (both edit `plugins/compressor/src/plugin.rs`; 17 first) · **Can run in parallel with:** everything else · **Shared files (append conflicts possible):** `plugins/compressor/src/plugin.rs` (Task 17), new file `crates/adapters/engine/tests/clap_fuzz.rs`
> **Gates sub-project 4:** no

**The gap (review M17, first half).** The architecture overview's testing section asks for a `process()` fuzz
test. Nothing feeds a hosted plugin random block sizes, non-finite samples or random parameter values. The
original plan's validator results (`mise.toml`) say the reference validator's `param-fuzz-*` tests crashed
once on the fixture; our own suite has no equivalent.

**What this task adds.**
1. `tests/clap_fuzz.rs`, host level: deterministic pseudo-random (xorshift, fixed seeds, no new dependency)
   blocks of 1…4096 frames, random parameter changes (in range, out of range, `NaN`) on the compressor and
   on the test fixture, mono and stereo. Properties: nothing panics or aborts, the block length is
   preserved, and finite input gives finite output. A separate test pushes blocks full of `NaN`/`±inf`/huge
   values through the host path and asserts only that the host survives and keeps the block length (what a
   plugin does with garbage is the plugin's business — but the *host* must not break).
2. Plugin level, in `plugins/compressor/src/plugin.rs`: after a burst of non-finite samples the compressor
   must come back. A feedback-style envelope that ever sees `NaN` stays `NaN` for ever, so one bad block
   from a broken upstream effect would mute the stem until the project is reloaded.

**Step 3 is an inventory step with a conditional fix.** When this plan was revised the property was probed on
a scratch copy of the tree (`api-inventory.md` V6): the compressor **already recovers** from a block of
`NaN`/`±inf`/`f32::MAX`, so the plugin-level test is green on arrival and Step 4 is expected to be skipped.
It stays in the plan because the answer depends on the DSP, which may change; run Step 3 for real and trust
what you see.

**Files:**
- Create: `crates/adapters/engine/tests/clap_fuzz.rs`
- Modify: `plugins/compressor/src/plugin.rs` (tests; conditionally `run`)

**Interfaces:**
- Consumes: `support::{COMPRESSOR_ID, FIXTURE_ID, PathLocator}`, `ClapEffectResolver`, `CreatedEffect`, `EffectControl::{params, set_param, poll}`, `InfamousCompressor::{start, run}` (Task 17).
- Produces: nothing other tasks use.

- [ ] **Step 1: Write the host-level fuzz test**

Create `crates/adapters/engine/tests/clap_fuzz.rs`:

```rust
//! Hostile input through a hosted plugin: random block sizes, random parameter values, samples
//! that are not numbers (review finding M17). Deterministic: fixed seeds, no wall clock.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use infamous_adapter_engine::{ClapEffectResolver, CreateRequest, CreatedEffect, EffectResolver};
use infamous_domain::{EffectKind, EffectSlot, PluginId, SlotId};
use infamous_units::SampleRate;
use support::{COMPRESSOR_ID, FIXTURE_ID, PathLocator};

/// The most frames the host ever hands a plugin (`clap::MAX_FRAMES`).
const MAX_FRAMES: usize = 4_096;

/// xorshift64: deterministic, dependency-free.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    /// A sample in [-1, 1).
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 8_388_608.0 - 1.0
    }
}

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

/// A block length in 1..=`MAX_FRAMES`; the two extremes are hit on a fixed schedule, because a
/// uniform draw reaches the upper bound only once in 4096 blocks (the mutation check below
/// would otherwise stay green).
fn block_len(rng: &mut Rng, round: usize) -> usize {
    match round % 10 {
        0 => 1,
        1 => MAX_FRAMES,
        _ => 1 + rng.below(MAX_FRAMES),
    }
}

/// A block that is anything but well-behaved.
fn hostile(rng: &mut Rng) -> f32 {
    match rng.below(8) {
        0 => f32::NAN,
        1 => f32::INFINITY,
        2 => f32::NEG_INFINITY,
        3 => f32::MAX,
        4 => f32::MIN_POSITIVE / 4.0, // subnormal
        5 => 1.0e20,
        _ => rng.unit(),
    }
}

#[test]
fn random_blocks_and_parameters_never_break_the_host_path() {
    for (seed, plugin) in [(0x9E37_79B9_7F4A_7C15_u64, COMPRESSOR_ID), (0xD1B5_4A32_D192_ED03, FIXTURE_ID)] {
        for channels in [1_usize, 2] {
            let CreatedEffect {
                mut effect,
                control,
            } = create(plugin, channels);
            let mut control = control.unwrap();
            let params = control.params();
            assert!(!params.is_empty());
            let mut rng = Rng(seed ^ channels as u64);
            for round in 0..300 {
                if rng.below(3) == 0 {
                    let param = &params[rng.below(params.len())];
                    let span = param.max - param.min;
                    let value = match rng.below(6) {
                        0 => f64::NAN,
                        1 => param.max + span, // out of range: must clamp, not break
                        2 => param.min - span,
                        _ => param.min + f64::from(rng.unit() * 0.5 + 0.5) * span,
                    };
                    let _ = control.set_param(param.id, value); // an error is fine, a panic is not
                }
                if round % 20 == 0 {
                    let _ = control.poll();
                }
                let frames = block_len(&mut rng, round);
                let mut block: Vec<Vec<f32>> = (0..channels)
                    .map(|_| (0..frames).map(|_| rng.unit()).collect())
                    .collect();
                let mut views: Vec<&mut [f32]> = block.iter_mut().map(Vec::as_mut_slice).collect();
                effect.process(&mut views);
                for channel in &block {
                    assert_eq!(channel.len(), frames);
                    assert!(
                        channel.iter().all(|v| v.is_finite() && v.abs() < 1_000.0),
                        "{plugin} with {channels} channel(s) produced a non-finite or huge sample in round {round}"
                    );
                }
            }
        }
    }
}

/// The host must survive garbage: whatever the plugin makes of it, the block keeps its length
/// and nothing panics, aborts or hangs. (What the plugin recovers to is tested in the plugin.)
#[test]
fn non_finite_and_huge_samples_do_not_break_the_host() {
    for plugin in [COMPRESSOR_ID, FIXTURE_ID] {
        let CreatedEffect { mut effect, .. } = create(plugin, 2);
        let mut rng = Rng(0xA076_1D64_78BD_642F);
        for round in 0..100 {
            let frames = block_len(&mut rng, round);
            let mut left: Vec<f32> = (0..frames).map(|_| hostile(&mut rng)).collect();
            let mut right: Vec<f32> = (0..frames).map(|_| hostile(&mut rng)).collect();
            effect.process(&mut [&mut left, &mut right]);
            assert_eq!(left.len(), frames);
            assert_eq!(right.len(), frames);
        }
    }
}
```

- [ ] **Step 2: Run it**

Run: `cargo test -p infamous-adapter-engine --test clap_fuzz`
Expected: PASS on arrival if the host path is sound (this is a hunting test: green is a result, not a
defect). If a property fails, the message names the plugin, layout and round — reproduce with that seed,
fix the host or plugin, keep the test. Do the **mutation check** once: temporarily change `MAX_FRAMES` in the
test to `4_097` and confirm the run fails (the host's contract violation fires — `should_panic`-style
debug assertion from `ClapEffect::process`), then restore it. That proves the test reaches the plugin.

- [ ] **Step 3: Plugin-level recovery test (V6)**

In `plugins/compressor/src/plugin.rs` `mod tests` (after Task 17's tests):

```rust
    /// One block of garbage from a broken upstream effect must not mute the stem for good: the
    /// compressor's envelope would keep a NaN for ever. After the burst, ordinary audio comes
    /// through again (review finding M17, probe V6).
    #[test]
    fn a_burst_of_non_finite_samples_does_not_poison_the_compressor() {
        let mut plugin = InfamousCompressor::default();
        plugin.start(SampleRate(48_000));
        let mut garbage = vec![f32::NAN; 256];
        garbage[10] = f32::INFINITY;
        garbage[11] = f32::NEG_INFINITY;
        garbage[12] = f32::MAX;
        let mut other = garbage.clone();
        let _ = plugin.run(&mut [&mut garbage, &mut other]);

        // Ordinary audio afterwards: finite in, finite out — within a few blocks.
        let mut last = vec![0.0_f32; 512];
        for _ in 0..16 {
            let mut left = vec![0.3_f32; 512];
            let mut right = vec![-0.3_f32; 512];
            let _ = plugin.run(&mut [&mut left, &mut right]);
            last = left;
        }
        assert!(
            last.iter().all(|v| v.is_finite()),
            "the compressor never recovered from a block of non-finite samples"
        );
    }
```

Run: `cargo test -p infamous-plugin-compressor --lib a_burst_of_non_finite`

**If it PASSES** (what the plan's second pass saw), keep the test as a guard and skip to Step 5.
**If it FAILS** (a later DSP change latched `NaN`), continue with Step 4.

- [ ] **Step 4: Conditional fix — sanitise at the plugin boundary**

In `InfamousCompressor::run`, before `compressor.process(channels)`:

```rust
        // A plugin cannot trust its host's other effects: a NaN or infinity would stay in the
        // compressor's envelope for ever. Silence is the safe reading of "not a number".
        for channel in channels.iter_mut() {
            for sample in channel.iter_mut() {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }
        }
        compressor.process(channels);
```

Run the test again. If it still fails, the cause is a *finite* extreme (`f32::MAX` squares to infinity in
the level detector): clamp instead, `*sample = sample.clamp(-1.0e6, 1.0e6)` after the finite check, and say in
the ledger which one it was. The test from Task 17 (`processing_a_block_allocates_nothing`) must stay green:
the loop allocates nothing.

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add crates/adapters/engine/tests/clap_fuzz.rs plugins/compressor
git commit -m "test(engine): fuzz the hosted plugin's audio path with hostile blocks and parameters"
```
(If Step 4 ran, the one commit is `fix(compressor): survive non-finite input and fuzz the hosted audio path` instead.)
