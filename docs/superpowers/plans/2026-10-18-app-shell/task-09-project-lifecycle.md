# Task 9 — Project lifecycle: new, open, save, autosave, close, dirty flag

> Task 9 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 8 · **Can run in parallel with:** none (critical path) · **Shared files (append conflicts possible):** application hot spots (command.rs, event.rs, error.rs, lib.rs, fakes.rs, session/mod.rs)

The `ProjectRepository` port (what storage must offer, Tasks 17–18 implement it), its in-memory fake,
the six lifecycle commands and the dirty flag. Spec S6–S9 and failure table. Rules:

- **Dirty** means: a project folder is attached and the project differs from the last saved copy
  (`saved: Option<Project>`; `None` after a recovery means "never saved" and so dirty). Anonymous
  projects (`LoadGraph`, the CLI) have no folder and are never dirty, so every earlier test's events stay
  exactly as they were. `DirtyChanged(bool)` is appended to a command's events when the flag flips.
- New/Open/OpenRecovered on a dirty project, and Close without `discard_changes` on a dirty project,
  are refused with `AppError::UnsavedChanges`; the UI asks, then saves or discards.
- Saving first captures live plugin state (Task 8) so the file holds what is audible.
- A read-only project can be played and mixed in memory; `SaveProject` is refused (`ReadOnly`).
- `repository.open` takes the new project's lock first and releases the previous one only on success
  (so a failed open leaves the open project locked and untouched).

**Files:**
- Create: `crates/application/src/storage_ports.rs`, `crates/application/src/session/lifecycle.rs`
- Modify: `crates/application/src/{lib.rs,command.rs,event.rs,error.rs,fakes.rs}`,
  `crates/application/src/session/{mod.rs,history.rs}`

**Interfaces:**
- Consumes: Tasks 3, 6–8 (`Project`, `SessionHandler`, `apply_project`, `capture_states`, `History`).
- Produces (`infamous_application`):
  - `OpenMode::{ReadWrite, ReadOnly}`; `OpenedProject { pub project: Project, pub path: PathBuf, pub read_only: bool, pub autosave_newer: bool }`.
  - `StorageError` (`thiserror`, `Debug, Clone, PartialEq, Eq`): `Locked { path: PathBuf }`,
    `NotFound { path: PathBuf }`, `Exists { path: PathBuf }`, `Unreadable { path: PathBuf, reason: String }`,
    `NewerFormat { found: u32, supported: u32, written_by: Option<String> }`,
    `Escapes { name: String }`, `NoProject`, `Io { path: PathBuf, reason: String }`.
  - `trait ProjectRepository` — `create(&self, parent: &Path, project: &Project) -> Result<PathBuf, StorageError>`;
    `open(&self, path: &Path, mode: OpenMode, recover: bool) -> Result<OpenedProject, StorageError>`;
    `save(&self, project: &Project) -> Result<(), StorageError>` (atomic; also removes the autosave);
    `autosave(&self, project: &Project) -> Result<(), StorageError>`;
    `close(&self)`; `audio_dir(&self) -> Result<PathBuf, StorageError>`;
    `cache_dir(&self) -> Result<PathBuf, StorageError>` (the open project's `cache/`, created if missing);
    `resolve_audio(&self, relative: &str) -> Result<PathBuf, StorageError>` (containment-checked);
    `remove_audio(&self, relative: &str) -> Result<(), StorageError>`.
  - `Command::{NewProject { name: ProjectName, parent: PathBuf, sample_rate: SampleRate }, OpenProject { path: PathBuf, read_only: bool }, OpenRecovered { path: PathBuf }, SaveProject, CloseProject { discard_changes: bool }, Autosave}`.
  - `Event::{ProjectOpened { project: Box<Project>, path: PathBuf, read_only: bool }, RecoveryAvailable { path: PathBuf }, ProjectSaved { path: PathBuf }, Autosaved, ProjectClosed, DirtyChanged(bool)}`.
  - `AppError::{UnsavedChanges, ReadOnly, Storage(StorageError)}` (+ `From<StorageError>`).
  - `trait CacheLocation: Send + Sync { fn use_directory(&self, directory: Option<PathBuf>); }` — tells the source store which
    folder holds the decoded audio of the open project (`None` when none is open); `fakes::FakeCacheLocation` (`new()`, `current() -> Option<PathBuf>`, `history() -> Vec<Option<PathBuf>>`).
  - `SessionHandler::with_cache_location(self, Arc<dyn CacheLocation>) -> Self`: `install` points it at
    `repository.cache_dir()` **before** loading the graph, `detach`/close sets `None`.
  - `fakes::{FakeProjectRepository, RepositoryCall}`; `SessionHandler::with_repository(self, Box<dyn ProjectRepository>) -> Self`.

- [ ] **Step 1: Port types and the fake (compile-only scaffold with its own tests)**

Create `storage_ports.rs` with the types and trait above. `OpenedProject` and `StorageError` need
`Debug, Clone, PartialEq` (and `Eq` for the error). Document every item. Add `mod storage_ports;` and
`pub use storage_ports::{CacheLocation, OpenMode, OpenedProject, ProjectRepository, StorageError};`
to `lib.rs` (`CacheLocation` lives in the same module and is exported with them).

In `fakes.rs` add (the module is single-threaded: `Rc<RefCell<_>>`, like its neighbours):

```rust
/// What a [`FakeProjectRepository`] was asked to do.
#[derive(Debug, Clone, PartialEq)]
pub enum RepositoryCall {
    /// `create` under this parent.
    Create(PathBuf),
    /// `open`.
    Open {
        /// The folder that was opened.
        path: PathBuf,
        /// How it was opened.
        mode: OpenMode,
        /// Whether the autosave copy was asked for.
        recover: bool,
    },
    /// `save`.
    Save,
    /// `autosave`.
    Autosave,
    /// `close`.
    Close,
    /// `remove_audio`.
    RemoveAudio(String),
}

/// `ProjectRepository` that remembers its calls; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakeProjectRepository {
    calls: Rc<RefCell<Vec<RepositoryCall>>>,
    saved: Rc<RefCell<Option<Project>>>,
    autosaved: Rc<RefCell<Option<Project>>>,
    to_open: Rc<RefCell<Option<OpenedProject>>>,
    failure: Rc<RefCell<Option<StorageError>>>,
}

impl FakeProjectRepository {
    /// A repository that accepts everything.
    pub fn new() -> Self {
        Self::default()
    }

    /// The next `open` returns this.
    pub fn will_open(&self, opened: OpenedProject) {
        *self.to_open.borrow_mut() = Some(opened);
    }

    /// Every later call fails with `error` until `clear_failure`.
    pub fn fail_with(&self, error: StorageError) {
        *self.failure.borrow_mut() = Some(error);
    }

    /// Stops failing.
    pub fn clear_failure(&self) {
        *self.failure.borrow_mut() = None;
    }

    /// Calls so far.
    pub fn calls(&self) -> Vec<RepositoryCall> {
        self.calls.borrow().clone()
    }

    /// The project of the last successful `save`.
    pub fn last_saved(&self) -> Option<Project> {
        self.saved.borrow().clone()
    }

    /// The project of the last successful `autosave`.
    pub fn last_autosaved(&self) -> Option<Project> {
        self.autosaved.borrow().clone()
    }

    fn record(&self, call: RepositoryCall) -> Result<(), StorageError> {
        self.calls.borrow_mut().push(call);
        match self.failure.borrow().clone() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl ProjectRepository for FakeProjectRepository {
    fn create(&self, parent: &Path, project: &Project) -> Result<PathBuf, StorageError> {
        self.record(RepositoryCall::Create(parent.to_path_buf()))?;
        Ok(parent.join(project.name().folder_name()))
    }

    fn open(
        &self,
        path: &Path,
        mode: OpenMode,
        recover: bool,
    ) -> Result<OpenedProject, StorageError> {
        self.record(RepositoryCall::Open {
            path: path.to_path_buf(),
            mode,
            recover,
        })?;
        self.to_open
            .borrow()
            .clone()
            .ok_or_else(|| StorageError::NotFound {
                path: path.to_path_buf(),
            })
    }

    fn save(&self, project: &Project) -> Result<(), StorageError> {
        self.record(RepositoryCall::Save)?;
        *self.saved.borrow_mut() = Some(project.clone());
        Ok(())
    }

    fn autosave(&self, project: &Project) -> Result<(), StorageError> {
        self.record(RepositoryCall::Autosave)?;
        *self.autosaved.borrow_mut() = Some(project.clone());
        Ok(())
    }

    fn close(&self) {
        self.calls.borrow_mut().push(RepositoryCall::Close);
    }

    fn audio_dir(&self) -> Result<PathBuf, StorageError> {
        Ok(PathBuf::from("/fake/project/audio"))
    }

    fn cache_dir(&self) -> Result<PathBuf, StorageError> {
        Ok(PathBuf::from("/fake/project/cache"))
    }

    fn resolve_audio(&self, relative: &str) -> Result<PathBuf, StorageError> {
        Ok(PathBuf::from("/fake/project").join(relative))
    }

    fn remove_audio(&self, relative: &str) -> Result<(), StorageError> {
        self.record(RepositoryCall::RemoveAudio(relative.to_owned()))
    }
```

```rust
/// `CacheLocation` that remembers every directory it was pointed at; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakeCacheLocation {
    history: Arc<Mutex<Vec<Option<PathBuf>>>>,
}

impl FakeCacheLocation {
    /// A location that was never pointed anywhere.
    pub fn new() -> Self {
        Self::default()
    }

    /// The directory it points at now.
    pub fn current(&self) -> Option<PathBuf> {
        locked(&self.history).last().cloned().flatten()
    }

    /// Every directory it was pointed at, oldest first.
    pub fn history(&self) -> Vec<Option<PathBuf>> {
        locked(&self.history).clone()
    }
}

impl CacheLocation for FakeCacheLocation {
    fn use_directory(&self, directory: Option<PathBuf>) {
        locked(&self.history).push(directory);
    }
```

Run `cargo build -p infamous-application --features fakes` — Expected: compiles.

- [ ] **Step 2: Write the failing session tests**

Append to the test module of `session/mod.rs` (add `use std::sync::Arc; use crate::fakes::{FakeCacheLocation, FakeProjectRepository, RepositoryCall};`
and `use crate::storage_ports::{OpenMode, OpenedProject, StorageError};`,
`use infamous_domain::{Project, ProjectName};`, `use std::path::PathBuf;`):

```rust
    fn session() -> (
        SessionHandler<FakeEngine>,
        FakeEngine,
        FakeProjectRepository,
    ) {
        let engine = FakeEngine::new();
        let repo = FakeProjectRepository::new();
        let h = SessionHandler::new(engine.clone()).with_repository(Box::new(repo.clone()));
        (h, engine, repo)
    }

    fn new_project(h: &mut SessionHandler<FakeEngine>) -> Vec<Event> {
        run(
            h,
            Command::NewProject {
                name: ProjectName::new("Song").unwrap(),
                parent: PathBuf::from("/music"),
                sample_rate: SampleRate(48_000),
            },
        )
        .unwrap()
    }

    fn opened(autosave_newer: bool, read_only: bool) -> OpenedProject {
        let mut p = Project::new(ProjectName::new("Old").unwrap(), SampleRate(44_100));
        p.add_stem("kick".into(), infamous_domain::StemSource::default())
            .unwrap();
        OpenedProject {
            project: p,
            path: PathBuf::from("/music/Old.infamous"),
            read_only,
            autosave_newer,
        }
    }

    #[test]
    fn a_new_project_is_created_on_disk_and_loaded_clean() {
        let (mut h, engine, repo) = session();
        let events = new_project(&mut h);
        assert!(
            matches!(&events[0], Event::ProjectOpened { path, read_only: false, .. } if path == &PathBuf::from("/music/Song.infamous"))
        );
        assert!(!events.iter().any(|e| matches!(e, Event::DirtyChanged(_))));
        assert_eq!(
            repo.calls(),
            vec![RepositoryCall::Create(PathBuf::from("/music"))]
        );
        assert!(
            matches!(engine.calls().last(), Some(EngineCall::Load(g)) if g.stems.is_empty() && g.sample_rate == SampleRate(48_000))
        );
    }

    #[test]
    fn the_cache_follows_the_open_project() {
        let engine = FakeEngine::new();
        let repo = FakeProjectRepository::new();
        let cache = FakeCacheLocation::new();
        let mut h = SessionHandler::new(engine)
            .with_repository(Box::new(repo.clone()))
            .with_cache_location(Arc::new(cache.clone()));
        new_project(&mut h);
        assert_eq!(cache.current(), Some(PathBuf::from("/fake/project/cache")));
        run(
            &mut h,
            Command::CloseProject {
                discard_changes: false,
            },
        )
        .unwrap();
        assert_eq!(cache.current(), None);
        assert_eq!(
            cache.history(),
            vec![Some(PathBuf::from("/fake/project/cache")), None]
        );
    }

    #[test]
    fn an_edit_makes_the_project_dirty_and_undoing_it_makes_it_clean_again() {
        let (mut h, _, _) = session();
        new_project(&mut h);
        let events = run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        assert!(events.contains(&Event::DirtyChanged(true)));
        let events = run(&mut h, Command::Undo).unwrap();
        assert!(events.contains(&Event::DirtyChanged(false)));
    }

    #[test]
    fn saving_writes_the_project_and_clears_dirty() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        let events = run(&mut h, Command::SaveProject).unwrap();
        assert_eq!(
            events[0],
            Event::ProjectSaved {
                path: PathBuf::from("/music/Song.infamous")
            }
        );
        assert!(events.contains(&Event::DirtyChanged(false)));
        assert!(!repo.last_saved().unwrap().master().safety_limiter);
        // saved again without changes: still clean, no flip
        let again = run(&mut h, Command::SaveProject).unwrap();
        assert!(!again.iter().any(|e| matches!(e, Event::DirtyChanged(_))));
    }

    #[test]
    fn saving_captures_the_live_plugin_state() {
        let engine = FakeEngine::new().with_effect_state(SlotId(1), b"live".to_vec());
        let repo = FakeProjectRepository::new();
        let mut h = SessionHandler::new(engine).with_repository(Box::new(repo.clone()));
        new_project(&mut h);
        run(
            &mut h,
            Command::AddEffect {
                target: ChainTarget::Master,
                kind: EffectKind("clap:x".into()),
                index: None,
            },
        )
        .unwrap();
        run(&mut h, Command::SaveProject).unwrap();
        let saved = repo.last_saved().unwrap();
        assert_eq!(
            saved.slot(SlotId(1)).unwrap().state,
            Some(EffectState::new(b"live".to_vec()))
        );
    }

    #[test]
    fn a_missing_plugin_slot_keeps_its_state_through_a_save() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(
            &mut h,
            Command::AddEffect {
                target: ChainTarget::Master,
                kind: EffectKind("clap:com.example.gone".into()),
                index: None,
            },
        )
        .unwrap();
        let mut p = h.project().unwrap().clone();
        p.set_slot_state(SlotId(1), Some(EffectState::new(vec![4, 5, 6])))
            .unwrap();
        h.project = Some(p);
        run(&mut h, Command::SaveProject).unwrap();
        assert_eq!(
            repo.last_saved().unwrap().slot(SlotId(1)).unwrap().state,
            Some(EffectState::new(vec![4, 5, 6]))
        );
    }

    #[test]
    fn a_failed_save_leaves_the_project_dirty() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        repo.fail_with(StorageError::Io {
            path: PathBuf::from("/music/Song.infamous"),
            reason: "disk full".into(),
        });
        assert!(matches!(
            run(&mut h, Command::SaveProject),
            Err(AppError::Storage(StorageError::Io { .. }))
        ));
        repo.clear_failure();
        // still dirty: a later save flips the flag
        assert!(
            run(&mut h, Command::SaveProject)
                .unwrap()
                .contains(&Event::DirtyChanged(false))
        );
    }

    #[test]
    fn closing_a_dirty_project_without_force_is_refused() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        assert_eq!(
            run(
                &mut h,
                Command::CloseProject {
                    discard_changes: false
                }
            ),
            Err(AppError::UnsavedChanges)
        );
        assert!(h.project().is_some());
        let events = run(
            &mut h,
            Command::CloseProject {
                discard_changes: true,
            },
        )
        .unwrap();
        assert!(events.contains(&Event::ProjectClosed));
        assert!(h.project().is_none());
        assert!(repo.calls().contains(&RepositoryCall::Close));
    }

    #[test]
    fn closing_a_clean_project_needs_no_confirmation() {
        let (mut h, _, _) = session();
        new_project(&mut h);
        assert!(
            run(
                &mut h,
                Command::CloseProject {
                    discard_changes: false
                }
            )
            .unwrap()
            .contains(&Event::ProjectClosed)
        );
    }

    #[test]
    fn closing_the_project_ends_the_gesture_and_forgets_the_history() {
        let (mut h, _, _) = session();
        new_project(&mut h);
        run(&mut h, Command::BeginGesture).unwrap();
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        run(
            &mut h,
            Command::CloseProject {
                discard_changes: true,
            },
        )
        .unwrap();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        // a one-step edit, not swallowed by the dead gesture
        assert!(
            run(&mut h, Command::Undo)
                .unwrap()
                .contains(&Event::HistoryChanged {
                    can_undo: false,
                    can_redo: true
                })
        );
    }

    #[test]
    fn new_and_open_are_refused_over_unsaved_changes() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        let before = repo.calls().len();
        assert_eq!(
            run(
                &mut h,
                Command::NewProject {
                    name: ProjectName::new("B").unwrap(),
                    parent: PathBuf::from("/m"),
                    sample_rate: SampleRate(48_000)
                }
            ),
            Err(AppError::UnsavedChanges)
        );
        assert_eq!(
            run(
                &mut h,
                Command::OpenProject {
                    path: PathBuf::from("/m/x.infamous"),
                    read_only: false
                }
            ),
            Err(AppError::UnsavedChanges)
        );
        // a graph would replace the open project, so it is refused as well
        assert_eq!(
            run(&mut h, Command::LoadGraph(spec())),
            Err(AppError::UnsavedChanges)
        );
        assert_eq!(repo.calls().len(), before);
    }

    #[test]
    fn opening_loads_the_project_and_offers_recovery_when_an_autosave_is_newer() {
        let (mut h, engine, repo) = session();
        repo.will_open(opened(true, false));
        let events = run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: false,
            },
        )
        .unwrap();
        assert!(matches!(
            &events[0],
            Event::ProjectOpened {
                read_only: false,
                ..
            }
        ));
        assert!(events.contains(&Event::RecoveryAvailable {
            path: PathBuf::from("/music/Old.infamous")
        }));
        assert_eq!(h.project().unwrap().stems().len(), 1);
        assert!(
            matches!(engine.calls().last(), Some(EngineCall::Load(g)) if g.sample_rate == SampleRate(44_100))
        );
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::DirtyChanged(true)))
        );
    }

    #[test]
    fn a_recovered_project_counts_as_unsaved() {
        let (mut h, _, repo) = session();
        repo.will_open(opened(false, false));
        let events = run(
            &mut h,
            Command::OpenRecovered {
                path: PathBuf::from("/music/Old.infamous"),
            },
        )
        .unwrap();
        assert!(events.contains(&Event::DirtyChanged(true)));
        assert!(repo.calls().contains(&RepositoryCall::Open {
            path: PathBuf::from("/music/Old.infamous"),
            mode: OpenMode::ReadWrite,
            recover: true
        }));
    }

    #[test]
    fn a_read_only_project_cannot_be_saved() {
        let (mut h, _, repo) = session();
        repo.will_open(opened(false, true));
        run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: true,
            },
        )
        .unwrap();
        assert_eq!(run(&mut h, Command::SaveProject), Err(AppError::ReadOnly));
    }

    #[test]
    fn a_failed_open_changes_nothing() {
        let (mut h, engine, repo) = session();
        new_project(&mut h);
        repo.fail_with(StorageError::Locked {
            path: PathBuf::from("/music/Old.infamous"),
        });
        let err = run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: false,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Storage(StorageError::Locked { .. })
        ));
        assert_eq!(h.project().unwrap().name().as_str(), "Song");
        // the storage refused before it opened anything: the open project is untouched
        assert!(!repo.calls().contains(&RepositoryCall::Close));
        // the engine refuses the new graph: the storage had already opened the new project,
        // so it is closed again and nothing is left half-attached
        repo.clear_failure();
        repo.will_open(opened(false, false));
        engine.fail_with("device lost");
        let err = run(
            &mut h,
            Command::OpenProject {
                path: PathBuf::from("/music/Old.infamous"),
                read_only: false,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Port {
                port: "AudioEngine",
                ..
            }
        ));
        assert!(repo.calls().contains(&RepositoryCall::Close));
        assert!(h.project().is_none());
    }

    #[test]
    fn autosave_writes_only_a_dirty_project() {
        let (mut h, _, repo) = session();
        new_project(&mut h);
        assert!(run(&mut h, Command::Autosave).unwrap().is_empty());
        assert!(repo.last_autosaved().is_none());
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        assert_eq!(
            run(&mut h, Command::Autosave).unwrap(),
            vec![Event::Autosaved]
        );
        assert!(repo.last_autosaved().is_some());
    }

    #[test]
    fn an_anonymous_project_is_never_dirty() {
        let (mut h, _, _) = session();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        assert!(!events.iter().any(|e| matches!(e, Event::DirtyChanged(_))));
        assert_eq!(run(&mut h, Command::SaveProject), Err(AppError::NoProject));
    }
```

(imports needed in the test module: `SampleRate` is already imported via `infamous_units`.)

- [ ] **Step 3: Run to verify they fail**

Run: `cargo test -p infamous-application session:: --features fakes` — Expected: FAIL to compile
(`NewProject` unknown).

- [ ] **Step 4: Commands, events, errors**

Add the commands and events from the Interfaces block (documented). `kind()` names are the variant
names. `target()` stays `_ => Session`. In `error.rs` add

```rust
    /// The project has unsaved changes; save them or discard them first.
    #[error("the project has unsaved changes")]
    UnsavedChanges,
    /// The project was opened read-only.
    #[error("the project is open read-only")]
    ReadOnly,
    /// Project storage failed.
    #[error("{0}")]
    Storage(#[from] StorageError),
```

- [ ] **Step 5: Implement the lifecycle**

In `session/mod.rs`: field `cache: Option<Arc<dyn CacheLocation>>` (builder `with_cache_location`), fields `repository: Box<dyn ProjectRepository>` (default `Box::new(NoRepository)`,
a private unit struct whose methods all return `StorageError::Io { path: PathBuf::new(), reason: "no
project storage is configured".into() }` and whose `close` does nothing), `path: Option<PathBuf>`,
`saved: Option<Project>`, `read_only: bool`, `last_dirty: bool`; the builder
`pub fn with_repository(mut self, repository: Box<dyn ProjectRepository>) -> Self`; rename the current
`handle` body to `fn dispatch(&mut self, command: &Command) -> Result<Vec<Event>, AppError>` and make
`handle`:

```rust
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        let mut events = self.dispatch(command)?;
        let dirty = self.is_dirty();
        if dirty != self.last_dirty {
            self.last_dirty = dirty;
            events.push(Event::DirtyChanged(dirty));
        }
        Ok(events)
    }
```

with

```rust
    /// A folder is attached and the project differs from the last saved copy.
    pub fn is_dirty(&self) -> bool {
        self.path.is_some() && self.saved.as_ref() != self.project.as_ref()
    }
```

Add the dispatch arm for the six commands calling `self.handle_lifecycle(command)`.
`LoadGraph` (in `mix.rs`) also resets `path = None; saved = None; read_only = false;` (it replaces any
attached project; refuse with `UnsavedChanges` when `is_dirty()`) and releases the folder it
replaces (`release_folder`: the repository is closed and the cache points at `None`).
`install` asks the repository for the cache directory *before* it loads the graph, and every
failure after the repository has opened the project closes it again and detaches the session
(`detach`), so nothing is ever left half-attached.

`session/lifecycle.rs`:

```rust
//! New, open, save, autosave and close.

use std::path::{Path, PathBuf};

use infamous_domain::{Project, ProjectName};
use infamous_units::SampleRate;

use super::{SessionHandler, port};
use crate::command::Command;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::storage_ports::OpenMode;

impl<E: AudioEngine> SessionHandler<E> {
    /// The commands that open, write and close a project.
    pub(super) fn handle_lifecycle(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::NewProject {
                name,
                parent,
                sample_rate,
            } => self.new_project(name, parent, *sample_rate),
            Command::OpenProject { path, read_only } => self.open_project(path, *read_only, false),
            Command::OpenRecovered { path } => self.open_project(path, false, true),
            Command::SaveProject => self.save_project(),
            Command::CloseProject { discard_changes } => self.close_project(*discard_changes),
            Command::Autosave => self.autosave(),
            other => Err(AppError::Port {
                port: "SessionHandler",
                message: format!("not a lifecycle command: {}", other.kind()),
            }),
        }
    }

    /// Refuses the command when the open project has unsaved changes.
    fn refuse_unsaved(&self) -> Result<(), AppError> {
        if self.is_dirty() {
            Err(AppError::UnsavedChanges)
        } else {
            Ok(())
        }
    }

    /// Creates a project folder and opens the new project.
    fn new_project(
        &mut self,
        name: &ProjectName,
        parent: &Path,
        rate: SampleRate,
    ) -> Result<Vec<Event>, AppError> {
        self.refuse_unsaved()?;
        let project = Project::new(name.clone(), rate);
        let path = self.repository.create(parent, &project)?;
        let saved = Some(project.clone());
        self.install(project, path, saved, false)
    }

    /// Opens a project folder; `recover` opens its autosave copy instead.
    fn open_project(
        &mut self,
        path: &Path,
        read_only: bool,
        recover: bool,
    ) -> Result<Vec<Event>, AppError> {
        self.refuse_unsaved()?;
        let mode = if read_only {
            OpenMode::ReadOnly
        } else {
            OpenMode::ReadWrite
        };
        let opened = self.repository.open(path, mode, recover)?;
        // A recovered project was never written: it counts as unsaved.
        let saved = if recover {
            None
        } else {
            Some(opened.project.clone())
        };
        let offer_recovery = opened.autosave_newer && !recover;
        let location = opened.path.clone();
        let mut events = self.install(opened.project, opened.path, saved, opened.read_only)?;
        if offer_recovery {
            events.push(Event::RecoveryAvailable { path: location });
        }
        Ok(events)
    }

    /// Makes `project` the open project: the engine first, then the session's own state.
    ///
    /// The storage is already attached to the new project when this runs, so every failure
    /// below lets go of it again and detaches the session: nothing is left half-attached.
    fn install(
        &mut self,
        project: Project,
        path: PathBuf,
        saved: Option<Project>,
        read_only: bool,
    ) -> Result<Vec<Event>, AppError> {
        let cache = match self.repository.cache_dir() {
            Ok(directory) => Some(directory),
            Err(error) => {
                // The storage already opened the new project; leave nothing half-attached.
                self.detach();
                return Err(error.into());
            }
        };
        self.point_cache(cache);
        if let Err(error) = self.engine.load(&project.graph()) {
            // The storage already switched to the new project; leave nothing half-attached.
            self.detach();
            return Err(port(error));
        }
        // The loop region is transport state, not part of the graph: the engine keeps the one
        // it has, so it is only set when the new project wants a different one.
        let previous = self.project.as_ref().and_then(|p| p.loop_region());
        let wanted = project.loop_region();
        if previous != wanted
            && let Err(error) = self.engine.set_loop(wanted)
        {
            tracing::warn!(%error, "the engine did not accept the stored loop region");
        }
        self.history.clear();
        self.project = Some(project.clone());
        self.path = Some(path.clone());
        self.saved = saved;
        self.read_only = read_only;
        Ok(vec![Event::ProjectOpened {
            project: Box::new(project),
            path,
            read_only,
        }])
    }

    /// Points the source store at `directory`; `None` when no project is open.
    fn point_cache(&self, directory: Option<PathBuf>) {
        if let Some(cache) = &self.cache {
            cache.use_directory(directory);
        }
    }

    /// Lets go of everything: the storage's hold on the folder, the cache and the project.
    fn detach(&mut self) {
        self.repository.close();
        self.point_cache(None);
        self.project = None;
        self.path = None;
        self.saved = None;
        self.read_only = false;
        self.history.clear();
    }

    /// Releases the open folder, if there is one; the project that replaces it has no folder.
    pub(super) fn release_folder(&mut self) {
        if self.path.is_some() {
            self.repository.close();
            self.point_cache(None);
        }
        self.path = None;
        self.saved = None;
        self.read_only = false;
    }

    /// Writes the open project to its folder.
    fn save_project(&mut self) -> Result<Vec<Event>, AppError> {
        let mut project = self.project.clone().ok_or(AppError::NoProject)?;
        let path = self.path.clone().ok_or(AppError::NoProject)?;
        if self.read_only {
            return Err(AppError::ReadOnly);
        }
        // The live state of the plugins is captured first: the file holds what is audible.
        self.capture_states(&mut project);
        self.repository.save(&project)?;
        self.saved = Some(project.clone());
        self.project = Some(project);
        Ok(vec![Event::ProjectSaved { path }])
    }

    /// Writes the autosave copy of the open project; a clean project is not written.
    fn autosave(&mut self) -> Result<Vec<Event>, AppError> {
        if !self.is_dirty() || self.read_only {
            return Ok(Vec::new());
        }
        let mut project = self.project.clone().ok_or(AppError::NoProject)?;
        self.capture_states(&mut project);
        self.repository.autosave(&project)?;
        Ok(vec![Event::Autosaved])
    }

    /// Closes the open project; unsaved changes are only thrown away when asked for.
    fn close_project(&mut self, discard_changes: bool) -> Result<Vec<Event>, AppError> {
        if !discard_changes {
            self.refuse_unsaved()?;
        }
        if self.project.is_none() {
            return Ok(Vec::new());
        }
        if let Err(error) = self.engine.pause() {
            tracing::warn!(%error, "could not pause the engine while closing the project");
        }
        self.detach();
        Ok(vec![Event::ProjectClosed])
    }
}
```

`save_project`: because `capture_states` replaces the project's slot states, `self.project` (now
equal to `saved`) is also what undo compares against later — correct.

In `session/history.rs` nothing changes; `mix.rs::load_graph` additions as above.

- [ ] **Step 6: Run to verify they pass**

Run: `cargo test -p infamous-application --features fakes` — Expected: all pass (including every
earlier task's tests).

- [ ] **Step 7: Gate and commit**

```bash
mise run rs-check
git add -A crates docs
git commit -m "feat(application): project lifecycle with dirty tracking, autosave and recovery"
```

## Deviations from the plan (Task 9, 2026-10-20)

The code was written as the plan describes; the plan was corrected where the plan and the code
(or the plan and itself) disagreed. Nothing of the plan's behaviour was dropped.

1. **`CacheLocation` is exported too.** The Interfaces block lists `trait CacheLocation` as a
   product of the crate, but Step 1's `pub use` line left it out. It lives in `storage_ports.rs`
   next to the repository, and `lib.rs` now re-exports
   `{CacheLocation, OpenMode, OpenedProject, ProjectRepository, StorageError}`.
2. **The loop region is only set when it changes.** The plan's `install` called
   `engine.set_loop(project.loop_region())` after every load, which makes the engine's last call
   a `SetLoop` and contradicts the plan's own test (it asserts the engine's last call is the
   `Load` of the new graph). The real engine refuses `set_loop` before a graph is loaded and
   keeps the loop region across a load, so the call has to come after the load — but it is only
   needed when the new project wants a different loop region than the one the engine has. The
   code uses the same rule as `session/history.rs::apply_project` (compare with the loop region
   of the project being replaced), and the plan's test passes unchanged.
3. **`install` leaves nothing half-attached.** The plan's `self.point_cache(Some(self.repository
   .cache_dir()?))` used `?` *after* the repository had opened the new project: a failing
   `cache_dir` would have left the repository holding the new project while the session kept the
   old one. The code asks for the cache directory first and, on any failure (the directory, the
   engine's load), closes the repository again and detaches the session (`detach`):
   the storage lets go of the folder and the session keeps no project, no folder and no
   history. The plan's own `install` already did this for the engine failure; the code does it
   for the cache directory as well.
4. **`LoadGraph` releases the folder it replaces.** `mix.rs::load_graph` resets `path`, `saved`
   and `read_only` (as the plan says) and also closes the repository and points the cache at
   `None` when a folder was open: a graph has no folder, so the folder must not stay attached.
   `LoadGraph` refuses with `UnsavedChanges` when the open project is dirty; the plan's test
   `new_and_open_are_refused_over_unsaved_changes` covers that refusal as well.
5. **`Event::DirtyChanged` is appended by the wrapper, not by the commands.** The plan's
   `handle` computes `is_dirty()` after `dispatch` and only then flips the flag, so a command
   that failed leaves the flag as it was — a failed command reports no `DirtyChanged` at all.
   An anonymous project (a graph, the CLI) has no folder and is therefore never dirty, so the
   events of the earlier tasks are unchanged.
6. **The step-2 test block also covers the install failure.** The plan's test
   `a_failed_open_changes_nothing` only covers a storage that refuses the open. The test now
   also covers the storage that opened the project and an engine that then refuses the graph:
   the repository is closed again and the session keeps nothing.

