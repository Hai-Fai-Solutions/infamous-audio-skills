# Task 9 — Live changes: mix ramps, chain and source swaps, stems added and removed

> This is Task 9. of the audio engine plan. Tasks run test-first, in order. Global constraints, review focus and the file structure live in [`shared-constraints.md`](shared-constraints.md); the spec is [`../../specs/2026-10-15-audio-engine-design.md`](../../../specs/2026-10-15-audio-engine-design.md).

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
  - `ChainFade` (`new(old, frames)`, `(...)`, `is_done()`); `Planar::copy_from`.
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

> **Signature change that spans Tasks 9–10:** `Voice::new` gains a `fade_in: bool` parameter.
> When `true`, the level ramp starts at 0 and ramps to the target over `ramp_frames` (a 5 ms
> fade-in), so a stem added while playing does not click. Task 9's tests use it; Task 10's
> `apply_diff` passes `true` for newly added stems and `false` for the initial load (where the
> transport fade-in already covers it).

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
    let voice = crate::voice::Voice::new(&spec, true, Box::new(DirectInput::new(reader)), chain, true, 512, 240, true);
    r.send(Message::AddStem { voice: Box::new(voice), mix: spec.mix });
    let out = r.run(30);
    assert!((out[out.len() - 1] - 0.3).abs() < 1e-4, "{}", out[out.len() - 1]);
}

#[test]
fn an_added_stem_fades_in_without_a_click() {
    // A non-constant signal exposes the click of a stem that starts at full level:
    // the first frame of the added stem jumps from 0 to its full value in one sample.
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000])]);
    r.start();
    let mut spec = stem(2, "b", Channels::Mono, 200_000);
    spec.mix = StemMix::default();
    // A ramp signal: every frame differs, so a full-level start would show a large step.
    let signal: Vec<f32> = (0..200_000).map(|n| 0.2 * (n as f32 * 1e-4).sin()).collect();
    let o = opener(vec![("b", Channels::Mono, signal)]);
    let reader = o.open(&spec.source).unwrap();
    let chain = ChainRuntime::build(&[], 1, &r.registry, RATE).unwrap();
    // fade_in = true: the added stem's level ramps from 0 to full over 5 ms.
    let voice = crate::voice::Voice::new(&spec, true, Box::new(DirectInput::new(reader)), chain, true, 512, 240, true);
    r.send(Message::AddStem { voice: Box::new(voice), mix: spec.mix });
    let out = r.run(30);
    // No click: the largest single-frame step stays small (the 0.1 stem is constant, so any
    // large step comes from the added stem's level jumping).
    assert!(max_step(&out) < 0.02, "step {}", max_step(&out));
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
Expected: FAIL to compile (`Retirer`, new `Message` variants, `build_live` signature, and the new
`Voice::new` `fade_in` argument).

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
        self.data[1][..frames].copy_from_slice(&other.data[1..frames]);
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
3. **Change `Voice::new`'s signature** to add a trailing `fade_in: bool` parameter. When
   `fade_in` is `true`, the level ramp starts at 0 and ramps to the target over `ramp_frames`
   (so a stem added while playing fades in instead of clicking); when `false`, the level ramp
   starts at the target (the initial load, where the transport fade-in covers it):

```rust
    pub fn new(
        spec: &StemSpec,
        audible: bool,
        input: Box<dyn StemInput>,
        chain: ChainRuntime,
        compensate: bool,
        max_block: usize,
        ramp_frames: u32,
        fade_in: bool,
    ) -> Self {
        let in_channels = input.channels();
        let target = level_gain(&spec.mix, audible);
        let level = if fade_in {
            let mut ramp = Ramp::new(0.0);
            ramp.set_target(target, ramp_frames);
            ramp
        } else {
            Ramp::new(target)
        };
        Self {
            id: spec.id,
            length: spec.frames.0,
            last_delivered: 0,
            input,
            in_channels,
            trim: Ramp::new(trim_gain(&spec.mix)),
            level,
            pan: Ramp::new(spec.mix.pan),
            compensate,
            chain: Box::new(chain),
            scratch: Planar::new(max_block),
            interleaved: vec![0.0; max_block * 2],
            ramp_frames,
            fading: None,
            fade_buf: Planar::new(max_block),
            swap: None,
            interleaved_b: vec![0.0; max_block * 2],
            removing: false,
        }
    }
```

   (Every existing call site in Task 7 and Task 8 passes `false`; Task 10's `apply_diff` passes
   `true` for newly added stems.)

4. New methods:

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

5. In `process_block`: change the signature to
   `pub fn process_block(&mut self, frames: usize, bus: &mut Planar, retire: &mut Retirer);`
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
```

`RealtimeCore::process_block` gains a `retirer: &mut Retirer` parameter and forwards it to every
`voice.process_block(frames, &mut self.bus, retirer)`. `MasterRuntime` gains a
`fading: Option<ChainFade>` field and processes it in `process_block` (same blend pattern as the
voice chain). `set_safety_limiter(bool)` toggles `self.master.limiter` (keeping the audio delay
constant).

`src/live.rs` — `LiveCore` holds a `Retirer`; `process_chunk` passes it to
`self.core.process_block(out, frames, retirer)` and to voice removal. New `Message` variants are
applied: `SetMix`, `SetCompensation`, `SetSafetyLimiter`, `ReplaceChain`, `ReplaceMaster`,
`ReplaceSource`, `AddStem`, `RemoveStem`. `build_live` takes the initial mixes and a `Retirer`.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p infamous-adapter-engine live_changes`
Expected: PASS. `an_added_stem_fades_in_without_a_click` fails before the `fade_in` change (the
first frame jumps by ~0.2) and passes after.

- [ ] **Step 5: Lint and commit**

Run: `cargo clippy --workspace --all-targets --all-features -- -D warnings && cargo fmt --all --check && cargo xtask arch-check`
Expected: clean.

```bash
git add crates/adapters/engine Cargo.lock
git commit -m "feat(engine): add retire queue, live mix ramps, chain/source swaps and stem add/remove"
```
