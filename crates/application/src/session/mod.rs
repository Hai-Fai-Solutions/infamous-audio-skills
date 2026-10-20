//! The session: the open project, the engine and everything that edits them.
//!
//! One handler owns the [`Project`] (the source of truth, spec S1) and keeps the engine in step
//! with it. Later tasks add the undo history, effects, the project lifecycle, jobs and export as
//! sibling modules.

mod effects;
mod history;
mod mix;

use infamous_domain::Project;

use crate::command::{Command, CommandId};
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;
use crate::history::History;
use crate::pipeline::CommandHandler;
use crate::ports::PortError;

/// Holds the open project and drives the engine.
pub struct SessionHandler<E> {
    engine: E,
    project: Option<Project>,
    history: History,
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
            history: History::new(),
        }
    }

    /// The open project, if any.
    pub fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }

    /// The state to record if the coming edit succeeds; none while a gesture records for us.
    pub(super) fn snapshot(&self) -> Option<Project> {
        if self.history.in_gesture() {
            None
        } else {
            self.project.clone()
        }
    }

    /// Records `before` (when there is one) and appends the history state to `events`.
    pub(super) fn commit_edit(
        &mut self,
        before: Option<Project>,
        mut events: Vec<Event>,
    ) -> Vec<Event> {
        if let Some(before) = before {
            self.history.record(before);
        }
        events.push(self.history_event());
        events
    }

    /// The undo and redo availability, as the events report it.
    pub(super) fn history_event(&self) -> Event {
        Event::HistoryChanged {
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
        }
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
            Command::GetEngineHealth => Ok(vec![Event::EngineHealthReported(self.engine.health())]),
            Command::AddEffect { .. }
            | Command::RemoveEffect(_)
            | Command::MoveEffect { .. }
            | Command::SetEffectBypass { .. }
            | Command::SetEffectParam { .. }
            | Command::GetEffectParams(_) => self.handle_effect(command),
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
    use crate::engine_ports::EffectParam;
    use crate::fakes::{EngineCall, FakeEngine};
    use infamous_domain::{
        BusId, CacheKey, ChainSection, ChainTarget, Channels, EffectKind, EffectSlot, EffectState,
        GraphError, GraphSpec, ProjectError, SlotId, StemId, StemMix, StemSpec, TimeMap,
    };
    use infamous_units::{Db, FrameCount, SampleRate};

    /// A stem with the given id.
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

    fn spec() -> GraphSpec {
        let mut g = GraphSpec::new(SampleRate(48_000));
        g.stems.push(stem(1));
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
    fn a_graph_with_stems_out_of_order_never_reaches_the_engine() {
        let (mut h, engine) = handler();
        let mut g = spec();
        g.stems.push(stem(2));
        // The stems are not in ascending id order. `GraphSpec::validate` accepts that (it only
        // checks limits, unique ids and the mix values), but `Project::from_graph` refuses it,
        // so this is the refusal that only the project model can make.
        g.stems.swap(0, 1);
        assert!(g.validate().is_ok());
        assert_eq!(
            run(&mut h, Command::LoadGraph(g)),
            Err(AppError::Project(ProjectError::StemsOutOfOrder))
        );
        // The engine never saw the refused graph, and no project is open.
        assert!(
            !engine
                .calls()
                .iter()
                .any(|call| matches!(call, EngineCall::Load(_)))
        );
        assert!(h.project().is_none());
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
            Err(AppError::NoProject)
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
            vec![
                Event::SafetyLimiterChanged(false),
                Event::HistoryChanged {
                    can_undo: false,
                    can_redo: false
                }
            ]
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

    fn fader(h: &SessionHandler<FakeEngine>, stem: u32) -> Db {
        h.project().unwrap().stem(StemId(stem)).unwrap().mix.fader
    }

    fn set_gain(h: &mut SessionHandler<FakeEngine>, db: f32) {
        run(
            h,
            Command::SetGain {
                stem: StemId(1),
                fader: Db(db),
            },
        )
        .unwrap();
    }

    #[test]
    fn a_mix_change_can_be_undone_and_redone() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        set_gain(&mut h, -6.0);
        let events = run(&mut h, Command::Undo).unwrap();
        assert!(events.contains(&Event::HistoryChanged {
            can_undo: false,
            can_redo: true
        }));
        assert_eq!(fader(&h, 1), Db(0.0));
        run(&mut h, Command::Redo).unwrap();
        assert_eq!(fader(&h, 1), Db(-6.0));
    }

    #[test]
    fn every_recording_command_reports_the_history_state() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = run(
            &mut h,
            Command::Mute {
                stem: StemId(1),
                muted: true,
            },
        )
        .unwrap();
        assert_eq!(
            events.last(),
            Some(&Event::HistoryChanged {
                can_undo: true,
                can_redo: false
            })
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
        assert!(ended.contains(&Event::HistoryChanged {
            can_undo: true,
            can_redo: false
        }));
        assert_eq!(fader(&h, 1), Db(-5.0));
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(fader(&h, 1), Db(0.0));
        let again = run(&mut h, Command::Undo).unwrap();
        assert_eq!(
            again,
            vec![Event::HistoryChanged {
                can_undo: false,
                can_redo: true
            }]
        );
    }

    #[test]
    fn a_gesture_that_changed_nothing_records_nothing() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        run(&mut h, Command::BeginGesture).unwrap();
        let events = run(&mut h, Command::EndGesture).unwrap();
        assert_eq!(
            events,
            vec![Event::HistoryChanged {
                can_undo: false,
                can_redo: false
            }]
        );
    }

    #[test]
    fn a_new_edit_after_an_undo_clears_redo() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        set_gain(&mut h, -6.0);
        run(&mut h, Command::Undo).unwrap();
        set_gain(&mut h, -2.0);
        let events = run(&mut h, Command::Redo).unwrap();
        assert_eq!(
            events,
            vec![Event::HistoryChanged {
                can_undo: true,
                can_redo: false
            }]
        );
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
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ProjectChanged(p) if **p == *h.project().unwrap()))
        );
    }

    #[test]
    fn a_failed_engine_load_keeps_the_history() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        set_gain(&mut h, -6.0);
        engine.fail_with("device lost");
        assert!(matches!(
            run(&mut h, Command::Undo),
            Err(AppError::Port { .. })
        ));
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
        assert_eq!(
            events,
            vec![Event::HistoryChanged {
                can_undo: false,
                can_redo: false
            }]
        );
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

    /// The insert chain of the only stem of `spec()`.
    fn insert() -> ChainTarget {
        ChainTarget::Stem(StemId(1), ChainSection::Insert)
    }

    /// Adds an effect of `kind` to the insert chain and reports the events.
    fn add(h: &mut SessionHandler<FakeEngine>, kind: &str) -> Vec<Event> {
        run(
            h,
            Command::AddEffect {
                target: insert(),
                kind: EffectKind(kind.into()),
                index: None,
            },
        )
        .unwrap()
    }

    /// The one parameter the fake compressor plugin has.
    fn threshold() -> EffectParam {
        EffectParam {
            id: 7,
            name: "Threshold".into(),
            module: String::new(),
            min: -60.0,
            max: 0.0,
            default: -18.0,
            value: -18.0,
            text: "-18 dB".into(),
            stepped: false,
        }
    }

    /// A handler with one plugin effect (slot 1) that the fake engine knows about.
    fn with_compressor() -> (SessionHandler<FakeEngine>, FakeEngine) {
        let engine = FakeEngine::new()
            .with_effect_params(SlotId(1), vec![threshold()])
            .with_effect_state(SlotId(1), b"live".to_vec());
        let mut h = SessionHandler::new(engine.clone());
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        add(&mut h, "clap:com.hai-fai.infamous.compressor");
        (h, engine)
    }

    /// The slot with `id` as the project holds it.
    fn slot_of(h: &SessionHandler<FakeEngine>, id: u32) -> EffectSlot {
        h.project().unwrap().slot(SlotId(id)).unwrap().clone()
    }

    #[test]
    fn adding_an_effect_reloads_the_graph_and_reports_the_slot() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let events = add(&mut h, "gain");
        assert_eq!(
            events[0],
            Event::EffectAdded {
                slot: SlotId(1),
                target: insert(),
                index: 0
            }
        );
        match engine.calls().into_iter().last().unwrap() {
            EngineCall::Load(graph) => assert_eq!(graph.stems[0].insert_slots.len(), 1),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn an_undo_does_not_hand_out_an_id_that_was_used_before() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let first = add(&mut h, "gain");
        assert_eq!(
            first[0],
            Event::EffectAdded {
                slot: SlotId(1),
                target: insert(),
                index: 0
            }
        );
        run(&mut h, Command::Undo).unwrap();
        // The id of the effect that was undone is not handed out again: a new effect would
        // inherit the state file of the old one (`plugin-state/<slot-id>.bin`).
        let second = add(&mut h, "gain");
        assert_eq!(
            second[0],
            Event::EffectAdded {
                slot: SlotId(2),
                target: insert(),
                index: 0
            }
        );
        assert!(h.project().unwrap().slot(SlotId(1)).is_none());
    }

    #[test]
    fn structural_edits_report_the_whole_project_but_parameter_changes_do_not() {
        let (mut h, _) = with_compressor();
        let events = add(&mut h, "gain");
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ProjectChanged(p) if **p == *h.project().unwrap()))
        );
        let events = run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: -30.0,
            },
        )
        .unwrap();
        assert!(!events.iter().any(|e| matches!(e, Event::ProjectChanged(_))));
    }

    #[test]
    fn adding_to_a_full_chain_fails_and_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        for _ in 0..8 {
            add(&mut h, "gain");
        }
        let calls = engine.calls().len();
        let err = run(
            &mut h,
            Command::AddEffect {
                target: insert(),
                kind: EffectKind("gain".into()),
                index: None,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Project(infamous_domain::ProjectError::TooManySlots { .. })
        ));
        assert_eq!(engine.calls().len(), calls);
        assert_eq!(
            h.project()
                .unwrap()
                .stem(StemId(1))
                .unwrap()
                .insert_slots
                .len(),
            8
        );
    }

    #[test]
    fn an_effect_can_be_moved_bypassed_and_removed() {
        let (mut h, _) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        add(&mut h, "a");
        add(&mut h, "b");
        let moved = run(
            &mut h,
            Command::MoveEffect {
                slot: SlotId(1),
                index: 1,
            },
        )
        .unwrap();
        assert_eq!(
            moved[0],
            Event::EffectMoved {
                slot: SlotId(1),
                index: 1
            }
        );
        assert_eq!(h.project().unwrap().slot_index(SlotId(1)), Some(1));
        let bypassed = run(
            &mut h,
            Command::SetEffectBypass {
                slot: SlotId(2),
                bypassed: true,
            },
        )
        .unwrap();
        assert_eq!(
            bypassed[0],
            Event::EffectBypassChanged {
                slot: SlotId(2),
                bypassed: true
            }
        );
        assert!(slot_of(&h, 2).bypassed);
        let removed = run(&mut h, Command::RemoveEffect(SlotId(1))).unwrap();
        assert_eq!(removed[0], Event::EffectRemoved(SlotId(1)));
        assert!(h.project().unwrap().slot(SlotId(1)).is_none());
    }

    #[test]
    fn an_unknown_slot_is_an_error_and_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        let calls = engine.calls().len();
        for command in [
            Command::RemoveEffect(SlotId(99)),
            Command::SetEffectBypass {
                slot: SlotId(99),
                bypassed: true,
            },
            Command::MoveEffect {
                slot: SlotId(99),
                index: 0,
            },
            Command::SetEffectParam {
                slot: SlotId(99),
                param: 1,
                value: 0.0,
            },
        ] {
            assert_eq!(
                run(&mut h, command).unwrap_err(),
                AppError::Project(infamous_domain::ProjectError::UnknownSlot(SlotId(99)))
            );
        }
        assert_eq!(engine.calls().len(), calls);
    }

    #[test]
    fn effects_need_a_project() {
        let (mut h, _) = handler();
        assert_eq!(
            run(
                &mut h,
                Command::AddEffect {
                    target: ChainTarget::Master,
                    kind: EffectKind("g".into()),
                    index: None,
                }
            )
            .unwrap_err(),
            AppError::NoProject
        );
    }

    #[test]
    fn reading_the_parameters_of_an_effect_needs_a_project() {
        let (mut h, _) = handler();
        assert_eq!(
            run(&mut h, Command::GetEffectParams(SlotId(1))).unwrap_err(),
            AppError::NoProject
        );
    }

    #[test]
    fn an_engine_that_refuses_the_load_changes_nothing() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        add(&mut h, "gain");
        let calls = engine.calls().len();
        engine.fail_with("device lost");
        let err = run(
            &mut h,
            Command::AddEffect {
                target: insert(),
                kind: EffectKind("gain".into()),
                index: None,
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
        // The project is unchanged: the refused effect is not in it.
        assert_eq!(
            h.project()
                .unwrap()
                .stem(StemId(1))
                .unwrap()
                .insert_slots
                .len(),
            1
        );
        // The engine was not asked again.
        assert_eq!(engine.calls().len(), calls);
        // And the refused effect is not in the history: the undo removes the effect that
        // was added before it.
        engine.clear_failure();
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(
            h.project()
                .unwrap()
                .stem(StemId(1))
                .unwrap()
                .insert_slots
                .len(),
            0
        );
    }

    #[test]
    fn undo_of_an_added_effect_removes_it_from_the_engine() {
        let (mut h, engine) = handler();
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        add(&mut h, "gain");
        run(&mut h, Command::Undo).unwrap();
        match engine.calls().into_iter().last().unwrap() {
            EngineCall::Load(graph) => assert!(graph.stems[0].insert_slots.is_empty()),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn an_undo_reports_the_project_as_it_stands() {
        let (mut h, engine) = with_compressor();
        engine.set_effect_state(SlotId(1), b"newer".to_vec());
        add(&mut h, "gain");
        let events = run(&mut h, Command::Undo).unwrap();
        let reported = events
            .iter()
            .find_map(|e| match e {
                Event::ProjectChanged(p) => Some((**p).clone()),
                _ => None,
            })
            .unwrap();
        // The event carries the project as it stands, not the snapshot the undo took: the
        // state of the plugin is the live one.
        assert_eq!(reported, *h.project().unwrap());
        assert_eq!(
            reported.slot(SlotId(1)).unwrap().state,
            Some(EffectState::new(b"newer".to_vec()))
        );
    }

    #[test]
    fn a_parameter_change_goes_to_the_engine_and_is_remembered_in_the_slot() {
        let (mut h, engine) = with_compressor();
        let events = run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: -30.0,
            },
        )
        .unwrap();
        assert!(
            matches!(&events[0], Event::EffectParamChanged { slot, param } if *slot == SlotId(1) && param.value == -30.0)
        );
        assert!(engine.calls().contains(&EngineCall::SetEffectParam {
            slot: SlotId(1),
            param: 7,
            value: -30.0
        }));
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), Some(&-30.0));
    }

    #[test]
    fn a_parameter_drag_is_one_undo_step_and_undo_restores_the_plugin() {
        let (mut h, mut engine) = with_compressor();
        run(&mut h, Command::BeginGesture).unwrap();
        for v in [-20.0, -30.0, -40.0] {
            run(
                &mut h,
                Command::SetEffectParam {
                    slot: SlotId(1),
                    param: 7,
                    value: v,
                },
            )
            .unwrap();
        }
        run(&mut h, Command::EndGesture).unwrap();
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), Some(&-40.0));
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), None);
        assert_eq!(
            engine.calls().into_iter().last().unwrap(),
            EngineCall::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: -18.0
            } // the plugin's default
        );
        // The plugin really holds the default again, not just the call that asked for it.
        assert_eq!(engine.effect_params(SlotId(1)).unwrap()[0].value, -18.0);
    }

    #[test]
    fn a_non_finite_parameter_is_refused_before_the_engine_is_told() {
        let (mut h, engine) = with_compressor();
        let calls = engine.calls().len();
        let err = run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: f64::NAN,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Project(ProjectError::NonFiniteValue)
        ));
        // The engine was not asked: a command that fails changes nothing.
        assert_eq!(engine.calls().len(), calls);
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), None);
    }

    #[test]
    fn a_parameter_the_project_cannot_hold_is_refused_before_the_engine_is_told() {
        let (mut h, engine) = with_compressor();
        let calls = engine.calls().len();
        let err = run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: 1e300,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Project(ProjectError::NonFiniteValue)
        ));
        assert_eq!(engine.calls().len(), calls);
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), None);
    }

    #[test]
    fn a_plugin_that_reports_an_unstorable_value_leaves_the_engine_and_the_project_in_step() {
        let (mut h, mut engine) = with_compressor();
        // The plugin answers with a value the project cannot hold.
        engine.report_effect_param_once(SlotId(1), 7, f64::NAN);
        let err = run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: -30.0,
            },
        )
        .unwrap_err();
        assert!(matches!(
            err,
            AppError::Project(ProjectError::NonFiniteValue)
        ));
        // The project keeps the value it had ...
        assert_eq!(slot_of(&h, 1).params.get("Threshold"), None);
        // ... and the plugin was put back where it was.
        assert_eq!(engine.effect_params(SlotId(1)).unwrap()[0].value, -18.0);
    }

    #[test]
    fn a_parameter_change_does_not_rebuild_the_graph() {
        let (mut h, engine) = with_compressor();
        let loads = |engine: &FakeEngine| {
            engine
                .calls()
                .iter()
                .filter(|call| matches!(call, EngineCall::Load(_)))
                .count()
        };
        let before = loads(&engine);
        run(
            &mut h,
            Command::SetEffectParam {
                slot: SlotId(1),
                param: 7,
                value: -30.0,
            },
        )
        .unwrap();
        // A slider tick must not rebuild the chain: the engine is not loaded again.
        assert_eq!(loads(&engine), before);
        // A structural edit does rebuild it.
        add(&mut h, "gain");
        assert_eq!(loads(&engine), before + 1);
    }

    #[test]
    fn live_state_is_captured_before_a_structural_reload() {
        let (mut h, engine) = with_compressor();
        // The plugin writes new state while the session is open.
        engine.set_effect_state(SlotId(1), b"newer".to_vec());
        add(&mut h, "gain");
        match engine
            .calls()
            .into_iter()
            .rfind(|c| matches!(c, EngineCall::Load(_)))
            .unwrap()
        {
            EngineCall::Load(graph) => {
                // The graph the engine got holds the state the plugin wrote last: a state
                // captured after the load would be lost when the chain is rebuilt.
                assert_eq!(
                    graph.stems[0].insert_slots[0].state,
                    Some(EffectState::new(b"newer".to_vec()))
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            slot_of(&h, 1).state,
            Some(EffectState::new(b"newer".to_vec()))
        );
    }

    #[test]
    fn the_state_of_a_removed_effect_survives_an_undo_of_the_removal() {
        let (mut h, engine) = with_compressor();
        engine.set_effect_state(SlotId(1), b"newer".to_vec());
        run(&mut h, Command::RemoveEffect(SlotId(1))).unwrap();
        assert!(h.project().unwrap().slot(SlotId(1)).is_none());
        // The undo brings the effect back with the state the plugin wrote last.
        run(&mut h, Command::Undo).unwrap();
        assert_eq!(
            slot_of(&h, 1).state,
            Some(EffectState::new(b"newer".to_vec()))
        );
    }

    #[test]
    fn a_slot_the_engine_cannot_answer_for_keeps_its_stored_state() {
        let (mut h, engine) = handler(); // FakeEngine knows no effect states
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        add(&mut h, "clap:com.example.gone");
        // The plugin writes its state, and the project takes it over.
        engine.set_effect_state(SlotId(1), vec![9, 9]);
        add(&mut h, "gain");
        assert_eq!(slot_of(&h, 1).state, Some(EffectState::new(vec![9, 9])));
        // The plugin disappears: the engine cannot answer for it any more.
        engine.forget_effect(SlotId(1));
        add(&mut h, "other");
        // The state the project holds is the only one left, and it survives.
        assert_eq!(slot_of(&h, 1).state, Some(EffectState::new(vec![9, 9])));
    }

    #[test]
    fn get_effect_params_reports_what_the_engine_lists() {
        let (mut h, _) = with_compressor();
        let events = run(&mut h, Command::GetEffectParams(SlotId(1))).unwrap();
        assert_eq!(
            events,
            vec![Event::EffectParamsReported {
                slot: SlotId(1),
                params: vec![threshold()],
            }]
        );
        assert!(matches!(
            run(&mut h, Command::GetEffectParams(SlotId(5))),
            Err(AppError::Port {
                port: "AudioEngine",
                ..
            })
        ));
    }
}
