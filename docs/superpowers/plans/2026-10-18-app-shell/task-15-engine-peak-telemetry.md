# Task 15 — Engine: peak telemetry, the `EngineTelemetry` handle and engine notices

> Task 15 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 13 · **Can run in parallel with:** 14 · **Shared files (append conflicts possible):** crates/adapters/engine/src/engine.rs

The engine publishes peak values per stem and on the master through relaxed atomics, and exposes a
`Send + Sync` handle implementing `EngineTelemetry` (Task 13). Audio-thread cost: one `abs`/`max` per
sample per stem in a loop that already runs, and a handful of `fetch_max` calls per block. No
allocation, no lock (the existing `assert_no_alloc` tests stay green and a new one is added).

Design (all in `crates/adapters/engine/src`):

- `meters.rs`: `Meters` — `MAX_STEMS` (64) cells of `{ id: AtomicU32 (stem id + 1, 0 = empty), left,
  right: AtomicU32 (f32 bits) }` plus master `left/right`. Peaks are non-negative, and for non-negative
  `f32` the bit patterns order like the values, so `AtomicU32::fetch_max(bits)` is an atomic float max.
  The reader `swap(0)`s each cell (read and reset).
- `Voice` tracks its own block peak (post-fader, pre-pan) while it mixes; `LiveCore::process_chunk`
  publishes each voice's peak into `Meters` after `process_block`, and the master peak from the
  output buffer.
- `Shared` gains `meters: Meters` and the static facts `Running` knows (`sample_rate`, `buffer_frames`,
  `resampling`) so a handle can build `EngineHealth` without touching `Running`. `EngineHealth` also
  carries `plugin_failures` (added by sub-project 2's follow-up Task 5), so `Shared` gains a
  `plugin_failures: AtomicU64` as well: `poll()` stores `Running::plugin_failures` into it, so the
  handle reports the same number `NativeEngine::health()` does.
- `NativeEngine` keeps `telemetry: Arc<Mutex<Option<Arc<Shared>>>>`, replaced whenever a `Running`
  starts or stops (device change, project rate change). `NativeEngine::telemetry(&self) ->
  EngineTelemetryHandle` returns a clone-able handle over that cell; its `snapshot()` clones the
  current `Arc<Shared>` under the (main-thread-only, uncontended) mutex and reads atomics.

**Files:**
- Create: `crates/adapters/engine/src/meters.rs`, `crates/adapters/engine/src/telemetry.rs`
- Modify: `crates/adapters/engine/src/{lib.rs,live.rs,voice.rs,engine.rs}`

**Interfaces:**
- Consumes: `EngineTelemetry`, `TelemetrySnapshot`, `Peak`, `EngineHealth` (Task 13), `Shared`, `Voice`,
  `LiveCore`, `NativeEngine::start`.
- Produces (`infamous_adapter_engine`):
  - `EngineTelemetryHandle` (`Clone`, `Send + Sync`, `impl EngineTelemetry`);
    `NativeEngine::telemetry(&self) -> EngineTelemetryHandle`.
  - crate-private: `Meters::{new, publish_stem(slot: usize, id: StemId, peak: (f32, f32)), publish_master(peak: (f32, f32)), take_stems() -> Vec<(StemId, Peak)>, take_master() -> Peak}`,
    `Voice::take_block_peak(&mut self) -> (f32, f32)`.
  - Before any graph is loaded the handle returns `TelemetrySnapshot` with idle health (the same
    values `NativeEngine::health()` returns for `running: None`), empty stems, silent master.

- [x] **Step 1: Write the failing `Meters` tests**

Create `meters.rs` with only this test module and add `mod meters;` to `lib.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use assert_no_alloc::assert_no_alloc;
    use infamous_application::Peak;
    use infamous_domain::StemId;

    #[test]
    fn a_published_peak_is_read_once_then_reset() {
        let m = Meters::new();
        m.publish_stem(0, StemId(7), (0.5, 0.25));
        let first = m.take_stems();
        assert_eq!(first, vec![(StemId(7), Peak { left: 0.5, right: 0.25 })]);
        assert_eq!(m.take_stems(), vec![(StemId(7), Peak::default())]);
    }

    #[test]
    fn several_blocks_between_reads_keep_the_loudest() {
        let m = Meters::new();
        for p in [(0.1, 0.9), (0.4, 0.2), (0.3, 0.3)] {
            m.publish_stem(0, StemId(1), p);
            m.publish_master(p);
        }
        assert_eq!(m.take_stems()[0].1, Peak { left: 0.4, right: 0.9 });
        assert_eq!(m.take_master(), Peak { left: 0.4, right: 0.9 });
    }

    #[test]
    fn a_cell_follows_the_stem_that_now_owns_it() {
        let m = Meters::new();
        m.publish_stem(2, StemId(5), (0.5, 0.5));
        m.take_stems();
        m.publish_stem(2, StemId(9), (0.1, 0.1));
        let stems = m.take_stems();
        assert_eq!(stems.len(), 1);
        assert_eq!(stems[0].0, StemId(9));
    }

    #[test]
    fn slots_past_the_end_are_ignored() {
        let m = Meters::new();
        m.publish_stem(Meters::CAPACITY, StemId(1), (1.0, 1.0));
        assert!(m.take_stems().is_empty());
    }

    #[test]
    fn non_finite_or_negative_peaks_are_stored_as_silence() {
        let m = Meters::new();
        m.publish_stem(0, StemId(1), (f32::NAN, -3.0));
        assert_eq!(m.take_stems()[0].1, Peak::default());
        m.publish_master((f32::INFINITY, f32::NAN));
        assert_eq!(m.take_master(), Peak::default());
    }

    #[test]
    fn publishing_never_allocates() {
        let m = Meters::new();
        assert_no_alloc(|| {
            for i in 0..1000 {
                m.publish_stem(i % 4, StemId(i as u32), (0.5, 0.5));
                m.publish_master((0.5, 0.5));
            }
        });
    }
}
```

The test module imports `Peak` itself: the file has no `use` of its own yet in this step, and the
failure must be "`Meters` is missing", not "`Peak` is missing".

- [x] **Step 2: Run to verify it fails** — `cargo test -p infamous-adapter-engine meters` (FAIL: `Meters` missing).

- [x] **Step 3: Implement `Meters`**

```rust
//! Peak values published by the audio thread and read by the user interface.

use std::sync::atomic::{AtomicU32, Ordering};

use infamous_application::Peak;
use infamous_domain::{MAX_STEMS, StemId};

/// One stem's published peak. `id` is the stem id plus one; zero marks an unused cell.
#[derive(Debug, Default)]
struct Cell {
    id: AtomicU32,
    left: AtomicU32,
    right: AtomicU32,
}

/// Lock-free peak storage: written with relaxed atomic maxima, read with swap-to-zero.
#[derive(Debug)]
pub(crate) struct Meters {
    cells: Vec<Cell>,
    master_left: AtomicU32,
    master_right: AtomicU32,
}

/// The bit pattern of a non-negative finite `f32` (anything else counts as silence). For such
/// values the patterns order like the numbers, so an integer maximum is a float maximum.
fn bits(value: f32) -> u32 {
    if value.is_finite() && value > 0.0 {
        value.to_bits()
    } else {
        0
    }
}

impl Meters {
    /// Stems that can be metered at once.
    pub(crate) const CAPACITY: usize = MAX_STEMS;

    pub(crate) fn new() -> Self {
        Self {
            cells: (0..Self::CAPACITY).map(|_| Cell::default()).collect(),
            master_left: AtomicU32::new(0),
            master_right: AtomicU32::new(0),
        }
    }

    /// Audio thread: records a stem's block peak in cell `slot`.
    pub(crate) fn publish_stem(&self, slot: usize, id: StemId, peak: (f32, f32)) {
        let Some(cell) = self.cells.get(slot) else {
            return;
        };
        let tag = id.0.wrapping_add(1);
        if cell.id.load(Ordering::Relaxed) != tag {
            cell.id.store(tag, Ordering::Relaxed);
            cell.left.store(0, Ordering::Relaxed);
            cell.right.store(0, Ordering::Relaxed);
        }
        cell.left.fetch_max(bits(peak.0), Ordering::Relaxed);
        cell.right.fetch_max(bits(peak.1), Ordering::Relaxed);
    }

    /// Audio thread: records the master's block peak.
    pub(crate) fn publish_master(&self, peak: (f32, f32)) {
        self.master_left.fetch_max(bits(peak.0), Ordering::Relaxed);
        self.master_right.fetch_max(bits(peak.1), Ordering::Relaxed);
    }

    /// Reader: every used cell's peak since the previous read.
    pub(crate) fn take_stems(&self) -> Vec<(StemId, Peak)> {
        self.cells
            .iter()
            .filter_map(|cell| {
                let tag = cell.id.load(Ordering::Relaxed);
                (tag != 0).then(|| {
                    (
                        StemId(tag - 1),
                        Peak {
                            left: f32::from_bits(cell.left.swap(0, Ordering::Relaxed)),
                            right: f32::from_bits(cell.right.swap(0, Ordering::Relaxed)),
                        },
                    )
                })
            })
            .collect()
    }

    /// Reader: the master peak since the previous read.
    pub(crate) fn take_master(&self) -> Peak {
        Peak {
            left: f32::from_bits(self.master_left.swap(0, Ordering::Relaxed)),
            right: f32::from_bits(self.master_right.swap(0, Ordering::Relaxed)),
        }
    }
}
```

`MAX_STEMS` must be re-exported by `infamous_domain` (it is: `pub use graph::{… MAX_STEMS …}`).
Cells whose stem was removed keep reporting a stale id with zero peak until the slot is reused; the
UI filters by the stems it knows (Task 26).

The peak a voice publishes is an absolute value, and `bits` maps everything that is not a positive
finite number to silence — a negative sample can therefore never be stored as a negative peak.

Run: `cargo test -p infamous-adapter-engine meters` — Expected: 6 passed.

- [x] **Step 4: Write the failing voice and engine tests**

In `voice.rs` tests (the file's existing helpers are `mono_voice(&registry, level)` and
`mix(&mut voice, &mut retire)`) add:

```rust
    #[test]
    fn a_voice_reports_the_peak_of_what_it_mixed_and_resets_on_read() {
        let registry = EffectRegistry::with_builtin();
        let mut voice = mono_voice(&registry, 0.5);
        let mut retire = Retirer::none();
        mix(&mut voice, &mut retire);
        let (l, r) = voice.take_block_peak();
        assert!(l > 0.3 && l <= 0.6, "{l}");
        assert!(r > 0.3 && r <= 0.6, "{r}");
        assert_eq!(voice.take_block_peak(), (0.0, 0.0));
    }
```

(The peak is post-fader and pre-pan, so a mono voice at level 0.5 reports 0.5 on both sides; the
bounds leave room for the centre-pan law.)

In `engine.rs` tests:

```rust
    #[test]
    fn telemetry_reports_playhead_and_peaks_and_resets_the_peaks() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Stereo, sine(440.0, 0.5, 96_000))],
            backend.clone(),
        );
        let telemetry = e.telemetry();
        let idle = telemetry.snapshot();
        assert!(!idle.health.playing && idle.stems.is_empty());
        e.load(&graph(vec![stem(1, "a", Channels::Stereo, 48_000)]))
            .unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        let snap = telemetry.snapshot();
        assert!(snap.health.playing);
        assert_eq!(snap.stems.len(), 1);
        assert_eq!(snap.stems[0].0, StemId(1));
        assert!(snap.stems[0].1.left > 0.2, "{:?}", snap.stems[0].1);
        assert!(
            snap.master.left > 0.2 && snap.master.left <= 1.0,
            "{:?}",
            snap.master
        );
        e.pause().unwrap();
        backend.drive(256);
        backend.drive(256);
        let _ = telemetry.snapshot();
        let quiet = telemetry.snapshot();
        assert_eq!(quiet.master, Peak::default());
    }

    #[test]
    fn the_telemetry_handle_survives_a_project_rate_change() {
        let backend = FakeBackend::new(vec![48_000, 44_100], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.3; 100_000])],
            backend.clone(),
        );
        let telemetry = e.telemetry();
        e.load(&graph(vec![stem(1, "a", Channels::Mono, 40_000)]))
            .unwrap();
        let mut other = graph(vec![stem(1, "a", Channels::Mono, 40_000)]);
        other.sample_rate = SampleRate(44_100);
        e.load(&other).unwrap();
        assert_eq!(telemetry.snapshot().health.sample_rate, SampleRate(44_100));
    }

    #[test]
    fn the_telemetry_handle_agrees_with_the_engines_own_health() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.2; 100_000])],
            backend.clone(),
        );
        let telemetry = e.telemetry();
        e.load(&graph(vec![stem(1, "a", Channels::Mono, 50_000)]))
            .unwrap();
        e.play().unwrap();
        drive_until_sound(&backend, 256);
        // A poll is what mirrors the plugin failure count into the shared values.
        let _ = e.poll();
        assert_eq!(telemetry.snapshot().health, e.health());
    }
```

(`sine`, `graph`, `stem`, `drive_until_sound` are the test helpers already used in `engine.rs` /
`testing.rs`; add `use infamous_application::{AudioEngine, EngineNotice, EngineTelemetry, Peak,
SourceOpener};`.)

- [x] **Step 5: Run to verify they fail** — `cargo test -p infamous-adapter-engine` (FAIL: no `telemetry()`, no `take_block_peak`).

- [x] **Step 6: Implement**

`voice.rs`: add `block_peak: (f32, f32)` to `Voice` (initialised `(0.0, 0.0)` in `Voice::new`),

```rust
    /// The peak of what this voice mixed since the last call (post-fader, pre-pan).
    pub fn take_block_peak(&mut self) -> (f32, f32) {
        std::mem::take(&mut self.block_peak)
    }
```

and in the mixing loop of `process_block` track the peaks: in the `out_ch == 1` branch
`peak.0 = peak.0.max(x.abs()); peak.1 = peak.0;`, in the stereo branch
`peak.0 = peak.0.max(a.abs()); peak.1 = peak.1.max(b.abs());` with a local
`let mut peak = self.block_peak;` before the loop and `self.block_peak = peak;` after it (keeping
the maximum across blocks until read).

`live.rs`: `Shared` gains `pub meters: Meters` (manual `Default` is no longer derivable: replace
`#[derive(Default)]` by an explicit `impl Default for Shared` that calls `Meters::new()`), plus
`pub sample_rate: AtomicU32, pub buffer_frames: AtomicU32, pub resampling: AtomicBool` and
`pub plugin_failures: AtomicU64`. In `LiveCore::process_chunk` (not in `process`: the callback
renders in chunks of up to `MAX_BLOCK` frames, and the master peak must be the level that leaves
the device, after the limiter and the fade), right after the core rendered the block and after the
fade was applied:

```rust
                // The peaks are published into preallocated cells: relaxed atomic maxima, no
                // allocation and no lock on the audio thread.
                for (slot, voice) in self.core.voices.iter_mut().enumerate() {
                    self.shared
                        .meters
                        .publish_stem(slot, voice.id, voice.take_block_peak());
                }
```

```rust
                // The master peak is the level that leaves the device, after the limiter and
                // the fade.
                let (mut l, mut r) = (0.0_f32, 0.0_f32);
                for i in 0..frames {
                    l = l.max(out[2 * i].abs());
                    r = r.max(out[2 * i + 1].abs());
                }
                self.shared.meters.publish_master((l, r));
```

`telemetry.rs`:

```rust
//! The engine's read-only telemetry handle.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use infamous_application::{EngineHealth, EngineTelemetry, Peak, TelemetrySnapshot};
use infamous_units::{FrameCount, SampleRate};

use crate::live::Shared;

/// Where the current run's shared values live; replaced when the engine restarts its stream.
///
/// The mutex is only ever taken on the main thread — the engine publishes into the shared
/// values without it — and it is never held while anything else runs, so it is uncontended.
pub(crate) type SharedCell = Arc<Mutex<Option<Arc<Shared>>>>;

/// Cheap to clone; reads only atomics of the current run.
#[derive(Debug, Clone)]
pub struct EngineTelemetryHandle {
    cell: SharedCell,
    idle_buffer_frames: u32,
}

impl EngineTelemetryHandle {
    pub(crate) fn new(cell: SharedCell, idle_buffer_frames: u32) -> Self {
        Self {
            cell,
            idle_buffer_frames,
        }
    }

    /// The values of the current run, or the idle ones when nothing runs.
    fn current(&self) -> Option<Arc<Shared>> {
        self.cell
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl EngineTelemetry for EngineTelemetryHandle {
    fn snapshot(&self) -> TelemetrySnapshot {
        let Some(shared) = self.current() else {
            return TelemetrySnapshot {
                health: EngineHealth {
                    dsp_load: 0.0,
                    xruns: 0,
                    underruns: 0,
                    read_errors: 0,
                    plugin_failures: 0,
                    sample_rate: SampleRate(0),
                    buffer_frames: self.idle_buffer_frames,
                    resampling: false,
                    playing: false,
                    position: FrameCount(0),
                },
                master: Peak::default(),
                stems: Vec::new(),
            };
        };
        let buffer = shared.buffer_frames.load(Ordering::Relaxed);
        let transport = shared.position.load(Ordering::Relaxed);
        let latency = shared.latency.load(Ordering::Relaxed);
        // What is being heard: the transport minus the total latency (spec §5).
        let heard = transport.saturating_sub(latency + u64::from(buffer));
        TelemetrySnapshot {
            health: EngineHealth {
                dsp_load: f32::from_bits(shared.dsp_load_bits.load(Ordering::Relaxed)),
                xruns: shared.xruns.load(Ordering::Relaxed),
                underruns: shared.underruns.load(Ordering::Relaxed),
                read_errors: shared.read_errors.load(Ordering::Relaxed),
                plugin_failures: shared.plugin_failures.load(Ordering::Relaxed),
                sample_rate: SampleRate(shared.sample_rate.load(Ordering::Relaxed)),
                buffer_frames: buffer,
                resampling: shared.resampling.load(Ordering::Relaxed),
                playing: shared.playing.load(Ordering::Relaxed),
                position: FrameCount(heard),
            },
            master: shared.meters.take_master(),
            stems: shared.meters.take_stems(),
        }
    }
}
```

`engine.rs`: field `telemetry: SharedCell` (initialised `SharedCell::default()`), the facts of the
run stored into the new `Shared` *before* the stream opens

```rust
        // The facts of the run are published before the stream opens, so a telemetry handle
        // never sees a half-filled run.
        shared
            .sample_rate
            .store(spec.sample_rate.0, Ordering::Relaxed);
        shared
            .buffer_frames
            .store(self.config.buffer_frames, Ordering::Relaxed);
        shared
            .resampling
            .store(device_rate != spec.sample_rate.0, Ordering::Relaxed);
```

the cell set right after `running` is installed and cleared wherever `self.running = None` is
assigned:

```rust
    /// A handle for the user interface; stays valid across restarts of the stream.
    pub fn telemetry(&self) -> EngineTelemetryHandle {
        EngineTelemetryHandle::new(Arc::clone(&self.telemetry), self.config.buffer_frames)
    }

    /// Points the telemetry handle at the running stream (or at nothing, when idle).
    fn set_telemetry(&mut self, shared: Option<Arc<Shared>>) {
        let mut cell = self
            .telemetry
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *cell = shared;
    }
```

and `poll()` keeps the plugin failure count in step:

```rust
            // The telemetry handle reports the same number as `health`: the count is mirrored
            // into the shared values on every poll.
            running
                .shared
                .plugin_failures
                .store(running.plugin_failures, Ordering::Relaxed);
```

Export `EngineTelemetryHandle` from `lib.rs` (`mod telemetry;`).

- [x] **Step 6b: Engine notices (failing test first)**

In `engine.rs` tests add (model the set-up on `device_loss_emits_an_event_and_recovers_on_the_default_device`):

```rust
    #[test]
    fn poll_notices_translates_every_engine_event() {
        let backend = FakeBackend::new(vec![48_000], 48_000);
        let mut e = engine(
            vec![("a", Channels::Mono, vec![0.2; 100_000])],
            backend.clone(),
        );
        e.load(&graph(vec![stem(1, "a", Channels::Mono, 50_000)]))
            .unwrap();
        e.play().unwrap();
        backend.lose_device();
        let notices = AudioEngine::poll_notices(&mut e);
        assert!(notices.contains(&EngineNotice::DeviceLost), "{notices:?}");
        assert!(
            AudioEngine::poll_notices(&mut e)
                .iter()
                .all(|n| *n != EngineNotice::DeviceLost),
            "each notice is delivered once"
        );
    }
```

Implement `fn poll_notices(&mut self) -> Vec<EngineNotice>` in `impl AudioEngine for NativeEngine<B>` as
`self.poll().into_iter().map(notice).collect()` with a private exhaustive `fn notice(event: EngineEvent) -> EngineNotice`
(a `match` over every `EngineEvent` variant, so adding a variant later is a compile error):

```rust
/// One engine event as the application layer sees it.
///
/// The match is exhaustive on purpose: a new [`EngineEvent`] variant must be translated
/// here too, or the compiler says so.
fn notice(event: EngineEvent) -> EngineNotice {
    match event {
        EngineEvent::DeviceLost => EngineNotice::DeviceLost,
        EngineEvent::DeviceRecovered {
            sample_rate,
            resampling,
        } => EngineNotice::DeviceRecovered {
            sample_rate,
            resampling,
        },
        EngineEvent::RecoveryFailed(reason) => EngineNotice::RecoveryFailed(reason),
        EngineEvent::UnderrunsIncreased(count) => EngineNotice::UnderrunsIncreased(count),
        EngineEvent::SourceReadErrors(count) => EngineNotice::SourceReadErrors(count),
        EngineEvent::XrunsIncreased(count) => EngineNotice::XrunsIncreased(count),
        EngineEvent::PluginStateChanged { slot } => EngineNotice::PluginStateChanged { slot },
        EngineEvent::PluginRestarted { slot } => EngineNotice::PluginRestarted { slot },
        EngineEvent::PluginRestartFailed { slot, reason } => {
            EngineNotice::PluginRestartFailed { slot, reason }
        }
        EngineEvent::PluginProcessFailures { slot, count } => {
            EngineNotice::PluginProcessFailures { slot, count }
        }
    }
}
```

- [x] **Step 7: Run to verify they pass** — `cargo test -p infamous-adapter-engine` and `cargo bench -p infamous-adapter-engine --no-run` — Expected: all green; the stress benchmark still builds.

- [x] **Step 8: Gate and commit**

```bash
mise run rs-check
git add -A crates docs
git commit -m "feat(engine): publish peak levels, expose telemetry and translate engine events to notices"
```

## What the code says (deviations from the first draft of this task)

1. **`Peak` is imported by the test module.** The first draft's test module used `use super::*` only
   and relied on the file's own `use infamous_application::Peak;` — which does not exist yet in
   Step 1. The test module imports `Peak` itself.
2. **The peaks are published in `LiveCore::process_chunk`, not in `LiveCore::process`.** The
   callback renders in chunks of up to `MAX_BLOCK` frames, and the master peak must be the level
   that leaves the device (after the limiter and the fade), so it can only be measured per chunk.
3. **The master peak is measured with an index loop, not `chunks_exact(2)`.** Edition-2024 clippy
   has `chunks_exact_to_as_chunks` in `clippy::all`, which the workspace denies.
4. **`Shared` also gains `plugin_failures: AtomicU64`**, and `poll()` mirrors
   `Running::plugin_failures` into it, so the handle reports the same number
   `NativeEngine::health()` does. The test
   `the_telemetry_handle_agrees_with_the_engines_own_health` compares the two directly.
5. **`Shared`'s `Default` is written out by hand** (`Meters::new()` is not derivable).
6. **The voice test uses the file's existing helpers** `mono_voice(&registry, level)` and
   `mix(&mut voice, &mut retire)`; there is no `constant_voice` helper.
7. **`Shared::buffer_frames` holds the configured buffer size**, which is what the device is
   opened with, so the handle's `position` (the transport minus the latency and the device buffer)
   is the same number `NativeEngine::health()` reports.
