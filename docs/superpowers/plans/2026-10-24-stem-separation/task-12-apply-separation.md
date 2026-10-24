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
- Modify: `crates/application/src/session/mod.rs` (`mod separation;` — without it the new file is never
  compiled — and the tests)
- Modify: `crates/application/src/session/import.rs` (the `finish` arm; `prepared_stem` becomes
  `pub(super)`)
- Modify: `crates/application/src/lib.rs` (`pub use job_ports::{…, SeparatedImport}`)

**Interfaces:**
- `struct SeparatedImport { pub kind: StemKind, pub imported: ImportedStem }` — `Debug`, `Clone`, `PartialEq`
- `JobOutput::StemsSeparated { source: StemId, stems: Vec<SeparatedImport> }`
- `pub(super) fn apply_separation(&mut self, source: StemId, stems: &[SeparatedImport]) -> Result<Vec<Event>, String>`

- [ ] **Step 1: Write the failing tests**

They go in `session/mod.rs`'s existing `mod tests` (the module that already owns `with_jobs`,
`new_project`, `import`, `finish_next`, `run` — read them at `mod.rs:1564` and `:2032`). A separate
test module in `separation.rs` would have to rebuild all of that, and the plan wants the fixtures read
once. `apply_separation` is `pub(super)`, so the child module sees it.

Note `Project::stems()` returns a **slice** (`project.rs:389`): `stems().len()`, `stems()[0]`,
`stems().iter()` — never `.count()`/`.next()`.

```rust
use crate::job_ports::{ImportedStem, SeparatedImport};
use crate::separation_ports::StemKind;
use infamous_domain::{MAX_STEMS, Project, StemSource};

/// One separation result: four imports named `<prefix> - <kind>.wav`, in kind order.
fn separated(prefix: &str) -> Vec<SeparatedImport> {
    StemKind::ALL
        .into_iter()
        .map(|kind| {
            let name = format!("{prefix} - {}", kind.as_str());
            SeparatedImport {
                kind,
                imported: ImportedStem {
                    audio_file: format!("audio/{name}.wav"),
                    content_hash: format!("hash-{name}"),
                    display_name: name.clone(),
                    prepared: FakeStemImporter::prepared(&name),
                },
            }
        })
        .collect()
}
```

```rust
/// A handler with one imported stem — the source — and the fake importer in hand.
fn with_source() -> (SessionHandler<FakeEngine>, FakeJobRunner, FakeStemImporter, StemId) {
    let (mut h, _, _, runner, importer) = with_jobs();
    new_project(&mut h);
    import(&mut h, &["mix"]);
    finish_next(&mut h, &runner);
    let source = h.project().unwrap().stems()[0].id;
    (h, runner, importer, source)
}

#[test]
fn four_stems_are_one_undo_step() {
    let (mut h, _, importer, source) = with_source();
    let events = h.apply_separation(source, &separated("mix")).unwrap();

    assert_eq!(events.iter().filter(|e| matches!(e, Event::StemAdded { .. })).count(), 4);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::ProjectChanged(_))).count(), 1);
    // One recorded step is one HistoryChanged.
    assert_eq!(events.iter().filter(|e| matches!(e, Event::HistoryChanged { .. })).count(), 1);
    assert!(events.iter().any(|e| matches!(e, Event::HistoryChanged { can_undo: true, .. })));

    let project = h.project().unwrap();
    assert_eq!(project.stems().len(), 5);
    let names: Vec<&str> = project.stems().iter().skip(1).map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["mix - drums", "mix - bass", "mix - vocals", "mix - other"]);
    assert!(importer.discarded().is_empty(), "a clean result discards nothing");
}

#[test]
fn a_duplicated_kind_is_refused_and_all_four_are_discarded() {
    let (mut h, _, importer, source) = with_source();
    let mut four = separated("mix");
    four[3].kind = four[0].kind;

    let err = h.apply_separation(source, &four).unwrap_err();
    assert!(!err.is_empty());
    assert_eq!(h.project().unwrap().stems().len(), 1);
    assert_eq!(importer.discarded().len(), 4);
}

#[test]
fn a_full_project_refuses_the_fourth_and_discards_what_it_took() {
    // 64 stems: two more fit, the third add is refused, so this is the partial-add rollback.
    let mut project = Project::new(ProjectName::new("Song").unwrap(), SampleRate(48_000));
    for number in 0..MAX_STEMS - 2 {
        project
            .add_stem(format!("stem{number}"), StemSource { audio_file: None, content_hash: None })
            .unwrap();
    }
    let source = project.stems()[0].id;
    let (mut h, _, repo, _, importer) = with_jobs();
    repo.will_open(OpenedProject {
        project,
        path: PathBuf::from("/music/Song.infamous"),
        read_only: false,
        autosave_newer: false,
    });
    run(&mut h, Command::OpenProject { path: PathBuf::from("/music/Song.infamous"), read_only: false })
        .unwrap();

    let err = h.apply_separation(source, &separated("mix")).unwrap_err();
    assert!(!err.is_empty());
    assert_eq!(h.project().unwrap().stems().len(), MAX_STEMS - 2);
    assert_eq!(importer.discarded().len(), 4);
}

#[test]
fn a_separation_without_a_project_discards_everything() {
    let (mut h, _, _, _, importer) = with_jobs();
    let err = h.apply_separation(StemId(1), &separated("mix")).unwrap_err();
    assert!(!err.is_empty());
    assert_eq!(importer.discarded().len(), 4);
}

#[test]
fn the_source_stem_is_untouched() {
    let (mut h, _, _, source) = with_source();
    let before = h.project().unwrap().stems()[0].clone();
    h.apply_separation(source, &separated("mix")).unwrap();
    assert_eq!(h.project().unwrap().stems()[0], before);
}
```

`with_jobs` returns the repository as its third element. The full-project test needs
`FakeProjectRepository::will_open`, `OpenedProject`, `Command::OpenProject` and `run` (all already
imported or defined in that module's tests). `MAX_STEMS` is `infamous_domain::MAX_STEMS` (64).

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
/// Four separated stems, all imported (the order is the helper's; Task 11 sorts it by kind).
StemsSeparated { source: StemId, stems: Vec<SeparatedImport> },
```

`session/separation.rs`:

```rust
//! Stem separation: applying the result (this task) and the job that produces it (Task 13).

use infamous_domain::{StemId, StemSource};

use super::import::prepared_stem;   // `pub(super)` from this task
use super::SessionHandler;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::job_ports::SeparatedImport;
use crate::separation_ports::StemKind;

impl<E: AudioEngine> SessionHandler<E> {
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
        // No project is a refusal like any other: the files the job brought go too.
        let Some(mut next) = self.project.clone() else {
            self.discard_separated(stems);
            return Err(AppError::NoProject.to_string());
        };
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
