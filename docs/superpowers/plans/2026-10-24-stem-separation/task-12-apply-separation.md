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
- Modify: `crates/application/src/session/import.rs` (the `finish` arm; `prepared_stem` becomes
  `pub(super)`)
- Modify: `crates/application/src/lib.rs` (`pub use job_ports::{…, SeparatedImport}`)

**Interfaces:**
- `struct SeparatedImport { pub kind: StemKind, pub imported: ImportedStem }` — `Debug`, `Clone`, `PartialEq`
- `JobOutput::StemsSeparated { source: StemId, stems: Vec<SeparatedImport> }`
- `pub(super) fn apply_separation(&mut self, source: StemId, stems: Vec<SeparatedImport>) -> Result<Vec<Event>, String>`

- [ ] **Step 1: Write the failing tests** (`session/separation.rs`)

The file is a sibling of `import.rs`, so it sees `pub(super)` items but not the private ones. Its test
module uses the same fixtures as `import.rs`'s tests (read them first, `import.rs:640`+): a handler
with one project and a `FakeStemImporter` the test keeps a handle on
(`Arc<FakeStemImporter>`, `importer.discarded` is Task 5's record).

```rust
#[test]
fn four_stems_are_one_undo_step() {
    let (mut handler, importer) = handler_with_source();
    let source = handler.project().unwrap().stems().next().unwrap().id;
    let events = handler.apply_separation(source, four("mix")).unwrap();

    assert_eq!(events.iter().filter(|e| matches!(e, Event::StemAdded { .. })).count(), 4);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::ProjectChanged(_))).count(), 1);
    // One recorded step is one HistoryChanged (and exactly one ProjectChanged).
    assert_eq!(events.iter().filter(|e| matches!(e, Event::HistoryChanged { .. })).count(), 1);
    assert!(events.iter().any(|e| matches!(e, Event::HistoryChanged { can_undo: true, .. })));
    assert_eq!(handler.project().unwrap().stems().count(), 5);
    assert!(importer.discarded.borrow().is_empty());

    let names: Vec<String> = handler.project().unwrap().stems().map(|s| s.name.clone()).collect();
    for kind in StemKind::ALL {
        assert!(names.iter().any(|n| n == &format!("mix - {kind}")), "{names:?}");
    }
}

#[test]
fn a_short_result_is_refused_with_nothing_added_and_everything_discarded() {
    let (mut handler, importer) = handler_with_source();
    let source = handler.project().unwrap().stems().next().unwrap().id;
    let err = handler.apply_separation(source, three("mix")).unwrap_err();
    assert!(!err.is_empty());
    assert_eq!(handler.project().unwrap().stems().count(), 1);
    assert_eq!(importer.discarded.borrow().len(), 3, "the files it was given are discarded");
}

#[test]
fn a_repeated_kind_is_refused() {
    let (mut handler, importer) = handler_with_source();
    let source = handler.project().unwrap().stems().next().unwrap().id;
    let mut four = four("mix");
    four[3].kind = four[0].kind;
    assert!(handler.apply_separation(source, four).is_err());
    assert_eq!(handler.project().unwrap().stems().count(), 1);
    assert_eq!(importer.discarded.borrow().len(), 4);
}

#[test]
fn a_full_project_discards_the_four_files() {
    let (mut handler, importer) = handler_with_source();
    let source = handler.project().unwrap().stems().next().unwrap().id;
    while handler.project().unwrap().stems().count() < MAX_STEMS {
        // add one more stem directly through the domain type, as the neighbouring tests do
    }
    let err = handler.apply_separation(source, four("mix")).unwrap_err();
    assert!(!err.is_empty());
    assert_eq!(handler.project().unwrap().stems().count(), MAX_STEMS);
    assert_eq!(importer.discarded.borrow().len(), 4);
}

#[test]
fn the_four_stems_keep_the_source_untouched() {
    let (mut handler, _importer) = handler_with_source();
    let source = handler.project().unwrap().stems().next().unwrap().id;
    let before = handler.project().unwrap().stem(source).cloned();
    handler.apply_separation(source, four("mix")).unwrap();
    assert_eq!(handler.project().unwrap().stem(source).cloned(), before);
}
```

`four(prefix)` / `three(prefix)` build `ImportableFour`-style fixtures: four `SeparatedImport`s whose
`ImportedStem.audio_file` is `"<prefix> - drums.wav"` … and whose `prepared` is
`FakeStemImporter::prepared(...)`. `importer.discarded: RefCell<Vec<String>>` is Task 5's field (the
borrow in the tests is a `RefCell` borrow, not a `&`).

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-application apply_separation`; FAIL to compile.

- [ ] **Step 3: Implement**

`job_ports.rs`:

```rust
/// One separated stem on its way from the job to the project: the kind must survive the boundary.
#[derive(Debug, Clone, PartialEq)]
pub struct SeparatedImport {
    /// Which of the four it is.
    pub kind: StemKind,
    /// The file the job imported and prepared.
    pub imported: ImportedStem,
}

// in JobKind:
pub const SEPARATE: JobKind = JobKind("separate-stem");

// in JobOutput:
/// Four separated stems, in `StemKind` order, all imported.
StemsSeparated { source: StemId, stems: Vec<SeparatedImport> },
```

`session/separation.rs`:

```rust
//! Stem separation: applying the result (this task) and the job that produces it (Task 13).

use std::path::Path;

use infamous_domain::{StemId, StemSource};

use super::import::prepared_stem;   // `pub(super)` from this task
use super::SessionHandler;
use crate::error::AppError;
use crate::event::Event;
use crate::job_ports::SeparatedImport;
use crate::separation_ports::StemKind;

impl SessionHandler {
    /// Adds the four separated stems in **one** edit. `Err` is the message for `Event::JobFailed`,
    /// and every file the stems brought is discarded: the project is unchanged.
    pub(super) fn apply_separation(
        &mut self,
        _source: StemId,
        stems: &[SeparatedImport],
    ) -> Result<Vec<Event>, String> {
        let mut kinds: Vec<StemKind> = stems.iter().map(|s| s.kind).collect();
        kinds.sort_unstable();
        if kinds != StemKind::ALL {
            self.discard_separated(stems);
            return Err("the separation helper sent an unexpected set of stems".to_owned());
        }
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or_else(|| AppError::NoProject.to_string())?;
        let mut added = Vec::with_capacity(4);
        for SeparatedImport { imported, .. } in stems {
            let stem = match next.add_stem(
                imported.display_name.clone(),
                StemSource {
                    audio_file: Some(imported.audio_file.clone()),
                    content_hash: Some(imported.content_hash.clone()),
                },
            ) {
                Ok(stem) => stem,
                Err(error) => {
                    self.discard_separated(stems);
                    return Err(error.to_string());
                }
            };
            if let Err(error) = next.set_prepared(stem, prepared_stem(&imported.prepared)) {
                self.discard_separated(stems);
                return Err(error.to_string());
            }
            added.push(stem);
        }
        if let Err(error) = self.apply_project(next) {
            self.discard_separated(stems);
            return Err(error.to_string());
        }
        let mut events: Vec<Event> = added.iter().map(|stem| Event::StemAdded { stem: *stem }).collect();
        events.extend(self.project_changed());
        let mut events = self.commit_edit(before, events);
        for stem in added {
            events.extend(self.request_peaks(stem));
        }
        Ok(events)
    }

    /// Removes the files of a refused result (bare names, the project's `audio/`).
    ///
    /// A separation whose import fails leaves nothing behind, so a retry starts from the same
    /// project (spec S11). It is a no-op without an importer (a test handler).
    fn discard_separated(&self, stems: &[SeparatedImport]) {
        let Some(importer) = self.importer.as_ref() else { return };
        let Ok(audio_dir) = self.repository.audio_dir() else { return };
        for stem in stems {
            if let Some(name) = std::path::Path::new(&stem.imported.audio_file).file_name() {
                importer.discard(&name.to_string_lossy(), &audio_dir);
            }
        }
    }
}
```

`apply_separation` takes `&[SeparatedImport]` (the caller owns the vector and clones nothing): the
`finish` arm below passes `stems` by reference. The accessors are the ones `add_imported` uses —
`snapshot` (`mod.rs:255`), `apply_project` (`history.rs:95`), `commit_edit` (`mod.rs:264`),
`project_changed` (`effects.rs:35`), `request_peaks` (`peaks.rs:21`), `self.importer:
Option<Arc<dyn StemImporter>>` (`mod.rs:58`). `prepared_stem` (`import.rs:32`) becomes `pub(super)`.

`prepared_stem` and its type live in `session/import.rs`; do not hand-build a `PreparedStem`. A new
sibling module inherits **none** of `mod.rs`'s `use` statements, which is why the block above repeats
the few names this file needs.

`import.rs`'s `finish`, as a new arm **before** the final catch-all:

```rust
JobOutput::StemsSeparated { source, stems } => match self.apply_separation(*source, stems) {
    Ok(mut events) => {
        // `JobFinished` is this arm's job, as it is the `StemImported` arm's (`import.rs:344`):
        // the caller (`finish`) only maps the output to events.
        events.insert(0, Event::JobFinished(id));
        Ok(events)
    }
    Err(message) => Ok(vec![Event::JobFailed { id, label: label.to_owned(), message }]),
},
```

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-application`; expect PASS. `JobFinished` is
  inserted by the `finish` arm (not by `apply_separation`), which is why the
  `four_stems_are_one_undo_step` test — calling `apply_separation` directly — does not see it.

- [ ] **Step 5: Commit**

```bash
git add crates/application/src
git commit -m "feat(application): four separated stems, one undo step"
```
