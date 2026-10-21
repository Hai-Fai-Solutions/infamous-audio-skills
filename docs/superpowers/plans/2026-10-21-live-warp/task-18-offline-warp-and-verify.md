# Task 18 — Engine: offline warp render; the desktop exporter's verify

> Task 18 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 14, 17 · **Can run in parallel with:** none · **Shared files:** **E** (`render.rs`), `crates/application/src/{engine_ports,render_mix}.rs`, `apps/desktop/src/export.rs`

"As heard" exports (L10, L11): the offline renderer takes the job's `WarpJob`, builds every voice's
`WarpInput` with a stretcher in `Quality::Offline`, and renders until the **source** range (× the
repetitions, through the loop of sub-project 5) has been consumed — so the output length is the map's
`output_len`. The desktop's `OfflineMixExporter` then verifies a steady export: it keeps a mono copy
of the written mix (only for exports up to 30 minutes; longer ones report "not verified: longer than
30 minutes"), runs 6a's `mir::beats::analyse` on it and puts `verify_report` into the outcome.

**Files:**
- Modify: `crates/application/src/engine_ports.rs` (`RenderRequest.warp: Option<WarpJob>`), `render_mix.rs` (`RenderMixRequest.warp`, passed to both passes; a `MonoTap` sink option), `crates/adapters/engine/src/render.rs` (the warp in the offline loop; `OfflineEngine::new(registry, opener, stretchers)`), `apps/desktop/src/export.rs` (the factory, the tap, the verify)
- Modify: the `RenderRequest` / `RenderMixRequest` / `OfflineEngine::new` call sites the compiler names (`warp: None`, the factory)

**Interfaces:**
- `RenderRequest { …, pub warp: Option<WarpJob> }`, `RenderMixRequest { …, pub warp: Option<WarpJob>, pub tap: Option<&'a mut Vec<f32>> }` — `tap` receives the mono mix (mean of L and R) of the written pass
- `OfflineEngine::new(registry: EffectRegistry, opener: Arc<dyn SourceOpener>, stretchers: Arc<dyn StretcherFactory>)`
- `pub const VERIFY_MAX_SECONDS: u64 = 30 * 60`

- [ ] **Step 1: Write the failing tests**

`crates/adapters/engine/src/render.rs` tests:

```rust
    #[test]
    fn an_as_heard_export_has_the_planned_length() {
        let spec = graph(vec![stem(1, "a", Channels::Mono, 48_000)]);
        let warp = WarpJob { map: WarpMap::constant(0.8).unwrap(), pitch: 1.0, kind: StretcherKind::Signalsmith };
        let out = render_with_warp(&spec, vec![("a", Channels::Mono, sine(440.0, 0.5, 48_000))], warp, 0, 48_000);
        let frames = out.len() / 2;
        assert!((frames as i64 - 60_000).abs() <= 1_024, "48 000 source frames at 0.8 are ≈60 000 out, got {frames}");
    }

    #[test]
    fn an_offline_warp_uses_the_offline_quality() {
        let factory = FakeStretcherFactory::default();
        let spec = graph(vec![stem(1, "a", Channels::Mono, 4_800)]);
        render_with_factory(&spec, vec![("a", Channels::Mono, vec![0.1; 4_800])], WarpJob { map: WarpMap::constant(0.9).unwrap(), pitch: 1.0, kind: StretcherKind::Signalsmith }, &factory);
        assert_eq!(factory.last_quality(), Some(Quality::Offline));
    }

    #[test]
    fn repetitions_with_warp_repeat_the_stretched_region() {
        let spec = graph(vec![stem(1, "a", Channels::Mono, 48_000)]);
        let warp = WarpJob { map: WarpMap::constant(0.5).unwrap(), pitch: 1.0, kind: StretcherKind::Signalsmith };
        // Region 10 000..20 000 four times: 40 000 source frames → ≈80 000 out at 0.5.
        let out = render_looped_with_warp(&spec, vec![("a", Channels::Mono, sine(220.0, 0.5, 48_000))], warp, (10_000, 20_000), 4);
        assert!(((out.len() / 2) as i64 - 80_000).abs() <= 1_024);
    }
```

(`render_with_warp`, `render_with_factory` and `render_looped_with_warp` are siblings of the
module's `render_looped` helper from sub-project 5's Task 4, taking a `WarpJob` and a factory —
`FakeStretcherFactory` from Task 17 for the length tests, so they need no C++ stretcher.)

`apps/desktop/src/export.rs` tests (real stretcher through the `infamous-adapter-stretch` crate):

```rust
    #[test]
    fn a_steady_export_is_verified() {
        // 20 s of clicks at 120 BPM, exported "as heard" at a steady 120 with speed 1:
        // the verify must say ≈120 and name no bar.
        let dir = tempfile::tempdir().unwrap();
        let job = steady_click_job(dir.path(), 120.0); // a helper building cache entry + ExportJob with verify_bpm
        let outcome = OfflineMixExporter::new(locator(), Arc::new(StretchFactory::new()))
            .export(&job, &CancelToken::new(), &mut |_| {})
            .unwrap();
        let report = outcome.verify.unwrap();
        assert!((report.lowest_bpm - 120.0).abs() < 2.0 && (report.highest_bpm - 120.0).abs() < 2.0, "{report:?}");
        assert_eq!(report.worst_bar, None);
    }

    #[test]
    fn a_long_export_is_not_verified() {
        assert!(!should_verify(VERIFY_MAX_SECONDS * 48_000 + 1, 48_000));
        assert!(should_verify(60 * 48_000, 48_000));
    }
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-adapter-engine render && cargo test -p infamous-desktop --no-default-features export`; FAIL to compile.

- [ ] **Step 3: Implement**

`render.rs`: when `request.warp` is `Some`, compile the voices with `WarpInput`s (stretchers from the
engine's factory in `Quality::Offline`), set the core's `WarpState` from the job's map and pitch
(neutral = false), and change the loop's stop condition from "output frames written" to "source frames
consumed ≥ end − start" (the core's `process_block` returns the consumed frames since Task 17); the
latency drop at the start uses the stretcher's output latency plus the chain latency.

`render_mix.rs`: pass `warp` into both passes' `RenderRequest`; when `tap` is `Some`, the write pass
pushes `(l + r) / 2` of every frame into it (after the finalise gain).

`apps/desktop/src/export.rs`: `OfflineMixExporter::new(locator, stretchers)`; build `OfflineEngine`
with the factory; when `job.verify_bpm` is `Some(t)` and the job's output is at most
`VERIFY_MAX_SECONDS`, render with a tap, then
`analyse(&mut SliceSource::new(&tap), rate, 0, &mut |_, _| !cancel.is_cancelled())` →
`verify_report(&beats, t, rate)` → `outcome.verify`; longer → `outcome.verify = None` and a
`tracing::info!` saying why. `should_verify(frames, rate)` is the length rule as a function.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-adapter-engine --release && cargo test -p infamous-desktop --no-default-features --release`; PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates apps
git commit -m "feat(engine): offline renders follow the warp map in offline quality, and steady exports are verified"
```
