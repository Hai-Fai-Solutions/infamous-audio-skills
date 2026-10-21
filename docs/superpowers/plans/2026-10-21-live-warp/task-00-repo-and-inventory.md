# Task 0 — Verify the repo; inventory; toolchain; licences

> Task 0 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** – · **Can run in parallel with:** none · **Shared files:** none

No product code. A verified base, the integration branch, and `api-inventory.md`.

**Files:**
- Create: `docs/superpowers/plans/2026-10-21-live-warp/api-inventory.md`
- Modify: task files of this plan where a fact contradicts them (listed under "Plan corrections")

- [ ] **Step 1: Stop unless 6a is merged**

```sh
git merge-base --is-ancestor feat/tempo-analysis design/rust-rewrite && echo MERGED || echo NOT-MERGED
```

Expected `MERGED`; otherwise STOP ("sub-project 6a is not merged into design/rust-rewrite").

- [ ] **Step 2: The toolchain**

```sh
c++ --version; cmake --version; git switch -c feat/live-warp design/rust-rewrite; mise run rs-check
```

Expected: a C++17 compiler, CMake ≥ 3.16, a green gate. A missing compiler or CMake is a STOP:
report what to install (`mise.toml` gets them in Task 15/16).

- [ ] **Step 3: The libraries — versions, licences, APIs**

Read and record, each with the URL or `path:line` it came from:

1. **`splinefit`**: the exact latest version, its `license` field, `CubicSplineFit::new(x, y)`,
   `smoothing_spline(rms)`, the evaluation call, whether it takes weights, and what it does for
   fewer than 4 points.
2. **`lowess`**: the `license` field. MIT, Apache-2.0, BSD or a dual of them → use the crate (record
   its API: fraction/span, robustness iterations, the fit call). Anything else → write
   "lowess: own implementation" (Task 6 then ports Cleveland's algorithm).
3. **Signalsmith Stretch**: the upstream repository, the latest tag, the licence file (MIT
   expected), and the C++ API: `presetDefault(channels, sampleRate)`, `presetCheaper`,
   `inputLatency()`, `outputLatency()`, `reset()`, `seek(inputs, samples, playbackRate)`,
   `process(inputs, inputSamples, outputs, outputSamples)`, `setTransposeFactor(f)` /
   `setTransposeSemitones(st)`. Note how buffers are passed (channel-planar `float**`).
4. **`bungee-rs`** (and `bungee-sys`): latest versions, licences (MPL-2.0 expected), the
   high-level stream API (create with sample rate and channels, set speed and pitch per call,
   push/pull or process signature, latency, reset), and the build requirements (C++17, CMake,
   submodules).
5. **`assert_no_alloc`**: already used by the engine (`core.rs` tests) — record how.

- [ ] **Step 4: Names this plan borrows**

From the merged code (`path:line` each):
- 6a: `BeatGrid::{beats, suspects, median_bpm}`, `Project::{beat_grid, tempo}`, `TempoSettings`,
  `Event::TempoAnalysed`, `infamous_mir::beats::{analyse, SliceSource, SampleSource}`, the capture
  script `crates/mir/tests/fixtures/capture.py`.
- Engine: `Voice`, `StemInput` (`pull`, `restart`, `ready`), `RealtimeCore::process_block`,
  `live.rs` `Message` and how a graph update is sent and retired, the transport's `position` and
  `advance`, `OfflineEngine::render`, `Retirer`, the chain crossfade (`ChainTransition`).
- `AudioEngine` port methods and `FakeEngine`'s `EngineCall`.
- Sub-project 5/6a: `RegionExportRequest`, `ExportRequest`, `ExportJob`, `RenderOutcome`,
  `OfflineMixExporter`, `TransportView`, `EditorState`, the export dialog.
- `project.json` `FORMAT_VERSION` (expected 3) and `TempoDto`.

- [ ] **Step 5: Write `api-inventory.md`** with sections 1 Toolchain, 2 Libraries (the five above),
  3 Borrowed names, 4 Plan corrections.

- [ ] **Step 6: Commit**

```sh
git add docs/superpowers/plans/2026-10-21-live-warp
git commit -m "docs(live-warp): API inventory, toolchain and licences for sub-project 6b"
```
