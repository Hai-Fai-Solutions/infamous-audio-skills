# Task 10 — Settings port, `SettingsHandler` and the recent-projects command

> Task 10 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 5, Task 6 · **Can run in parallel with:** 17 · **Shared files (append conflicts possible):** application hot spots (command.rs, event.rs, error.rs, lib.rs, fakes.rs, session/mod.rs), router.rs, apps/cli/src/main.rs

Settings are changed only through commands (spec S4, S10). A separate small handler owns the current
`AppSettings`; the router gets a fourth arm. The handler never lets an invalid value through: it
sanitizes (Task 5) and reports what it replaced.

**Files:**
- Create: `crates/application/src/settings_ports.rs`, `crates/application/src/settings_handler.rs`
- Modify: `crates/application/src/{lib.rs,command.rs,event.rs,router.rs,fakes.rs}`,
  `apps/cli/src/main.rs`

**Interfaces:**
- Consumes: `AppSettings`, `SettingsWarning` (Task 5), `PortError`, `CommandHandler`.
- Produces (`infamous_application`):
  - `trait SettingsRepository { fn save(&self, settings: &AppSettings) -> Result<(), PortError>; }`
    (loading happens once, in the composition root, before the handler exists: the adapter's
    `load()` returns `LoadedSettings`, an adapter type; the handler receives the result.)
  - `SettingsHandler<R: SettingsRepository>::new(repository: R, initial: AppSettings) -> Self`.
  - `Command::{GetSettings, SetSettings(Box<AppSettings>), NoteRecentProject(PathBuf)}`;
    `CommandTarget::Settings`.
  - `Event::{SettingsReported(Box<AppSettings>), SettingsChanged { settings: Box<AppSettings>, warnings: Vec<SettingsWarning> }}`.
  - `RouterHandler::new(diagnostics, engine, plugins, settings)` (four handlers; the second parameter
    is still called `engine` in the code, the session handler it holds).
  - `fakes::FakeSettingsRepository` (`new()`, `saved() -> Vec<AppSettings>`, `fail_with(&str)`, `clear_failure()`).

- [ ] **Step 1: Write the failing tests**

Create `settings_handler.rs` with this test module only (and `mod settings_handler; mod settings_ports;`
in `lib.rs`, plus the `pub use` lines for the new public names):

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::FakeSettingsRepository;
    use infamous_domain::ExportMode;
    use std::path::PathBuf;

    fn handler() -> (
        SettingsHandler<FakeSettingsRepository>,
        FakeSettingsRepository,
    ) {
        let repo = FakeSettingsRepository::new();
        (
            SettingsHandler::new(repo.clone(), AppSettings::default()),
            repo,
        )
    }

    fn run(
        h: &mut SettingsHandler<FakeSettingsRepository>,
        c: Command,
    ) -> Result<Vec<Event>, AppError> {
        h.handle(CommandId(1), &c)
    }

    #[test]
    fn get_reports_the_current_settings() {
        let (mut h, _) = handler();
        assert_eq!(
            run(&mut h, Command::GetSettings).unwrap(),
            vec![Event::SettingsReported(Box::default())]
        );
    }

    #[test]
    fn set_stores_saves_and_reports() {
        let (mut h, repo) = handler();
        let mut s = AppSettings::default();
        s.export.mode = ExportMode::Peak;
        s.ui.light_theme = true;
        let events = run(&mut h, Command::SetSettings(Box::new(s.clone()))).unwrap();
        assert_eq!(
            events,
            vec![Event::SettingsChanged {
                settings: Box::new(s.clone()),
                warnings: vec![]
            }]
        );
        assert_eq!(repo.saved(), vec![s.clone()]);
        assert_eq!(
            run(&mut h, Command::GetSettings).unwrap(),
            vec![Event::SettingsReported(Box::new(s))]
        );
    }

    #[test]
    fn invalid_values_are_replaced_and_reported() {
        let (mut h, repo) = handler();
        let mut s = AppSettings::default();
        s.audio.buffer_frames = 7;
        let events = run(&mut h, Command::SetSettings(Box::new(s))).unwrap();
        match &events[0] {
            Event::SettingsChanged { settings, warnings } => {
                assert_eq!(settings.audio.buffer_frames, 256);
                assert_eq!(warnings.len(), 1);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(repo.saved()[0].audio.buffer_frames, 256);
    }

    #[test]
    fn a_failed_save_changes_nothing() {
        let (mut h, repo) = handler();
        repo.fail_with("read-only file system");
        let mut s = AppSettings::default();
        s.ui.light_theme = true;
        assert_eq!(
            run(&mut h, Command::SetSettings(Box::new(s))),
            Err(AppError::Port {
                port: "SettingsRepository",
                message: "read-only file system".into()
            })
        );
        assert_eq!(
            run(&mut h, Command::GetSettings).unwrap(),
            vec![Event::SettingsReported(Box::default())]
        );
    }

    #[test]
    fn recent_projects_are_noted_newest_first() {
        let (mut h, repo) = handler();
        run(
            &mut h,
            Command::NoteRecentProject(PathBuf::from("/a.infamous")),
        )
        .unwrap();
        run(
            &mut h,
            Command::NoteRecentProject(PathBuf::from("/b.infamous")),
        )
        .unwrap();
        let saved = repo.saved();
        assert_eq!(
            saved.last().unwrap().recent_projects,
            vec![PathBuf::from("/b.infamous"), PathBuf::from("/a.infamous")]
        );
    }

    #[test]
    fn other_commands_are_not_settings_commands() {
        let (mut h, _) = handler();
        assert!(run(&mut h, Command::Play).is_err());
    }
}
```

Router test (add to `router.rs` tests): a `GetSettings` command reaches the settings handler and a
`Play` still reaches the session handler (update both existing tests to the four-handler `new`):

```rust
    /// The settings commands reach the settings handler; the transport commands still reach
    /// the session handler.
    #[test]
    fn settings_commands_go_to_the_settings_handler() {
        let engine = FakeEngine::new();
        let probe = engine.clone();
        let mut router = RouterHandler::new(
            DiagnosticsHandler::new(
                FakeLogControl::new(LogSettings::with_directory(PathBuf::from("/logs"))),
                FakeLogStore::default(),
            ),
            SessionHandler::new(engine),
            PluginHandler::new(FakePluginCatalog::default()),
            SettingsHandler::new(FakeSettingsRepository::new(), AppSettings::default()),
        );
        let events = router.handle(CommandId(4), &Command::GetSettings).unwrap();
        assert!(matches!(events.as_slice(), [Event::SettingsReported(_)]));
        let events = router.handle(CommandId(5), &Command::Play).unwrap();
        assert_eq!(events, vec![Event::Played]);
        assert_eq!(probe.calls().len(), 1);
    }
```

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p infamous-application --features fakes settings` — Expected: FAIL to compile.

**Note (clippy).** `Box::new(AppSettings::default())` trips clippy's `box_default` (the workspace
denies `clippy::all`, and `clippy.toml` does not exempt that lint in tests), so the test writes
`Box::default()` instead — the type comes from the event variant.

- [ ] **Step 3: Implement**

`settings_ports.rs`:

```rust
//! Port for persisting the user's settings.

use infamous_domain::AppSettings;

use crate::ports::PortError;

/// Writes the settings file. Reading happens once at startup in the composition root.
pub trait SettingsRepository {
    /// Stores `settings` atomically; on error the previous file is untouched.
    fn save(&self, settings: &AppSettings) -> Result<(), PortError>;
}
```

`settings_handler.rs` (above the tests):

```rust
//! Executes the settings commands.

use infamous_domain::AppSettings;

use crate::command::{Command, CommandId};
use crate::error::AppError;
use crate::event::Event;
use crate::pipeline::CommandHandler;
use crate::ports::PortError;
use crate::settings_ports::SettingsRepository;

/// Owns the current settings; every change is validated, saved, then adopted.
pub struct SettingsHandler<R> {
    repository: R,
    current: AppSettings,
}

fn port(error: PortError) -> AppError {
    AppError::Port {
        port: "SettingsRepository",
        message: error.0,
    }
}

impl<R: SettingsRepository> SettingsHandler<R> {
    /// A handler starting from `initial` (already sanitized by the composition root).
    pub fn new(repository: R, initial: AppSettings) -> Self {
        Self {
            repository,
            current: initial,
        }
    }

    fn adopt(&mut self, wanted: AppSettings) -> Result<Vec<Event>, AppError> {
        let (settings, warnings) = wanted.sanitized();
        self.repository.save(&settings).map_err(port)?;
        self.current = settings.clone();
        Ok(vec![Event::SettingsChanged {
            settings: Box::new(settings),
            warnings,
        }])
    }
}

impl<R: SettingsRepository> CommandHandler for SettingsHandler<R> {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::GetSettings => Ok(vec![Event::SettingsReported(Box::new(
                self.current.clone(),
            ))]),
            Command::SetSettings(settings) => self.adopt((**settings).clone()),
            Command::NoteRecentProject(path) => {
                let mut next = self.current.clone();
                next.note_recent(path.clone());
                self.adopt(next)
            }
            other => Err(AppError::Port {
                port: "SettingsHandler",
                message: format!("not a settings command: {}", other.kind()),
            }),
        }
    }
}
```

`command.rs`: variants + `kind()` names + `target()` arm `Self::GetSettings | Self::SetSettings(_) |
Self::NoteRecentProject(_) => CommandTarget::Settings` (before the `_` arm); `CommandTarget::Settings`.
`event.rs`: the two events. `router.rs`: add a fourth generic `S` and field `settings`, arm
`CommandTarget::Settings => self.settings.handle(id, command)`:

```rust
/// Routes by [`Command::target`].
pub struct RouterHandler<D, E, P, S> {
    diagnostics: D,
    engine: E,
    plugins: P,
    settings: S,
}

impl<D: CommandHandler, E: CommandHandler, P: CommandHandler, S: CommandHandler>
    RouterHandler<D, E, P, S>
{
    /// A router over the diagnostics, engine, plugin and settings handlers.
    pub fn new(diagnostics: D, engine: E, plugins: P, settings: S) -> Self {
        Self {
            diagnostics,
            engine,
            plugins,
            settings,
        }
    }
}
```

`fakes.rs`:

```rust
/// `SettingsRepository` that keeps every saved value; clones share state.
#[derive(Debug, Clone, Default)]
pub struct FakeSettingsRepository {
    saved: Rc<RefCell<Vec<AppSettings>>>,
    failure: Rc<RefCell<Option<String>>>,
}

impl FakeSettingsRepository {
    /// A repository that accepts everything.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every value saved so far, oldest first.
    pub fn saved(&self) -> Vec<AppSettings> {
        self.saved.borrow().clone()
    }

    /// Later saves fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *self.failure.borrow_mut() = Some(message.to_owned());
    }

    /// Stops failing.
    pub fn clear_failure(&self) {
        *self.failure.borrow_mut() = None;
    }
}

impl SettingsRepository for FakeSettingsRepository {
    fn save(&self, settings: &AppSettings) -> Result<(), PortError> {
        if let Some(message) = self.failure.borrow().clone() {
            return Err(PortError(message));
        }
        self.saved.borrow_mut().push(settings.clone());
        Ok(())
    }
}
```

Also update the one existing caller of `RouterHandler::new`, `apps/cli/src/main.rs`: add next to
`NoEngine` a `NoSettings` handler (same shape, `port: "SettingsRepository"`, message "this binary has no
settings storage") and pass it as the fourth argument. Add `apps/cli` to the files list of this commit.

- [ ] **Step 4: Run to verify it passes**

Run: `cargo test -p infamous-application --features fakes` — Expected: all pass (93 tests: the 86
before this task, the 6 settings handler tests and the 1 new router test).

- [ ] **Step 5: Gate and commit**

```bash
mise run rs-check
git add -A crates apps
git commit -m "feat(application): settings commands and handler"
```
