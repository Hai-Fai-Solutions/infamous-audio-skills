# Task 5 — `application`: region commands

> Task 5 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 2 · **Can run in parallel with:** 11, 16 · **Shared files:** **A** (`command.rs`, `event.rs`, `error.rs`, `session/mod.rs`)

Every region edit is a command with undo (W11, spec section 3). Region edits change only the
project, never the graph, so they **do not reload the engine**: the handler edits a clone, installs
it and records the step. A drag is a gesture (the existing `BeginGesture … EndGesture`), so it is
one step. Forward region commands never touch the engine, but `Undo`/`Redo` go through the shared
`apply_project` path which calls `engine.load(&next.graph())` — a no-op `apply_diff` in the real
engine, but `FakeEngine` counts a `Load`, so don't assert `loads()` stays flat across an undo
(round 4 review).

**Files:**
- Create: `crates/application/src/session/regions.rs`
- Modify: `crates/application/src/command.rs` (variants, `kind()` arms)
- Modify: `crates/application/src/event.rs` (`RegionAdded`, `RegionsChanged`)
- Modify: `crates/application/src/error.rs` (`InvalidRegion`)
- Modify: `crates/application/src/session/mod.rs` (`mod regions;`, dispatch arm)
- Modify: `apps/desktop/src/model/mod.rs` only if the build fails on a new variant (the model's
  `match` has a `_ => {}` arm, so it should not; Task 18 handles the events)

**Interfaces:**
- Consumes: Task 2's `Project` region methods, `Region`, `RegionId`, `RegionColour`, `RegionSpan`,
  `RegionError`.
- Produces:
  - `Command::AddRegion { start: FrameCount, end: FrameCount }`
  - `Command::RenameRegion { region: RegionId, name: String }`
  - `Command::SetRegionColour { region: RegionId, colour: RegionColour }`
  - `Command::SetRegionLooping { region: RegionId, looping: bool }`
  - `Command::SetRegionStems { region: RegionId, stems: BTreeSet<StemId> }`
  - `Command::MoveRegion { region: RegionId, start: FrameCount }`
  - `Command::ResizeRegion { region: RegionId, start: FrameCount, end: FrameCount }`
  - `Command::RemoveRegion(RegionId)`
  - `Event::RegionAdded(RegionId)` (before the `RegionsChanged` of the same command, so the UI can
    select it) and `Event::RegionsChanged(Vec<Region>)` (the whole list after every region command)
  - `AppError::InvalidRegion(#[from] RegionError)`
  - All eight have target `CommandTarget::Session` (the default arm) and a `kind()` equal to their name.

- [ ] **Step 1: Write the failing tests**

Create `crates/application/src/session/regions.rs`:

```rust
//! Region commands: named spans of the timeline (spec section 3).
//!
//! A region is project data only: it never reaches the engine, so an edit installs the edited
//! project without a graph load, and records one undo step (or none inside a gesture).

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use infamous_domain::{
        BusId, CacheKey, Channels, GraphSpec, ProjectError, RegionColour, RegionError, RegionId,
        StemId, StemMix, StemSpec, TimeMap,
    };
    use infamous_units::{FrameCount, SampleRate};

    use crate::command::{Command, CommandId};
    use crate::error::AppError;
    use crate::event::Event;
    use crate::fakes::{EngineCall, FakeEngine};
    use crate::pipeline::CommandHandler;
    use crate::session::SessionHandler;

    fn stem(id: u32) -> StemSpec {
        StemSpec {
            id: StemId(id),
            name: format!("stem{id}"),
            source: CacheKey(format!("k{id}")),
            channels: Channels::Mono,
            frames: FrameCount(1_000),
            output: BusId::Master,
            mix: StemMix::default(),
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        }
    }

    /// A session with an anonymous project of two prepared stems, 1 000 frames long.
    fn session() -> (SessionHandler<FakeEngine>, FakeEngine) {
        let engine = FakeEngine::new();
        let mut h = SessionHandler::new(engine.clone());
        let mut spec = GraphSpec::new(SampleRate(48_000));
        spec.stems = vec![stem(1), stem(2)];
        run(&mut h, Command::LoadGraph(spec)).unwrap();
        (h, engine)
    }

    fn run(h: &mut SessionHandler<FakeEngine>, c: Command) -> Result<Vec<Event>, AppError> {
        h.handle(CommandId(1), &c)
    }

    fn add(h: &mut SessionHandler<FakeEngine>, start: u64, end: u64) -> RegionId {
        let events = run(h, Command::AddRegion { start: FrameCount(start), end: FrameCount(end) }).unwrap();
        events
            .iter()
            .find_map(|e| match e {
                Event::RegionAdded(id) => Some(*id),
                _ => None,
            })
            .unwrap()
    }

    fn loads(engine: &FakeEngine) -> usize {
        engine.calls().iter().filter(|c| matches!(c, EngineCall::Load(_))).count()
    }

    #[test]
    fn adding_a_region_reports_it_and_the_whole_list() {
        let (mut h, _) = session();
        let events = run(&mut h, Command::AddRegion { start: FrameCount(0), end: FrameCount(100) }).unwrap();
        let regions = h.project().unwrap().regions().to_vec();
        assert_eq!(events[0], Event::RegionAdded(RegionId(1)));
        assert_eq!(events[1], Event::RegionsChanged(regions));
        assert!(matches!(events.last(), Some(Event::HistoryChanged { can_undo: true, .. })));
    }

    #[test]
    fn region_edits_never_reload_the_engine() {
        let (mut h, engine) = session();
        let before = loads(&engine);
        let id = add(&mut h, 0, 100);
        run(&mut h, Command::MoveRegion { region: id, start: FrameCount(200) }).unwrap();
        run(&mut h, Command::RenameRegion { region: id, name: "Verse".into() }).unwrap();
        assert_eq!(loads(&engine), before);
    }

    #[test]
    fn every_region_command_can_be_undone() {
        let (mut h, _) = session();
        let id = add(&mut h, 0, 100);
        let commands = [
            Command::RenameRegion { region: id, name: "Chorus".into() },
            Command::SetRegionColour { region: id, colour: RegionColour::new(3).unwrap() },
            Command::SetRegionLooping { region: id, looping: true },
            Command::SetRegionStems { region: id, stems: BTreeSet::from([StemId(2)]) },
            Command::MoveRegion { region: id, start: FrameCount(500) },
            Command::ResizeRegion { region: id, start: FrameCount(10), end: FrameCount(20) },
            Command::RemoveRegion(id),
        ];
        for command in commands {
            let before = h.project().unwrap().clone();
            run(&mut h, command.clone()).unwrap();
            assert_ne!(h.project().unwrap(), &before, "{} changed nothing", command.kind());
            run(&mut h, Command::Undo).unwrap();
            assert_eq!(h.project().unwrap().regions(), before.regions(), "undo of {}", command.kind());
            run(&mut h, Command::Redo).unwrap();
        }
    }

    #[test]
    fn a_move_gesture_is_one_undo_step() {
        let (mut h, _) = session();
        let id = add(&mut h, 0, 100);
        run(&mut h, Command::BeginGesture).unwrap();
        for start in [10, 20, 30, 40] {
            run(&mut h, Command::MoveRegion { region: id, start: FrameCount(start) }).unwrap();
        }
        run(&mut h, Command::EndGesture).unwrap();
        run(&mut h, Command::Undo).unwrap();
        let span = h.project().unwrap().region(id).unwrap().span;
        assert_eq!(span.start(), FrameCount(0), "one undo goes back to before the drag");
    }

    #[test]
    fn a_failed_region_command_changes_nothing() {
        let (mut h, _) = session();
        let id = add(&mut h, 0, 100);
        let before = h.project().unwrap().clone();
        assert_eq!(
            run(&mut h, Command::AddRegion { start: FrameCount(50), end: FrameCount(50) }),
            Err(AppError::InvalidRegion(RegionError::Empty))
        );
        assert!(matches!(
            run(&mut h, Command::MoveRegion { region: id, start: FrameCount(990) }),
            Err(AppError::Project(ProjectError::RegionPastEnd { .. }))
        ));
        assert_eq!(
            run(&mut h, Command::RemoveRegion(RegionId(42))),
            Err(AppError::Project(ProjectError::UnknownRegion(RegionId(42))))
        );
        assert_eq!(h.project().unwrap(), &before);
        run(&mut h, Command::Undo).unwrap();
        assert!(h.project().unwrap().regions().is_empty(), "only the add was a step");
    }

    #[test]
    fn region_commands_need_a_project() {
        let mut h = SessionHandler::new(FakeEngine::new());
        assert_eq!(
            run(&mut h, Command::AddRegion { start: FrameCount(0), end: FrameCount(1) }),
            Err(AppError::NoProject)
        );
    }

    #[test]
    fn undo_of_a_stem_removal_restores_the_region_sets() {
        let (mut h, _) = session();
        let id = add(&mut h, 0, 100);
        run(&mut h, Command::SetRegionStems { region: id, stems: BTreeSet::from([StemId(1)]) }).unwrap();
        run(&mut h, Command::RemoveStem(StemId(1))).unwrap();
        assert!(h.project().unwrap().region(id).unwrap().stems.is_empty());
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(h.project().unwrap().region(id).unwrap().stems, BTreeSet::from([StemId(1)]));
    }
}
```

If `RemoveStem` on an anonymous project needs a repository in the current code, build the session
with `.with_repository(Box::new(FakeProjectRepository::new()))` and say so in your report.

- [ ] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-application --features fakes session::regions`
Expected: FAIL to compile — `Command::AddRegion`, `Event::RegionAdded`, `AppError::InvalidRegion`
not found.

- [ ] **Step 3: Implement**

1. `command.rs`: the eight variants (documented like their neighbours), their `kind()` arms
   (`"AddRegion"` …), imports `RegionColour, RegionId` and `std::collections::BTreeSet`.
2. `event.rs`: `/// A region was created; the list follows in \`RegionsChanged\`.` `RegionAdded(RegionId)`
   and `/// The regions as they now stand, sorted by start.` `RegionsChanged(Vec<Region>)`.
3. `error.rs`: `/// A region value was refused.` `#[error("{0}")] InvalidRegion(#[from] RegionError)`.
4. `session/mod.rs`: `mod regions;` and in `dispatch`:

```rust
            Command::AddRegion { .. }
            | Command::RenameRegion { .. }
            | Command::SetRegionColour { .. }
            | Command::SetRegionLooping { .. }
            | Command::SetRegionStems { .. }
            | Command::MoveRegion { .. }
            | Command::ResizeRegion { .. }
            | Command::RemoveRegion(_) => self.handle_region(command),
```

5. `session/regions.rs`, above the tests:

```rust
use infamous_domain::{Project, RegionSpan};

use super::SessionHandler;
use crate::command::Command;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;

impl<E: AudioEngine> SessionHandler<E> {
    /// Runs one region command.
    pub(super) fn handle_region(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::NoProject)?;
        let mut events = Vec::new();
        match command {
            Command::AddRegion { start, end } => {
                let id = next.add_region(RegionSpan::new(*start, *end)?)?;
                events.push(Event::RegionAdded(id));
            }
            Command::RenameRegion { region, name } => next.rename_region(*region, name)?,
            Command::SetRegionColour { region, colour } => next.set_region_colour(*region, *colour)?,
            Command::SetRegionLooping { region, looping } => next.set_region_looping(*region, *looping)?,
            Command::SetRegionStems { region, stems } => next.set_region_stems(*region, stems.clone())?,
            Command::MoveRegion { region, start } => next.move_region(*region, *start)?,
            Command::ResizeRegion { region, start, end } => {
                next.resize_region(*region, RegionSpan::new(*start, *end)?)?;
            }
            Command::RemoveRegion(region) => {
                next.remove_region(*region)?;
            }
            other => {
                return Err(AppError::Port {
                    port: "SessionHandler",
                    message: format!("not a region command: {}", other.kind()),
                });
            }
        }
        events.push(Event::RegionsChanged(next.regions().to_vec()));
        self.install_without_engine(next);
        Ok(self.commit_edit(before, events))
    }

    /// Installs a project that differs from the current one only in data the engine never sees.
    fn install_without_engine(&mut self, next: Project) {
        self.project = Some(next);
    }
}
```

`?` on a `ProjectError` goes through `From<ProjectError> for AppError` (unknown stem → `UnknownStem`,
the rest → `Project`), and on a `RegionError` through the new `#[from]`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p infamous-application --features fakes`
Expected: PASS (all old tests and the 7 new ones).

- [ ] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/application apps/desktop
git commit -m "feat(application): region commands — add, rename, colour, loop flag, stems, move, resize, remove — with undo"
```
