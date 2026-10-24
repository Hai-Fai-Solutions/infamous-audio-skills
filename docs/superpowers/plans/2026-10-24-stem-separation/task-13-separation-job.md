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
- Modify: `crates/application/src/session/separation.rs` (`handle_separation`, `run_separation`)

**Interfaces:**
- `Command::SeparateStem { stem: StemId, allow_model_download: bool }`
- `SessionHandler::with_separation(separator: Arc<dyn StemSeparator>, models: Arc<dyn SeparationModels>) -> Self`
- fields `separator`, `models`, `next_separation: u64`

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
    assert_eq!(importer.discarded.len(), 3);
    assert_eq!(handler.project().unwrap().stems().len(), 1);
}

#[test]
fn a_cancelled_separation_discards_and_stops() {
    // cancel the token while the fake separator is inside; assert JobFailed("cancelled"),
    // nothing imported, the temp folder deleted.
}
```

Add to `lifecycle.rs`'s tests:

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

and its `kind()` arm → `Some(JobKind::SEPARATE)` (matching the file's shape).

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

The dispatch arm — put it beside `CancelJob` in `handle_import`, the catch-all is a trap:

```rust
Command::SeparateStem { stem, allow_model_download } => {
    self.handle_separation(stem, allow_model_download)
}
```

`separation.rs`:

```rust
pub(super) fn handle_separation(&mut self, stem: StemId, allow_model_download: bool) -> Result<Vec<Event>, AppError> {
    if self.read_only { return Err(AppError::ReadOnly); }
    let project = self.project.as_ref().ok_or(AppError::NoProject)?;
    let entry = project.stem(stem).ok_or_else(|| AppError::Port {
        port: "Separation", message: "this stem is not in the project".to_owned() })?;
    let relative = entry.source.audio_file.clone().ok_or_else(|| AppError::Port {
        port: "Separation", message: "this stem has no audio file".to_owned() })?;
    let name = entry.name.clone();
    let frames = entry.prepared.as_ref().map(|p| p.info.frames).unwrap_or(0);
    let rate = project.sample_rate().0 as f64;
    if frames > 0 && frames as f64 / rate > MAX_SEPARATION_SECONDS {
        return Err(AppError::Separation(SeparationError::SourceTooLong {
            limit_s: MAX_SEPARATION_SECONDS as u64, actual_s: (frames as f64 / rate).ceil() as u64 }));
    }
    if self.in_flight.values().any(|job| job.kind == JobKind::SEPARATE) {
        return Err(AppError::Separation(SeparationError::Busy));
    }
    let separator = self.separator.clone().ok_or_else(|| AppError::Port {
        port: "Separation", message: "separation is not configured".to_owned() })?;
    let models = self.models.clone().ok_or_else(|| AppError::Port {
        port: "Separation", message: "separation is not configured".to_owned() })?;
    let source = self.repository.resolve_audio(&relative)?;
    let audio_dir = self.repository.audio_dir()?;
    // `cache_dir()` fails for a project with no folder: that is the anonymous-project refusal.
    let cache_dir = self.repository.cache_dir()?;
    let stem_name = std::path::Path::new(&relative).file_stem()
        .map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "mix".to_owned());
    let n = self.next_separation; self.next_separation += 1;
    let out_dir = cache_dir.join("separation").join(format!("{}-{}-{}", std::process::id(), self.epoch, n));
    let importer = self.importer.clone();
    let job = SeparationJob { separator, models, importer, audio_dir, source, out_dir, stem_name,
        allow_download: allow_model_download, model: ModelRef { id: "htdemucs".to_owned() } };
    let spec = JobSpec { kind: JobKind::SEPARATE, label: format!("Separate {name}"),
        run: Box::new(move |ctx| run_separation(&job, &ctx)) };
    Ok(vec![self.start(spec)?])
}
```

`run_separation` (free fn, uses `ctx.cancel()`, `ctx.report`, `ctx.status`):

```rust
fn run_separation(job: &SeparationJob, ctx: &JobContext) -> Result<JobOutput, JobFailure> {
    let result = (|| -> Result<Vec<SeparatedImport>, SeparationError> {
        std::fs::create_dir_all(job.out_dir.parent().ok_or_else(|| SeparationError::Protocol { message: "no parent".into() })?)
            .map_err(|e| SeparationError::Protocol { message: e.to_string() })?;
        std::fs::create_dir(&job.out_dir).map_err(|e| SeparationError::Protocol { message: e.to_string() })?;
        let weights = job.models.ensure(job.allow_download, ctx.cancel(),
            &mut |f| ctx.report(f * 0.15), &mut |s| ctx.status(s))?;
        let request = SeparationRequest { source: job.source.clone(), out_dir: job.out_dir.clone(),
            weights, model: job.model.clone(), max_seconds: MAX_SEPARATION_SECONDS };
        let stems = job.separator.separate(&request, ctx.cancel(),
            &mut |f| ctx.report(0.15 + f * 0.70), &mut |s| ctx.status(s))?;
        let mut kinds: Vec<StemKind> = stems.iter().map(|s| s.kind).collect();
        kinds.sort_unstable();
        if kinds != StemKind::ALL { return Err(SeparationError::Protocol { message: "the helper sent an unexpected set".into() }); }
        let mut imported = Vec::with_capacity(4);
        for (i, stem) in stems.into_iter().enumerate() {
            if ctx.cancel().is_cancelled() { discard(&job.importer, &job.audio_dir, &imported); return Err(SeparationError::Cancelled); }
            let target = job.out_dir.join(format!("{} - {}.wav", job.stem_name, stem.kind.as_str()));
            std::fs::rename(&stem.path, &target).map_err(|e| SeparationError::Protocol { message: e.to_string() })?;
            match job.importer.import(/* exactly as handle_import builds it: source = target */) {
                Ok(imported_stem) => imported.push(SeparatedImport { kind: stem.kind, imported: imported_stem }),
                Err(error) => { discard(&job.importer, &job.audio_dir, &imported); return Err(SeparationError::BadSource { message: error.to_string() }); }
            }
            ctx.report(0.85 + (i as f32 + 1.0) * 0.05);   // or the importer's fraction, see the inventory
        }
        Ok(imported)
    })();
    let _ = std::fs::remove_dir_all(&job.out_dir);
    let stems = result.map_err(|error| JobFailure(error.to_string()))?;
    Ok(JobOutput::StemsSeparated { source: source_id, stems })
}
```

Use the importer's real callback for the per-import slice (`0.85 + (i + f) * 0.05`), as the
inventory's signature allows; `discard` takes `imported.audio_file`'s bare name (Task 5).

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
