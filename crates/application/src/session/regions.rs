//! Region commands: named spans of the timeline (spec section 3).
//!
//! A region is project data only: it never reaches the engine, so an edit installs the edited
//! project without a graph load, and records one undo step (or none inside a gesture).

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
            Command::SetRegionColour { region, colour } => {
                next.set_region_colour(*region, *colour)?;
            }
            Command::SetRegionLooping { region, looping } => {
                next.set_region_looping(*region, *looping)?;
            }
            Command::SetRegionStems { region, stems } => {
                next.set_region_stems(*region, stems.clone())?;
            }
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use infamous_domain::{
        BusId, CacheKey, Channels, GraphSpec, ProjectError, RegionColour, RegionError, RegionId,
        StemId, StemMix, StemSpec, TimeMap,
    };
    use infamous_units::{Db, FrameCount, SampleRate};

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
        let events = run(
            h,
            Command::AddRegion {
                start: FrameCount(start),
                end: FrameCount(end),
            },
        )
        .unwrap();
        events
            .iter()
            .find_map(|e| match e {
                Event::RegionAdded(id) => Some(*id),
                _ => None,
            })
            .unwrap()
    }

    fn loads(engine: &FakeEngine) -> usize {
        engine
            .calls()
            .iter()
            .filter(|c| matches!(c, EngineCall::Load(_)))
            .count()
    }

    #[test]
    fn adding_a_region_reports_it_and_the_whole_list() {
        let (mut h, _) = session();
        let events = run(
            &mut h,
            Command::AddRegion {
                start: FrameCount(0),
                end: FrameCount(100),
            },
        )
        .unwrap();
        let regions = h.project().unwrap().regions().to_vec();
        assert_eq!(events[0], Event::RegionAdded(RegionId(1)));
        assert_eq!(events[1], Event::RegionsChanged(regions));
        assert!(matches!(
            events.last(),
            Some(Event::HistoryChanged { can_undo: true, .. })
        ));
    }

    #[test]
    fn region_edits_never_reload_the_engine() {
        let (mut h, engine) = session();
        let before = loads(&engine);
        let id = add(&mut h, 0, 100);
        run(
            &mut h,
            Command::MoveRegion {
                region: id,
                start: FrameCount(200),
            },
        )
        .unwrap();
        run(
            &mut h,
            Command::RenameRegion {
                region: id,
                name: "Verse".into(),
            },
        )
        .unwrap();
        assert_eq!(loads(&engine), before);
    }

    #[test]
    fn every_region_command_can_be_undone() {
        let (mut h, _) = session();
        let id = add(&mut h, 0, 100);
        let commands = [
            Command::RenameRegion {
                region: id,
                name: "Chorus".into(),
            },
            Command::SetRegionColour {
                region: id,
                colour: RegionColour::new(3).unwrap(),
            },
            Command::SetRegionLooping {
                region: id,
                looping: true,
            },
            Command::SetRegionStems {
                region: id,
                stems: BTreeSet::from([StemId(2)]),
            },
            Command::MoveRegion {
                region: id,
                start: FrameCount(500),
            },
            Command::ResizeRegion {
                region: id,
                start: FrameCount(10),
                end: FrameCount(20),
            },
            Command::RemoveRegion(id),
        ];
        for command in commands {
            let before = h.project().unwrap().clone();
            run(&mut h, command.clone()).unwrap();
            assert_ne!(
                h.project().unwrap(),
                &before,
                "{} changed nothing",
                command.kind()
            );
            run(&mut h, Command::Undo).unwrap();
            assert_eq!(
                h.project().unwrap().regions(),
                before.regions(),
                "undo of {}",
                command.kind()
            );
            run(&mut h, Command::Redo).unwrap();
        }
    }

    #[test]
    fn a_move_gesture_is_one_undo_step() {
        let (mut h, _) = session();
        let id = add(&mut h, 0, 100);
        run(&mut h, Command::BeginGesture).unwrap();
        for start in [10, 20, 30, 40] {
            run(
                &mut h,
                Command::MoveRegion {
                    region: id,
                    start: FrameCount(start),
                },
            )
            .unwrap();
        }
        run(&mut h, Command::EndGesture).unwrap();
        run(&mut h, Command::Undo).unwrap();
        let span = h.project().unwrap().region(id).unwrap().span;
        assert_eq!(
            span.start(),
            FrameCount(0),
            "one undo goes back to before the drag"
        );
    }

    #[test]
    fn a_cancelled_gesture_restores_the_project_and_records_nothing() {
        let (mut h, _) = session();
        let id = add(&mut h, 0, 100);
        run(&mut h, Command::BeginGesture).unwrap();
        run(
            &mut h,
            Command::MoveRegion {
                region: id,
                start: FrameCount(300),
            },
        )
        .unwrap();
        let events = run(&mut h, Command::CancelGesture).unwrap();
        assert_eq!(
            h.project().unwrap().region(id).unwrap().span.start(),
            FrameCount(0)
        );
        assert!(events.iter().any(|e| matches!(e, Event::ProjectChanged(_))));
        run(&mut h, Command::Undo).unwrap();
        assert!(
            h.project().unwrap().regions().is_empty(),
            "the next undo removes the add, not the drag"
        );
    }

    #[test]
    fn cancel_without_a_gesture_changes_nothing() {
        let (mut h, _) = session();
        add(&mut h, 0, 100);
        let before = h.project().unwrap().clone();
        let events = run(&mut h, Command::CancelGesture).unwrap();
        assert_eq!(h.project().unwrap(), &before);
        assert_eq!(
            events,
            vec![Event::HistoryChanged {
                can_undo: true,
                can_redo: false
            }],
            "the add is still undoable and there is nothing to redo"
        );
    }

    #[test]
    fn a_cancelled_fader_drag_puts_the_engine_back() {
        let (mut h, engine) = session();
        let loads_before = loads(&engine);
        run(&mut h, Command::BeginGesture).unwrap();
        run(
            &mut h,
            Command::SetGain {
                stem: StemId(1),
                fader: Db(-12.0),
            },
        )
        .unwrap();
        run(&mut h, Command::CancelGesture).unwrap();
        // The last call **overall** must be the resync load: the last `Load` alone is
        // satisfied by the initial load of `session()` (fader 0) even when the cancel never
        // reached the engine — the SetMix(-12) of the drag would then be the real last call.
        let calls = engine.calls();
        match calls.last() {
            Some(EngineCall::Load(spec)) => assert_eq!(spec.stems[0].mix.fader, Db(0.0)),
            other => panic!("the last engine call is {other:?}, not the resync Load"),
        }
        assert_eq!(
            loads(&engine),
            loads_before + 1,
            "exactly one resync load, no more"
        );
        assert_eq!(
            h.project().unwrap().stem(StemId(1)).unwrap().mix.fader,
            Db(0.0),
            "the project is back at the gesture start"
        );
    }

    #[test]
    fn a_failed_region_command_changes_nothing() {
        let (mut h, _) = session();
        let id = add(&mut h, 0, 100);
        let before = h.project().unwrap().clone();
        assert_eq!(
            run(
                &mut h,
                Command::AddRegion {
                    start: FrameCount(50),
                    end: FrameCount(50),
                }
            ),
            Err(AppError::InvalidRegion(RegionError::Empty))
        );
        assert!(matches!(
            run(
                &mut h,
                Command::MoveRegion {
                    region: id,
                    start: FrameCount(990),
                }
            ),
            Err(AppError::Project(ProjectError::RegionPastEnd { .. }))
        ));
        assert_eq!(
            run(&mut h, Command::RemoveRegion(RegionId(42))),
            Err(AppError::Project(ProjectError::UnknownRegion(RegionId(42))))
        );
        assert_eq!(h.project().unwrap(), &before);
        run(&mut h, Command::Undo).unwrap();
        assert!(
            h.project().unwrap().regions().is_empty(),
            "only the add was a step"
        );
    }

    #[test]
    fn region_commands_need_a_project() {
        let mut h = SessionHandler::new(FakeEngine::new());
        assert_eq!(
            run(
                &mut h,
                Command::AddRegion {
                    start: FrameCount(0),
                    end: FrameCount(1),
                }
            ),
            Err(AppError::NoProject)
        );
    }

    #[test]
    fn undo_of_a_stem_removal_restores_the_region_sets() {
        let (mut h, _) = session();
        let id = add(&mut h, 0, 100);
        run(
            &mut h,
            Command::SetRegionStems {
                region: id,
                stems: BTreeSet::from([StemId(1)]),
            },
        )
        .unwrap();
        run(&mut h, Command::RemoveStem(StemId(1))).unwrap();
        assert!(h.project().unwrap().region(id).unwrap().stems.is_empty());
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(
            h.project().unwrap().region(id).unwrap().stems,
            BTreeSet::from([StemId(1)])
        );
    }
}
