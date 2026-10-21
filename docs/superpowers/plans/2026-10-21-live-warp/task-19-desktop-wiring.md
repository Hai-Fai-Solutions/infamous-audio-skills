# Task 19 — Desktop: wiring, practice model, fallback

> Task 19 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) and section 3 of [`api-inventory.md`](api-inventory.md) first.
>
> **Depends on:** 11, 16, 18 · **Can run in parallel with:** none · **Shared files:** **D** (`model/mod.rs`, `lib.rs`), `bootstrap.rs`, `Cargo.toml` of the app

The composition root and the headless model (spec sections 5, 6, 8):

- `bootstrap.rs` creates one `Arc<StretchFactory>` and passes it to `NativeEngine::new` and to
  `OfflineMixExporter::new`.
- **Fallback (spec section 8):** a factory wrapper `FallbackFactory` that, when `Bungee` cannot be
  created, creates `Signalsmith` instead and records the fallback once; the pump turns it into a
  status message ("Bungee is not available; using Signalsmith for this session") and the setting is
  kept.
- `AppModel.practice: PracticeView` — the settings, the plan's note and `far_from_median`, from
  `PracticeChanged` and every project rebuild.
- `PracticeView::status_line()` — the note as text ("Steady tempo needs a tempo", "Rates were limited
  to 25–400 %", "Smoothing failed: …") and the far-from-median warning with the effective change
  ("−38 % — artifacts likely").
- The editor's playhead stays in source frames (L7): the transport view takes the engine's published
  position as it is (Task 17 already compensates the latency).

**Files:**
- Create: `apps/desktop/src/model/practice.rs`, `apps/desktop/src/fallback.rs`
- Modify: `apps/desktop/src/bootstrap.rs`, `model/mod.rs`, `pump.rs` (the fallback notice), `lib.rs`, `Cargo.toml` (`infamous-adapter-stretch`)

**Interfaces:**
- `PracticeView { pub settings: PracticeSettings, pub note: Option<PlanNote>, pub far_from_median: bool }` — `Default`
- `PracticeView::status_line(&self, median_bpm: Option<f64>) -> Option<String>`
- `FallbackFactory::new(inner: Arc<dyn StretcherFactory>) -> FallbackFactory`, `impl StretcherFactory`, `take_fallback(&self) -> Option<StretcherKind>` (the kind that failed, once)

- [ ] **Step 1: Write the failing tests**

`fallback.rs`:

```rust
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use infamous_application::{PortError, Quality, Stretcher, StretcherFactory};
    use infamous_domain::{Channels, StretcherKind};
    use infamous_units::SampleRate;

    use super::*;

    /// A factory where Bungee always fails and Signalsmith returns a no-op stretcher.
    struct NoBungee;
    impl StretcherFactory for NoBungee {
        fn create(&self, kind: StretcherKind, _: Channels, _: SampleRate, _: usize, _: Quality) -> Result<Box<dyn Stretcher>, PortError> {
            match kind {
                StretcherKind::Bungee => Err(PortError("no cmake on this machine".into())),
                StretcherKind::Signalsmith => Ok(Box::new(crate::fallback::tests_support::Silent)),
            }
        }
    }

    #[test]
    fn a_failing_stretcher_kind_falls_back() {
        let f = FallbackFactory::new(Arc::new(NoBungee));
        assert!(f.create(StretcherKind::Bungee, Channels::Mono, SampleRate(48_000), 512, Quality::Live).is_ok());
        assert_eq!(f.take_fallback(), Some(StretcherKind::Bungee));
        assert_eq!(f.take_fallback(), None, "reported once");
    }
}
```

(`tests_support::Silent` is a `#[cfg(test)]` stretcher that writes zeros and reports zero latency.)

`model/practice.rs`:

```rust
#[cfg(test)]
mod tests {
    use infamous_application::PlanNote;

    use super::*;

    #[test]
    fn notes_become_status_lines() {
        let mut v = PracticeView::default();
        assert_eq!(v.status_line(Some(120.0)), None);
        v.note = Some(PlanNote::NeedsTempo);
        assert_eq!(v.status_line(Some(120.0)).as_deref(), Some("Steady tempo needs a tempo"));
        v.note = None;
        v.far_from_median = true;
        v.settings.steady = Some(infamous_domain::SteadyTempo::new(80.0).unwrap());
        v.settings.speed = infamous_domain::Speed::new(0.9).unwrap();
        // 80 BPM × 0.9 against a median of 120: −40 %.
        assert_eq!(v.status_line(Some(120.0)).as_deref(), Some("−40 % from the band's tempo — artifacts likely"));
    }
}
```

`model/mod.rs`: `practice_changed_reaches_the_model` (apply a `PracticeChanged`, read
`model.practice`) and `a_rebuild_takes_the_project_settings` (apply `ProjectChanged` with a project
whose practice has speed 0.8).

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-desktop --no-default-features -- practice fallback`; FAIL to compile.

- [ ] **Step 3: Implement** the view, the status texts (effective change =
`(target · speed − median) / median`, rounded to a whole percent, with a typographic minus), the
fallback wrapper (`Mutex<Option<StretcherKind>>`), the model arms, the bootstrap wiring and the pump
step that turns `take_fallback()` into a warning status once.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-desktop --no-default-features && cargo build -p infamous-desktop`; PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add apps/desktop
git commit -m "feat(desktop): the stretchers wired in, a practice model with its notes, and a fallback when Bungee is missing"
```
