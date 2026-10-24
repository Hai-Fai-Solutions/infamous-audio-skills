# Task 15 — Desktop: the separation view, the decision, the pump refresh, `has_audio`

> Task 15 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 4, 13, 14 · **Can run in parallel with:** – · **Shared files:** **D**
> (`model/mod.rs`, `model/project.rs`, `pump.rs`, `flows.rs`, the `StripKey` literals)

Spec section 6 (state, decision, progress text) and section 8 (the menu's enable rule). Three facts
the window needs — what the store says, where the model is kept, which stem a consent panel is for —
and the one function that decides between "send it" and "ask first". The views (Task 16) only draw
what this task computes.

**Files:**
- Modify: `apps/desktop/src/model/mod.rs` (`SeparationView`, `AppModel.separation`, `JobView.status`,
  the `apply` arms, the `StemView` literal)
- Modify: `apps/desktop/src/model/project.rs` (`StemView.has_audio`; `StripKey.has_audio` is declared
  in the same file)
- Modify: `apps/desktop/src/pump.rs` (seed in `new`, refresh after a terminal job event)
- Modify: `apps/desktop/src/flows.rs` (`separation_choice`)
- Modify: `apps/desktop/src/ui/mixer.rs`, `ui/region_strip.rs`, `ui/mod.rs` (the `StripKey`/`StemView`
  literals gain `has_audio`; nothing visual changes yet)

**Interfaces:**
- `pub struct SeparationView { pub info: ModelInfo, pub status: ModelStatus, pub consent: bool,
  pub models_dir: PathBuf, pub pending: Option<StemId> }` — `Debug, Clone, PartialEq`
- `pub enum SeparationChoice { Send(Command), Consent }`
- `pub fn separation_choice(model: &AppModel, stem: StemId) -> SeparationChoice`
- `JobView.status: Option<String>`; `StemView.has_audio: bool`; `StripKey.has_audio: bool`

- [ ] **Step 1: Write the failing tests**

`model/mod.rs` (the file's tests apply events to an `AppModel`):

```rust
#[test]
fn a_job_status_replaces_the_percentage_for_the_rest_of_the_job() {
    let mut m = AppModel::new(AppSettings::default());
    let id = JobId(7);
    m.apply(&Event::JobStarted { id, kind: JobKind::SEPARATE, label: "Separate mix".into() });
    assert_eq!(m.jobs[0].status, None);
    m.apply(&Event::JobStatus { id, text: "Downloading model 34 %".into() });
    assert_eq!(m.jobs[0].status.as_deref(), Some("Downloading model 34 %"));
    m.apply(&Event::JobProgress { id, fraction: 0.4 });
    assert_eq!(m.jobs[0].status.as_deref(), Some("Downloading model 34 %"));
    m.apply(&Event::JobFinished(id));
    assert!(m.jobs.is_empty());
}

#[test]
fn a_status_for_a_job_that_already_ended_is_ignored() {
    let mut m = AppModel::new(AppSettings::default());
    m.apply(&Event::JobStatus { id: JobId(9), text: "late".into() });
    assert!(m.jobs.is_empty());   // no panic, no ghost row
}

#[test]
fn the_separation_view_states_the_size_in_mib() {
    let view = SeparationView {
        info: ModelInfo {
            model: ModelRef { id: "htdemucs".into() },
            url: "https://example.invalid/htdemucs.safetensors".into(),
            size: 84_000_000,
            licence: "MIT".into(),
        },
        status: ModelStatus::Missing,
        consent: false,
        models_dir: "/home/me/.cache/infamous-audio/models".into(),
        pending: None,
    };
    assert_eq!(view.size_mib(), 81);
}
```

`flows.rs`:

```rust
/// A model whose store answered `status` and remembers `consent`; it needs no stems,
/// because the choice never looks at one.
fn model_with_separation(status: ModelStatus, consent: bool) -> AppModel {
    let mut model = AppModel::new(AppSettings::default());
    model.separation = Some(SeparationView {
        info: ModelInfo {
            model: ModelRef { id: "htdemucs".into() },
            url: "https://example.invalid/htdemucs.safetensors".into(),
            size: 84_000_000,
            licence: "MIT".into(),
        },
        status,
        consent,
        models_dir: "/cache/models".into(),
        pending: None,
    });
    model
}

#[test]
fn a_missing_unconsented_model_asks_first() {
    let m = model_with_separation(ModelStatus::Missing, false);
    assert!(matches!(separation_choice(&m, StemId(1)), SeparationChoice::Consent));
}

#[test]
fn a_missing_model_that_was_consented_to_repairs_without_asking() {
    let m = model_with_separation(ModelStatus::Missing, true);
    let SeparationChoice::Send(Command::SeparateStem { allow_model_download, .. }) =
        separation_choice(&m, StemId(1)) else { panic!("expected a send") };
    assert!(allow_model_download);
}

#[test]
fn a_ready_model_is_verified_even_with_consent() {
    let m = model_with_separation(ModelStatus::Ready, true);
    let SeparationChoice::Send(Command::SeparateStem { allow_model_download, .. }) =
        separation_choice(&m, StemId(1)) else { panic!("expected a send") };
    assert!(allow_model_download, "a cached file is hashed, not trusted blindly");

    let m = model_with_separation(ModelStatus::Ready, false);
    let SeparationChoice::Send(Command::SeparateStem { allow_model_download, .. }) =
        separation_choice(&m, StemId(1)) else { panic!("expected a send") };
    assert!(!allow_model_download, "no consent, no network — a missing file then fails");
}

#[test]
fn a_window_without_a_pump_never_downloads_by_itself() {
    let m = AppModel::new(AppSettings::default());
    assert!(matches!(separation_choice(&m, StemId(1)), SeparationChoice::Consent));
}
```

`pump.rs` (the file's `Pump::new` test, if it has one; otherwise this is a `bootstrap`-backed test):

```rust
#[test]
fn the_pump_seeds_the_separation_view_from_the_store() {
    // build the runtime with `Paths::under(root)`: the store is Missing and unconsented
    let pump = Pump::new(runtime, AppModel::new(AppSettings::default()), Box::new(SystemClock));
    assert!(pump.model().separation.is_some());
}
```

`Pump::model()` already exists (`pump.rs:213`, `pub fn model(&self) -> &AppModel`); do not add a second
accessor.

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-desktop`; FAIL to compile.

- [ ] **Step 3: Implement**

`model/project.rs`:

```rust
/// Whether the stem has an audio file (it may not be decoded yet — a file that is still
/// preparing is separable, spec section 6).
pub has_audio: bool,
```

`model/mod.rs`:

```rust
/// What the window shows about the separation model (spec section 6).
#[derive(Debug, Clone, PartialEq)]
pub struct SeparationView {
    /// The pinned facts the consent panel states.
    pub info: ModelInfo,
    /// Whether the file is there and trusted.
    pub status: ModelStatus,
    /// Whether the user has ever agreed to the download (the store's marker).
    pub consent: bool,
    /// Where the file lives, so the panel can say it.
    pub models_dir: PathBuf,
    /// The stem a consent panel is open for; cleared when it closes.
    pub pending: Option<StemId>,
}

impl SeparationView {
    /// The size the panel states, in whole MiB.
    pub fn size_mib(&self) -> u64 { self.info.size.div_ceil(1 << 20) }
}

pub struct JobView {
    …
    /// What the job is doing right now ("Downloading model 34 %"), once it said.
    pub status: Option<String>,
}
```

`apply`:

```rust
Event::JobStarted { id, kind, label } => {
    self.jobs.push(JobView { id: *id, kind: *kind, label: label.clone(), fraction: 0.0, status: None });
}
Event::JobStatus { id, text } => {
    if let Some(job) = self.jobs.iter_mut().find(|job| job.id == *id) {
        job.status = Some(text.clone());
    }
}
```

The three terminal arms keep their existing body (they remove the row).

`AppModel` gains `pub separation: Option<SeparationView>`; `AppModel::new` sets `None`. It is **not**
part of the per-project reset: the store outlives a project.

Every `StemView { … }` and `StripKey { … }` literal gains `has_audio` — `stem.source.audio_file
.is_some()` in the production ones, `true`/`false` in the tests (`model/mod.rs:400`, `ui/mixer.rs:372`,
`ui/region_strip.rs:204`, `:210`). `ui/mixer.rs` copies the flag from `StemView` into `StripKey` where
the strip list is built.

`pump.rs`, in `new`, before the `Self { … }`:

```rust
// The store is a port, not a command: seed what it says before the first frame.
if let Some(view) = model.separation.as_mut() {
    view.status = runtime.models.status();
    view.consent = runtime.models.consent_given();
}
```
and in the same function, when `separation` is still `None`:

```rust
if model.separation.is_none() && !matches!(runtime.models.status(), ModelStatus::Missing) {
    model.separation = Some(SeparationView { info: runtime.models.info(),
        status: runtime.models.status(), consent: runtime.models.consent_given(),
        models_dir: runtime.paths.models_dir(), pending: None });
}
```

Simplify to one path: always seed, because the store exists in every runtime (Task 14 makes the
fields non-optional):

```rust
model.separation = Some(SeparationView {
    info: runtime.models.info(),
    status: runtime.models.status(),
    consent: runtime.models.consent_given(),
    models_dir: runtime.paths.models_dir(),
    pending: None,
});
```

In `tick`, after `apply_all(&events)` (or just before it — the view is not drawn until the frame):

```rust
// The store's answer after a job that may have changed it (a download, a quarantine).
// `status()` is two file checks; this runs only when a job ended.
if events.iter().any(|event| matches!(
    event, Event::JobFinished(_) | Event::JobFailed { .. } | Event::JobCancelled(_)))
{
    if let Some(view) = self.model.separation.as_mut() {
        view.status = self.runtime.models.status();
        view.consent = self.runtime.models.consent_given();
    }
}
```

`flows.rs`:

```rust
/// What a click on "Separate into stems…" should do (spec section 6).
///
/// `None` separation is *missing and unconsented*: a model without a pump can never start a
/// download by itself, which is the conservative choice the spec asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum SeparationChoice { Send(Command), Consent }

pub fn separation_choice(model: &AppModel, stem: StemId) -> SeparationChoice {
    let Some(view) = model.separation.as_ref() else { return SeparationChoice::Consent };
    if view.status == ModelStatus::Missing && !view.consent {
        return SeparationChoice::Consent;
    }
    SeparationChoice::Send(Command::SeparateStem {
        stem,
        allow_model_download: view.consent,
    })
}
```

`Runtime::paths` is already public (Task 14's `build` returns it); if the field is named otherwise,
use the inventory's name.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-desktop`; expect PASS. `cargo test -p
  infamous-desktop --features gui-tests` compiles too (the literals changed).

- [ ] **Step 5: Commit**

```bash
git add apps/desktop/src
git commit -m "feat(desktop): the separation view, its one decision and the job status line"
```
