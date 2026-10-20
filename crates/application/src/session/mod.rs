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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{EngineCall, FakeEngine};
    use infamous_domain::{
        BusId, CacheKey, Channels, GraphError, GraphSpec, StemId, StemMix, StemSpec, TimeMap,
    };
    use infamous_units::{Db, FrameCount, SampleRate};

    fn spec() -> GraphSpec {
        let mut g = GraphSpec::new(SampleRate(48_000));
        g.stems.push(StemSpec {
            id: StemId(1),
            name: "kick".into(),
            source: CacheKey("k".into()),
            channels: Channels::Mono,
            frames: FrameCount(1_000),
            output: BusId::Master,
            mix: StemMix::default(),
            input_slots: vec![],
            insert_slots: vec![],
            time_map: TimeMap::identity(),
        });
        g
    }

    fn handler() -> (SessionHandler<FakeEngine>, FakeEngine) {
        let engine = FakeEngine::new();
        (SessionHandler::new(engine.clone()), engine)
    }

    fn run(h: &mut SessionHandler<FakeEngine>, c: Command) -> Result<Vec<Event>, AppError> {
        h.handle(CommandId(1), &c)
    }

    #[test]
    fn loading_a_valid_graph_reaches_the_engine() {
        let (mut h, engine) = handler();
        let events = run(&mut h, Command::LoadGraph(spec())).unwrap();
        assert_eq!(events, vec![Event::GraphLoaded { stems: 1 }]);
        assert!(matches!(engine.calls().as_slice(), [EngineCall::Load(_)]));
    }

    #[test]
    fn an_invalid_graph_is_rejected_before_the_engine() {
        let (mut h, engine) = handler();
        let mut g = spec();
        g.stems[0].mix.pan = 2.0;
        assert!(matches!(
            run(&mut h, Command::LoadGraph(g)),
            Err(AppError::InvalidGraph(_))
        ));
        assert!(engine.calls().is_empty());
    }

    #[test]
    fn mix_commands_update_the_stem_and_notify() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = run(
            &mut h,
            Command::SetPan {
                stem: StemId(1),
                pan: -0.4,
            },
        )
        .unwrap();
        let mix = match &events[0] {
            Event::MixChanged { stem, mix } => {
                assert_eq!(*stem, StemId(1));
                *mix
            }
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(mix.pan, -0.4);
        run(
            &mut h,
            Command::SetGain {
                stem: StemId(1),
                fader: Db(-3.0),
            },
        )
        .unwrap();
        run(
            &mut h,
            Command::Solo {
                stem: StemId(1),
                solo: true,
            },
        )
        .unwrap();
        let last = engine.calls().into_iter().last().unwrap();
        match last {
            EngineCall::SetMix(id, m) => {
                assert_eq!(id, StemId(1));
                assert_eq!((m.pan, m.fader, m.solo), (-0.4, Db(-3.0), true));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn pan_out_of_range_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let before = engine.calls().len();
        assert!(matches!(
            run(
                &mut h,
                Command::SetPan {
                    stem: StemId(1),
                    pan: 1.5
                }
            ),
            Err(AppError::InvalidGraph(_))
        ));
        assert_eq!(engine.calls().len(), before);
    }

    #[test]
    fn non_finite_gain_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let before = engine.calls().len();
        let err = run(
            &mut h,
            Command::SetGain {
                stem: StemId(1),
                fader: Db(f32::NAN),
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::InvalidGraph(GraphError::NonFiniteMix(_))
        ));
        assert_eq!(engine.calls().len(), before);
        // The stored mix did not change: a follow-up event shows the default fader.
        let events = run(
            &mut h,
            Command::Mute {
                stem: StemId(1),
                muted: true,
            },
        )
        .unwrap();
        match &events[0] {
            Event::MixChanged { mix, .. } => assert_eq!(mix.fader, Db::default()),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn overflowing_gain_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let before = engine.calls().len();
        let err = run(
            &mut h,
            Command::SetGain {
                stem: StemId(1),
                fader: Db(800.0),
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::InvalidGraph(GraphError::NonFiniteMix(_))
        ));
        assert_eq!(engine.calls().len(), before);
    }

    #[test]
    fn unknown_stems_and_missing_graph_are_errors() {
        let (mut h, _) = handler();
        assert_eq!(
            run(
                &mut h,
                Command::Mute {
                    stem: StemId(1),
                    muted: true
                }
            ),
            Err(AppError::UnknownStem(StemId(1)))
        );
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        assert_eq!(
            run(
                &mut h,
                Command::Mute {
                    stem: StemId(9),
                    muted: true
                }
            ),
            Err(AppError::UnknownStem(StemId(9)))
        );
    }

    #[test]
    fn transport_commands_map_to_events() {
        let (mut h, engine) = handler();
        assert_eq!(run(&mut h, Command::Play).unwrap(), vec![Event::Played]);
        assert_eq!(run(&mut h, Command::Pause).unwrap(), vec![Event::Paused]);
        assert_eq!(
            run(&mut h, Command::Seek(FrameCount(480))).unwrap(),
            vec![Event::Sought(FrameCount(480))]
        );
        assert_eq!(
            run(&mut h, Command::SetSafetyLimiter(false)).unwrap(),
            vec![Event::SafetyLimiterChanged(false)]
        );
        assert_eq!(engine.calls().len(), 4);
    }

    #[test]
    fn engine_failures_become_port_errors_and_leave_state_alone() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        engine.fail_with("device lost");
        let err = run(
            &mut h,
            Command::SetPan {
                stem: StemId(1),
                pan: 0.5,
            },
        )
        .unwrap_err();
        assert_eq!(
            err,
            AppError::Port {
                port: "AudioEngine",
                message: "device lost".into()
            }
        );
        // The stored mix did not change: a later valid command starts from pan 0.
        engine.clear_failure();
        let events = run(
            &mut h,
            Command::Mute {
                stem: StemId(1),
                muted: true,
            },
        )
        .unwrap();
        match &events[0] {
            Event::MixChanged { mix, .. } => assert_eq!(mix.pan, 0.0),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn health_is_reported_from_the_engine() {
        let (mut h, _) = handler();
        let events = run(&mut h, Command::GetEngineHealth).unwrap();
        assert!(matches!(
            events.as_slice(),
            [Event::EngineHealthReported(_)]
        ));
    }
}
