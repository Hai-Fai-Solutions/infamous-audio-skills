# Task 7 — Undo history, gestures and the first recorded edits

> Task 7 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 6 · **Can run in parallel with:** none (critical path) · **Shared files (append conflicts possible):** application hot spots (command.rs, event.rs, error.rs, lib.rs, fakes.rs, session/mod.rs)

Spec S2/S3: undo is a stack of `Project` snapshots, in memory only. `BeginGesture` … `EndGesture`
(a slider drag, a knob turn) coalesce into one step. Undoing replaces the project and re-syncs the
engine with `load` (the engine diffs graphs and ramps changes, sub-project 1). This task adds the
history type, the four commands, and makes the mix, safety limiter and loop commands record.

**Files:**
- Create: `crates/application/src/history.rs`, `crates/application/src/session/history.rs`
- Modify: `crates/application/src/{lib.rs,command.rs,event.rs}`,
  `crates/application/src/session/{mod.rs,mix.rs}`

**Interfaces:**
- Consumes: `SessionHandler` and `port` (Task 6), `Project` (Task 3).
- Produces:
  - `History` (crate-private module, `pub(crate)`): `new()`, `clear()`, `in_gesture() -> bool`,
    `begin_gesture(&mut self, &Project)`, `end_gesture(&mut self, &Project) -> bool` (true when a step
    was recorded), `record(&mut self, before: Project)`, `undo_target(&self) -> Option<&Project>`,
    `commit_undo(&mut self, current: Project)`, `redo_target(&self) -> Option<&Project>`,
    `commit_redo(&mut self, current: Project)`, `can_undo() / can_redo() -> bool`,
    `History::CAPACITY = 200`.
  - `Command::{BeginGesture, EndGesture, Undo, Redo}` (all target `Session`; kinds are the variant names).
  - `Event::HistoryChanged { can_undo: bool, can_redo: bool }` — appended to the events of every
    command that records, and returned by Undo/Redo/EndGesture.
  - `Event::ProjectChanged(Box<Project>)` — the whole project after an undo or redo; the UI rebuilds
    its model from it (Task 26).
  - `SessionHandler` fields `history: History`; private helpers `snapshot(&self) -> Option<Project>`
    (none while a gesture is open) and `commit_edit(&mut self, before: Option<Project>, events: Vec<Event>) -> Vec<Event>`
    (records `before`, appends `HistoryChanged`); `apply_project(&mut self, next: Project) -> Result<Project, AppError>`
    (engine `load`, loop and limiter in step, returns the replaced project).

- [ ] **Step 1: Write the failing history tests**

Create `crates/application/src/history.rs` with only this module, and add `mod history;` to `lib.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_domain::{Project, ProjectName};
    use infamous_units::SampleRate;

    fn project(name: &str) -> Project {
        Project::new(ProjectName::new(name).unwrap(), SampleRate(48_000))
    }

    #[test]
    fn a_recorded_edit_can_be_undone_and_redone() {
        let mut h = History::new();
        h.record(project("a"));
        assert!(h.can_undo() && !h.can_redo());
        assert_eq!(h.undo_target(), Some(&project("a")));
        h.commit_undo(project("b"));
        assert!(!h.can_undo() && h.can_redo());
        assert_eq!(h.redo_target(), Some(&project("b")));
        h.commit_redo(project("a"));
        assert!(h.can_undo() && !h.can_redo());
    }

    #[test]
    fn a_new_edit_clears_the_redo_stack() {
        let mut h = History::new();
        h.record(project("a"));
        h.commit_undo(project("b"));
        h.record(project("c"));
        assert!(!h.can_redo());
    }

    #[test]
    fn a_gesture_records_one_step_only_when_something_changed() {
        let mut h = History::new();
        h.begin_gesture(&project("a"));
        h.begin_gesture(&project("zzz")); // a second begin does not replace the snapshot
        assert!(h.in_gesture());
        assert!(!h.end_gesture(&project("a")));
        assert!(!h.can_undo());
        h.begin_gesture(&project("a"));
        assert!(h.end_gesture(&project("b")));
        assert_eq!(h.undo_target(), Some(&project("a")));
        assert!(!h.in_gesture());
    }

    #[test]
    fn ending_a_gesture_that_never_began_does_nothing() {
        let mut h = History::new();
        assert!(!h.end_gesture(&project("a")));
    }

    #[test]
    fn the_history_keeps_at_most_capacity_steps() {
        let mut h = History::new();
        for i in 0..(History::CAPACITY + 10) {
            h.record(project(&format!("p{i}")));
        }
        let mut n = 0;
        while h.undo_target().is_some() {
            h.commit_undo(project("x"));
            n += 1;
        }
        assert_eq!(n, History::CAPACITY);
    }

    #[test]
    fn clear_forgets_everything_including_a_gesture() {
        let mut h = History::new();
        h.record(project("a"));
        h.begin_gesture(&project("a"));
        h.clear();
        assert!(!h.can_undo() && !h.can_redo() && !h.in_gesture());
    }
}
```

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p infamous-application history::` — Expected: FAIL to compile (`History` missing).

- [ ] **Step 3: Implement `History`**

Add above the tests:

```rust
//! Undo and redo as snapshots of the project (spec S2).

use infamous_domain::Project;

/// The undo and redo stacks and the gesture that is being coalesced.
#[derive(Debug, Default)]
pub(crate) struct History {
    undo: Vec<Project>,
    redo: Vec<Project>,
    gesture: Option<Project>,
}

impl History {
    /// Most steps kept; the oldest is dropped first.
    pub(crate) const CAPACITY: usize = 200;

    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Forgets all steps and any open gesture.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn in_gesture(&self) -> bool {
        self.gesture.is_some()
    }

    /// Remembers `current` as the state to return to; a second call before `end_gesture` is ignored.
    pub(crate) fn begin_gesture(&mut self, current: &Project) {
        if self.gesture.is_none() {
            self.gesture = Some(current.clone());
        }
    }

    /// Closes the gesture; records one step when the project differs from where it began.
    pub(crate) fn end_gesture(&mut self, current: &Project) -> bool {
        match self.gesture.take() {
            Some(before) if before != *current => {
                self.push_undo(before);
                self.redo.clear();
                true
            }
            _ => false,
        }
    }

    /// Records the state before one edit.
    pub(crate) fn record(&mut self, before: Project) {
        self.push_undo(before);
        self.redo.clear();
    }

    fn push_undo(&mut self, snapshot: Project) {
        self.undo.push(snapshot);
        if self.undo.len() > Self::CAPACITY {
            self.undo.remove(0);
        }
    }

    pub(crate) fn undo_target(&self) -> Option<&Project> {
        self.undo.last()
    }

    /// Call after the engine accepted `undo_target`: moves `current` onto the redo stack.
    pub(crate) fn commit_undo(&mut self, current: Project) {
        self.undo.pop();
        self.redo.push(current);
    }

    pub(crate) fn redo_target(&self) -> Option<&Project> {
        self.redo.last()
    }

    /// Call after the engine accepted `redo_target`: moves `current` onto the undo stack.
    pub(crate) fn commit_redo(&mut self, current: Project) {
        self.redo.pop();
        self.push_undo(current);
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}
```

Run: `cargo test -p infamous-application history::` — Expected: 6 passed.

- [ ] **Step 4: Write the failing session tests**

Append to the test module of `crates/application/src/session/mod.rs` (it already has `spec()`,
`handler()`, `run()` helpers from Task 6):

```rust
    fn fader(h: &SessionHandler<FakeEngine>, stem: u32) -> Db {
        h.project().unwrap().stem(StemId(stem)).unwrap().mix.fader
    }

    fn set_gain(h: &mut SessionHandler<FakeEngine>, db: f32) {
        run(h, Command::SetGain { stem: StemId(1), fader: Db(db) }).unwrap();
    }

    #[test]
    fn a_mix_change_can_be_undone_and_redone() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        set_gain(&mut h, -6.0);
        let events = run(&mut h, Command::Undo).unwrap();
        assert!(events.contains(&Event::HistoryChanged { can_undo: false, can_redo: true }));
        assert_eq!(fader(&h, 1), Db(0.0));
        run(&mut h, Command::Redo).unwrap();
        assert_eq!(fader(&h, 1), Db(-6.0));
    }

    #[test]
    fn every_recording_command_reports_the_history_state() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = run(&mut h, Command::Mute { stem: StemId(1), muted: true }).unwrap();
        assert_eq!(
            events.last(),
            Some(&Event::HistoryChanged { can_undo: true, can_redo: false })
        );
    }

    #[test]
    fn a_gesture_is_one_undo_step() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::BeginGesture).unwrap();
        for db in [-1.0, -2.0, -3.0, -4.0, -5.0] {
            set_gain(&mut h, db);
        }
        let ended = run(&mut h, Command::EndGesture).unwrap();
        assert!(ended.contains(&Event::HistoryChanged { can_undo: true, can_redo: false }));
        assert_eq!(fader(&h, 1), Db(-5.0));
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(fader(&h, 1), Db(0.0));
        let again = run(&mut h, Command::Undo).unwrap();
        assert_eq!(again, vec![Event::HistoryChanged { can_undo: false, can_redo: true }]);
    }

    #[test]
    fn a_gesture_that_changed_nothing_records_nothing() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::BeginGesture).unwrap();
        let events = run(&mut h, Command::EndGesture).unwrap();
        assert_eq!(events, vec![Event::HistoryChanged { can_undo: false, can_redo: false }]);
    }

    #[test]
    fn a_new_edit_after_an_undo_clears_redo() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        set_gain(&mut h, -6.0);
        run(&mut h, Command::Undo).unwrap();
        set_gain(&mut h, -2.0);
        let events = run(&mut h, Command::Redo).unwrap();
        assert_eq!(events, vec![Event::HistoryChanged { can_undo: true, can_redo: false }]);
        assert_eq!(fader(&h, 1), Db(-2.0));
    }

    #[test]
    fn undo_resyncs_the_engine_with_the_project() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let original = h.project().unwrap().graph();
        set_gain(&mut h, -6.0);
        run(&mut h, Command::Undo).unwrap();
        match engine.calls().into_iter().last().unwrap() {
            EngineCall::Load(graph) => {
                assert_eq!(graph, original);
                assert_eq!(graph, h.project().unwrap().graph());
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn undo_reports_the_whole_project() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        set_gain(&mut h, -6.0);
        let events = run(&mut h, Command::Undo).unwrap();
        assert!(events.iter().any(|e| matches!(e, Event::ProjectChanged(p) if **p == *h.project().unwrap())));
    }

    #[test]
    fn a_failed_engine_load_keeps_the_history() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        set_gain(&mut h, -6.0);
        engine.fail_with("device lost");
        assert!(matches!(run(&mut h, Command::Undo), Err(AppError::Port { .. })));
        assert_eq!(fader(&h, 1), Db(-6.0));
        engine.clear_failure();
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(fader(&h, 1), Db(0.0));
    }

    #[test]
    fn loading_a_graph_resets_history_and_gesture() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::BeginGesture).unwrap();
        set_gain(&mut h, -6.0);
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = run(&mut h, Command::Undo).unwrap();
        assert_eq!(events, vec![Event::HistoryChanged { can_undo: false, can_redo: false }]);
        // and a new edit is a normal one-step edit, not swallowed by the dead gesture
        set_gain(&mut h, -1.0);
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(fader(&h, 1), Db(0.0));
    }

    #[test]
    fn the_safety_limiter_and_the_loop_are_undoable() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::SetSafetyLimiter(false)).unwrap();
        let region = infamous_domain::LoopRegion::new(FrameCount(0), FrameCount(100)).unwrap();
        run(&mut h, Command::SetLoop(Some(region))).unwrap();
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(h.project().unwrap().loop_region(), None);
        run(&mut h, Command::Undo).unwrap();
        assert!(h.project().unwrap().master().safety_limiter);
    }
```

(import `FrameCount`/`Db` are already in the test module's `use`.)

- [ ] **Step 5: Run to verify they fail**

Run: `cargo test -p infamous-application session::` — Expected: FAIL to compile (`Command::Undo` etc.).

- [ ] **Step 6: Add the commands and events**

`command.rs`: add variants

```rust
    /// Start coalescing the edits that follow into one undo step.
    BeginGesture,
    /// Finish the open gesture.
    EndGesture,
    /// Undo the last step.
    Undo,
    /// Redo the last undone step.
    Redo,
```

with `kind()` arms `"BeginGesture" | "EndGesture" | "Undo" | "Redo"` (they fall under `_ => Session` in
`target()`). `event.rs`: add

```rust
    /// The undo and redo availability changed (or was queried).
    HistoryChanged {
        /// Whether `Undo` would do something.
        can_undo: bool,
        /// Whether `Redo` would do something.
        can_redo: bool,
    },
    /// The whole project was replaced (undo, redo); rebuild everything shown from it.
    ProjectChanged(Box<infamous_domain::Project>),
```

- [ ] **Step 7: Implement the session part**

`session/mod.rs`: add `mod history;`, the field `history: History` (initialised with `History::new()` in
`new`), `use crate::history::History;`, `use infamous_domain::Project;` and these helpers:

```rust
impl<E: AudioEngine> SessionHandler<E> {
    /// The state to record if the coming edit succeeds; none while a gesture records for us.
    pub(super) fn snapshot(&self) -> Option<Project> {
        if self.history.in_gesture() {
            None
        } else {
            self.project.clone()
        }
    }

    /// Records `before` (when there is one) and appends the history state to `events`.
    pub(super) fn commit_edit(&mut self, before: Option<Project>, mut events: Vec<Event>) -> Vec<Event> {
        if let Some(before) = before {
            self.history.record(before);
        }
        events.push(self.history_event());
        events
    }

    pub(super) fn history_event(&self) -> Event {
        Event::HistoryChanged {
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
        }
    }
}
```

Replace the arms `SetLoop` and `SetSafetyLimiter` in `handle`:

```rust
            Command::SetLoop(region) => {
                let before = self.snapshot();
                self.engine.set_loop(*region).map_err(port)?;
                if let Some(project) = self.project.as_mut() {
                    project.set_loop(*region);
                }
                Ok(self.commit_edit(before, vec![Event::LoopChanged(*region)]))
            }
            Command::SetSafetyLimiter(enabled) => {
                let before = self.snapshot();
                self.engine.set_safety_limiter(*enabled).map_err(port)?;
                if let Some(project) = self.project.as_mut() {
                    project.set_safety_limiter(*enabled);
                }
                Ok(self.commit_edit(before, vec![Event::SafetyLimiterChanged(*enabled)]))
            }
            Command::BeginGesture => self.begin_gesture(),
            Command::EndGesture => self.end_gesture(),
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
```

(`transport_commands_map_to_events` asserts `SetSafetyLimiter` returns exactly
`vec![Event::SafetyLimiterChanged(false)]` — update that test line to
`vec![Event::SafetyLimiterChanged(false), Event::HistoryChanged { can_undo: false, can_redo: false }]`:
with no project loaded `snapshot()` is `None`, so nothing is recorded.)

In `session/mix.rs`: `load_graph` ends with `self.history.clear();` before returning; `update_mix`
takes `let before = self.snapshot();` first and returns `Ok(self.commit_edit(before, vec![Event::MixChanged { stem, mix }]))`
(the `project` borrow must end before `commit_edit`: restructure by computing the event first).

Create `session/history.rs`:

```rust
//! Gestures, undo and redo.

use infamous_domain::Project;

use super::{SessionHandler, port};
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;

impl<E: AudioEngine> SessionHandler<E> {
    pub(super) fn begin_gesture(&mut self) -> Result<Vec<Event>, AppError> {
        if let Some(project) = self.project.as_ref() {
            self.history.begin_gesture(project);
        }
        Ok(vec![self.history_event()])
    }

    pub(super) fn end_gesture(&mut self) -> Result<Vec<Event>, AppError> {
        if let Some(project) = self.project.as_ref() {
            self.history.end_gesture(project);
        }
        Ok(vec![self.history_event()])
    }

    pub(super) fn undo(&mut self) -> Result<Vec<Event>, AppError> {
        self.end_open_gesture();
        let Some(target) = self.history.undo_target().cloned() else {
            return Ok(vec![self.history_event()]);
        };
        let replaced = self.apply_project(target.clone())?;
        self.history.commit_undo(replaced);
        Ok(vec![Event::ProjectChanged(Box::new(target)), self.history_event()])
    }

    pub(super) fn redo(&mut self) -> Result<Vec<Event>, AppError> {
        self.end_open_gesture();
        let Some(target) = self.history.redo_target().cloned() else {
            return Ok(vec![self.history_event()]);
        };
        let replaced = self.apply_project(target.clone())?;
        self.history.commit_redo(replaced);
        Ok(vec![Event::ProjectChanged(Box::new(target)), self.history_event()])
    }

    fn end_open_gesture(&mut self) {
        if let Some(project) = self.project.as_ref() {
            self.history.end_gesture(project);
        }
    }

    /// Makes `next` the project and brings the engine in step; returns the replaced project.
    /// On an engine error nothing changed.
    pub(super) fn apply_project(&mut self, next: Project) -> Result<Project, AppError> {
        let current = self.project.as_ref();
        self.engine.load(&next.graph()).map_err(port)?;
        if current.map(Project::loop_region) != Some(next.loop_region())
            && let Err(error) = self.engine.set_loop(next.loop_region())
        {
            // The graph is already in; a loop that cannot be set is reported, not fatal.
            tracing::warn!(%error, "the engine did not accept the restored loop region");
        }
        let replaced = self.project.replace(next);
        // `replaced` is `Some` whenever there was something to undo
        replaced.ok_or(AppError::Port {
            port: "SessionHandler",
            message: "no project is open".into(),
        })
    }
}
```


- [ ] **Step 8: Run to verify it passes**

Run: `cargo test -p infamous-application` — Expected: all pass (history 6, session +10).

- [ ] **Step 9: Gate and commit**

```bash
mise run rs-check
git add -A crates
git commit -m "feat(application): undo, redo and gesture coalescing over project snapshots"
```
