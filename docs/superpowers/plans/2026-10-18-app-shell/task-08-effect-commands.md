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
4. `History` stores whole-`Project` snapshots, and a `Project` carries the id counters
   (`next_stem_id`, `next_slot_id`). An undo installs an older snapshot, so the counters would
   roll back and **hand out an id that was used before** — and the state of a plugin lives in
   `plugin-state/<slot-id>.bin`, so the new effect would inherit the old one's state file. The
   counters are therefore raised (`Project::keep_ids_above`) whenever a snapshot is installed.

Task 16 makes the engine ignore `params` and `state` when it decides whether a chain changed, so a
live parameter edit (which this task records in the project) does not rebuild chains on the next load.
Task 16 is merged: a chain is rebuilt only when the chain really changed.

**Files:**
- Create: `crates/application/src/session/effects.rs`
- Modify: `crates/domain/src/chain_edit.rs` (adds `slot_index`), `crates/domain/src/project.rs`
  (adds `keep_ids_above`), `crates/application/src/{command.rs,event.rs,error.rs,lib.rs,fakes.rs}`,
  `crates/application/src/session/{mod.rs,history.rs,mix.rs}`

**Interfaces:**
- Consumes: Tasks 4, 6, 7 (`Project` chain editing, `SessionHandler`, `snapshot`, `commit_edit`,
  `apply_project`), `EffectParam::slot_key` and `AudioEngine::{effect_params,set_effect_param,effect_state}`.
- Produces:
  - `Project::slot_index(&self, SlotId) -> Option<usize>`.
  - `Project::keep_ids_above(&mut self, other: &Project)`: raises the id counters of the
    project to at least the counters of `other`. The counters of a session are monotonic: an
    undo may raise them, never lower them.
  - `Command::{AddEffect { target: ChainTarget, kind: EffectKind, index: Option<usize> }, RemoveEffect(SlotId), MoveEffect { slot: SlotId, index: usize }, SetEffectBypass { slot: SlotId, bypassed: bool }, SetEffectParam { slot: SlotId, param: u32, value: f64 }, GetEffectParams(SlotId)}` (target `Session`).
  - `Event::{EffectAdded { slot: SlotId, target: ChainTarget, index: usize }, EffectRemoved(SlotId), EffectMoved { slot: SlotId, index: usize }, EffectBypassChanged { slot: SlotId, bypassed: bool }, EffectParamChanged { slot: SlotId, param: EffectParam }, EffectParamsReported { slot: SlotId, params: Vec<EffectParam> }}`.
  - `AppError::NoProject` ("no project is open"). Every command that needs an open project
    reports it — a mix edit without a project, a parameter edit without a project and
    `GetEffectParams` without a project — never a `Port` error and never `UnknownStem`.
  - `SessionHandler::project_changed(&self) -> Option<Event>`: `Event::ProjectChanged` with the current
    project (Task 7's event). Every **structural** edit (chains here, stems in Task 11) appends it so the
    UI can rebuild from one snapshot instead of replaying many small events; per-slider events
    (`MixChanged`, `EffectParamChanged`) stay small and do not. An undo and a redo append it too, and
    it carries the project **as it stands** (the state of a plugin is the live one), not the snapshot
    the undo took.
  - In `SessionHandler`: `capture_states(&mut self, &mut Project)`, `sync_params(&mut self, old: &Project, next: &Project)`,
    and `apply_project` now raises the id counters, captures states before `load` and syncs
    parameters after it.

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

- [ ] **Step 1b: `keep_ids_above` (domain, test first)**

The id counters of a session are monotonic (see fact 4 above): an undo installs an older
snapshot, and the counters of that snapshot must not roll back. In `crates/domain/src/project.rs`
tests add:

```rust
    #[test]
    fn the_id_counters_stay_above_the_ones_of_an_older_snapshot() {
        let mut p = project();
        let a = p.add_stem("a".into(), StemSource::default()).unwrap();
        p.set_prepared(a, prepared("ka")).unwrap();
        let first = p
            .add_slot(
                ChainTarget::Stem(a, ChainSection::Insert),
                EffectKind("gain".into()),
                None,
            )
            .unwrap();
        let older = p.clone();
        // The session moves on: a stem and an effect are added.
        let b = p.add_stem("b".into(), StemSource::default()).unwrap();
        let second = p
            .add_slot(
                ChainTarget::Stem(a, ChainSection::Insert),
                EffectKind("lowpass".into()),
                None,
            )
            .unwrap();
        assert_eq!((b, second), (StemId(2), SlotId(2)));

        // Without the raise, the older snapshot hands out the very ids that are in use.
        let mut careless = older.clone();
        assert_eq!(
            careless
                .add_stem("c".into(), StemSource::default())
                .unwrap(),
            StemId(2)
        );

        // An undo raises the counters of the snapshot it installs.
        let mut restored = older.clone();
        restored.keep_ids_above(&p);
        let c = restored
            .add_stem("c".into(), StemSource::default())
            .unwrap();
        let third = restored
            .add_slot(
                ChainTarget::Stem(a, ChainSection::Insert),
                EffectKind("comp".into()),
                None,
            )
            .unwrap();
        assert_eq!(c, StemId(3));
        assert_eq!(third, SlotId(3));
        assert_ne!(third, first);
        assert_ne!(third, second);
    }
```

Run `cargo test -p infamous-domain the_id_counters_stay_above` (FAIL: no method), then add to
`impl Project` in `crates/domain/src/project.rs`:

```rust
    /// Raises the id counters so that they stay above every id `other` handed out.
    ///
    /// The counters of a session are monotonic: an undo that installs an older snapshot must
    /// not hand out an id that was used before, or a new effect would inherit the state file
    /// of the effect that once had the id (the state of a plugin lives in
    /// `plugin-state/<slot-id>.bin`). The higher of the two counters wins, so an undo can
    /// only ever raise the counters, never lower them.
    pub fn keep_ids_above(&mut self, other: &Project) {
        self.next_stem_id = self.next_stem_id.max(other.next_stem_id);
        self.next_slot_id = self.next_slot_id.max(other.next_slot_id);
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
use crate::engine_ports::{AudioEngine, EffectParam};
use crate::error::AppError;
use crate::event::Event;

/// Whether a value can live in the project: the project holds `f32` values, and a value
/// that is not a finite number (or that overflows an `f32`) would be refused.
fn storable(value: f64) -> bool {
    value.is_finite() && (value as f32).is_finite()
}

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
                // The state the plugin wrote last must survive the removal: an undo of the
                // removal brings the effect back, and it comes back with that state. The
                // engine is asked before the project is copied, so the snapshot the undo
                // restores holds it.
                self.capture_slot_state(slot);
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
                if self.project.is_none() {
                    return Err(AppError::NoProject);
                }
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
    ///
    /// The value is checked before the plugin is told about it, and the project is edited on
    /// a copy: a command that fails leaves the plugin, the project and the history as they
    /// were.
    fn set_effect_param(
        &mut self,
        slot: SlotId,
        param: u32,
        value: f64,
    ) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let project = self.project.clone().ok_or(AppError::NoProject)?;
        if project.slot(slot).is_none() {
            return Err(ProjectError::UnknownSlot(slot).into());
        }
        if !storable(value) {
            // The project could not hold the value, so the plugin is not told about it.
            return Err(ProjectError::NonFiniteValue.into());
        }
        let changed = self
            .engine
            .set_effect_param(slot, param, value)
            .map_err(port)?;
        if !storable(changed.value) {
            // The plugin reported a value the project cannot hold (a plugin that reports
            // something else): the plugin is put back where it was, and the project keeps
            // the value it had.
            self.restore_effect_param(slot, &changed, &project);
            return Err(ProjectError::NonFiniteValue.into());
        }
        let mut next = project;
        next.set_slot_param(slot, changed.slot_key(), changed.value as f32)?;
        self.project = Some(next);
        Ok(self.commit_edit(
            before,
            vec![Event::EffectParamChanged {
                slot,
                param: changed,
            }],
        ))
    }

    /// Puts a plugin's parameter back to the value the project holds, after the plugin
    /// reported a value the project cannot hold.
    fn restore_effect_param(&mut self, slot: SlotId, changed: &EffectParam, project: &Project) {
        let key = changed.slot_key();
        let value = project
            .slot(slot)
            .and_then(|s| s.params.get(&key))
            .map_or(changed.default, |v| f64::from(*v));
        if let Err(error) = self.engine.set_effect_param(slot, changed.id, value) {
            tracing::warn!(slot = slot.0, param = changed.id, %error, "could not restore a parameter");
        }
    }

    /// Copies the live state of every plugin effect into `project`; a slot the engine cannot
    /// answer for keeps the state it has (a missing plugin's state must survive).
    ///
    /// The state is the live one, so it is taken before the load: a chain that is rebuilt
    /// starts from the state the plugin really has.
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

    /// Copies the live state of one plugin effect into the open project.
    ///
    /// A plugin that is about to be removed must not lose the state it wrote last: an undo
    /// of the removal brings it back, and it comes back with that state.
    fn capture_slot_state(&mut self, slot: SlotId) {
        let Some(project) = self.project.as_mut() else {
            return;
        };
        if project.slot(slot).is_none() {
            return;
        }
        if let Ok(state) = self.engine.effect_state(slot) {
            let _ = project.set_slot_state(slot, Some(state));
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
            let params = match self.engine.effect_params(slot.id) {
                Ok(params) => params,
                Err(error) => {
                    tracing::warn!(slot = slot.id.0, %error, "could not read the parameters of an effect");
                    continue;
                }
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
    /// The id counters only ever grow: an undo installs an older snapshot, and its ids must
    /// not be handed out again.
    pub(super) fn apply_project(&mut self, mut next: Project) -> Result<Project, AppError> {
        let Some(current) = self.project.clone() else {
            return Err(AppError::NoProject);
        };
        next.keep_ids_above(&current);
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

Rewrite `undo` and `redo` in `session/history.rs`: the event carries the project **as it
stands**, not the snapshot the undo took (the state of a plugin is the live one):

```rust
    /// Restores the project of the last step.
    pub(super) fn undo(&mut self) -> Result<Vec<Event>, AppError> {
        self.end_open_gesture();
        let Some(target) = self.history.undo_target().cloned() else {
            return Ok(vec![self.history_event()]);
        };
        let replaced = self.apply_project(target)?;
        self.history.commit_undo(replaced);
        // The event carries the project as it stands, not the snapshot the undo took: the
        // state of a plugin is the live one.
        let mut events = Vec::new();
        events.extend(self.project_changed());
        events.push(self.history_event());
        Ok(events)
    }

    /// Restores the project of the last undone step.
    pub(super) fn redo(&mut self) -> Result<Vec<Event>, AppError> {
        self.end_open_gesture();
        let Some(target) = self.history.redo_target().cloned() else {
            return Ok(vec![self.history_event()]);
        };
        let replaced = self.apply_project(target)?;
        self.history.commit_redo(replaced);
        let mut events = Vec::new();
        events.extend(self.project_changed());
        events.push(self.history_event());
        Ok(events)
    }
```

- [ ] **Step 5b: the fake engine must model a running engine**

`FakeEngine` answers about a plugin effect only for the slots the **loaded** graph really
holds: a slot that was never loaded, or whose plugin has gone, is unknown to it, and the app
must then keep what the project holds. `crates/application/src/fakes.rs`:

```rust
    /// Makes `slot` save `state` from now on: the plugin wrote it.
    ///
    /// The engine only hands the state out for a slot it really loaded, so a state that was
    /// written before the slot was loaded is only seen after the next `load`.
    pub fn set_effect_state(&self, slot: SlotId, state: Vec<u8>) {
        self.effect_states.borrow_mut().insert(slot, state);
    }

    /// Makes the engine forget `slot`: it cannot answer for it any more, as if the plugin
    /// had disappeared. The state the project holds is then the only one left.
    pub fn forget_effect(&self, slot: SlotId) {
        self.effect_states.borrow_mut().remove(&slot);
        self.loaded_plugins.borrow_mut().remove(&slot);
    }

    /// Makes the plugin in `slot` answer `value` for `param` the next time it is asked, and
    /// to really hold that value afterwards: a plugin that reports something else.
    pub fn report_effect_param_once(&self, slot: SlotId, param: u32, value: f64) {
        self.reported_params
            .borrow_mut()
            .insert((slot, param), value);
    }
```

and in `impl AudioEngine for FakeEngine`:

```rust
    fn load(&mut self, spec: &GraphSpec) -> Result<(), PortError> {
        self.record(EngineCall::Load(spec.clone()))?;
        // The engine runs the plugin effects of the graph it just took.
        *self.loaded_plugins.borrow_mut() = spec
            .slots()
            .filter(|s| s.kind.plugin_id().is_some())
            .map(|s| s.id)
            .collect();
        Ok(())
    }
```

`effect_state` and `effect_params` refuse a slot that is not in `loaded_plugins`
(`"slot {n} has no running plugin"`), and `set_effect_param` answers with the value a
`report_effect_param_once` asked for instead of the one it was given.

- [ ] **Step 5c: `session/mix.rs` — no project, no mix**

`update_mix` reports `AppError::NoProject` when no project is open; `AppError::UnknownStem`
is for a stem that is not in the project that **is** open:

```rust
        let project = self.project.as_mut().ok_or(AppError::NoProject)?;
        let mut mix = project.stem(stem).ok_or(AppError::UnknownStem(stem))?.mix;
```

- [ ] **Step 6: The capture rule, and what an undo does to the plugin state**

**The rule.** The state of a plugin lives in `plugin-state/<slot-id>.bin` (spec S7) and is
written from the **live** plugin: the state a plugin holds is a snapshot of a running
process, and the audible state is the one that must be written to disk. The project therefore
holds the live state, and `capture_states` takes it **before** the load, because a rebuilt
plugin starts from `slot.state` — a state captured after the load would be lost.

**The trade-off, written down.** An undo installs an older snapshot of the project, and the
snapshot holds the state the project had then. But `capture_states` runs on the snapshot too,
so **an undo overwrites the plugin state in the project with the live one and the historical
state is dropped**. That is deliberate: the live plugin is the only thing that knows what the
plugin really is now, and the file that is written to disk must describe the plugin that
plays. The historical state is not a thing the app can restore anyway — the plugin instance
that wrote it is gone.

**The two riders that make the trade-off safe.**

1. The event an undo sends carries the project **as it stands** (the live state), not the
   snapshot the undo took. The UI rebuilds from the event, so the event and the project must
   be the same thing.
2. The state of an effect that is **removed** must survive the removal: an undo of the
   removal brings the effect back, and it comes back with the state the plugin wrote last.
   `handle_effect` asks the engine for the state of the slot it is about to remove, before
   the project is copied, so the snapshot the undo restores holds it.

**The ids.** The id counters are raised, never lowered (fact 4): a slot id that was used
before is never handed out again, so `plugin-state/<slot-id>.bin` can never be inherited by
another effect.

- [ ] **Step 7: Run to verify they pass**

Run: `cargo test -p infamous-application && cargo test -p infamous-domain` — Expected: all pass
(95 application tests, 61 domain tests).
If `a_parameter_drag_is_one_undo_step_and_undo_restores_the_plugin` fails on the final assertion,
check that `sync_params` sees `old` = the project *before* `apply_project` replaced it (that is why
`apply_project` clones `current` first).
If `live_state_is_captured_before_a_structural_reload` fails with the *old* state instead of the new
one, the state was captured after the load — it has to be captured before it, because a rebuilt
plugin starts from `slot.state`.

- [ ] **Step 8: Gate and commit**

```bash
mise run rs-check
git add -A crates
git commit -m "feat(application): effect chain and parameter commands with undo"
```
