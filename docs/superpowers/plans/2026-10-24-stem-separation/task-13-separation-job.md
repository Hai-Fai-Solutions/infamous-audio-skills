# Task 13 — `application`: the command, the job, atomic discard, cleanup

> Task 13 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 7, 8, 9, 12 · **Can run in parallel with:** 14 · **Shared files:** **A**
> (`command.rs`, `session/mod.rs`, `session/lifecycle.rs`)

Spec section 3. The integration: the refusals (including `Busy` **before** anything downloads), the
temp folder, the three-phase job, and the two ways it must leave the project untouched (a failure
and a cancel). The adapter's `Busy` is the second line of defence; this task's check is the first.

**Files:**
- Modify: `crates/application/src/command.rs` (`SeparateStem` + `kind()`)
- Modify: `crates/application/src/session/mod.rs` (fields, `with_separation`, the dispatch arm)
- Modify: `crates/application/src/session/lifecycle.rs` (stale-cleanup)
- Modify: `crates/application/src/session/import.rs` (the `handle_import` dispatch arm)
- Modify: `crates/application/src/session/separation.rs` (`handle_separation`, `run_separation`;
  Task 12 created it)

**Interfaces:**
- `Command::SeparateStem { stem: StemId, allow_model_download: bool }`
- `SessionHandler::with_separation(separator: Arc<dyn StemSeparator>, models: Arc<dyn SeparationModels>) -> Self`
- fields `separator: Option<Arc<dyn StemSeparator>>`, `models: Option<Arc<dyn SeparationModels>>`,
  `next_separation: u64`
- `struct SeparationJob { separator, models, importer, source, source_path, audio_dir, cache_dir, rate,
  out_dir, stem_name, allow_download, model }`
- `fn run_separation(&SeparationJob, &JobContext) -> Result<JobOutput, JobFailure>`
- `fn discard_imported(&Arc<dyn StemImporter>, &Path, &[SeparatedImport])`
- `handle_separation` is reached from `handle_import`'s group (`session/mod.rs:374`), **not** the
  catch-all at `mod.rs:391`

- [ ] **Step 1: Write the failing tests** (`session/separation.rs`; fakes from Task 3/5):

```rust
#[test]
fn the_command_submits_one_separate_job() {
    let events = handler.handle(Command::SeparateStem { stem: source, allow_model_download: true }).unwrap();
    assert!(matches!(&events[0], Event::JobStarted { kind, .. } if *kind == JobKind::SEPARATE));
}

#[test]
fn a_read_only_project_is_refused() {
    // reopen the fixture read-only
    assert!(matches!(handler.handle(cmd()), Err(AppError::ReadOnly)));
}

#[test]
fn a_stem_without_audio_is_refused() {
    assert!(matches!(handler.handle(cmd_for(a_stem_without_audio)), Err(AppError::Port { .. })));
}

#[test]
fn a_second_separation_is_refused_before_the_first_finishes() {
    handler.handle(cmd()).unwrap();
    assert!(matches!(handler.handle(cmd()), Err(AppError::Separation(SeparationError::Busy))));
    assert_eq!(separator.calls(), 0, "the first job has not been drained yet");
}

#[test]
fn an_over_cap_stem_never_reaches_the_pool() {
    // a fixture project whose prepared source is 700 s
    assert!(matches!(handler.handle(cmd()), Err(AppError::Separation(SeparationError::SourceTooLong { .. }))));
    assert_eq!(separator.calls(), 0);
}

#[test]
fn a_crashed_separation_leaves_the_project_intact() {
    // the fake separator returns HelperCrashed; drain the job through JobUpdate
    let events = drain(&mut handler);
    assert!(events.iter().any(|e| matches!(e, Event::JobFailed { .. })));
    assert!(!events.iter().any(|e| matches!(e, Event::StemUnavailable { .. })), "the source is untouched");
    assert_eq!(handler.project().unwrap().stems().len(), 1);
    assert!(!out_dir_parent_has_entries(), "the temp folder is gone");
}

#[test]
fn a_failing_fourth_import_discards_the_three() {
    // the fake importer fails on the 4th call; the fake separator returns four valid stems
    let events = drain(&mut handler);
    assert!(events.iter().any(|e| matches!(e, Event::JobFailed { .. })));
    assert_eq!(importer.discarded.borrow().len(), 3);
    assert_eq!(handler.project().unwrap().stems().len(), 1);
}

#[test]
fn a_cancelled_separation_discards_and_stops() {
    // The fake separator cancels the job's token from its `during` hook and returns
    // `SeparationError::Cancelled`. The runner turns a cancelled token's `Err` into
    // `JobEvent::Cancelled` (runner.rs:193), so the session emits `Event::JobCancelled`:
    let events = drain(&mut handler);
    assert!(events.iter().any(|e| matches!(e, Event::JobCancelled(_))));
    assert!(!events.iter().any(|e| matches!(e, Event::StemAdded { .. })));
    assert_eq!(handler.project().unwrap().stems().count(), 1);
    assert!(!out_dir_parent_has_entries(), "the temp folder is gone");
}
```

Add to the tests of `crates/application/src/session/mod.rs` (there is **no** test module in
`lifecycle.rs`; the file's tests at `mod.rs:400` already cover open/read-only):

```rust
#[test]
fn opening_a_project_removes_stale_separation_folders() {
    // cache/separation/old/ with a file inside → open read-write → the folder is gone
}

#[test]
fn a_read_only_open_leaves_the_cache_alone() {
    // the same folder + open read-only → the folder and the file are still there
}
```

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-application separation`; FAIL to compile.

- [ ] **Step 3: Implement**

`command.rs`:

```rust
/// Separates one stem into drums, bass, vocals and other (sub-project 8).
///
/// `allow_model_download` is the user's consent: `false` never touches the network.
SeparateStem { stem: StemId, allow_model_download: bool },
```

and its `kind()` arm — the file returns `&'static str`, not an `Option` (`command.rs:337`):

```rust
Self::SeparateStem { .. } => "SeparateStem",
```

`session/mod.rs`:

```rust
separator: Option<Arc<dyn StemSeparator>>,
models: Option<Arc<dyn SeparationModels>>,
/// Makes the temp folder unique within this session.
next_separation: u64,

pub fn with_separation(mut self, separator: Arc<dyn StemSeparator>, models: Arc<dyn SeparationModels>) -> Self {
    self.separator = Some(separator);
    self.models = Some(models);
    self
}
```

The dispatch arm — `SeparateStem` joins the `handle_import` group, and the group edit is part of
this task (the catch-all at `mod.rs:391` would otherwise reject it as "not a session command"):

```rust
Command::ImportStems(_)
| Command::RemoveStem(_)
| Command::RenameStem { .. }
| Command::JobUpdate(_)
| Command::CancelJob(_)
| Command::SeparateStem { .. } => self.handle_import(command),
```

and inside `handle_import` (`import.rs`), before its own `match`:

```rust
Command::SeparateStem { stem, allow_model_download } => {
    self.handle_separation(stem, allow_model_download)
}
```

`separation.rs` — **extend** Task 12's `use` block with these (do not repeat the ones already there):

```rust
use std::path::{Path, PathBuf};
use std::sync::Arc;

use infamous_domain::SampleRate;

use crate::job_ports::{
    ImportRequest, JobContext, JobFailure, JobKind, JobOutput, JobSpec, ModelRef, SeparatedImport,
    StemImporter,
};
use crate::separation_ports::{
    MAX_SEPARATION_SECONDS, SeparationError, SeparationModels, SeparationRequest, StemKind,
    StemSeparator,
};

/// Everything one separation needs, owned by the job's closure (it runs on a worker thread).
struct SeparationJob {
    separator: Arc<dyn StemSeparator>,
    models: Arc<dyn SeparationModels>,
    importer: Arc<dyn StemImporter>,
    /// The stem the four come from.
    source: StemId,
    /// The source's file on disk.
    source_path: PathBuf,
    /// The project's `audio/` folder (the imports copy into it).
    audio_dir: PathBuf,
    /// The project's `cache/` folder (the imports prepare into it).
    cache_dir: PathBuf,
    /// The rate the project prepares at.
    rate: SampleRate,
    /// This job's own temp folder, under `cache/separation/`.
    out_dir: PathBuf,
    /// The source's file stem: `"<this> - drums.wav"`.
    stem_name: String,
    /// The user's consent to a download.
    allow_download: bool,
    model: ModelRef,
}
```

The job is shared with the closure as `Arc<SeparationJob>` (the closure is `FnOnce + Send`, so it
needs an owned handle):

```rust
let job = Arc::new(SeparationJob { separator, models, importer, source: stem, source_path: source,
    audio_dir, cache_dir: cache_dir.clone(), rate, out_dir: out_dir.clone(), stem_name,
    allow_download: allow_model_download, model: ModelRef { id: "htdemucs".to_owned() } });
let spec = JobSpec { kind: JobKind::SEPARATE, label: format!("Separate {name}"),
    run: Box::new({ let job = Arc::clone(&job); move |ctx| run_separation(&job, &ctx) }) };
```

`handle_separation` (the whole function; the refusals are ordered as spec §7 lists them):

```rust
pub(super) fn handle_separation(&mut self, stem: StemId, allow_model_download: bool)
    -> Result<Vec<Event>, AppError> {
    if self.read_only { return Err(AppError::ReadOnly); }
    let project = self.project.as_ref().ok_or(AppError::NoProject)?;
    let entry = project.stem(stem).ok_or_else(|| AppError::Port {
        port: "Separation", message: "this stem is not in the project".to_owned() })?;
    let relative = entry.source.audio_file.clone().ok_or_else(|| AppError::Port {
        port: "Separation", message: "this stem has no audio file".to_owned() })?;
    let name = entry.name.clone();
    let rate = project.sample_rate();
    let frames = entry.prepared.as_ref().map_or(0, |prepared| prepared.frames);
    let seconds = frames as f64 / rate.0 as f64;
    if frames > 0 && seconds > MAX_SEPARATION_SECONDS {
        return Err(AppError::Separation(SeparationError::SourceTooLong {
            limit_s: MAX_SEPARATION_SECONDS as u64,
            actual_s: seconds.ceil() as u64,
        }));
    }
    if self.in_flight.values().any(|job| job.kind == JobKind::SEPARATE) {
        return Err(AppError::Separation(SeparationError::Busy));
    }
    let separator = self.separator.clone().ok_or_else(|| AppError::Port {
        port: "Separation", message: "separation is not configured".to_owned() })?;
    let models = self.models.clone().ok_or_else(|| AppError::Port {
        port: "Separation", message: "separation is not configured".to_owned() })?;
    let importer = self.importer.clone().ok_or_else(|| AppError::Port {
        port: "Separation", message: "no importer is configured".to_owned() })?;
    let source_path = self.repository.resolve_audio(&relative)?;
    let audio_dir = self.repository.audio_dir()?;
    // `cache_dir()` fails for an anonymous project: that is the refusal the spec lists.
    let cache_dir = self.repository.cache_dir()?;
    let stem_name = Path::new(&relative).file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "mix".to_owned());
    let n = self.next_separation;
    self.next_separation += 1;
    let out_dir = cache_dir.join("separation")
        .join(format!("{}-{}-{}", std::process::id(), self.epoch, n));
    let job = Arc::new(SeparationJob { separator, models, importer, source: stem, source_path,
        audio_dir, cache_dir, rate, out_dir, stem_name,
        allow_download: allow_model_download,
        model: ModelRef { id: "htdemucs".to_owned() } });
    let spec = JobSpec { kind: JobKind::SEPARATE, label: format!("Separate {name}"),
        run: Box::new({ let job = Arc::clone(&job); move |ctx| run_separation(&job, &ctx) }) };
    Ok(vec![self.start(spec)?])
}
```

`run_separation`:

```rust
fn run_separation(job: &SeparationJob, ctx: &JobContext) -> Result<JobOutput, JobFailure> {
    let result = (|| -> Result<Vec<SeparatedImport>, SeparationError> {
        let parent = job.out_dir.parent().ok_or_else(|| SeparationError::Protocol {
            message: "no temp folder".to_owned() })?;
        std::fs::create_dir_all(parent)
            .map_err(|e| SeparationError::Protocol { message: e.to_string() })?;
        std::fs::create_dir(&job.out_dir)
            .map_err(|e| SeparationError::Protocol { message: e.to_string() })?;

        // 0 – 15 %: the model (verify, download, or refuse).
        let weights = job.models.ensure(
            job.allow_download,
            ctx.cancel(),
            &mut |fraction| ctx.report(fraction * 0.15),
            &mut |text| ctx.status(text),
        )?;
        let request = SeparationRequest {
            source: job.source_path.clone(),
            out_dir: job.out_dir.clone(),
            weights,
            model: job.model.clone(),
            max_seconds: MAX_SEPARATION_SECONDS,
        };
        // 15 – 85 %: the separation.
        let stems = job.separator.separate(
            &request,
            ctx.cancel(),
            &mut |fraction| ctx.report(0.15 + fraction * 0.70),
            &mut |text| ctx.status(text),
        )?;
        let mut kinds: Vec<StemKind> = stems.iter().map(|stem| stem.kind).collect();
        kinds.sort_unstable();
        if kinds != StemKind::ALL {
            return Err(SeparationError::Protocol {
                message: "the helper sent an unexpected set".to_owned() });
        }
        // 85 – 100 %: the imports, each its own slice, all in one later edit.
        let mut imported: Vec<SeparatedImport> = Vec::with_capacity(4);
        for (index, stem) in stems.into_iter().enumerate() {
            if ctx.cancel().is_cancelled() {
                discard_imported(&job.importer, &job.audio_dir, &imported);
                return Err(SeparationError::Cancelled);
            }
            let target = job.out_dir
                .join(format!("{} - {}.wav", job.stem_name, stem.kind.as_str()));
            std::fs::rename(&stem.path, &target)
                .map_err(|e| SeparationError::Protocol { message: e.to_string() })?;
            let request = ImportRequest {
                source: target,
                audio_dir: job.audio_dir.clone(),
                cache_dir: job.cache_dir.clone(),
                rate: job.rate,
            };
            let from = 0.85 + index as f32 * 0.05;
            match job.importer.import(&request, ctx.cancel(), &mut |fraction| {
                ctx.report((from + fraction * 0.05).min(1.0))
            }) {
                Ok(imported_stem) => imported.push(SeparatedImport { kind: stem.kind, imported: imported_stem }),
                Err(error) => {
                    discard_imported(&job.importer, &job.audio_dir, &imported);
                    return Err(SeparationError::BadSource { message: error.to_string() });
                }
            }
        }
        Ok(imported)
    })();
    let _ = std::fs::remove_dir_all(&job.out_dir);
    let stems = result.map_err(|error| JobFailure(error.to_string()))?;
    Ok(JobOutput::StemsSeparated { source: job.source, stems })
}

/// Removes the files of the stems already imported (bare names, the project's `audio/`).
fn discard_imported(importer: &Arc<dyn StemImporter>, audio_dir: &Path, imported: &[SeparatedImport]) {
    for stem in imported {
        if let Some(name) = Path::new(&stem.imported.audio_file).file_name() {
            importer.discard(&name.to_string_lossy(), audio_dir);
        }
    }
}
```

`ctx.report` takes `f32` (clamped again by the adapter's own report).
Cancellation is `SeparationError::Cancelled`; the runner sees the cancelled token and emits
`JobEvent::Cancelled` (`runner.rs:193`), which the session maps to `Event::JobCancelled`.

`lifecycle.rs`, in `open_project` **after** `install`:

```rust
if !self.read_only {
    if let Ok(cache) = self.repository.cache_dir() {
        // The cache is disposable; a failure here must never fail the open.
        let _ = std::fs::remove_dir_all(cache.join("separation"));
    }
}
```

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-application`; expect PASS. Then
  `cargo test -p infamous-application a_read_only_open_asks_for_no_cache` still passes (proves the
  cleanup respects the reader invariant).

- [ ] **Step 5: Commit**

```bash
git add crates/application/src
git commit -m "feat(application): the separation command and its atomic job"
```
