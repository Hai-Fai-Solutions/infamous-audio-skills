# Task 4 — Unity finalise and the loop-aware offline render

> Task 4 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 2, 15, 17 · **Shared files:** `crates/dsp/src/loudness.rs`, **A** (`fakes.rs`), `apps/desktop/src/export.rs`

Two small capabilities the region export (Task 9) needs:

1. **`FinalizeMode::Unity`** — no finalise gain at all, so stem files of one region line up when
   stacked (spec section 7).
2. **A loop in the offline render** — repetitions are one continuous render from `start` for
   N × length frames with the voices looping over the region, so effect tails carry across the joins
   like a played loop. The voices already take a loop (`Voice::restart(start, Option<(u64, u64)>)`,
   `DirectInput` wraps sample-exactly); the offline engine only passes `None` today.

**Files:**
- Modify: `crates/dsp/src/loudness.rs` (`Unity` variant, `finalize_gain`, test)
- Modify: `crates/application/src/engine_ports.rs` (`RenderRequest.loop_region`)
- Modify: `crates/application/src/render_mix.rs` (`RenderMixRequest.loop_region`, passed to both passes)
- Modify: `crates/application/src/job_ports.rs` (`ExportJob.loop_region`)
- Modify: `crates/application/src/session/export.rs` (`loop_region: None`)
- Modify: `crates/application/src/fakes.rs` (`FakeRenderer` remembers the loop of each render)
- Modify: `crates/adapters/engine/src/render.rs` (restart with the loop; test)
- Modify: `apps/desktop/src/export.rs` (copy `job.loop_region` into the request)
- Modify: every other `RenderRequest {` / `RenderMixRequest {` / `ExportJob {` literal the compiler
  names (`rg -n "RenderRequest \{|RenderMixRequest \{|ExportJob \{" crates apps`) — add `loop_region: None`

**Interfaces:**
- Consumes: `infamous_domain::LoopRegion`.
- Produces:
  - `infamous_dsp::FinalizeMode::Unity` — `finalize_gain(Unity, …) == 1.0` for every input
  - `RenderRequest { …, pub loop_region: Option<LoopRegion> }`
  - `RenderMixRequest { …, pub loop_region: Option<LoopRegion> }`
  - `ExportJob { …, pub loop_region: Option<LoopRegion> }`
  - `FakeRenderer::loops(&self) -> Vec<Option<LoopRegion>>` — the loop of every render, in order

- [ ] **Step 1: Write the failing tests**

In `crates/dsp/src/loudness.rs` tests:

```rust
    #[test]
    fn unity_never_changes_the_level() {
        for (lufs, peak) in [(Some(-30.0), 0.1), (Some(-3.0), 4.0), (None, 0.0)] {
            assert_eq!(finalize_gain(FinalizeMode::Unity, lufs, peak, -14.0, -1.0), 1.0);
        }
    }
```

In `crates/adapters/engine/src/render.rs` tests:

```rust
    /// Renders `[start, end)` with the voices looping over `looped`.
    fn render_looped(
        spec: &GraphSpec,
        sources: Vec<(&str, Channels, Vec<f32>)>,
        start: u64,
        end: u64,
        looped: (u64, u64),
    ) -> Vec<f32> {
        let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(opener(sources)));
        let mut sink = Sink(Vec::new());
        let request = RenderRequest {
            spec,
            start: FrameCount(start),
            end: FrameCount(end),
            block_frames: 64,
            loop_region: Some(
                infamous_domain::LoopRegion::new(FrameCount(looped.0), FrameCount(looped.1)).unwrap(),
            ),
        };
        engine
            .render(&request, &mut sink, &CancelToken::new(), &mut |_| {})
            .unwrap();
        sink.0
    }

    #[test]
    fn a_looped_render_repeats_the_range_sample_exactly() {
        let x = ramp_signal(1_000);
        let spec = graph(vec![stem(1, "a", Channels::Mono, 1_000)]);
        let out = render_looped(&spec, vec![("a", Channels::Mono, x.clone())], 100, 250, (100, 150));
        assert_eq!(out.len(), 2 * 150);
        for n in 0..150 {
            let expected = x[100 + n % 50];
            assert_eq!(out[2 * n], expected, "frame {n}");
        }
    }

    #[test]
    fn a_looped_render_keeps_the_effect_tails_across_the_join() {
        let x = sine(997.0, 0.5, 4_800);
        let mut s = stem(1, "a", Channels::Mono, 4_800);
        s.insert_slots = vec![lowpass_slot(1)];
        let spec = graph(vec![s]);
        let looped = render_looped(&spec, vec![("a", Channels::Mono, x.clone())], 1_000, 3_000, (1_000, 2_000));
        let fresh = render_looped(&spec, vec![("a", Channels::Mono, x)], 1_000, 2_000, (1_000, 2_000));
        // The second pass starts with the filter's state from the first pass, not from rest.
        assert_ne!(looped[2 * 1_000], fresh[0], "the filter was not reset at the join");
    }
```

In `crates/application/src/render_mix.rs` tests (the module has a `FakeRenderer` and
`FakeOutputFactory` setup; copy its request literal and add the loop):

```rust
    #[test]
    fn both_passes_render_with_the_requested_loop() {
        let renderer = FakeRenderer::new(vec![0.1; 2 * 64]);
        let files = FakeOutputFactory::default();
        let spec = GraphSpec::new(SampleRate(48_000));
        let looped = LoopRegion::new(FrameCount(0), FrameCount(16)).unwrap();
        let request = RenderMixRequest {
            spec: &spec,
            start: FrameCount(0),
            end: FrameCount(64),
            path: Path::new("/out/a.wav"),
            format: OutputFormat::Float32,
            mode: FinalizeMode::Unity,
            target_lufs: -14.0,
            ceiling_db: -1.0,
            block_frames: 32,
            loop_region: Some(looped),
        };
        RenderMix::new(&renderer, &files)
            .run(&request, &CancelToken::new(), &mut |_, _| {})
            .unwrap();
        assert_eq!(renderer.loops(), vec![Some(looped), Some(looped)]);
    }
```

(Use the module's existing imports; add `LoopRegion` from `infamous_domain` if missing.)

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-dsp unity && cargo test -p infamous-adapter-engine looped && cargo test -p infamous-application --features fakes both_passes`
Expected: FAIL to compile — `FinalizeMode::Unity`, the `loop_region` field and `FakeRenderer::loops` do not exist.

- [ ] **Step 3: Implement**

1. `loudness.rs`:

```rust
    /// No gain at all: the stems of one export keep their relative levels.
    Unity,
```

   and at the top of `finalize_gain`: `if mode == FinalizeMode::Unity { return 1.0; }`.
2. The three request structs get the documented field
   `/// Loop the voices over this region; \`None\` plays straight through.` `pub loop_region: Option<LoopRegion>`.
3. `RenderMix::run` copies `request.loop_region` into the `RenderRequest` of both passes.
4. `render.rs`:

```rust
        let looped = request.loop_region.map(|l| (l.start().0, l.end().0));
        for voice in &mut core.voices {
            voice.restart(request.start.0, looped);
        }
```

5. `FakeRenderer`: an `Arc<Mutex<Vec<Option<LoopRegion>>>>` (or `Rc<RefCell<…>>` like its other
   fields) pushed in `render`, read by `loops()`.
6. `session/export.rs` sets `loop_region: None` in its `ExportJob`; `apps/desktop/src/export.rs`
   sets `loop_region: job.loop_region` in its `RenderMixRequest`.

- [ ] **Step 4: Run the tests**

Run the three commands of Step 2, then `cargo test --workspace --no-default-features` (the headless
build of every crate).
Expected: PASS; the existing export goldens (`apps/cli/tests/export_golden.rs`) are unchanged.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates apps
git commit -m "feat(engine): offline renders can loop a range, and exports can skip the finalise gain"
```
