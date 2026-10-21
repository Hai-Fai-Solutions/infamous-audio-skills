# Task 13 — `application`: listening commands, `set_warp`, re-planning

> Task 13 of the live warp plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 10, 12 · **Can run in parallel with:** none · **Shared files:** **A** (`command.rs`, `event.rs`, `fakes.rs`, `session/mod.rs`), `engine_ports.rs`, `session/history.rs`, `session/lifecycle.rs`

The five listening commands (spec section 6, L2) and the one rule that keeps the engine in step:
**after every command, if the listening settings or the beat grid changed since the last plan, plan
again and hand the plan to the engine** (`AudioEngine::set_warp`). Three invariants:

1. listening commands are **never undo steps** and **never make the project dirty**
   (`is_dirty` compares with `Project::same_content`);
2. an **undo/redo never changes the listening settings** — `apply_project` copies the current
   `practice` into the snapshot it installs;
3. listening settings are **saved** with the next save or autosave, and on close even when they are
   the only change (a quiet `save` when not read-only).

**Files:**
- Create: `crates/application/src/session/practice.rs`
- Modify: `crates/application/src/engine_ports.rs` (`set_warp`), `fakes.rs` (`EngineCall::SetWarp`), `command.rs`, `event.rs`, `session/mod.rs` (dirty rule, the re-plan step in `handle`, `planned` field, dispatch), `session/history.rs` (`apply_project` keeps `practice`), `session/lifecycle.rs` (save on close)
- Modify: every other `impl AudioEngine` (`crates/adapters/engine` `NativeEngine`, `apps/cli` if it has one) with a `set_warp` that returns `Ok(())` for now — Task 17 implements it in the engine

**Interfaces:**
- `AudioEngine::set_warp(&mut self, plan: &WarpPlan) -> Result<(), PortError>`
- `Command::SetSpeed(f64)`, `SetSteadyTempo(Option<f64>)`, `SetTranspose(i8)`, `SetSmoothing { method: SmoothingMethod, jitter_ms: u8 }`, `SetStretcher(StretcherKind)`
- `Event::PracticeChanged { settings: PracticeSettings, note: Option<PlanNote>, far_from_median: bool }`
- `AppError::InvalidPractice(#[from] PracticeError)`
- `EngineCall::SetWarp(WarpPlan)` in the fake

- [ ] **Step 1: Write the failing tests** (`session/practice.rs`):

```rust
//! Listening settings: how the project is heard, not what it is (spec L2).

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use infamous_domain::{ProjectName, SmoothingMethod, StretcherKind};
    use infamous_units::SampleRate;

    use crate::command::{Command, CommandId};
    use crate::error::AppError;
    use crate::event::Event;
    use crate::fakes::{EngineCall, FakeEngine, FakeProjectRepository};
    use crate::pipeline::CommandHandler;
    use crate::session::SessionHandler;

    fn run(h: &mut SessionHandler<FakeEngine>, c: Command) -> Result<Vec<Event>, AppError> {
        h.handle(CommandId(1), &c)
    }

    /// A saved, clean project with one stem.
    fn session() -> (SessionHandler<FakeEngine>, FakeEngine, FakeProjectRepository) {
        let engine = FakeEngine::new();
        let repo = FakeProjectRepository::new();
        let mut h = SessionHandler::new(engine.clone()).with_repository(Box::new(repo.clone()));
        run(&mut h, Command::NewProject { name: ProjectName::new("Song").unwrap(), parent: PathBuf::from("/music"), sample_rate: SampleRate(48_000) }).unwrap();
        (h, engine, repo)
    }

    fn warps(engine: &FakeEngine) -> Vec<crate::warp_plan::WarpPlan> {
        engine.calls().into_iter().filter_map(|c| match c { EngineCall::SetWarp(p) => Some(p), _ => None }).collect()
    }

    #[test]
    fn a_speed_change_is_planned_sent_and_reported_but_neither_dirty_nor_undoable() {
        let (mut h, engine, _) = session();
        let events = run(&mut h, Command::SetSpeed(0.8)).unwrap();
        assert!(events.iter().any(|e| matches!(e, Event::PracticeChanged { .. })));
        assert!(!events.iter().any(|e| matches!(e, Event::DirtyChanged(true) | Event::HistoryChanged { .. })));
        assert_eq!(warps(&engine).last().unwrap().map.rate_at(infamous_units::FrameCount(0)), 0.8);
        assert!(!h.is_dirty());
    }

    #[test]
    fn every_listening_command_is_accepted_and_checked() {
        let (mut h, _, _) = session();
        run(&mut h, Command::SetTranspose(-3)).unwrap();
        run(&mut h, Command::SetSteadyTempo(Some(124.0))).unwrap();
        run(&mut h, Command::SetSmoothing { method: SmoothingMethod::Kalman, jitter_ms: 20 }).unwrap();
        run(&mut h, Command::SetStretcher(StretcherKind::Bungee)).unwrap();
        let p = h.project().unwrap().practice().clone();
        assert_eq!((p.transpose.value(), p.steady.unwrap().target_bpm(), p.smoothing, p.jitter.seconds(), p.stretcher), (-3, 124.0, SmoothingMethod::Kalman, 0.020, StretcherKind::Bungee));
        assert!(matches!(run(&mut h, Command::SetSpeed(2.0)), Err(AppError::InvalidPractice(_))));
        assert!(matches!(run(&mut h, Command::SetTranspose(30)), Err(AppError::InvalidPractice(_))));
    }

    #[test]
    fn steady_without_a_grid_is_kept_and_noted() {
        let (mut h, _, _) = session();
        let events = run(&mut h, Command::SetSteadyTempo(Some(120.0))).unwrap();
        assert!(events.iter().any(|e| matches!(e, Event::PracticeChanged { note: Some(crate::warp_plan::PlanNote::NeedsTempo), .. })));
        assert!(h.project().unwrap().practice().steady.is_some());
    }

    #[test]
    fn undo_does_not_change_the_listening_settings() {
        let (mut h, _, _) = session();
        // An undoable edit, then a speed change, then undo the edit.
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        run(&mut h, Command::SetSpeed(0.7)).unwrap();
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(h.project().unwrap().practice().speed.value(), 0.7);
        assert!(h.project().unwrap().master().safety_limiter);
    }

    #[test]
    fn nothing_is_sent_when_nothing_changed() {
        let (mut h, engine, _) = session();
        run(&mut h, Command::SetSpeed(0.8)).unwrap();
        let before = warps(&engine).len();
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        assert_eq!(warps(&engine).len(), before, "a limiter change does not re-plan");
    }

    #[test]
    fn listening_settings_reach_the_file_on_save_and_on_close() {
        let (mut h, _, repo) = session();
        run(&mut h, Command::SetSpeed(0.9)).unwrap();
        run(&mut h, Command::CloseProject { discard_changes: false }).unwrap();
        assert_eq!(repo.last_saved().unwrap().practice().speed.value(), 0.9, "a close with only listening changes saves quietly");
    }

    #[test]
    fn opening_a_project_sends_its_plan() {
        let (_, engine, _) = session();
        assert!(!warps(&engine).is_empty(), "the engine always knows the plan of the open project");
    }
}
```

(A new beat grid re-planning steady tempo is pinned in Task 14, `a_new_grid_re_plans_steady_tempo`.)

- [ ] **Step 2: Run them to see them fail** — `cargo test -p infamous-application --features fakes session::practice`; FAIL to compile.

- [ ] **Step 3: Implement**

`session/practice.rs` above the tests:

```rust
use infamous_domain::{JitterTolerance, PracticeSettings, Semitones, Speed, SteadyTempo};

impl<E: AudioEngine> SessionHandler<E> {
    /// Runs one listening command: the project's `practice` changes; no step, not dirty.
    pub(super) fn handle_practice(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        let project = self.project.as_mut().ok_or(AppError::NoProject)?;
        let mut s = project.practice().clone();
        match command {
            Command::SetSpeed(v) => s.speed = Speed::new(*v)?,
            Command::SetSteadyTempo(t) => s.steady = t.map(SteadyTempo::new).transpose()?,
            Command::SetTranspose(st) => s.transpose = Semitones::new(*st)?,
            Command::SetSmoothing { method, jitter_ms } => {
                s.smoothing = *method;
                s.jitter = JitterTolerance::new(*jitter_ms)?;
            }
            Command::SetStretcher(kind) => s.stretcher = *kind,
            other => return Err(AppError::Port { port: "SessionHandler", message: format!("not a listening command: {}", other.kind()) }),
        }
        project.set_practice(s);
        Ok(Vec::new()) // the re-plan step in `handle` reports PracticeChanged
    }

    /// Plans again when the settings or the grid changed since the last plan.
    pub(super) fn replan_if_needed(&mut self) -> Option<Event> {
        let project = self.project.as_ref()?;
        let inputs = (project.practice().clone(), project.beat_grid().map(|g| g.key().clone()), project.sample_rate());
        if self.planned.as_ref() == Some(&inputs) {
            return None;
        }
        let plan = plan_warp(project.practice(), project.beat_grid(), project.sample_rate());
        if let Err(error) = self.engine.set_warp(&plan) {
            tracing::warn!(%error, "the engine did not take the warp plan");
            return None;
        }
        let event = Event::PracticeChanged { settings: inputs.0.clone(), note: plan.note.clone(), far_from_median: plan.far_from_median };
        self.planned = Some(inputs);
        Some(event)
    }
}
```

- `session/mod.rs`: field `planned: Option<(PracticeSettings, Option<AnalysisKey>, SampleRate)>`
  (cleared with every epoch bump); in `handle`, after `dispatch` and before the dirty check:
  `events.extend(self.replan_if_needed());`; `is_dirty` becomes
  `self.path.is_some() && !self.saved.as_ref().is_some_and(|s| s.same_content(project))` (with the
  open project); the dispatch arm for the five commands.
- `session/history.rs` `apply_project`: before installing `next`, `next.set_practice(current.practice().clone());`.
- `session/lifecycle.rs` close: when not dirty, not read-only, a folder is attached and
  `saved.practice() != project.practice()`, call `self.repository.save(project)` first (a failure is
  logged, not an error — the close goes on).
- `FakeEngine`: `set_warp` pushes `EngineCall::SetWarp(plan.clone())`; `WarpPlan` needs
  `PartialEq` (it has it) and `EngineCall` derives it.

- [ ] **Step 4: Run the tests** — `cargo test -p infamous-application --features fakes && cargo build --workspace --no-default-features`; PASS.

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates apps
git commit -m "feat(application): listening commands — never an undo step, never dirty — and the warp plan sent to the engine"
```
