# Task 6 — `EngineHandler` becomes `SessionHandler` (refactor, no new behaviour)

> Task 6 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 3 · **Can run in parallel with:** 4 · **Shared files (append conflicts possible):** application hot spots (command.rs, event.rs, error.rs, lib.rs, fakes.rs, session/mod.rs), domain/src/project.rs

Spec S1: the open `Project` is the single source of truth and `GraphSpec` is derived. Today
`EngineHandler` owns an `Option<GraphSpec>`. This task turns it into `SessionHandler`, which owns an
`Option<Project>`, splits it into a `session/` module directory (so Tasks 7–12 each add one file), and
renames `CommandTarget::Engine` to `CommandTarget::Session`. **Every existing test keeps passing
unchanged apart from the type name** — that is the proof that nothing behavioural moved.

**Files:**
- Create: `crates/application/src/session/mod.rs`, `crates/application/src/session/mix.rs`
- Delete: `crates/application/src/engine_handler.rs` (its tests move to `session/mod.rs`)
- Modify: `crates/application/src/lib.rs`, `command.rs`, `router.rs`, `error.rs`;
  `crates/domain/src/project.rs` (adds `Project::check_mix`)

**Interfaces:**
- Consumes: `Project`, `ProjectError` (Tasks 3–4); the existing `AudioEngine` port.
- Produces:
  - `infamous_domain::Project::check_mix(id: StemId, mix: &StemMix) -> Result<(), ProjectError>`
    (associated function; the validation `set_mix` already does, extracted). It already exists
    (the round-3 fix of Task 3).
  - `infamous_domain::Project::from_graph(spec: &GraphSpec) -> Result<Project, ProjectError>` —
    **fallible** since the round-3 fix of Task 3: the spec is validated and its stems must be in
    ascending id order, so a refused graph never reaches the engine.
  - `infamous_application::SessionHandler<E: AudioEngine>` with `new(engine: E) -> Self` and
    `project(&self) -> Option<&Project>`; `impl CommandHandler for SessionHandler<E>`.
  - `CommandTarget::Session` (replaces `Engine`).
  - `impl From<ProjectError> for AppError`: `ProjectError::Graph(g)` → `AppError::InvalidGraph(g)`,
    `ProjectError::UnknownStem(s)` → `AppError::UnknownStem(s)`, anything else → the new variant
    `AppError::Project(ProjectError)`.
  - `pub(super) fn port(PortError) -> AppError` in `session/mod.rs` (used by later session files).

- [ ] **Step 1: Write the test for `check_mix`**

`Project::check_mix` already exists (the round-3 fix of Task 3 extracted it, with the same
signature as below), so this step only adds the test that pins it. In
`crates/domain/src/project.rs`, add to the existing test module:

```rust
    #[test]
    fn check_mix_validates_without_a_project() {
        assert!(Project::check_mix(StemId(1), &StemMix::default()).is_ok());
        let nan = StemMix {
            pan: f32::NAN,
            ..StemMix::default()
        };
        assert!(matches!(
            Project::check_mix(StemId(1), &nan),
            Err(ProjectError::Graph(_))
        ));
        let huge = StemMix {
            fader: Db(800.0),
            ..StemMix::default()
        };
        assert!(matches!(
            Project::check_mix(StemId(1), &huge),
            Err(ProjectError::Graph(GraphError::NonFiniteMix(_)))
        ));
    }
```

Run: `cargo test -p infamous-domain check_mix` — Expected: PASS (the function is there).

- [ ] **Step 2: Nothing to implement for `check_mix`**

It is already in `crates/domain/src/project.rs`:

```rust
    /// Checks a stem's mixer state against the graph rules.
    ///
    /// The pan must be a finite number within −1…+1, and the trim and the fader must not
    /// overflow to a non-finite gain.
    pub fn check_mix(stem: StemId, mix: &StemMix) -> Result<(), ProjectError> {
        if !mix.pan.is_finite() || mix.pan.abs() > 1.0 {
            return Err(GraphError::PanOutOfRange(stem).into());
        }
        if !mix.trim.to_linear().is_finite() || !mix.fader.to_linear().is_finite() {
            return Err(GraphError::NonFiniteMix(stem).into());
        }
        Ok(())
    }
```

Run: `cargo test -p infamous-domain` — Expected: all pass.

- [ ] **Step 3: Add the error conversion (test first)**

In `crates/application/src/error.rs` add the variant and conversion, with this test appended in a new
`#[cfg(test)] mod tests`:

```rust
    #[test]
    fn project_errors_map_onto_the_app_errors_the_ui_already_knows() {
        use infamous_domain::{GraphError, ProjectError};
        assert_eq!(
            AppError::from(ProjectError::UnknownStem(StemId(4))),
            AppError::UnknownStem(StemId(4))
        );
        assert_eq!(
            AppError::from(ProjectError::Graph(GraphError::PanOutOfRange(StemId(1)))),
            AppError::InvalidGraph(GraphError::PanOutOfRange(StemId(1)))
        );
        assert_eq!(
            AppError::from(ProjectError::TooManyStems),
            AppError::Project(ProjectError::TooManyStems)
        );
    }
```

Run it (FAIL: no `AppError::Project`), then add:

```rust
    /// An edit of the project was refused.
    #[error("{0}")]
    Project(ProjectError),
```
to the enum (import `ProjectError` from `infamous_domain`: the file's import becomes
`use infamous_domain::{GraphError, ProjectError, StemId};` — `AppError::InvalidGraph` and
`AppError::UnknownStem` already exist, so only the new variant is added), and

```rust
impl From<ProjectError> for AppError {
    fn from(error: ProjectError) -> Self {
        match error {
            ProjectError::Graph(graph) => Self::InvalidGraph(graph),
            ProjectError::UnknownStem(stem) => Self::UnknownStem(stem),
            other => Self::Project(other),
        }
    }
}
```

The `Project` variant carries **no** `#[from]`: thiserror would then generate a second
`From<ProjectError> for AppError` and the two would collide.

- [ ] **Step 4: Create the session module**

`git mv crates/application/src/engine_handler.rs crates/application/src/session/mod.rs`, then replace
everything **above** `#[cfg(test)] mod tests` with:

```rust
//! The session: the open project, the engine and everything that edits them.
//!
//! One handler owns the [`Project`] (the source of truth, spec S1) and keeps the engine in step
//! with it. Later tasks add the undo history, effects, the project lifecycle, jobs and export as
//! sibling modules.

mod mix;

use infamous_domain::Project;

use crate::command::{Command, CommandId};
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::pipeline::CommandHandler;
use crate::ports::PortError;

/// Holds the open project and drives the engine.
pub struct SessionHandler<E> {
    engine: E,
    project: Option<Project>,
}

/// Maps an engine failure to the error a command returns.
pub(super) fn port(error: PortError) -> AppError {
    AppError::Port {
        port: "AudioEngine",
        message: error.0,
    }
}

impl<E: AudioEngine> SessionHandler<E> {
    /// A handler driving `engine`, with no project open.
    pub fn new(engine: E) -> Self {
        Self {
            engine,
            project: None,
        }
    }

    /// The open project, if any.
    pub fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }
}

impl<E: AudioEngine> CommandHandler for SessionHandler<E> {
    fn handle(&mut self, _id: CommandId, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::LoadGraph(spec) => self.load_graph(spec),
            Command::SetTrim { stem, trim } => self.update_mix(*stem, |m| m.trim = *trim),
            Command::SetGain { stem, fader } => self.update_mix(*stem, |m| m.fader = *fader),
            Command::SetPan { stem, pan } => self.update_mix(*stem, |m| m.pan = *pan),
            Command::Mute { stem, muted } => self.update_mix(*stem, |m| m.mute = *muted),
            Command::Solo { stem, solo } => self.update_mix(*stem, |m| m.solo = *solo),
            Command::Play => {
                self.engine.play().map_err(port)?;
                Ok(vec![Event::Played])
            }
            Command::Pause => {
                self.engine.pause().map_err(port)?;
                Ok(vec![Event::Paused])
            }
            Command::Seek(position) => {
                self.engine.seek(*position).map_err(port)?;
                Ok(vec![Event::Sought(*position)])
            }
            Command::SetLoop(region) => {
                self.engine.set_loop(*region).map_err(port)?;
                Ok(vec![Event::LoopChanged(*region)])
            }
            Command::SetSafetyLimiter(enabled) => {
                self.engine.set_safety_limiter(*enabled).map_err(port)?;
                if let Some(project) = self.project.as_mut() {
                    project.set_safety_limiter(*enabled);
                }
                Ok(vec![Event::SafetyLimiterChanged(*enabled)])
            }
            Command::GetEngineHealth => Ok(vec![Event::EngineHealthReported(self.engine.health())]),
            other => Err(AppError::Port {
                port: "SessionHandler",
                message: format!("not a session command: {}", other.kind()),
            }),
        }
    }
}
```

and change the test module's `use`/helper lines: `EngineHandler` → `SessionHandler` (type names in
`handler()` only). Keep every test body as it is.

The test module's `use` line also grows: the new head of the file imports only `Project` from
`infamous_domain`, so the names the tests use (`GraphError`, `GraphSpec`, `StemId`) move into the
test module's own import:

```rust
    use infamous_domain::{
        BusId, CacheKey, Channels, GraphError, GraphSpec, StemId, StemMix, StemSpec, TimeMap,
    };
```

Create `session/mix.rs`:

```rust
//! Loading a graph and changing a stem's mixer state.

use infamous_domain::{GraphSpec, Project, StemId, StemMix};

use super::{SessionHandler, port};
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;

impl<E: AudioEngine> SessionHandler<E> {
    /// `LoadGraph`: plays `spec` as an unsaved project.
    pub(super) fn load_graph(&mut self, spec: &GraphSpec) -> Result<Vec<Event>, AppError> {
        spec.validate()?;
        // The project is built first: `Project::from_graph` refuses an invalid graph, and a
        // refused graph must not reach the engine.
        let project = Project::from_graph(spec)?;
        self.engine.load(spec).map_err(port)?;
        self.project = Some(project);
        Ok(vec![Event::GraphLoaded {
            stems: spec.stems.len(),
        }])
    }

    /// Applies `change` to a stem's mix: validate, tell the engine, then commit.
    pub(super) fn update_mix(
        &mut self,
        stem: StemId,
        change: impl FnOnce(&mut StemMix),
    ) -> Result<Vec<Event>, AppError> {
        let project = self.project.as_mut().ok_or(AppError::UnknownStem(stem))?;
        let mut mix = project.stem(stem).ok_or(AppError::UnknownStem(stem))?.mix;
        change(&mut mix);
        Project::check_mix(stem, &mix)?;
        self.engine.set_mix(stem, &mix).map_err(port)?;
        project.set_mix(stem, mix)?;
        Ok(vec![Event::MixChanged { stem, mix }])
    }
}
```

- [ ] **Step 5: Rename the target, the exports and the router**

- `command.rs`: `CommandTarget::Engine` → `CommandTarget::Session` (variant doc: "The open project and the audio engine."), including `_ => CommandTarget::Session`.
- `router.rs`: `CommandTarget::Engine` → `CommandTarget::Session`; the field and type parameter named
  `engine` may stay; in its tests `EngineHandler` → `SessionHandler`.
- `lib.rs`: remove `mod engine_handler;` and `pub use engine_handler::EngineHandler;`, add `mod session;`
  and `pub use session::SessionHandler;`.

- [ ] **Step 6: Run everything**

```bash
cargo test -p infamous-application
cargo test --workspace --all-features
```

Expected: all green; the number of application tests grows by exactly one (the error mapping test).

- [ ] **Step 7: Gate and commit**

```bash
mise run rs-check
git add -A crates
git commit -m "refactor(application): EngineHandler becomes SessionHandler owning the Project"
```
