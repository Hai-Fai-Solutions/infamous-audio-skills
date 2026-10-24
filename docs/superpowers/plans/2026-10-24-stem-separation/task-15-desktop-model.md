# Task 15 — Desktop: model view, `separate_command`, pump refresh

> Task 15 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 3, 4, 13, 14 · **Can run in parallel with:** – · **Shared files:** **D**
> (`model/mod.rs`, `pump.rs`, `flows.rs`)

Spec sections 6 and 8. The window's view of the two new facts — what the model store says, and what
a separation job is doing — and the one function that decides between "run it" and "ask for the
download". The UI (Task 16) only draws what this task computes.

**Files:**
- Modify: `apps/desktop/src/model/mod.rs` (`SeparationView`, `AppModel.separation`, `JobView.status`,
  the `apply` arms)
- Modify: `apps/desktop/src/pump.rs` (seed in `new`, refresh in `tick`)
- Modify: `apps/desktop/src/flows.rs` (`separation_intent`)
- Modify: `apps/desktop/src/ui/mod.rs` (the jobs line, Task 16 asserts it)

**Interfaces:**
- `pub struct SeparationView { pub info: ModelInfo, pub status: ModelStatus, pub consent_given: bool }`
- `pub enum SeparationIntent { Start(Command), AskConsent }`
- `pub fn separation_intent(model: &AppModel, stem: StemId) -> Option<SeparationIntent>`
- `JobView.status: Option<String>`

- [ ] **Step 1: Write the failing tests**

`model/mod.rs` (the file's tests build an `AppModel` and apply events):

```rust
#[test]
fn a_job_status_replaces_the_percentage_and_progress_keeps_it() {
    let mut m = AppModel::new(AppSettings::default());
    let id = JobId(7);
    m.apply(&Event::JobStarted { id, kind: JobKind::SEPARATE, label: "Separate mix".into() });
    assert_eq!(m.jobs[0].status, None);
    m.apply(&Event::JobStatus { id, text: "Downloading model 34 %".into() });
    assert_eq!(m.jobs[0].status.as_deref(), Some("Downloading model 34 %"));
    m.apply(&Event::JobProgress { id, fraction: 0.4 });
    assert_eq!(m.jobs[0].status.as_deref(), Some("Downloading model 34 %"));
    assert_eq!(m.jobs[0].fraction, 0.4);
    m.apply(&Event::JobFinished(id));
    assert!(m.jobs.is_empty());
}

#[test]
fn the_separation_view_seeds_from_the_stores_answer() {
    let view = SeparationView::seed(ModelInfo { model: ModelRef { id: "htdemucs".into() },
        url: "https://example.invalid/m".into(), size: 84_000_000, licence: "MIT".into() },
        ModelStatus::Missing, false);
    assert_eq!(view.size_mb().map(|mb| mb > 70 && mb < 100), Some(true));
    assert_eq!(view.status, ModelStatus::Missing);
}
```

`flows.rs`:

```rust
#[test]
fn a_missing_model_asks_for_consent() {
    let m = model_with_project_and("mix", ModelStatus::Missing, false);
    assert!(matches!(separation_intent(&m, m.stems[0].id), Some(SeparationIntent::AskConsent)));
}

#[test]
fn a_ready_model_runs_and_still_verifies() {
    let m = model_with_project_and("mix", ModelStatus::Ready, true);
    let Some(SeparationIntent::Start(Command::SeparateStem { stem, allow_model_download })) =
        separation_intent(&m, m.stems[0].id) else { panic!("expected a start") };
    assert_eq!(stem, m.stems[0].id);
    assert!(allow_model_download, "a cached file is hashed, not trusted blindly");
}

#[test]
fn a_read_only_project_or_a_stem_without_audio_is_refused() {
    assert!(separation_intent(&read_only_model(), id).is_none());
    assert!(separation_intent(&model_without_audio(), id).is_none());
    assert!(separation_intent(&AppModel::new(AppSettings::default()), StemId(0)).is_none());
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-desktop`; FAIL to compile.

- [ ] **Step 3: Implement**

`model/mod.rs`:

```rust
/// What the window shows about the separation model (spec section 6).
#[derive(Debug, Clone, PartialEq)]
pub struct SeparationView {
    pub info: ModelInfo,
    pub status: ModelStatus,
    pub consent_given: bool,
}

impl SeparationView {
    pub fn seed(info: ModelInfo, status: ModelStatus, consent_given: bool) -> Self {
        Self { info, status, consent_given }
    }

    /// The size the consent panel states, in whole MiB.
    pub fn size_mb(&self) -> Option<u64> {
        (self.info.size > 0).then(|| self.info.size.div_ceil(1 << 20))
    }
}
```

`AppModel.separation: Option<SeparationView>`; the derive/`Default` path sets `None` (add it to
`AppModel::new` and to `reset_project_state`? **No** — the store outlives a project; only the project
state is reset).

`JobView.status: Option<String>`; `apply`:

```rust
Event::JobStarted { .. } => { /* existing push gains `status: None` */ }
Event::JobStatus { id, text } => {
    if let Some(job) = self.jobs.iter_mut().find(|job| job.id == *id) {
        job.status = Some(text.clone());
    }
}
```

`pump.rs`, in `new`, before `runtime` moves into `Self`:

```rust
let separation = runtime.models.as_ref().map(|store| {
    SeparationView::seed(store.info(), store.status(), store.consent_given())
});
// … Self { … } with `model.separation = separation` (the model is the caller's: set it on `model`)
```

and in `tick`, after the model refreshes:

```rust
if let (Some(view), Some(store)) = (self.model.separation.as_mut(), self.runtime.models.as_ref()) {
    view.status = store.status();
    view.consent_given = store.consent_given();
}
```

`flows.rs`:

```rust
/// What a click on "Separate into 4 stems…" should do.
///
/// `None` when it cannot: no project, a read-only project, a stem that is not ready,
/// or a window without the store (a test model).
pub enum SeparationIntent { Start(Command), AskConsent }

pub fn separation_intent(model: &AppModel, stem: StemId) -> Option<SeparationIntent> {
    let project = model.project.as_ref()?;
    if project.read_only { return None; }
    let view = model.separation.as_ref()?;
    let strip = model.stems.iter().find(|s| s.id == stem)?;
    if !strip.ready { return None; }
    Some(match view.status {
        ModelStatus::Ready => SeparationIntent::Start(Command::SeparateStem {
            stem, allow_model_download: true,
        }),
        ModelStatus::Missing => SeparationIntent::AskConsent,
    })
}
```

Use the `StemView` field the model actually has for readiness (the inventory names it; `StripKey.ready`
is the same fact).

`ui/mod.rs`'s jobs line (the loop around line 441):

```rust
.map(|job| match job.status.as_deref() {
    Some(status) => format!("{} — {status}", job.label),
    None => format!("{} {} %", job.label, (job.fraction * 100.0).round() as i32),
})
```

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-desktop`; expect PASS (`mise run rs-check`
  covers the rest). Add a `flows` test that the status text of a finished job does not linger
  (the row is removed).

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src
git commit -m "feat(desktop): the separation view, its decision and the job status line"
```
