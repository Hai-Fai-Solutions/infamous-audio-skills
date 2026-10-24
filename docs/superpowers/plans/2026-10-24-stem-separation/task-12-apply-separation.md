# Task 12 — `application`: the result type, `apply_separation`, one undo step

> Task 12 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 3, 4, 5 · **Can run in parallel with:** 9, 11 · **Shared files:** **A** (`job_ports.rs`,
> `import.rs`, `session/mod.rs`, `lib.rs`)

Spec section 3, the second half: a `JobOutput` that survives the job boundary with its kinds, and the
one edit that adds four stems. **Do not call `add_imported` four times** — that is four undo steps.
The batch mirrors `add_imported` (`import.rs:431`), including `set_prepared` and the legacy-region
hook is **not** needed (a separation never fills a legacy region).

**Files:**
- Modify: `crates/application/src/job_ports.rs` (`JobKind::SEPARATE`, `JobOutput::StemsSeparated`,
  `SeparatedImport`)
- Create: `crates/application/src/session/separation.rs` (this task: `apply_separation` only)
- Modify: `crates/application/src/session/import.rs` (the `finish` arm)
- Modify: `crates/application/src/lib.rs` (re-export `SeparatedImport`)

**Interfaces:**
- `struct SeparatedImport { pub kind: StemKind, pub imported: ImportedStem }` — `Debug`, `Clone`, `PartialEq`
- `JobOutput::StemsSeparated { source: StemId, stems: Vec<SeparatedImport> }`
- `pub(super) fn apply_separation(&mut self, source: StemId, stems: Vec<SeparatedImport>) -> Result<Vec<Event>, String>`

- [ ] **Step 1: Write the failing tests** (`session/separation.rs`, using the fakes of `import.rs`'s tests):

```rust
#[test]
fn four_stems_are_one_undo_step() {
    // a project with one source stem; four fake imports named "mix - drums" … "mix - other"
    let events = handler.apply_separation(source, four()).unwrap();
    assert_eq!(events.iter().filter(|e| matches!(e, Event::StemAdded { .. })).count(), 4);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::ProjectChanged)).count(), 1);
    assert_eq!(handler.history().undo_len(), 1, "one edit");
    assert_eq!(handler.project().unwrap().stems().len(), 5);
    for kind in StemKind::ALL { /* the four names exist, prepared */ }
}

#[test]
fn a_short_result_is_refused_with_nothing_added_and_everything_discarded() {
    let err = handler.apply_separation(source, three()).unwrap_err();
    assert!(!err.is_empty());
    assert_eq!(handler.project().unwrap().stems().len(), 1);
    assert_eq!(handler.history().undo_len(), 0);
    assert_eq!(importer.discarded.len(), 3, "the files it was given are discarded");
}

#[test]
fn a_repeated_kind_is_refused() {
    let mut four = four();
    four[3].kind = four[0].kind;
    assert!(handler.apply_separation(source, four).is_err());
    assert_eq!(handler.project().unwrap().stems().len(), 1);
}

#[test]
fn a_full_project_discards_the_four_files() {
    // fill the project to MAX_STEMS, then apply
    let err = handler.apply_separation(source, four()).unwrap_err();
    assert_eq!(handler.project().unwrap().stems().len(), MAX_STEMS);
    assert_eq!(importer.discarded.len(), 4);
}

#[test]
fn the_four_stems_keep_the_source_untouched() {
    let before = handler.project().unwrap().stem(source).cloned();
    handler.apply_separation(source, four()).unwrap();
    assert_eq!(handler.project().unwrap().stem(source).cloned(), before);
}
```

`handler` and `four()` come from the file's existing harness; build the imports with the same
`ImportedStem` fixture the import tests use. `importer.discarded` is Task 5's `FakeStemImporter`.

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-application apply_separation`; FAIL to compile.

- [ ] **Step 3: Implement**

`job_ports.rs`:

```rust
/// One separated stem on its way from the job to the project: the kind must survive the boundary.
#[derive(Debug, Clone, PartialEq)]
pub struct SeparatedImport { pub kind: StemKind, pub imported: ImportedStem }

// in JobKind:
pub const SEPARATE: JobKind = JobKind("separate-stem");

// in JobOutput:
/// Four separated stems, in `StemKind` order, all imported.
StemsSeparated { source: StemId, stems: Vec<SeparatedImport> },
```

`session/separation.rs`:

```rust
//! Stem separation: applying the result (this task) and the job that produces it (Task 13).

impl SessionHandler {
    /// Adds the four separated stems in **one** edit. `Err` is the message for `Event::JobFailed`,
    /// and every file the stems brought is discarded: the project is unchanged.
    pub(super) fn apply_separation(
        &mut self,
        _source: StemId,
        stems: Vec<SeparatedImport>,
    ) -> Result<Vec<Event>, String> {
        let mut kinds: Vec<StemKind> = stems.iter().map(|s| s.kind).collect();
        kinds.sort_unstable();
        if kinds != StemKind::ALL {
            self.discard_separated(&stems);
            return Err("the separation helper sent an unexpected set of stems".to_owned());
        }
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or_else(|| AppError::NoProject.to_string())?;
        let mut added = Vec::with_capacity(4);
        for Sep { imported, .. } in &stems {
            let stem = match next.add_stem(
                imported.display_name.clone(),
                StemSource {
                    audio_file: Some(imported.audio_file.clone()),
                    content_hash: Some(imported.content_hash.clone()),
                },
            ) {
                Ok(stem) => stem,
                Err(error) => {
                    self.discard_separated(&stems);
                    return Err(error.to_string());
                }
            };
            if let Err(error) = next.set_prepared(stem, prepared_stem(&imported.prepared)) {
                self.discard_separated(&stems);
                return Err(error.to_string());
            }
            added.push(stem);
        }
        if let Err(error) = self.apply_project(next) {
            self.discard_separated(&stems);
            return Err(error.to_string());
        }
        let mut events: Vec<Event> = added.iter().map(|stem| Event::StemAdded { stem: *stem }).collect();
        events.extend(self.project_changed());
        let mut events = self.commit_edit(before, events);
        for stem in added { events.extend(self.request_peaks(stem)); }
        Ok(events)
    }

    /// Removes the files of a refused result (bare names, the project's `audio/`).
    fn discard_separated(&self, stems: &[SeparatedImport]) {
        let Ok(audio_dir) = self.repository.audio_dir() else { return };
        for stem in stems {
            if let Some(name) = std::path::Path::new(&stem.imported.audio_file).file_name() {
                self.importer.discard(&name.to_string_lossy(), &audio_dir);
            }
        }
    }
}
```

Match the file's real accessors: `snapshot`, `project`, `apply_project`, `commit_edit`,
`request_peaks`, `repository.audio_dir()`, `prepared_stem` — all exist in `session/import.rs` and
`session/peaks.rs`; if `importer` is not a field name, use the inventory's name.

`import.rs`'s `finish`:

```rust
JobOutput::StemsSeparated { source, stems } => match self.apply_separation(*source, stems.clone()) {
    Ok(events) => Ok(events),
    Err(message) => Ok(vec![Event::JobFailed { id, label: label.to_owned(), message }]),
},
```

(`source`/`stems` come by value in the match — drop the clones if the arm owns them; follow the
neighbouring arms.)

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-application`; expect PASS. Check the event
  order by asserting the vector's shape in `four_stems_are_one_undo_step` (JobFinished is added by
  `finish`, not here — the arm's caller).

- [ ] **Step 5: Commit**

```bash
git add crates/application/src
git commit -m "feat(application): four separated stems, one undo step"
```
