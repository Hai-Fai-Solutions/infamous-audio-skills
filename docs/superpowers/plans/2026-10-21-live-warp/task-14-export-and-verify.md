# Task 14 — `application`: "as heard" exports, suffix, verify report

> Task 14 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 13 · **Can run in parallel with:** 17 · **Shared files:** **A** (`command.rs`, `event.rs`, `fakes.rs`), `job_ports.rs`, `render_mix.rs`, `session/export.rs`

Spec section 6 (L10, L11), application side. Every export gets `render: RenderAs::{AsHeard,
Original}`. "As heard" with non-neutral settings puts the plan into the `ExportJob`, names the file
with a suffix and, when steady is on, asks the exporter to verify. The rendering itself (offline
warp) and the measuring (6a's tracker on the written mix) are Task 18's — this task defines the data
and the pure verify arithmetic.

**Files:**
- Create: `crates/application/src/verify.rs`
- Modify: `command.rs` (`RenderAs`; `ExportRequest.render`; `RegionExportRequest.render`), `job_ports.rs` (`ExportJob.warp: Option<WarpJob>`, `ExportJob.verify_bpm: Option<f64>`), `render_mix.rs` (`RenderOutcome.verify: Option<VerifyReport>`), `event.rs` (`RegionExported { …, verify: Option<VerifyReport> }`), `session/export.rs`, `fakes.rs` (`FakeMixExporter` returns a canned report when `verify_bpm` is set), `lib.rs`

**Interfaces:**
- `pub enum RenderAs { AsHeard, Original }` — `Copy, PartialEq, Eq, Debug`, `Default` = `AsHeard`
- `pub struct WarpJob { pub map: WarpMap, pub pitch: f64, pub kind: StretcherKind }`
- `pub fn export_suffix(settings: &PracticeSettings) -> String` — `""` when neutral; else the active parts joined: `-80pct`, `-124bpm`, `+2st` / `-3st` (e.g. `-80pct-124bpm+2st`)
- `pub struct VerifyReport { pub lowest_bpm: f64, pub highest_bpm: f64, pub median_offset_ms: f64, pub spread_ms: f64, pub worst_bar: Option<u32> }` — `Clone, Copy, Debug, PartialEq`
- `pub fn verify_report(beats: &[u64], target_bpm: f64, sample_rate: SampleRate) -> Option<VerifyReport>` — `None` with fewer than 17 beats; windows of 16 intervals; offsets to the ideal grid `first + i · 60/T`; `worst_bar` (1-based, 4 beats per bar) of the window furthest outside `target ± VERIFY_TOLERANCE_BPM`, `None` when all are inside
- `pub const VERIFY_TOLERANCE_BPM: f64 = 2.0`
- `VerifyReport::summary(&self, target: f64) -> String` — "Steady at 124.0 BPM ± 0.6 (16-beat windows), offset 18 ms" or "… ⚠ bar 34 is 3.1 BPM off"

- [ ] **Step 1: Write the failing tests**

`verify.rs`:

```rust
#[cfg(test)]
mod tests {
    use infamous_domain::{PracticeSettings, Semitones, Speed, SteadyTempo};
    use infamous_units::SampleRate;

    use super::*;

    fn beats(n: usize, bpm: f64, offset: u64) -> Vec<u64> {
        (0..n).map(|i| offset + (i as f64 * 60.0 * 48_000.0 / bpm).round() as u64).collect()
    }

    #[test]
    fn a_perfect_grid_verifies_exactly() {
        let r = verify_report(&beats(64, 124.0, 960), 124.0, SampleRate(48_000)).unwrap();
        assert!((r.lowest_bpm - 124.0).abs() < 0.05 && (r.highest_bpm - 124.0).abs() < 0.05);
        assert!(r.spread_ms < 0.1);
        assert_eq!(r.worst_bar, None);
    }

    #[test]
    fn a_drifting_window_is_named_by_its_bar() {
        let mut b = beats(64, 124.0, 0);
        for i in 32..48 { b[i] += ((i - 31) * 400) as u64; } // a stretch that runs slow
        for i in 48..64 { b[i] += 16 * 400; }
        let r = verify_report(&b, 124.0, SampleRate(48_000)).unwrap();
        assert!(r.worst_bar.is_some());
        assert!(r.summary(124.0).contains("bar"));
    }

    #[test]
    fn too_few_beats_cannot_be_verified() {
        assert!(verify_report(&beats(16, 124.0, 0), 124.0, SampleRate(48_000)).is_none());
    }

    #[test]
    fn the_suffix_names_only_active_settings() {
        assert_eq!(export_suffix(&PracticeSettings::default()), "");
        let s = PracticeSettings { speed: Speed::new(0.8).unwrap(), steady: Some(SteadyTempo::new(124.0).unwrap()), transpose: Semitones::new(2).unwrap(), ..PracticeSettings::default() };
        assert_eq!(export_suffix(&s), "-80pct-124bpm+2st");
        let only_down = PracticeSettings { transpose: Semitones::new(-3).unwrap(), ..PracticeSettings::default() };
        assert_eq!(export_suffix(&only_down), "-3st");
    }
}
```

`session/export.rs` tests (sub-project 5's export rig, plus steady settings):

```rust
    #[test]
    fn an_as_heard_export_carries_the_plan_the_suffix_and_the_verify_request() {
        let mut rig = rig();
        run(&mut rig.h, Command::SetSpeed(0.8)).unwrap();
        export(&mut rig, RegionExportKind::Mixdown, 1); // the helper sends render: AsHeard
        let job = &rig.exporter.jobs()[0];
        assert_eq!(job.warp.as_ref().unwrap().map.rate_at(FrameCount(0)), 0.8);
        assert!(job.path.to_string_lossy().contains("-80pct"));
        assert_eq!(job.verify_bpm, None, "no steady tempo, nothing to verify");
    }

    #[test]
    fn an_original_export_ignores_the_listening_settings() {
        let mut rig = rig();
        run(&mut rig.h, Command::SetSpeed(0.8)).unwrap();
        export_as(&mut rig, RegionExportKind::Mixdown, 1, RenderAs::Original);
        let job = &rig.exporter.jobs()[0];
        assert!(job.warp.is_none());
        assert!(!job.path.to_string_lossy().contains("pct"));
    }

    #[test]
    fn neutral_settings_need_no_warp_even_as_heard() {
        let mut rig = rig();
        export(&mut rig, RegionExportKind::Mixdown, 1);
        assert!(rig.exporter.jobs()[0].warp.is_none());
    }
```

(Next to sub-project 5's `export` helper add `export_as(rig, kind, repetitions, render: RenderAs)`
building the request with that `render`, and make `export` call it with `RenderAs::AsHeard`.)

and in `session/tempo.rs` (6a's analysis rig) add:

```rust
        #[test]
        fn a_new_grid_re_plans_steady_tempo() {
            let mut rig = rig();
            run(&mut rig.h, Command::SetSteadyTempo(Some(118.0))).unwrap();
            analyse(&mut rig);
            land(&mut rig); // 20 beats at 120 BPM → a grid
            let last = rig.h.engine_for_test().calls().into_iter().rev().find_map(|c| match c {
                crate::fakes::EngineCall::SetWarp(p) => Some(p),
                _ => None,
            }).unwrap();
            assert!(last.note.is_none(), "the grid makes steady possible");
            assert!((last.map.rate_at(infamous_units::FrameCount(48_000)) - 118.0 / 120.0).abs() < 0.01);
        }
```

(`engine_for_test` is a `#[cfg(test)]` accessor of the session's engine; or keep the `FakeEngine`
clone in the rig as the other rigs do — prefer that and say so.)

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-application --features fakes`; FAIL to compile.

- [ ] **Step 3: Implement**

`export_suffix`: `format!("-{}pct", (speed·100).round())` when speed ≠ 1, `-{T}bpm` (rounded) when
steady, `{:+}st` when transpose ≠ 0.

`verify_report`: intervals → for each window of 16 consecutive intervals the BPM `60·fs·16 / span`;
lowest/highest; ideal grid from the first beat at `60/T`; offsets in ms; median and spread
(max − min) of the offsets; the worst window outside the tolerance → `worst_bar = window_start / 4 + 1`.

`session/export.rs`: in `export_mix` and `export_region`, when `request.render == AsHeard` and the
project's practice is not neutral: `warp = Some(WarpJob { map, pitch, kind })` from
`plan_warp(project.practice(), project.beat_grid(), rate)`; the file slug gets `export_suffix`;
`verify_bpm = practice.steady.map(|s| s.target_bpm() * practice.speed.value())` — the tempo the
export really plays (steady 120 at 80 % is 96 BPM). The `RenderMixRequest`/`ExportJob` literal
sites get `warp: None, verify_bpm: None` where they are built elsewhere. The `RegionExported` event
and `ExportFinished` carry the report from the outcome (`outcome.verify`).

`FakeMixExporter`: when `job.verify_bpm` is `Some(t)`, `outcome.verify = Some(VerifyReport { lowest_bpm: t - 0.3, highest_bpm: t + 0.3, median_offset_ms: 12.0, spread_ms: 4.0, worst_bar: None })`.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-application --features fakes && cargo build --workspace --no-default-features`; PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates apps
git commit -m "feat(application): as-heard exports with their suffix, and the steady-tempo verify report"
```
