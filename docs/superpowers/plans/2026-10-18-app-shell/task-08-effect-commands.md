# Task 8 — Effect commands: add, remove, move, bypass, parameters

> Task 8 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** Task 4, Task 7 · **Can run in parallel with:** none (critical path) · **Shared files (append conflicts possible):** application hot spots (command.rs, event.rs, error.rs, lib.rs, fakes.rs, session/mod.rs)

Everything that edits effect chains, as commands with undo. Three engine facts shape the design
(all verified in `crates/adapters/engine/src/engine.rs`):

1. `AudioEngine::load` diffs graphs; a stem whose `insert_slots`/`input_slots` differ gets a **new
   chain** (new plugin instances built from the slot's `kind`, `bypassed`, `params` and `state`).
   Adding, removing, moving and bypassing therefore go through `load`.
2. `set_effect_param` changes the *live* plugin only; the engine's stored graph is not updated.
3. A rebuilt plugin starts from `slot.state`, so **the project must hold the live state before any
   load that rebuilds a chain**. `capture_states` below does that; it is best-effort: a slot the
   engine cannot answer for (no plugin control, missing plugin) keeps the state the project has
   (sub-project 2 D4: a missing plugin's state survives).

Task 16 makes the engine ignore `params` and `state` when it decides whether a chain changed, so a
live parameter edit (which this task records in the project) does not rebuild chains on the next load.
Task 16 is merged: a chain is rebuilt only when the chain really changed.

**Files:**
- Create: `crates/application/src/session/effects.rs`
- Modify: `crates/domain/src/chain_edit.rs` (adds `slot_index`), `crates/application/src/{command.rs,event.rs,error.rs,lib.rs}`,
  `crates/application/src/session/{mod.rs,history.rs}`

**Interfaces:**
- Consumes: Tasks 4, 6, 7 (`Project` chain editing, `SessionHandler`, `snapshot`, `commit_edit`,
  `apply_project`), `EffectParam::slot_key` and `AudioEngine::{effect_params,set_effect_param,effect_state}`.
- Produces:
  - `Project::slot_index(&self, SlotId) -> Option<usize>`.
  - `Command::{AddEffect { target: ChainTarget, kind: EffectKind, index: Option<usize> }, RemoveEffect(SlotId), MoveEffect { slot: SlotId, index: usize }, SetEffectBypass { slot: SlotId, bypassed: bool }, SetEffectParam { slot: SlotId, param: u32, value: f64 }, GetEffectParams(SlotId)}` (target `Session`).
  - `Event::{EffectAdded { slot: SlotId, target: ChainTarget, index: usize }, EffectRemoved(SlotId), EffectMoved { slot: SlotId, index: usize }, EffectBypassChanged { slot: SlotId, bypassed: bool }, EffectParamChanged { slot: SlotId, param: EffectParam }, EffectParamsReported { slot: SlotId, params: Vec<EffectParam> }}`.
  - `AppError::NoProject` ("no project is open").
  - `SessionHandler::project_changed(&self) -> Option<Event>`: `Event::ProjectChanged` with the current
    project (Task 7's event). Every **structural** edit (chains here, stems in Task 11) appends it so the
    UI can rebuild from one snapshot instead of replaying many small events; per-slider events
    (`MixChanged`, `EffectParamChanged`) stay small and do not.
  - In `SessionHandler`: `capture_states(&mut self, &mut Project)`, `sync_params(&mut self, old: &Project, next: &Project)`,
    and `apply_project` now captures states before `load` and syncs parameters after it.

- [ ] **Step 1: `slot_index` (domain, test first)**

In `crates/domain/src/chain_edit.rs` tests add:

```rust
    #[test]
    fn slot_index_is_the_position_inside_the_chain() {
        let (mut p, s) = project_with_stem();
        let t = ChainTarget::Stem(s, ChainSection::Insert);
        p.add_slot(t, kind("a"), None).unwrap();
        let b = p.add_slot(t, kind("b"), None).unwrap();
        assert_eq!(p.slot_index(b), Some(1));
        assert_eq!(p.slot_index(SlotId(99)), None);
    }
```

Run `cargo test -p infamous-domain slot_index` (FAIL: no method), then add to `impl Project`:

```rust
    /// The position of a slot inside its chain.
    pub fn slot_index(&self, slot: SlotId) -> Option<usize> {
        self.locate(slot).map(|(_, at)| at)
    }
```

Run again: PASS.

- [ ] **Step 2: Write the failing session tests**

Append to the test module of `crates/application/src/session/mod.rs` (the imports of the test
module grow by `ChainSection`, `ChainTarget`, `EffectKind`, `EffectSlot`, `EffectState` and
`SlotId` from `infamous_domain` and by `EffectParam` from `crate::engine_ports`):

```rust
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
        let (mut h, engine) = with_compressor();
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
    }

    #[test]
    fn live_state_is_captured_before_a_structural_reload() {
        let (mut h, engine) = with_compressor();
        add(&mut h, "gain");
        match engine
            .calls()
            .into_iter()
            .rfind(|c| matches!(c, EngineCall::Load(_)))
            .unwrap()
        {
            EngineCall::Load(graph) => {
                assert_eq!(
                    graph.stems[0].insert_slots[0].state,
                    Some(EffectState::new(b"live".to_vec()))
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            slot_of(&h, 1).state,
            Some(EffectState::new(b"live".to_vec()))
        );
    }

    #[test]
    fn a_slot_the_engine_cannot_answer_for_keeps_its_stored_state() {
        let (mut h, _) = handler(); // FakeEngine knows no effect states
        run(&mut h, Command::LoadGraph(spec())).unwrap();
        add(&mut h, "clap:com.example.gone");
        // pretend the project carried a state from its file
        let mut project = h.project().unwrap().clone();
        project
            .set_slot_state(SlotId(1), Some(EffectState::new(vec![9, 9])))
            .unwrap();
        h.project = Some(project);
        add(&mut h, "gain");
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
```

- [ ] **Step 3: Run to verify they fail**

Run: `cargo test -p infamous-application session::` — Expected: FAIL to compile (`Command::AddEffect` unknown).

- [ ] **Step 4: Commands, events, error**

`command.rs`: add the six variants (doc comments in the style of the file) and their `kind()` names
(`"AddEffect"`, `"RemoveEffect"`, `"MoveEffect"`, `"SetEffectBypass"`, `"SetEffectParam"`,
`"GetEffectParams"`); they target `Session` through the `_` arm. `event.rs`: the six events from the
Interfaces block (import `ChainTarget`, `SlotId`, `EffectParam`). `error.rs`:

```rust
    /// The command needs an open project.
    #[error("no project is open")]
    NoProject,
```

- [ ] **Step 5: Implement `session/effects.rs`**

```rust
//! Effect chains: adding, removing, moving, bypassing and tuning effects.

use infamous_domain::{Project, ProjectError, SlotId};

use super::{SessionHandler, port};
use crate::command::Command;
use crate::engine_ports::AudioEngine;
use crate::error::AppError;
use crate::event::Event;

impl<E: AudioEngine> SessionHandler<E> {
    /// Edits the chains on a copy, brings the engine along with `load`, then commits and records.
    ///
    /// The edit runs on a copy of the project: when it is refused, or when the engine refuses
    /// the new graph, the project, the history and the dirty flag are all left as they were.
    fn edit_chains(
        &mut self,
        edit: impl FnOnce(&mut Project) -> Result<Vec<Event>, ProjectError>,
    ) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::NoProject)?;
        let mut events = edit(&mut next)?;
        self.apply_project(next)?;
        events.extend(self.project_changed());
        Ok(self.commit_edit(before, events))
    }

    /// The whole project as an event, for the UI to rebuild from.
    pub(super) fn project_changed(&self) -> Option<Event> {
        self.project
            .clone()
            .map(|p| Event::ProjectChanged(Box::new(p)))
    }

    /// Handles the commands that edit an effect chain.
    pub(super) fn handle_effect(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::AddEffect {
                target,
                kind,
                index,
            } => {
                let (target, kind, index) = (*target, kind.clone(), *index);
                self.edit_chains(|p| {
                    let slot = p.add_slot(target, kind, index)?;
                    let at = p.slot_index(slot).unwrap_or(0);
                    Ok(vec![Event::EffectAdded {
                        slot,
                        target,
                        index: at,
                    }])
                })
            }
            Command::RemoveEffect(slot) => {
                let slot = *slot;
                self.edit_chains(|p| {
                    p.remove_slot(slot)?;
                    Ok(vec![Event::EffectRemoved(slot)])
                })
            }
            Command::MoveEffect { slot, index } => {
                let (slot, index) = (*slot, *index);
                self.edit_chains(|p| {
                    p.move_slot(slot, index)?;
                    Ok(vec![Event::EffectMoved { slot, index }])
                })
            }
            Command::SetEffectBypass { slot, bypassed } => {
                let (slot, bypassed) = (*slot, *bypassed);
                self.edit_chains(|p| {
                    p.set_slot_bypass(slot, bypassed)?;
                    Ok(vec![Event::EffectBypassChanged { slot, bypassed }])
                })
            }
            Command::SetEffectParam { slot, param, value } => {
                self.set_effect_param(*slot, *param, *value)
            }
            Command::GetEffectParams(slot) => {
                let params = self.engine.effect_params(*slot).map_err(port)?;
                Ok(vec![Event::EffectParamsReported {
                    slot: *slot,
                    params,
                }])
            }
            other => Err(AppError::Port {
                port: "SessionHandler",
                message: format!("not an effect command: {}", other.kind()),
            }),
        }
    }

    /// Changes one parameter of a plugin effect: the live plugin first, then the project.
    fn set_effect_param(
        &mut self,
        slot: SlotId,
        param: u32,
        value: f64,
    ) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let project = self.project.as_ref().ok_or(AppError::NoProject)?;
        if project.slot(slot).is_none() {
            return Err(ProjectError::UnknownSlot(slot).into());
        }
        let changed = self
            .engine
            .set_effect_param(slot, param, value)
            .map_err(port)?;
        if let Some(project) = self.project.as_mut() {
            project.set_slot_param(slot, changed.slot_key(), changed.value as f32)?;
        }
        Ok(self.commit_edit(
            before,
            vec![Event::EffectParamChanged {
                slot,
                param: changed,
            }],
        ))
    }

    /// Copies the live state of every plugin effect into `project`; a slot the engine cannot
    /// answer for keeps the state it has (a missing plugin's state must survive).
    pub(super) fn capture_states(&mut self, project: &mut Project) {
        let plugin_slots: Vec<SlotId> = project
            .graph()
            .slots()
            .filter(|s| s.kind.plugin_id().is_some())
            .map(|s| s.id)
            .collect();
        for slot in plugin_slots {
            if let Ok(state) = self.engine.effect_state(slot) {
                // the slot exists: it came from this very project
                let _ = project.set_slot_state(slot, Some(state));
            }
        }
    }

    /// After a `load` that kept a plugin instance alive, makes its live parameters match `next`
    /// wherever `old` and `next` differ (undo and redo of parameter edits). A key `next` does
    /// not have goes back to the plugin's default. Failures are logged, not fatal.
    pub(super) fn sync_params(&mut self, old: &Project, next: &Project) {
        for slot in next
            .graph()
            .slots()
            .filter(|s| s.kind.plugin_id().is_some())
        {
            let Some(before) = old.slot(slot.id).filter(|b| b.kind == slot.kind) else {
                continue;
            };
            if before.params == slot.params {
                continue;
            }
            let Ok(params) = self.engine.effect_params(slot.id) else {
                continue;
            };
            for param in params {
                let key = param.slot_key();
                let (was, wanted) = (before.params.get(&key), slot.params.get(&key));
                if was == wanted {
                    continue;
                }
                let value = wanted.map_or(param.default, |v| f64::from(*v));
                if let Err(error) = self.engine.set_effect_param(slot.id, param.id, value) {
                    tracing::warn!(slot = slot.id.0, param = param.id, %error, "could not restore a parameter");
                }
            }
        }
    }
}
```

In `session/mod.rs`: add `mod effects;` and in `handle` an arm
`Command::AddEffect { .. } | Command::RemoveEffect(_) | Command::MoveEffect { .. } | Command::SetEffectBypass { .. } | Command::SetEffectParam { .. } | Command::GetEffectParams(_) => self.handle_effect(command),`
before the `other =>` arm.

Rewrite `apply_project` in `session/history.rs`:

```rust
    /// Makes `next` the project and brings the engine in step; returns the replaced project.
    ///
    /// The engine is asked first: when it refuses the new graph, the project, the history and
    /// the dirty flag are all left as they were. The live state of the plugin effects is
    /// captured before the load, so a chain that is rebuilt starts from the state the plugin
    /// really has, and the parameters of a plugin that stayed alive are restored afterwards.
    pub(super) fn apply_project(&mut self, mut next: Project) -> Result<Project, AppError> {
        let Some(current) = self.project.clone() else {
            return Err(AppError::NoProject);
        };
        self.capture_states(&mut next);
        if let Err(error) = self.engine.load(&next.graph()) {
            // The engine kept its old graph: the project goes back where it was.
            return Err(port(error));
        }
        if current.loop_region() != next.loop_region()
            && let Err(error) = self.engine.set_loop(next.loop_region())
        {
            // The graph is already in; a loop that cannot be set is reported, not fatal.
            tracing::warn!(%error, "the engine did not accept the restored loop region");
        }
        self.sync_params(&current, &next);
        self.project = Some(next);
        Ok(current)
    }
```

(`Project::graph()` of `next` must not move out of it before `self.project = Some(next)`: it takes
`&self`, fine.)

The project is **cloned**, not taken out of `self`, so a refused load leaves the project exactly
where it was — there is no put-back to get wrong. A command that fails changes nothing: the
project, the history, the engine and the dirty flag all stay as they were.

- [ ] **Step 6: Run to verify they pass**

Run: `cargo test -p infamous-application && cargo test -p infamous-domain` — Expected: all pass.
If `a_parameter_drag_is_one_undo_step_and_undo_restores_the_plugin` fails on the final assertion,
check that `sync_params` sees `old` = the project *before* `apply_project` replaced it (that is why
`apply_project` clones `current` first).

- [ ] **Step 7: Gate and commit**

```bash
mise run rs-check
git add -A crates
git commit -m "feat(application): effect chain and parameter commands with undo"
```
