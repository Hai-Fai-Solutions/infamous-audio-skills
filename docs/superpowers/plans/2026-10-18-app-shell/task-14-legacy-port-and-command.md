# Task 14 — Legacy project import: port, report and command

> Task 14 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 11 · **Can run in parallel with:** 15 · **Shared files (append conflicts possible):** application hot spots (command.rs, event.rs, error.rs, lib.rs, fakes.rs, session/mod.rs)

Spec S16. A `LegacyScanner` (adapter, Task 22) looks at an old Python project folder and returns a
`LegacyPlan`: the project name, the audio files to carry over and an `ImportReport` saying what was
carried and what was left behind and why. The scanner **never copies and never modifies** anything.
The session then does what a user would do by hand: create a new project, import those files through
the normal import jobs (so copying happens in the background, with progress and cancel), and show the
report. The old project stays untouched.

**Files:**
- Create: `crates/application/src/legacy_ports.rs`, `crates/application/src/session/legacy.rs`
- Modify: `crates/application/src/{lib.rs,command.rs,event.rs,fakes.rs}`,
  `crates/application/src/session/{mod.rs,lifecycle.rs}`

**Interfaces:**
- Consumes: Tasks 9 and 11 (`new_project` internals, `ImportStems`), `ProjectName`, `PortError`.
- Produces (`infamous_application`):
  - `SkippedItem { pub item: String, pub reason: String }`;
    `ImportReport { pub carried: Vec<String>, pub skipped: Vec<SkippedItem> }`;
    `LegacyPlan { pub name: ProjectName, pub audio_files: Vec<PathBuf>, pub report: ImportReport }`
    (all `Debug, Clone, PartialEq`).
  - `trait LegacyScanner { fn scan(&self, source: &Path) -> Result<LegacyPlan, PortError>; }`.
  - `Command::ImportLegacyProject { source: PathBuf, parent: PathBuf, sample_rate: SampleRate }`.
  - `Event::LegacyReport { source: PathBuf, report: ImportReport }` (follows `ProjectOpened` and the
    `JobStarted` events).
  - `SessionHandler::with_legacy(self, Box<dyn LegacyScanner>) -> Self`.
  - `fakes::FakeLegacyScanner` (`new(plan: LegacyPlan)`, `fail_with(&str)`, `scanned() -> Vec<PathBuf>`).

- [x] **Step 1: Write the failing tests**

Append to the session tests (helpers `with_jobs`, `new_project`, `run`, `finish_next` from earlier
tasks; `use crate::fakes::FakeLegacyScanner; use crate::legacy_ports::{ImportReport, LegacyPlan, SkippedItem};`):

```rust
    /// The plan of a legacy project that holds `files`.
    fn plan(files: &[&str]) -> LegacyPlan {
        LegacyPlan {
            name: ProjectName::new("Old Song").unwrap(),
            audio_files: files
                .iter()
                .map(|f| PathBuf::from(format!("/old/Old Song/{f}")))
                .collect(),
            report: ImportReport {
                carried: files.iter().map(|f| (*f).to_owned()).collect(),
                skipped: vec![SkippedItem {
                    item: "beats.json".into(),
                    reason: "tempo data waits for the tempo sub-project".into(),
                }],
            },
        }
    }

    /// A handler that can import a legacy project.
    fn legacy_session(
        plan: LegacyPlan,
    ) -> (
        SessionHandler<FakeEngine>,
        FakeProjectRepository,
        FakeJobRunner,
        FakeLegacyScanner,
    ) {
        let repo = FakeProjectRepository::new();
        let runner = FakeJobRunner::new();
        let scanner = FakeLegacyScanner::new(plan);
        let h = SessionHandler::new(FakeEngine::new())
            .with_repository(Box::new(repo.clone()))
            .with_jobs(Rc::new(runner.clone()), Arc::new(FakeStemImporter::new()))
            .with_legacy(Box::new(scanner.clone()));
        (h, repo, runner, scanner)
    }

    /// The command that imports the old project in `/old/Old Song`.
    fn legacy_command() -> Command {
        Command::ImportLegacyProject {
            source: PathBuf::from("/old/Old Song"),
            parent: PathBuf::from("/music"),
            sample_rate: SampleRate(48_000),
        }
    }

    #[test]
    fn a_legacy_import_creates_a_project_queues_the_audio_and_reports() {
        let (mut h, repo, runner, scanner) = legacy_session(plan(&["kick.wav", "snare.wav"]));
        let events = run(&mut h, legacy_command()).unwrap();
        assert!(matches!(&events[0], Event::ProjectOpened { path, .. } if path == &PathBuf::from("/music/Old Song.infamous")));
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, Event::JobStarted { .. }))
                .count(),
            2
        );
        assert!(matches!(events.last(), Some(Event::LegacyReport { report, .. }) if report.skipped.len() == 1));
        assert_eq!(scanner.scanned(), vec![PathBuf::from("/old/Old Song")]);
        assert_eq!(
            repo.calls(),
            vec![RepositoryCall::Create(PathBuf::from("/music"))]
        );
        assert_eq!(h.project().unwrap().name().as_str(), "Old Song");
        // the audio arrives as ordinary undoable imports
        finish_next(&mut h, &runner);
        finish_next(&mut h, &runner);
        assert_eq!(h.project().unwrap().stems().len(), 2);
    }

    #[test]
    fn a_project_without_audio_still_opens_and_reports() {
        let (mut h, _, runner, _) = legacy_session(plan(&[]));
        let events = run(&mut h, legacy_command()).unwrap();
        assert!(runner.pending_labels().is_empty());
        assert!(matches!(events.last(), Some(Event::LegacyReport { .. })));
    }

    #[test]
    fn a_scan_failure_changes_nothing() {
        let (mut h, repo, _, scanner) = legacy_session(plan(&["a.wav"]));
        scanner.fail_with("not an infamous-audio project");
        assert_eq!(
            run(&mut h, legacy_command()),
            Err(AppError::Port {
                port: "LegacyScanner",
                message: "not an infamous-audio project".into()
            })
        );
        assert!(repo.calls().is_empty());
        assert!(h.project().is_none());
    }

    #[test]
    fn a_legacy_import_over_unsaved_changes_is_refused_before_scanning() {
        let (mut h, _, _, scanner) = legacy_session(plan(&["a.wav"]));
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        assert_eq!(run(&mut h, legacy_command()), Err(AppError::UnsavedChanges));
        assert!(scanner.scanned().is_empty());
    }

    #[test]
    fn an_existing_destination_is_an_error() {
        let (mut h, repo, _, _) = legacy_session(plan(&["a.wav"]));
        repo.fail_with(StorageError::Exists {
            path: PathBuf::from("/music/Old Song.infamous"),
        });
        assert!(matches!(
            run(&mut h, legacy_command()),
            Err(AppError::Storage(StorageError::Exists { .. }))
        ));
        assert!(h.project().is_none());
    }
```

- [x] **Step 2: Run to verify they fail** — `cargo test -p infamous-application --features fakes legacy` (FAIL: compile).

- [x] **Step 3: Port, command, event, fake**

`legacy_ports.rs` with the types above (documented; `mod legacy_ports;` + `pub use` in `lib.rs`).
`Command::ImportLegacyProject` (kind `"ImportLegacyProject"`, target `Session`), `Event::LegacyReport`.
Fake:

```rust
/// `LegacyScanner` returning a canned plan; clones share state.
#[derive(Clone)]
pub struct FakeLegacyScanner {
    plan: LegacyPlan,
    failing: Rc<RefCell<Option<String>>>,
    scanned: Rc<RefCell<Vec<PathBuf>>>,
}

impl FakeLegacyScanner {
    /// A scanner that returns `plan` for any folder.
    pub fn new(plan: LegacyPlan) -> Self {
        Self {
            plan,
            failing: Rc::default(),
            scanned: Rc::default(),
        }
    }

    /// Later scans fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *self.failing.borrow_mut() = Some(message.to_owned());
    }

    /// Folders scanned so far.
    pub fn scanned(&self) -> Vec<PathBuf> {
        self.scanned.borrow().clone()
    }
}

impl LegacyScanner for FakeLegacyScanner {
    fn scan(&self, source: &Path) -> Result<LegacyPlan, PortError> {
        if let Some(message) = self.failing.borrow().clone() {
            return Err(PortError(message));
        }
        self.scanned.borrow_mut().push(source.to_path_buf());
        Ok(self.plan.clone())
    }
}
```

- [x] **Step 4: Implement `session/legacy.rs`**

Field `legacy: Option<Box<dyn LegacyScanner>>`, builder `with_legacy`, `mod legacy;`, dispatch arm
`Command::ImportLegacyProject { .. } => self.import_legacy(command)`. In `lifecycle.rs` split
`new_project` so the part after validation is reusable: `pub(super) fn create_and_install(&mut self, name: &ProjectName, parent: &Path, rate: SampleRate) -> Result<Vec<Event>, AppError>`
(the existing body minus `refuse_unsaved`), and `new_project` calls `refuse_unsaved()` then it.

```rust
//! One-way import of an old Python project (spec S16).
//!
//! The scanner only looks at the old project. The session then does what a user would do
//! by hand: it creates a new project and imports the audio files through the normal import
//! jobs, so the copying happens in the background, with progress and cancel. The old
//! project is never written to.

use std::path::{Path, PathBuf};

use infamous_units::SampleRate;

use super::SessionHandler;
use crate::command::Command;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;

impl<E: AudioEngine> SessionHandler<E> {
    /// The command that imports an old project.
    pub(super) fn import_legacy(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        let Command::ImportLegacyProject {
            source,
            parent,
            sample_rate,
        } = command
        else {
            return Err(AppError::Port {
                port: "SessionHandler",
                message: format!("not a legacy command: {}", command.kind()),
            });
        };
        self.legacy_import(source, parent, *sample_rate)
    }

    /// Creates the new project from the plan and imports the audio through the normal
    /// import jobs.
    ///
    /// The old project is only read: the scanner's plan names the files, and the import
    /// jobs copy them into the new project folder.
    fn legacy_import(
        &mut self,
        source: &Path,
        parent: &Path,
        rate: SampleRate,
    ) -> Result<Vec<Event>, AppError> {
        // The unsaved changes are refused before the old project is even looked at.
        if self.is_dirty() {
            return Err(AppError::UnsavedChanges);
        }
        let scanner = self.legacy.as_ref().ok_or_else(|| AppError::Port {
            port: "LegacyScanner",
            message: "no legacy importer is configured".into(),
        })?;
        let plan = scanner.scan(source).map_err(|error| AppError::Port {
            port: "LegacyScanner",
            message: error.0,
        })?;
        // The new project is created the way a user would create it: the name comes from
        // the old project, and it is a valid name (the scanner refused the folder
        // otherwise).
        let mut events = self.create_and_install(&plan.name, parent, rate)?;
        if !plan.audio_files.is_empty() {
            // The audio is carried over by the ordinary import jobs: the copying happens
            // in the background, with progress and cancel.
            let files: Vec<PathBuf> = plan.audio_files.clone();
            events.extend(self.handle_import(&Command::ImportStems(files))?);
        }
        events.push(Event::LegacyReport {
            source: source.to_path_buf(),
            report: plan.report,
        });
        Ok(events)
    }
}
```

- [x] **Step 5: Run to verify they pass** — `cargo test -p infamous-application --features fakes`.
  **143 passed** (138 before + the 5 tests above).

- [x] **Step 6: Gate and commit**

```bash
mise run rs-check
git add -A crates
git commit -m "feat(application): legacy project import through the normal import jobs"
```

## Deviations from the plan (2026-10-20, Task 14)

1. **The plan's snippets were not rustfmt-clean** (long `assert!` lines, a one-line `Self { … }`).
   The snippets above are the formatted ones; `cargo fmt --all` produced them.
2. **`ImportReport`, `LegacyPlan` and `SkippedItem` also derive `Eq`.** Every field is `Eq`
   anyway, and Task 22 puts the `ImportReport` in a `BTreeMap` key position only for lookups, so
   `Eq` is a convenience, not a requirement.
3. **`Command::target()` needs no new arm.** Every command that is not a diagnostics, plugin or
   settings command is already routed to `CommandTarget::Session` by the catch-all, so
   `ImportLegacyProject` reaches the session without a change there.
4. **`import_stems` is private to `session/import.rs`**, so the legacy import goes through the
   sibling entry point `handle_import(&Command::ImportStems(files))` (as the plan wrote it).
5. **`LegacyScanner` has no `Send`/`Sync` bound.** The session lives on the main thread
   (spec S5), so `Box<dyn LegacyScanner>` and the `Rc<RefCell<…>>` fake are enough.
6. **The name of the new project cannot be an invalid `ProjectName`.** `LegacyPlan::name` is a
   `ProjectName`, and `ProjectName::new` is the only way to build one, so an old folder whose
   name is not a valid project name never reaches the session and the session cannot panic on
   it: Task 22's scanner sanitises it (`my.song.v2` → `my_song_v2`) or refuses the folder.
7. **`create_and_install` is `pub(super)`** — it lives in `session/lifecycle.rs`, so `pub(super)`
   means "visible in `session` and its children", which is what `session/legacy.rs` needs.
8. **The old project is never written to.** The session only reads the plan and hands the file
   names to the ordinary import jobs, which copy them into the *new* project folder.
