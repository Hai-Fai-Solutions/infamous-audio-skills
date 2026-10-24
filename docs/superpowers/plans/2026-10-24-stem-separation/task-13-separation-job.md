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
- Modify: `crates/application/Cargo.toml` (`tempfile` in `[dev-dependencies]`: the job creates folders)
- Modify: `crates/application/src/fakes.rs` (`FakeStemImporter::fail_on_call`, the cancelled mapping in
  `FakeJobRunner::run_next`, `FakeProjectRepository::with_cache_dir`)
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
- the refusals, in this order: read-only, no project, unknown stem, no audio file, over the cap, busy,
  not configured. The first four are properties of the click (they can never change into success);
  `Busy` is a property of the moment, so it comes after them.
- `handle_separation` is reached from `handle_import`'s group (`session/mod.rs:374`), **not** the
  catch-all at `mod.rs:391`

- [ ] **Step 1: Write the failing tests** (`session/mod.rs`'s `mod tests`, beside Task 12's)

The fixtures are already there: `with_jobs`, `new_project`, `import`, `finish_next`, `run` and
`opened(autosave_newer, read_only)` (`opened`'s project has one stem, `kick`, with **no** audio file —
exactly the refusal case). This task adds one struct and four helpers. The job creates folders, so the
repository must answer a **real** directory — `FakeProjectRepository::with_cache_dir`, added in this
task (its `cache_dir` hard-codes `/fake/project/cache` today, `fakes.rs:970`).

Note `Project::stems()` returns a slice (`project.rs:389`), `PreparedStem.frames` is a `FrameCount`
(`project.rs:23`) and `Entry.stem` has `prepared: Option<PreparedStem>`:

```rust
use std::path::Path;

use crate::fakes::{FakeSeparationModels, FakeStemSeparator};
use crate::separation_ports::{
    SeparatedStem, SeparationError, SeparationRequest, StemKind,
};
use infamous_domain::PreparedStem;

/// The four stems the fake separator writes into the job's own folder and reports back.
fn four_written(request: &SeparationRequest) -> Result<Vec<SeparatedStem>, SeparationError> {
    StemKind::ALL
        .into_iter()
        .map(|kind| {
            let path = request.out_dir.join(format!("{}.wav", kind.as_str()));
            std::fs::write(&path, b"RIFF").unwrap();
            Ok(SeparatedStem { kind, path })
        })
        .collect()
}

struct SeparationTest {
    handler: SessionHandler<FakeEngine>,
    repo: FakeProjectRepository,
    runner: FakeJobRunner,
    importer: FakeStemImporter,
    separator: Arc<FakeStemSeparator>,
    models: Arc<FakeSeparationModels>,
    /// The temp cache the job creates its folder in; dropped with the test.
    cache: tempfile::TempDir,
}

/// A handler with both separation ports and a writable cache, and no project yet.
fn separation_test_with(separator: FakeStemSeparator) -> SeparationTest {
    let cache = tempfile::tempdir().unwrap();
    let repo = FakeProjectRepository::new().with_cache_dir(cache.path().join("cache"));
    let runner = FakeJobRunner::new();
    let importer = FakeStemImporter::new();
    let separator = Arc::new(separator);
    let models = Arc::new(FakeSeparationModels::ready(cache.path()));
    let handler = SessionHandler::new(FakeEngine::new())
        .with_repository(Box::new(repo.clone()))
        .with_jobs(Rc::new(runner.clone()), Arc::new(importer.clone()))
        .with_separation(Arc::clone(&separator), Arc::clone(&models));
    SeparationTest { handler, repo, runner, importer, separator, models, cache }
}

/// The happy fixture: a fake separator that writes the four files.
fn separation_test() -> SeparationTest {
    separation_test_with(FakeStemSeparator::new(four_written))
}

/// The fixture with its one stem — the source — imported through the command path.
fn with_source(mut test: SeparationTest) -> (SeparationTest, StemId) {
    new_project(&mut test.handler);
    import(&mut test.handler, &["mix"]);
    finish_next(&mut test.handler, &test.runner);
    let source = test.handler.project().unwrap().stems()[0].id;
    (test, source)
}

/// Files in `dir`, zero when it does not exist.
fn entries(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|entries| entries.count()).unwrap_or(0)
}
```

`FakeSeparationModels` and `FakeStemSeparator` live in `crate::fakes` (Task 3 wrote them there).

```rust
#[test]
fn the_command_submits_one_separate_job() {
    let (mut test, source) = with_source(separation_test());
    let events = run(&mut test.handler, Command::SeparateStem {
        stem: source, allow_model_download: true,
    }).unwrap();

    assert!(matches!(&events[0], Event::JobStarted { kind, .. } if *kind == JobKind::SEPARATE));
    assert_eq!(test.runner.pending_labels(), ["Separate mix"]);
}

#[test]
fn a_read_only_project_is_refused() {
    let mut test = separation_test();
    test.repo.will_open(opened(false, true));
    run(&mut test.handler, Command::OpenProject {
        path: PathBuf::from("/music/Old.infamous"), read_only: true,
    }).unwrap();
    let stem = test.handler.project().unwrap().stems()[0].id;

    assert_eq!(
        run(&mut test.handler, Command::SeparateStem { stem, allow_model_download: true }),
        Err(AppError::ReadOnly)
    );
    assert!(test.runner.pending_labels().is_empty(), "no job was submitted");
}

#[test]
fn a_stem_without_audio_is_refused() {
    let mut test = separation_test();
    test.repo.will_open(opened(false, false)); // its stem is `StemSource::default()`
    run(&mut test.handler, Command::OpenProject {
        path: PathBuf::from("/music/Old.infamous"), read_only: false,
    }).unwrap();
    let stem = test.handler.project().unwrap().stems()[0].id;

    assert_eq!(
        run(&mut test.handler, Command::SeparateStem { stem, allow_model_download: true }),
        Err(AppError::Separation(SeparationError::NoAudio))
    );
}

#[test]
fn an_over_cap_stem_never_reaches_the_pool() {
    let mut test = separation_test();
    let mut project = Project::new(ProjectName::new("Song").unwrap(), SampleRate(48_000));
    let id = project
        .add_stem("long".into(), StemSource {
            audio_file: Some("audio/long.wav".into()), content_hash: None,
        })
        .unwrap();
    project.set_prepared(id, PreparedStem {
        key: CacheKey("k".into()),
        channels: Channels::Stereo,
        frames: FrameCount(700 * 48_000), // 700 s at 48 kHz
    }).unwrap();
    test.repo.will_open(OpenedProject {
        project, path: PathBuf::from("/music/Song.infamous"),
        read_only: false, autosave_newer: false,
    });
    run(&mut test.handler, Command::OpenProject {
        path: PathBuf::from("/music/Song.infamous"), read_only: false,
    }).unwrap();

    assert_eq!(
        run(&mut test.handler, Command::SeparateStem { stem: id, allow_model_download: true }),
        Err(AppError::Separation(SeparationError::SourceTooLong { limit_s: 600, actual_s: 700 }))
    );
    assert_eq!(test.separator.calls(), 0);
}

#[test]
fn a_second_separation_is_refused_before_the_first_finishes() {
    let (mut test, source) = with_source(separation_test());
    run(&mut test.handler, Command::SeparateStem { stem: source, allow_model_download: true }).unwrap();

    assert_eq!(
        run(&mut test.handler, Command::SeparateStem { stem: source, allow_model_download: true }),
        Err(AppError::Separation(SeparationError::Busy))
    );
    assert_eq!(test.separator.calls(), 0, "nothing ran on the calling thread");
    assert_eq!(test.runner.pending_labels().len(), 1);
}

#[test]
fn a_crashed_separation_leaves_the_project_and_no_temp_folder() {
    let separator = FakeStemSeparator::new(|_| {
        Err(SeparationError::HelperCrashed { exit: None, signal: Some(11), stderr: String::new() })
    });
    let (mut test, source) = with_source(separation_test_with(separator));
    run(&mut test.handler, Command::SeparateStem { stem: source, allow_model_download: true }).unwrap();
    let events = finish_next(&mut test.handler, &test.runner);

    assert!(events.iter().any(|e| matches!(e, Event::JobFailed { .. })));
    assert_eq!(test.handler.project().unwrap().stems().len(), 1);
    assert_eq!(entries(&test.cache.path().join("cache/separation")), 0,
               "the job's folder is gone");
}

#[test]
fn a_failing_fourth_import_discards_the_three() {
    let (mut test, source) = with_source(separation_test());
    test.importer.fail_on_call(4);
    run(&mut test.handler, Command::SeparateStem { stem: source, allow_model_download: true }).unwrap();
    let events = finish_next(&mut test.handler, &test.runner);

    assert!(events.iter().any(|e| matches!(e, Event::JobFailed { .. })));
    assert_eq!(test.importer.discarded().len(), 3, "the three already imported");
    assert_eq!(test.handler.project().unwrap().stems().len(), 1);
}

#[test]
fn a_cancelled_separation_discards_nothing_and_stops() {
    // The fake cancels the job's own token from inside `separate`, then still answers with
    // four files: the job must notice before its first import.
    let separator = FakeStemSeparator::new(four_written);
    separator.during(|cancel| cancel.cancel());
    let (mut test, source) = with_source(separation_test_with(separator));
    run(&mut test.handler, Command::SeparateStem { stem: source, allow_model_download: true }).unwrap();
    let events = finish_next(&mut test.handler, &test.runner);

    assert!(events.iter().any(|e| matches!(e, Event::JobCancelled(_))), "{events:?}");
    assert!(test.importer.discarded().is_empty(), "nothing had been imported");
    assert_eq!(test.handler.project().unwrap().stems().len(), 1);
    assert_eq!(entries(&test.cache.path().join("cache/separation")), 0);
}

#[test]
fn a_finished_separation_adds_four_stems_in_one_edit() {
    let (mut test, source) = with_source(separation_test());
    run(&mut test.handler, Command::SeparateStem { stem: source, allow_model_download: false }).unwrap();
    let events = finish_next(&mut test.handler, &test.runner);

    assert!(events.iter().any(|e| matches!(e, Event::JobFinished(_))));
    assert_eq!(events.iter().filter(|e| matches!(e, Event::StemAdded { .. })).count(), 4);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::ProjectChanged(_))).count(), 1);
    let names: Vec<&str> = test.handler.project().unwrap().stems().iter()
        .skip(1).map(|stem| stem.name.as_str()).collect();
    assert_eq!(names, ["mix - drums", "mix - bass", "mix - vocals", "mix - other"]);
}
```

`FakeStemSeparator::during` receives the job's `CancelToken` (`&CancelToken`), which is what makes the
cancelled test possible without a second thread: the token the runner maps with is the token the job
saw. `FakeJobRunner::run_next` must therefore map `Err` on a **cancelled** token to
`JobEvent::Cancelled { id }` before it maps it to `Failed` — the same order the real runner uses
(`runner.rs:193`). Add, in `fakes.rs`:

```rust
// FakeStemImporter: beside `failing`
/// The 1-based import call that fails, when set.
fail_on: Arc<Mutex<Option<usize>>>,
/// How many imports were attempted, counting the failing one.
calls: Arc<AtomicUsize>,

/// The n-th import (counting from 1) fails; the others succeed.
pub fn fail_on_call(&self, n: usize) { *locked(&self.fail_on) = Some(n); }

// in `import`, before the `failing` check:
let call = 1 + self.calls.fetch_add(1, Ordering::SeqCst);
if *locked(&self.fail_on) == Some(call) {
    return Err(PrepareError::Port(PortError(format!("fake import call {call} failed"))));
}

// FakeJobRunner::run_next, the mapping:
let token = CancelToken::new();
let ctx = JobContext::new(token.clone(), |_| {}, |_| {});
match (spec.run)(&ctx) {
    Ok(output) => JobEvent::Finished { id, output },
    Err(_) if token.is_cancelled() => JobEvent::Cancelled { id },
    Err(JobFailure(message)) => JobEvent::Failed { id, message },
}

// FakeProjectRepository: a field and a builder
/// The folder `cache_dir` answers; defaults to `/fake/project/cache`.
dir: Rc<RefCell<Option<PathBuf>>>,
pub fn with_cache_dir(mut self, dir: PathBuf) -> Self {
    *self.dir.borrow_mut() = Some(dir);
    self
}
// and in `cache_dir`, replace the literal:
let directory = self.dir.borrow().clone()
    .unwrap_or_else(|| PathBuf::from("/fake/project/cache"));
```

`Ordering::SeqCst` matches the file's other counters. The failing import is **not** pushed onto
`imported`, exactly as `FakeMixExporter::fail_on_call` does not record a failed export.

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
    self.handle_separation(*stem, *allow_model_download)
}
```

`separation.rs` — **extend** Task 12's `use` block with these (do not repeat the ones already there):

```rust
use std::path::{Path, PathBuf};
use std::sync::Arc;

use infamous_domain::SampleRate;

use crate::job_ports::{
    ImportRequest, JobContext, JobFailure, JobKind, JobOutput, JobSpec, SeparatedImport, StemImporter,
};
use crate::separation_ports::{
    ModelRef, MAX_SEPARATION_SECONDS, SeparationError, SeparationModels, SeparationRequest, StemKind,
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

`handle_separation` (the whole function; the refusals are ordered as the interfaces list them):

```rust
pub(super) fn handle_separation(&mut self, stem: StemId, allow_model_download: bool)
    -> Result<Vec<Event>, AppError> {
    if self.read_only {
        return Err(AppError::ReadOnly);
    }
    // The project borrow ends before the job starts: everything it needs is copied out.
    let (relative, name, rate, frames) = {
        let project = self.project.as_ref().ok_or(AppError::NoProject)?;
        let entry = project.stem(stem).ok_or_else(|| AppError::Port {
            port: "Separation",
            message: "this stem is not in the project".to_owned(),
        })?;
        let relative = entry
            .source
            .audio_file
            .clone()
            .ok_or(AppError::Separation(SeparationError::NoAudio))?;
        (
            relative,
            entry.name.clone(),
            project.sample_rate(),
            entry.prepared.as_ref().map(|prepared| prepared.frames),
        )
    };
    // The cap is checked on the prepared length when it is known; the helper checks again.
    if let Some(frames) = frames {
        let seconds = frames.to_seconds(rate).0;
        if seconds > MAX_SEPARATION_SECONDS {
            return Err(AppError::Separation(SeparationError::SourceTooLong {
                limit_s: MAX_SEPARATION_SECONDS as u64,
                actual_s: seconds.ceil() as u64,
            }));
        }
    }
    if self.in_flight.values().any(|job| job.kind == JobKind::SEPARATE) {
        return Err(AppError::Separation(SeparationError::Busy));
    }
    let (Some(separator), Some(models), Some(importer)) =
        (self.separator.clone(), self.models.clone(), self.importer.clone())
    else {
        return Err(AppError::Port {
            port: "Separation",
            message: "separation is not configured".to_owned(),
        });
    };
    let source_path = self.repository.resolve_audio(&relative)?;
    let audio_dir = self.repository.audio_dir()?;
    let cache_dir = self.repository.cache_dir()?;
    let stem_name = Path::new(&relative)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "mix".to_owned());
    let n = self.next_separation;
    self.next_separation += 1;
    let out_dir = cache_dir
        .join("separation")
        .join(format!("{}-{}-{}", std::process::id(), self.epoch, n));
    let job = Arc::new(SeparationJob {
        separator,
        models,
        importer,
        source: stem,
        source_path,
        audio_dir,
        cache_dir,
        rate,
        out_dir,
        stem_name,
        allow_download: allow_model_download,
        model: ModelRef { id: "htdemucs".to_owned() },
    });
    let spec = JobSpec {
        kind: JobKind::SEPARATE,
        label: format!("Separate {name}"),
        run: Box::new({
            let job = Arc::clone(&job);
            move |ctx| run_separation(&job, &ctx)
        }),
    };
    Ok(vec![self.start(spec)?])
}
```

`mod.rs` — the three fields and the builder. `SessionHandler::new` (`mod.rs:170`) gains
`separator: None`, `models: None`, `next_separation: 0`; and:

```rust
/// A handler that can separate stems, with the GPU work and the weights cache behind ports.
pub fn with_separation(
    mut self,
    separator: Arc<dyn StemSeparator>,
    models: Arc<dyn SeparationModels>,
) -> Self {
    self.separator = Some(separator);
    self.models = Some(models);
    self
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
            if let Err(error) = std::fs::rename(&stem.path, &target) {
                discard_imported(&job.importer, &job.audio_dir, &imported);
                return Err(SeparationError::Protocol { message: error.to_string() });
            }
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

`lifecycle.rs`, in `open_project` **after** `install` (and after `forget_audio`):

```rust
// A stale temp folder is not worth failing an open for, and a reader writes nothing:
// the sweep is for read-write opens only (the cache is asked for on this branch alone).
if !read_only {
    if let Ok(cache) = self.repository.cache_dir() {
        let _ = std::fs::remove_dir_all(cache.join("separation"));
    }
}
```

Its test goes in `session/mod.rs`'s tests (it needs `new_project`):

```rust
#[test]
fn a_read_write_open_sweeps_stale_separation_folders() {
    let cache = tempfile::tempdir().unwrap();
    let mut h = SessionHandler::new(FakeEngine::new()).with_repository(Box::new(
        FakeProjectRepository::new().with_cache_dir(cache.path().join("cache")),
    ));
    let stale = cache.path().join("cache/separation/old-run");
    std::fs::create_dir_all(&stale).unwrap();

    new_project(&mut h);

    assert!(!stale.exists(), "the previous run's folder is gone");
}
```

`a_read_only_open_asks_for_no_cache` (already in that module) is the other half: the reader never asks
for the cache folder, so it has nothing to sweep.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-application`; expect PASS. Then
  `cargo test -p infamous-application a_read_only_open_asks_for_no_cache` still passes (proves the
  cleanup respects the reader invariant).

- [ ] **Step 5: Commit**

```bash
git add crates/application/src
git commit -m "feat(application): the separation command and its atomic job"
```
